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
//! messages cannot interleave read-move-write.

use std::collections::HashSet;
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
use airforce_modbot_core::TicketsConfig;

use crate::store::RedbStore;

/// Channels currently being processed (per-channel serialization).
fn in_flight() -> &'static Mutex<HashSet<u64>> {
    static S: OnceLock<Mutex<HashSet<u64>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

struct ChannelGuard(u64);

impl Drop for ChannelGuard {
    fn drop(&mut self) {
        let mut s = in_flight().lock().unwrap_or_else(|e| e.into_inner());
        s.remove(&self.0);
    }
}

/// Wait (bounded, ~5s) for exclusive access to one ticket channel.
async fn lock_channel(channel: u64) -> Option<ChannelGuard> {
    for _ in 0..100 {
        {
            let mut s = in_flight().lock().unwrap_or_else(|e| e.into_inner());
            if s.insert(channel) {
                return Some(ChannelGuard(channel));
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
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
    let mut revert: Option<Option<ChannelId>> = None;
    if let Some(target) = q::target_category(cfg, status, tier) {
        let target = validate_category(http, guild_id, &target).await?;
        let parent = current_parent(http, guild_id, channel).await?;
        if parent != Some(target) {
            // Parent change only; overwrites stay as they are (no sync).
            channel
                .edit(http, EditChannel::new().category(Some(target)))
                .await
                .map_err(|e| format!("move failed: {e}"))?;
            revert = Some(parent);
        }
    }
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
        if let Some(parent) = revert {
            // Keep channel placement and stored state in agreement.
            let _ = channel
                .edit(http, EditChannel::new().category(parent))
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
    let _guard = lock_channel(channel.get()).await;
    let ch = channel.get().to_string();
    if TicketQueueState::load(store, guild, &ch).is_some() {
        if let Err(e) = TicketQueueState::clear(store, guild, &ch) {
            eprintln!("⚠️ ticket queue: state clear failed for #{ch}: {e}");
        }
    }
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

/// Staff-only `!ticket status [team|user|owner]` in a ticket channel.
/// Returns `true` when the message was this command (consumed).
pub async fn on_command(ctx: &Context, store: &RedbStore, message: &Message) -> bool {
    let Some(cmd) = q::parse_status_command(&message.content) else {
        return false;
    };
    let Some((guild_id, cfg, opener_id)) = ticket_context(store, message) else {
        return false;
    };
    let guild = guild_id.get().to_string();
    let channel = message.channel_id;
    let author = message.author.id;
    let roles = member_roles(ctx, guild_id, author, Some(message)).await;
    let owner = is_server_owner(ctx, guild_id, author).await;

    let Some(_guard) = lock_channel(channel.get()).await else {
        say(ctx, channel, "Ticket is busy, try again in a moment.").await;
        return true;
    };
    // Re-check under the guard: the ticket may have closed meanwhile.
    if store.ticket_opener(&guild, channel.get()).is_none() {
        return true;
    }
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
        return true;
    }
    let current = state.as_ref().map(|s| s.status);
    match cmd {
        StatusCommand::Usage => say(ctx, channel, q::STATUS_USAGE).await,
        StatusCommand::Show => {
            let label = current.map(|s| s.label()).unwrap_or("not tracked");
            say(ctx, channel, format!("Ticket status: **{label}**")).await;
        }
        StatusCommand::Set(target) => {
            let authority = Authority {
                staff,
                escalator: q::is_escalator(&cfg, &roles, owner),
            };
            match q::next_status(current, false, QueueEvent::Manual { target, authority }) {
                Transition::Unchanged => {
                    say(
                        ctx,
                        channel,
                        format!("Ticket is already **{}**.", target.label()),
                    )
                    .await;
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
    true
}

/// Automatic routing for a regular message in a ticket (call after moderation
/// filters, so removed messages never count).
pub async fn on_reply(ctx: &Context, store: &RedbStore, message: &Message) {
    let Some((guild_id, cfg, opener_id)) = ticket_context(store, message) else {
        return;
    };
    if cfg.queue.is_internal(&message.content) {
        return;
    }
    let guild = guild_id.get().to_string();
    let channel = message.channel_id;
    let ch = channel.get().to_string();
    // Cheap pre-check without the guard: untracked or Waiting for Owner → nothing to do.
    match TicketQueueState::load(store, &guild, &ch) {
        Some(s) if s.opener_id == opener_id && s.status != QueueStatus::WaitingOwner => {}
        _ => return,
    }
    let author = message.author.id;
    let author_s = author.get().to_string();

    let Some(_guard) = lock_channel(channel.get()).await else {
        eprintln!("⚠️ ticket queue: #{ch} busy, status update skipped");
        return;
    };
    if store.ticket_opener(&guild, channel.get()).is_none() {
        return;
    }
    let Some(state) =
        TicketQueueState::load(store, &guild, &ch).filter(|s| s.opener_id == opener_id)
    else {
        return;
    };
    let participant = if author_s == opener_id {
        Participant::Opener
    } else {
        let roles = member_roles(ctx, guild_id, author, Some(message)).await;
        let staff = q::is_staff(&cfg, &state.tier_role_id, &roles, false)
            || is_server_owner(ctx, guild_id, author).await;
        q::classify_participant(&author_s, &opener_id, staff)
    };
    let event = QueueEvent::Message {
        participant,
        internal: false,
    };
    let Transition::Set(status) = q::next_status(Some(state.status), false, event) else {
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
        Some(author),
    )
    .await
    {
        eprintln!("⚠️ ticket queue: guild {guild} #{ch}: {e}");
    }
}
