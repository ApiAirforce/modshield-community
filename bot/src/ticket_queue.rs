//! Ticket queue — host side: tracks the queue status of open tickets and moves
//! ticket channels between the configured status categories.
//!
//! Pure rules live in `airforce_modbot_core::ticket_queue`. This module only
//! gathers inputs (author, roles, server owner), applies the decided status and
//! persists it. Moving a channel only changes its parent category: permission
//! overwrites are never edited or synced with the category.
//!
//! Failure handling: the channel is moved first and state is written only after
//! a successful move; if the state write fails the move is reverted
//! (best-effort). Work on one channel is serialized in-process so concurrent
//! messages cannot interleave read-move-write. Replies that arrive while the
//! channel is busy are queued (in message order) and routed by the task that
//! holds the channel before it releases it, so no reply is lost to a timeout.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serenity::all::{
    Channel, ChannelId, ChannelType, Context, EditChannel, GuildId, Http, Message, MessageType,
    UserId,
};

use airforce_modbot_core::ticket_queue::{
    self as q, Authority, Denial, Participant, QueueEvent, QueueStatus, StatusCommand,
    TicketQueueState, Transition,
};
use airforce_modbot_core::tickets::TicketStatus;
use airforce_modbot_core::TicketsConfig;

use crate::store::RedbStore;

/// Replies kept per busy channel; the oldest are dropped first (the newest
/// replies decide the status).
const MAX_PENDING: usize = 50;

/// A regular reply waiting to be routed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingReply {
    message_id: u64,
    author: UserId,
    participant: Participant,
}

/// Per-channel serialization state.
#[derive(Debug, Default)]
struct Slot {
    lifecycle: std::sync::Arc<tokio::sync::Mutex<()>>,
    busy: bool,
    pending: Vec<PendingReply>,
    /// Newest message id already reflected in the status; older events are stale.
    last_applied: u64,
}

impl Slot {
    /// Queue a reply; returns `true` when the caller now holds the channel.
    fn enqueue(&mut self, reply: PendingReply) -> bool {
        if reply.message_id > self.last_applied {
            self.pending.push(reply);
            if self.pending.len() > MAX_PENDING {
                self.pending.sort_by_key(|p| p.message_id);
                self.pending.remove(0);
            }
        }
        !std::mem::replace(&mut self.busy, true)
    }

    /// Take queued replies newer than the last applied one, oldest first.
    fn take_batch(&mut self) -> Vec<PendingReply> {
        let last = self.last_applied;
        let mut batch = std::mem::take(&mut self.pending);
        batch.retain(|p| p.message_id > last);
        batch.sort_by_key(|p| p.message_id);
        batch.dedup_by_key(|p| p.message_id);
        if let Some(newest) = batch.last() {
            self.last_applied = newest.message_id;
        }
        batch
    }
}

fn with_slots<R>(f: impl FnOnce(&mut HashMap<u64, Slot>) -> R) -> R {
    static S: OnceLock<Mutex<HashMap<u64, Slot>>> = OnceLock::new();
    let mut slots = S
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    f(&mut slots)
}

/// Serialize the dashboard's write with Discord placement and queue persistence.
/// The synchronous slots mutex is never held while waiting for Discord.
pub(crate) async fn lifecycle(channel: u64) -> tokio::sync::OwnedMutexGuard<()> {
    let mutex = with_slots(|slots| slots.entry(channel).or_default().lifecycle.clone());
    mutex.lock_owned().await
}

/// Exclusive access to one ticket channel.
struct ChannelGuard {
    channel: u64,
    held: bool,
}

impl ChannelGuard {
    fn held(channel: u64, acquired: bool) -> Option<Self> {
        // Never build a guard that wasn't acquired: its drop would release
        // someone else's hold.
        if acquired {
            Some(Self {
                channel,
                held: true,
            })
        } else {
            None
        }
    }

    fn try_acquire(channel: u64) -> Option<Self> {
        let acquired = with_slots(|slots| {
            let slot = slots.entry(channel).or_default();
            !std::mem::replace(&mut slot.busy, true)
        });
        Self::held(channel, acquired)
    }

    /// Queue `reply`; returns the guard when this caller must route the queue,
    /// `None` when the current holder will pick the reply up.
    fn enqueue(channel: u64, reply: PendingReply) -> Option<Self> {
        // Observers cannot advance the watermark or evict legitimate replies.
        if reply.participant == Participant::Other {
            return None;
        }
        let acquired = with_slots(|slots| slots.entry(channel).or_default().enqueue(reply));
        Self::held(channel, acquired)
    }

    /// Mark `message_id` as reflected in the status (older replies are stale).
    fn mark_applied(&self, message_id: u64) {
        with_slots(|slots| {
            if let Some(slot) = slots.get_mut(&self.channel) {
                slot.last_applied = slot.last_applied.max(message_id);
            }
        });
    }

    /// Next batch of queued replies, or release the channel when none are left
    /// (checked and released atomically, so no reply can be stranded).
    fn next_batch(&mut self) -> Option<Vec<PendingReply>> {
        if !self.held {
            return None;
        }
        let channel = self.channel;
        let batch = with_slots(|slots| {
            let slot = slots.get_mut(&channel)?;
            let batch = slot.take_batch();
            if batch.is_empty() {
                slot.busy = false;
                None
            } else {
                Some(batch)
            }
        });
        if batch.is_none() {
            self.held = false;
        }
        batch
    }
}

impl Drop for ChannelGuard {
    fn drop(&mut self) {
        if self.held {
            with_slots(|slots| {
                if let Some(slot) = slots.get_mut(&self.channel) {
                    slot.busy = false;
                }
            });
        }
    }
}

/// Wait (bounded, ~5s) for exclusive access to one ticket channel.
async fn lock_channel(channel: u64) -> Option<ChannelGuard> {
    for _ in 0..100 {
        if let Some(guard) = ChannelGuard::try_acquire(channel) {
            return Some(guard);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

fn forget_channel(channel: u64) {
    with_slots(|slots| {
        slots.remove(&channel);
    });
}

/// True when the support-ticket record linked to this channel is closed (e.g.
/// closed in the dashboard while the channel still exists).
fn workflow_closed(store: &RedbStore, guild: &str, channel: u64) -> bool {
    store
        .support_ticket_id_for_channel(guild, channel)
        .and_then(|id| store.get_support_ticket(guild, id))
        .is_some_and(|t| {
            t.channel_id.trim().parse::<u64>().ok() == Some(channel)
                && t.status == TicketStatus::Closed
        })
}

/// Discord definitively refused a request (4xx other than timeout / rate
/// limit), so nothing was created and trying another category cannot create a
/// duplicate. Network errors, timeouts and 5xx responses are ambiguous.
pub fn definitively_rejected(err: &serenity::Error) -> bool {
    match err {
        serenity::Error::Http(e) => e
            .status_code()
            .is_some_and(|s| is_definitive_rejection(s.as_u16())),
        _ => false,
    }
}

fn is_definitive_rejection(status: u16) -> bool {
    (400..500).contains(&status) && status != 408 && status != 429
}

fn tier_for(cfg: &TicketsConfig, member_role_ids: &[String]) -> String {
    cfg.matched_rule(member_role_ids)
        .map(|r| r.role_id.trim().to_string())
        .unwrap_or_default()
}

/// A category id that exists in **this** guild and is a category.
async fn validate_category(http: &Http, guild_id: GuildId, id: &str) -> Result<ChannelId, String> {
    let n: u64 = id
        .trim()
        .parse()
        .ok()
        .filter(|n| *n != 0)
        .ok_or_else(|| "invalid category id".to_string())?;
    match ChannelId::new(n).to_channel(http).await {
        Ok(Channel::Guild(gc)) if gc.guild_id == guild_id && gc.kind == ChannelType::Category => {
            Ok(gc.id)
        }
        Ok(_) => Err("configured id is not a category of this server".into()),
        Err(e) => Err(format!("category lookup failed: {e}")),
    }
}

async fn current_parent(
    http: &Http,
    guild_id: GuildId,
    channel: ChannelId,
) -> Result<Option<ChannelId>, String> {
    match channel.to_channel(http).await {
        Ok(Channel::Guild(gc)) if gc.guild_id == guild_id => Ok(gc.parent_id),
        Ok(_) => Err("ticket channel is not in this server".into()),
        Err(e) => Err(format!("channel lookup failed: {e}")),
    }
}

/// A completed move; `previous` is the parent before the move.
struct Moved {
    previous: Option<ChannelId>,
}

/// Put the channel into the category for `status` when one applies and it
/// isn't there yet. Only the parent changes; overwrites are never synced.
async fn place(
    http: &Http,
    guild_id: GuildId,
    channel: ChannelId,
    cfg: &TicketsConfig,
    tier: &str,
    status: QueueStatus,
) -> Result<Option<Moved>, String> {
    let Some(target) = q::target_category(cfg, status, tier) else {
        return Ok(None);
    };
    let target = validate_category(http, guild_id, &target).await?;
    let parent = current_parent(http, guild_id, channel).await?;
    if parent == Some(target) {
        return Ok(None);
    }
    channel
        .edit(http, EditChannel::new().category(Some(target)))
        .await
        .map_err(|e| format!("move failed: {e}"))?;
    Ok(Some(Moved { previous: parent }))
}

/// Move (if configured) and persist `status`. Caller holds the channel guard.
#[allow(clippy::too_many_arguments)]
async fn apply_status(
    http: &Http,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    cfg: &TicketsConfig,
    opener_id: &str,
    tier: &str,
    status: QueueStatus,
    actor: Option<UserId>,
) -> Result<(), String> {
    let moved = place(http, guild_id, channel, cfg, tier, status).await?;
    let state = TicketQueueState {
        guild_id: guild_id.get().to_string(),
        channel_id: channel.get().to_string(),
        opener_id: opener_id.to_string(),
        status,
        tier_role_id: tier.to_string(),
        updated_unix: chrono::Utc::now().timestamp(),
        updated_by: actor.map(|u| u.get().to_string()).unwrap_or_default(),
    };
    if let Err(e) = state.save(store) {
        if let Some(moved) = moved {
            // Keep channel placement and stored state in agreement.
            let _ = channel
                .edit(http, EditChannel::new().category(moved.previous))
                .await;
        }
        return Err(format!("state save failed: {e}"));
    }
    Ok(())
}

/// Category to create a new ticket in (Waiting for Team), when the queue is
/// active and the configured category is valid for this guild.
pub async fn initial_category(
    http: &Http,
    guild_id: GuildId,
    cfg: &TicketsConfig,
    member_role_ids: &[String],
) -> Option<ChannelId> {
    let tier = tier_for(cfg, member_role_ids);
    let target = q::target_category(cfg, QueueStatus::WaitingTeam, &tier)?;
    match validate_category(http, guild_id, &target).await {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("⚠️ ticket queue: guild {guild_id}: {e}; using default category");
            None
        }
    }
}

/// Record a freshly created ticket as Waiting for Team.
pub fn on_opened(
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    opener: UserId,
    cfg: &TicketsConfig,
    member_role_ids: &[String],
) {
    if !q::queue_active(cfg) {
        return;
    }
    let Transition::Set(status) = q::next_status(None, false, QueueEvent::Opened) else {
        return;
    };
    let state = TicketQueueState {
        guild_id: guild_id.get().to_string(),
        channel_id: channel.get().to_string(),
        opener_id: opener.get().to_string(),
        status,
        tier_role_id: tier_for(cfg, member_role_ids),
        updated_unix: chrono::Utc::now().timestamp(),
        updated_by: String::new(),
    };
    if let Err(e) = state.save(store) {
        eprintln!(
            "⚠️ ticket queue: state save failed for #{}: {e}",
            channel.get()
        );
    }
}

/// Drop queue state when a ticket closes.
pub async fn on_closed(store: &RedbStore, guild: &str, channel: ChannelId) {
    // A close must not time out and clear the state under a running move.
    let _guard = loop {
        if let Some(guard) = ChannelGuard::try_acquire(channel.get()) {
            break guard;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let _lifecycle = lifecycle(channel.get()).await;
    let closed_unix = chrono::Utc::now().timestamp();
    if let Err(e) = store.close_support_ticket_by_channel(guild, channel.get(), closed_unix) {
        eprintln!("⚠️ tickets record close failed: {e}");
    }
    let _ = store.forget_ticket(guild, channel.get());
    let ch = channel.get().to_string();
    if TicketQueueState::load(store, guild, &ch).is_some() {
        if let Err(e) = TicketQueueState::clear(store, guild, &ch) {
            eprintln!("⚠️ ticket queue: state clear failed for #{ch}: {e}");
        }
    }
    // Queued replies of a closed ticket are discarded.
    forget_channel(channel.get());
}

fn is_regular_human(message: &Message) -> bool {
    !message.author.bot
        && message.webhook_id.is_none()
        && matches!(
            message.kind,
            MessageType::Regular | MessageType::InlineReply
        )
}

async fn member_roles(
    ctx: &Context,
    guild_id: GuildId,
    user: UserId,
    message: Option<&Message>,
) -> Vec<String> {
    if let Some(m) = message.and_then(|m| m.member.as_ref()) {
        return m.roles.iter().map(|r| r.get().to_string()).collect();
    }
    guild_id
        .member(&ctx.http, user)
        .await
        .map(|m| m.roles.iter().map(|r| r.get().to_string()).collect())
        .unwrap_or_default()
}

async fn is_server_owner(ctx: &Context, guild_id: GuildId, user: UserId) -> bool {
    let cached = ctx.cache.guild(guild_id).map(|g| g.owner_id);
    let owner = match cached {
        Some(o) => Some(o),
        None => ctx.http.get_guild(guild_id).await.ok().map(|g| g.owner_id),
    };
    owner == Some(user)
}

/// Ticket context `(guild, config, opener id)` when the queue is active and
/// `message` is a regular human message in an open ticket of its own guild.
fn ticket_context(
    store: &RedbStore,
    message: &Message,
) -> Option<(GuildId, TicketsConfig, String)> {
    let guild_id = message.guild_id?;
    if !is_regular_human(message) {
        return None;
    }
    let guild = guild_id.get().to_string();
    let cfg = TicketsConfig::load_for_guild(store, &guild);
    if !q::queue_active(&cfg) {
        return None;
    }
    let opener = store.ticket_opener(&guild, message.channel_id.get())?;
    Some((guild_id, cfg, opener.to_string()))
}

async fn say(ctx: &Context, channel: ChannelId, text: impl Into<String>) {
    let _ = channel.say(&ctx.http, text.into()).await;
}

/// True when `message` is `!ticket status …` in a live ticket with the queue
/// on. The host runs its message-removal filters first and only then hands
/// the message to [`on_command`].
pub fn is_status_command(store: &RedbStore, message: &Message) -> bool {
    q::parse_status_command(&message.content).is_some() && ticket_context(store, message).is_some()
}

/// Staff-only `!ticket status [team|user|owner]` in a ticket channel.
/// Returns `true` when the message was this command (consumed).
pub async fn on_command(ctx: &Context, store: &RedbStore, message: &Message) -> bool {
    let Some(cmd) = q::parse_status_command(&message.content) else {
        return false;
    };
    let Some((guild_id, _, _)) = ticket_context(store, message) else {
        return false;
    };
    let channel = message.channel_id;
    let Some(guard) = lock_channel(channel.get()).await else {
        say(ctx, channel, "Ticket is busy, try again in a moment.").await;
        return true;
    };
    run_command(ctx, store, message, guild_id, cmd, &guard).await;
    // Route replies that queued up while the command held the channel.
    drain(ctx, store, guild_id, channel, guard).await;
    true
}

/// Command body; runs under the channel guard. Config, ticket, caller
/// membership and ownership are all read after the guard was taken, so an
/// authority change made while waiting applies.
async fn run_command(
    ctx: &Context,
    store: &RedbStore,
    message: &Message,
    guild_id: GuildId,
    cmd: StatusCommand,
    guard: &ChannelGuard,
) {
    let guild = guild_id.get().to_string();
    let channel = message.channel_id;
    let author = message.author.id;
    let _lifecycle = lifecycle(channel.get()).await;
    let cfg = TicketsConfig::load_for_guild(store, &guild);
    if !q::queue_active(&cfg) {
        return;
    }
    let Some(opener_id) = store
        .ticket_opener(&guild, channel.get())
        .map(|o| o.to_string())
    else {
        return;
    };
    let closed = workflow_closed(store, &guild, channel.get());
    // Current membership (not the message snapshot) and current ownership.
    let roles = member_roles(ctx, guild_id, author, None).await;
    let owner = is_server_owner(ctx, guild_id, author).await;
    let state = TicketQueueState::load(store, &guild, &channel.get().to_string())
        .filter(|s| s.opener_id == opener_id);
    let tier = match &state {
        Some(s) => s.tier_role_id.clone(),
        None => {
            let opener_roles = match opener_id.parse::<u64>().ok().filter(|n| *n != 0) {
                Some(o) => member_roles(ctx, guild_id, UserId::new(o), None).await,
                None => Vec::new(),
            };
            tier_for(&cfg, &opener_roles)
        }
    };
    let staff = q::is_staff(&cfg, &tier, &roles, owner);
    if !staff {
        say(ctx, channel, "Only ticket staff can use this command.").await;
        return;
    }
    let current = state.as_ref().map(|s| s.status);
    match cmd {
        StatusCommand::Usage => say(ctx, channel, q::STATUS_USAGE).await,
        StatusCommand::Show => {
            let label = if closed {
                "closed"
            } else {
                current.map(|s| s.label()).unwrap_or("not tracked")
            };
            say(ctx, channel, format!("Ticket status: **{label}**")).await;
        }
        StatusCommand::Set(_) if closed => {
            say(
                ctx,
                channel,
                "This ticket is closed; its queue status is not changed.",
            )
            .await;
        }
        StatusCommand::Set(target) => {
            let authority = Authority {
                staff,
                escalator: q::is_escalator(&cfg, &roles, owner),
            };
            match q::next_status(current, closed, QueueEvent::Manual { target, authority }) {
                Transition::Unchanged => {
                    // Authorized, same status: repair the placement only (e.g.
                    // after an admin fixed the category); no state write.
                    guard.mark_applied(message.id.get());
                    let placed = place(&ctx.http, guild_id, channel, &cfg, &tier, target).await;
                    let text = match placed {
                        Ok(Some(_)) => format!(
                            "Ticket is already **{}**; moved it to its category.",
                            target.label()
                        ),
                        Ok(None) => format!("Ticket is already **{}**.", target.label()),
                        Err(e) => {
                            eprintln!("⚠️ ticket queue: guild {guild} #{}: {e}", channel.get());
                            format!(
                                "Ticket is already **{}**, but it could not be moved to its category. Check the queue categories and the bot's Manage Channels permission.",
                                target.label()
                            )
                        }
                    };
                    say(ctx, channel, text).await;
                }
                Transition::Denied(Denial::NotStaff) => {
                    say(ctx, channel, "Only ticket staff can use this command.").await;
                }
                Transition::Denied(Denial::NotEscalator) => {
                    say(
                        ctx,
                        channel,
                        "Only authorized staff can move a ticket into or out of Waiting for Owner.",
                    )
                    .await;
                }
                Transition::Set(status) => {
                    match apply_status(
                        &ctx.http,
                        store,
                        guild_id,
                        channel,
                        &cfg,
                        &opener_id,
                        &tier,
                        status,
                        Some(author),
                    )
                    .await
                    {
                        Ok(()) => {
                            // Replies older than this command must not override it.
                            guard.mark_applied(message.id.get());
                            say(
                                ctx,
                                channel,
                                format!("Ticket status set to **{}**.", status.label()),
                            )
                            .await;
                        }
                        Err(e) => {
                            eprintln!("⚠️ ticket queue: guild {guild} #{}: {e}", channel.get());
                            say(
                                ctx,
                                channel,
                                "Could not update the ticket status. Check the queue categories and the bot's Manage Channels permission.",
                            )
                            .await;
                        }
                    }
                }
            }
        }
    }
}

/// Automatic routing for a regular message in a ticket (call after moderation
/// filters, so removed messages never count). If the channel is busy the reply
/// is queued and routed by the current holder; it is never dropped on a wait.
pub async fn on_reply(ctx: &Context, store: &RedbStore, message: &Message) {
    let Some((guild_id, cfg, opener_id)) = ticket_context(store, message) else {
        return;
    };
    let channel = message.channel_id;
    if cfg.queue.is_internal(&message.content)
        || workflow_closed(store, &guild_id.get().to_string(), channel.get())
    {
        return;
    }
    let guild = guild_id.get().to_string();
    let author = message.author.id;
    let participant = if author.to_string() == opener_id {
        Participant::Opener
    } else {
        let Some(state) = TicketQueueState::load(store, &guild, &channel.get().to_string())
            .filter(|s| s.opener_id == opener_id)
        else {
            return;
        };
        let roles = member_roles(ctx, guild_id, author, Some(message)).await;
        let staff = q::is_staff(&cfg, &state.tier_role_id, &roles, false)
            || is_server_owner(ctx, guild_id, author).await;
        q::classify_participant(&author.to_string(), &opener_id, staff)
    };
    let reply = PendingReply {
        message_id: message.id.get(),
        author,
        participant,
    };
    let Some(guard) = ChannelGuard::enqueue(channel.get(), reply) else {
        return;
    };
    drain(ctx, store, guild_id, channel, guard).await;
}

/// Route queued replies until none are left, then release the channel.
async fn drain(
    ctx: &Context,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    mut guard: ChannelGuard,
) {
    while let Some(batch) = guard.next_batch() {
        route_batch(ctx, store, guild_id, channel, &batch).await;
    }
}

/// Apply one batch of replies (oldest first) as a single transition. Runs under
/// the channel guard and re-reads config and ticket state.
async fn route_batch(
    ctx: &Context,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    batch: &[PendingReply],
) {
    let _lifecycle = lifecycle(channel.get()).await;
    let guild = guild_id.get().to_string();
    let ch = channel.get().to_string();
    let cfg = TicketsConfig::load_for_guild(store, &guild);
    if !q::queue_active(&cfg) {
        return;
    }
    let Some(opener_id) = store
        .ticket_opener(&guild, channel.get())
        .map(|o| o.to_string())
    else {
        return;
    };
    let closed = workflow_closed(store, &guild, channel.get());
    let Some(state) =
        TicketQueueState::load(store, &guild, &ch).filter(|s| s.opener_id == opener_id)
    else {
        return;
    };
    let participants = batch.iter().map(|r| r.participant);
    let actor = batch.last().map(|r| r.author);
    let folded = q::fold_messages(Some(state.status), closed, participants);
    let Transition::Set(status) = folded else {
        return;
    };
    if let Err(e) = apply_status(
        &ctx.http,
        store,
        guild_id,
        channel,
        &cfg,
        &opener_id,
        &state.tier_role_id,
        status,
        actor,
    )
    .await
    {
        eprintln!("⚠️ ticket queue: guild {guild} #{ch}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(id: u64, author: u64) -> PendingReply {
        PendingReply {
            message_id: id,
            author: UserId::new(author),
            participant: Participant::Staff,
        }
    }

    fn ids(batch: &[PendingReply]) -> Vec<u64> {
        batch.iter().map(|r| r.message_id).collect()
    }

    #[test]
    fn replies_queue_while_busy_and_drain_in_order() {
        let ch = 9_000_001;
        // A staff reply takes the channel and starts its move...
        let mut holder = ChannelGuard::enqueue(ch, reply(10, 2)).expect("idle channel");
        assert_eq!(holder.next_batch().as_deref().map(ids), Some(vec![10]));
        // ...replies arriving meanwhile are queued for the holder, not dropped.
        assert!(ChannelGuard::enqueue(ch, reply(12, 1)).is_none());
        assert!(ChannelGuard::enqueue(ch, reply(11, 3)).is_none());
        assert!(ChannelGuard::try_acquire(ch).is_none());
        assert_eq!(holder.next_batch().as_deref().map(ids), Some(vec![11, 12]));
        // An event older than what was already applied is stale.
        assert!(ChannelGuard::enqueue(ch, reply(9, 1)).is_none());
        assert!(holder.next_batch().is_none());
        // Released atomically with the empty check.
        let next = ChannelGuard::try_acquire(ch);
        assert!(next.is_some());
        drop(next);
        forget_channel(ch);
    }

    #[test]
    fn manual_command_makes_older_replies_stale() {
        let ch = 9_000_002;
        let mut guard = ChannelGuard::try_acquire(ch).expect("idle channel");
        assert!(ChannelGuard::enqueue(ch, reply(20, 1)).is_none());
        assert!(ChannelGuard::enqueue(ch, reply(30, 1)).is_none());
        guard.mark_applied(25);
        assert_eq!(guard.next_batch().as_deref().map(ids), Some(vec![30]));
        assert!(guard.next_batch().is_none());
        forget_channel(ch);
    }

    #[test]
    fn dropped_guard_releases_channel() {
        let ch = 9_000_003;
        let guard = ChannelGuard::try_acquire(ch).expect("idle channel");
        assert!(ChannelGuard::try_acquire(ch).is_none());
        drop(guard);
        assert!(ChannelGuard::try_acquire(ch).is_some());
        forget_channel(ch);
    }

    #[test]
    fn observers_never_evict_replies_or_advance_the_watermark() {
        let ch = 9_000_004;
        let mut holder = ChannelGuard::try_acquire(ch).unwrap();
        assert!(ChannelGuard::enqueue(ch, reply(10, 2)).is_none());
        for id in 100..200 {
            let mut ignored = reply(id, 3);
            ignored.participant = Participant::Other;
            assert!(ChannelGuard::enqueue(ch, ignored).is_none());
        }
        assert_eq!(holder.next_batch().as_deref().map(ids), Some(vec![10]));
        assert!(ChannelGuard::enqueue(ch, reply(11, 2)).is_none());
        assert_eq!(holder.next_batch().as_deref().map(ids), Some(vec![11]));
        assert!(holder.next_batch().is_none());
        forget_channel(ch);
    }

    #[tokio::test]
    async fn discord_close_waits_for_real_holder_and_clears_afterwards() {
        let db = TempDb::new("serialize");
        let ch = 9_000_005;
        db.store.remember_ticket("1", ch, 42).unwrap();
        let holder = ChannelGuard::try_acquire(ch).unwrap();
        let close = on_closed(&db.store, "1", ChannelId::new(ch));
        tokio::pin!(close);
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut close)
            .await
            .is_err());
        assert_eq!(db.store.ticket_opener("1", ch), Some(42));
        drop(holder);
        close.await;
        assert_eq!(db.store.ticket_opener("1", ch), None);
        assert!(!with_slots(|slots| slots.contains_key(&ch)));
    }

    #[test]
    fn pending_replies_are_bounded_keeping_the_newest() {
        let mut slot = Slot {
            busy: true,
            ..Default::default()
        };
        for id in 1..=(MAX_PENDING as u64 + 5) {
            assert!(!slot.enqueue(reply(id, 1)));
        }
        let batch = slot.take_batch();
        assert_eq!(batch.len(), MAX_PENDING);
        assert_eq!(batch.first().map(|r| r.message_id), Some(6));
        assert_eq!(slot.last_applied, MAX_PENDING as u64 + 5);
    }

    #[test]
    fn only_definitive_rejections_fall_back() {
        for status in [400, 403, 404] {
            assert!(is_definitive_rejection(status), "{status}");
        }
        for status in [200, 408, 429, 500, 502, 503] {
            assert!(!is_definitive_rejection(status), "{status}");
        }
    }

    struct TempDb {
        path: std::path::PathBuf,
        store: RedbStore,
    }

    impl TempDb {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            let path = std::env::temp_dir().join(format!(
                "ticket-queue-{tag}-{}-{nanos}.redb",
                std::process::id()
            ));
            let store = RedbStore::open(path.to_str().expect("utf-8 temp path")).expect("open");
            Self { path, store }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    #[tokio::test]
    async fn ticket_closed_in_dashboard_is_not_routed() {
        use QueueStatus::*;
        let db = TempDb::new("closed");
        let s = &db.store;
        let (guild, channel, opener) = ("1", 500_u64, 42_u64);
        s.remember_ticket(guild, channel, opener).unwrap();
        let rec = s
            .add_support_ticket(guild, channel, opener, "default", 0, "", 1)
            .unwrap();
        TicketQueueState {
            guild_id: guild.into(),
            channel_id: channel.to_string(),
            opener_id: opener.to_string(),
            status: WaitingUser,
            tier_role_id: String::new(),
            updated_unix: 1,
            updated_by: String::new(),
        }
        .save(s)
        .unwrap();
        assert!(!workflow_closed(s, guild, channel));

        let moving = lifecycle(channel).await;
        let close = crate::dashboard::test_close_ticket(s, guild, rec.id);
        tokio::pin!(close);
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut close)
            .await
            .is_err());
        assert!(!workflow_closed(s, guild, channel));
        drop(moving);
        close.await;
        assert_eq!(s.ticket_opener(guild, channel), Some(opener));

        let closed = workflow_closed(s, guild, channel);
        assert!(closed);
        // Replies don't move it...
        assert_eq!(
            q::fold_messages(Some(WaitingUser), closed, [Participant::Opener]),
            Transition::Unchanged
        );
        // ...and neither do authorized status commands.
        let manual = QueueEvent::Manual {
            target: WaitingOwner,
            authority: Authority {
                staff: true,
                escalator: true,
            },
        };
        assert_eq!(
            q::next_status(Some(WaitingUser), closed, manual),
            Transition::Unchanged
        );
        // Records are guild-scoped.
        assert!(!workflow_closed(s, "2", channel));
    }
}
