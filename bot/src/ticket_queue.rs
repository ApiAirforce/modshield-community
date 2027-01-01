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
//! (best-effort). When Discord's answer to a move is ambiguous, the channel is
//! read back; if it is not confirmed in the target category (including when the
//! read still sees the old parent while Discord may still be applying the edit,
//! or when the read fails), the ticket is flagged as needing reconciliation
//! instead of reporting success or a definitive failure. Work on one channel is serialized in-process so concurrent
//! messages cannot interleave read-move-write. Replies that arrive while the
//! channel is busy are queued (in message order) and routed by the task that
//! holds the channel before it releases it, so no reply is lost to a timeout.
//! Replies seen before any queue state is saved are classified later, against
//! the saved state; while a status command initializes tracking it publishes
//! the staff role set of the tier it resolved, so such replies are qualified
//! on arrival (before the pending limit applies). `!close` first marks the channel closing (no new routing or
//! commands), lets in-flight work finish, then clears it. The lifecycle lock
//! lives apart from the routing slots so its identity survives the close.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use serenity::all::{
    Channel, ChannelId, ChannelType, Context, EditChannel, GuildId, Http, Message, MessageType,
    UserId,
};
use serenity::http::CacheHttp;

use airforce_modbot_core::ticket_queue::{
    self as q, Authority, Denial, Participant, QueueEvent, QueueStatus, StatusCommand,
    TicketQueueState, Transition,
};
use airforce_modbot_core::tickets::TicketStatus;
use airforce_modbot_core::TicketsConfig;

use crate::store::{Alert, RedbStore, TicketEdits};

/// Replies kept per busy channel; the oldest are dropped first (the newest
/// replies decide the status).
const MAX_PENDING: usize = 50;

/// How a queued reply's author takes part in the ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Role {
    /// Classified against the saved queue state when the reply arrived.
    Known(Participant),
    /// No queue state was saved yet (e.g. a command is initializing tracking);
    /// classified against the saved state when routed, under the lifecycle lock.
    Deferred { roles: Vec<String>, owner: bool },
}

/// A regular reply waiting to be routed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingReply {
    message_id: u64,
    author: UserId,
    role: Role,
}

impl PendingReply {
    fn is_deferred(&self) -> bool {
        matches!(self.role, Role::Deferred { .. })
    }
}

/// Staff qualification published by a status command that initializes
/// tracking: the opener and the staff roles of the tier it resolved (the tier
/// its state is saved with).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Published {
    opener_id: String,
    staff_roles: Vec<String>,
}

impl Published {
    /// Qualify a deferred reply against the published tier; same rule as
    /// [`plan_route`] (`is_staff(roles) || owner`).
    fn qualify(&self, reply: &mut PendingReply) {
        let participant = match &reply.role {
            Role::Deferred { roles, owner } => {
                let staff = *owner
                    || roles
                        .iter()
                        .map(|r| r.trim())
                        .any(|r| !r.is_empty() && self.staff_roles.iter().any(|s| s.trim() == r));
                q::classify_participant(&reply.author.to_string(), &self.opener_id, staff)
            }
            Role::Known(_) => return,
        };
        reply.role = Role::Known(participant);
    }
}

/// Per-channel serialization state.
#[derive(Debug, Default)]
struct Slot {
    busy: bool,
    /// `!close` started: no new routing work is admitted; in-flight work finishes.
    closing: bool,
    pending: Vec<PendingReply>,
    /// Newest message id already reflected in the status; older events are stale.
    last_applied: u64,
    /// Tier qualification published by the holding command, if any.
    published: Option<Published>,
    /// Staff was already warned in-channel that automatic routing could not
    /// confirm a category move; cleared once placement/status succeeds again.
    reconciliation_notified: bool,
    /// Exact category of a confirmed repair whose database commit failed.
    /// Any fresh edit invalidates this evidence before the request leaves.
    pending_clear: Option<ChannelId>,
}

impl Slot {
    /// Publish `published` and qualify the deferred replies already queued.
    fn publish(&mut self, published: Published) {
        for reply in &mut self.pending {
            published.qualify(reply);
        }
        // Observers cannot evict legitimate replies.
        self.pending
            .retain(|p| p.role != Role::Known(Participant::Other));
        self.published = Some(published);
    }

    /// Queue a reply; returns `true` when the caller now holds the channel.
    fn enqueue(&mut self, mut reply: PendingReply) -> bool {
        if self.closing {
            return false;
        }
        // Qualify before the limit applies, so a staff reply isn't evicted
        // as unqualified.
        if let Some(published) = &self.published {
            published.qualify(&mut reply);
            if reply.role == Role::Known(Participant::Other) {
                return false;
            }
        }
        if reply.message_id > self.last_applied {
            self.pending.push(reply);
            if self.pending.len() > MAX_PENDING {
                self.pending.sort_by_key(|p| p.message_id);
                // During membership lookup a full run of opener messages must
                // not evict a newer potential staff reply. Only the newest
                // opener can affect the final status. Preserve it even if the
                // rest of the batch turns out to be observers.
                let first_deferred = self.pending.iter().position(PendingReply::is_deferred);
                let victim = if let Some(deferred) = first_deferred {
                    let mut openers = self
                        .pending
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.role == Role::Known(Participant::Opener));
                    match (openers.next(), openers.next()) {
                        (Some((older, _)), Some(_)) => older,
                        _ => deferred,
                    }
                } else {
                    0
                };
                self.pending.remove(victim);
            }
        }
        !std::mem::replace(&mut self.busy, true)
    }

    /// Take queued replies newer than the last applied one, oldest first.
    /// Deferred replies do not advance the watermark until qualified. Nothing
    /// is handed out once the close has started.
    fn take_batch(&mut self) -> Vec<PendingReply> {
        if self.closing {
            self.pending.clear();
            return Vec::new();
        }
        let last = self.last_applied;
        let mut batch = std::mem::take(&mut self.pending);
        batch.retain(|p| p.message_id > last);
        batch.sort_by_key(|p| p.message_id);
        batch.dedup_by_key(|p| p.message_id);
        if let Some(newest) = batch.iter().rev().find(|p| !p.is_deferred()) {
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

type LifecycleLock = Arc<tokio::sync::Mutex<()>>;

/// The lifecycle mutex of `channel`. Kept apart from the routing slots so its
/// identity stays stable while any holder or waiter references it, even after
/// the slot was removed on close. Only entries with no references are pruned.
fn lifecycle_mutex(channel: u64) -> LifecycleLock {
    static L: OnceLock<Mutex<HashMap<u64, Weak<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let mut locks = L
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(live) = locks.get(&channel).and_then(Weak::upgrade) {
        return live;
    }
    locks.retain(|_, w| w.strong_count() > 0);
    let fresh = LifecycleLock::default();
    locks.insert(channel, Arc::downgrade(&fresh));
    fresh
}

/// Serialize the dashboard's write with Discord placement and queue persistence.
/// The synchronous maps are never held while waiting for Discord.
pub(crate) async fn lifecycle(channel: u64) -> tokio::sync::OwnedMutexGuard<()> {
    lifecycle_mutex(channel).lock_owned().await
}

fn is_closing(channel: u64) -> bool {
    with_slots(|slots| slots.get(&channel).is_some_and(|s| s.closing))
}

fn reconciliation_notified(channel: u64) -> bool {
    with_slots(|slots| {
        slots
            .get(&channel)
            .is_some_and(|s| s.reconciliation_notified)
    })
}

/// Called with the lifecycle lock after the dashboard close transaction
/// has removed the durable incident marker.
pub(crate) fn dashboard_closed(channel: u64) {
    set_reconciliation_notified(channel, false);
}

fn clear_incident(store: &RedbStore, channel: u64) -> Result<(), String> {
    store.confirm_ticket_placement(channel, None, None)?;
    set_reconciliation_notified(channel, false);
    Ok(())
}

fn set_reconciliation_notified(channel: u64, notified: bool) {
    with_slots(|slots| {
        if notified {
            slots.entry(channel).or_default().reconciliation_notified = true;
        } else if let Some(slot) = slots.get_mut(&channel) {
            slot.reconciliation_notified = false;
            slot.pending_clear = None;
        }
    });
}

/// Close intent for one channel; cleared if the close is abandoned midway.
struct CloseIntent(u64);

impl Drop for CloseIntent {
    fn drop(&mut self) {
        with_slots(|slots| {
            if let Some(slot) = slots.get_mut(&self.0) {
                slot.closing = false;
            }
        });
    }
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

    /// Take the idle channel; refused once a close has started.
    fn try_acquire(channel: u64) -> Option<Self> {
        let acquired = with_slots(|slots| {
            let slot = slots.entry(channel).or_default();
            !slot.closing && !std::mem::replace(&mut slot.busy, true)
        });
        Self::held(channel, acquired)
    }

    /// Mark the channel closing (blocking new work) and take it when idle.
    fn acquire_for_close(channel: u64) -> Option<Self> {
        let acquired = with_slots(|slots| {
            let slot = slots.entry(channel).or_default();
            slot.closing = true;
            !std::mem::replace(&mut slot.busy, true)
        });
        Self::held(channel, acquired)
    }

    /// Discard the channel's routing state while held, without releasing a
    /// slot that a later message may have created.
    fn forget(mut self) {
        self.held = false;
        forget_channel(self.channel);
    }

    /// Queue `reply`; returns the guard when this caller must route the queue,
    /// `None` when the current holder will pick the reply up.
    fn enqueue(channel: u64, reply: PendingReply) -> Option<Self> {
        // Observers cannot advance the watermark or evict legitimate replies.
        if reply.role == Role::Known(Participant::Other) {
            return None;
        }
        let acquired = with_slots(|slots| slots.entry(channel).or_default().enqueue(reply));
        Self::held(channel, acquired)
    }

    /// Publish the tier qualification for as long as the returned value lives
    /// (cleared on drop, including when the command is canceled).
    fn publish(&self, published: Published) -> Publication {
        with_slots(|slots| {
            if let Some(slot) = slots.get_mut(&self.channel) {
                if self.held && !slot.closing {
                    slot.publish(published);
                }
            }
        });
        Publication(self.channel)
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

/// A published tier qualification; withdrawn when dropped.
struct Publication(u64);

impl Drop for Publication {
    fn drop(&mut self) {
        with_slots(|slots| {
            if let Some(slot) = slots.get_mut(&self.0) {
                slot.published = None;
            }
        });
    }
}

#[derive(Debug, PartialEq, Eq)]
enum LockError {
    Busy,
    Closing,
}

/// Wait (bounded, ~5s) for exclusive access to one ticket channel; gives up
/// at once when the ticket is closing.
async fn lock_channel(channel: u64) -> Result<ChannelGuard, LockError> {
    for _ in 0..100 {
        if let Some(guard) = ChannelGuard::try_acquire(channel) {
            return Ok(guard);
        }
        if is_closing(channel) {
            return Err(LockError::Closing);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(LockError::Busy)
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

/// Ticket inputs re-read right before any Discord effect.
struct TicketView {
    cfg: TicketsConfig,
    opener_id: String,
    closed: bool,
    state: Option<TicketQueueState>,
}

/// Common boundary for routing and manual commands: `None` once `!close` has
/// started or the ticket is no longer mapped. The caller checks that the queue
/// is active for `cfg`.
fn ticket_view(
    store: &RedbStore,
    guild: &str,
    channel: u64,
    cfg: TicketsConfig,
) -> Option<TicketView> {
    if is_closing(channel) {
        return None;
    }
    let opener_id = store.ticket_opener(guild, channel)?.to_string();
    let closed = workflow_closed(store, guild, channel);
    let state = TicketQueueState::load(store, guild, &channel.to_string())
        .filter(|s| s.opener_id == opener_id);
    Some(TicketView {
        cfg,
        opener_id,
        closed,
        state,
    })
}

/// Early reply filter (before any Discord request): internal notes, tickets
/// closed in the dashboard and tickets being closed are not routed.
fn admit_reply(
    store: &RedbStore,
    guild: &str,
    cfg: &TicketsConfig,
    channel: u64,
    content: &str,
) -> bool {
    !cfg.queue.is_internal(content)
        && !workflow_closed(store, guild, channel)
        && !is_closing(channel)
}

/// What a status command does, decided from current inputs only.
#[derive(Debug, PartialEq, Eq)]
enum CommandPlan {
    NotStaff,
    NotEscalator,
    Usage,
    Show(String),
    Closed,
    /// Same status: repair the placement only.
    Repair(QueueStatus),
    Apply(QueueStatus),
}

fn plan_command(
    view: &TicketView,
    cmd: StatusCommand,
    staff: bool,
    escalator: bool,
) -> CommandPlan {
    if !staff {
        return CommandPlan::NotStaff;
    }
    let current = view.state.as_ref().map(|s| s.status);
    match cmd {
        StatusCommand::Usage => CommandPlan::Usage,
        StatusCommand::Show => CommandPlan::Show(if view.closed {
            "closed".to_string()
        } else {
            current
                .map(|s| s.label().to_string())
                .unwrap_or_else(|| "not tracked".to_string())
        }),
        StatusCommand::Set(_) if view.closed => CommandPlan::Closed,
        StatusCommand::Set(target) => {
            let authority = Authority { staff, escalator };
            match q::next_status(
                current,
                view.closed,
                QueueEvent::Manual { target, authority },
            ) {
                Transition::Unchanged => CommandPlan::Repair(target),
                Transition::Denied(Denial::NotStaff) => CommandPlan::NotStaff,
                Transition::Denied(Denial::NotEscalator) => CommandPlan::NotEscalator,
                Transition::Set(status) => CommandPlan::Apply(status),
            }
        }
    }
}

/// A transition to apply for one batch.
struct RouteApply {
    view: TicketView,
    tier: String,
    status: QueueStatus,
    actor: Option<UserId>,
}

/// Outcome of planning one batch.
struct RouteDecision {
    /// Newest deferred reply qualified against the saved state.
    qualified: Option<u64>,
    apply: Option<RouteApply>,
}

/// Plan one batch under the lifecycle lock: deferred replies are qualified
/// against the saved state; closed / closing / untracked tickets never move.
fn plan_route(
    store: &RedbStore,
    guild: &str,
    channel: u64,
    cfg: TicketsConfig,
    batch: &[PendingReply],
) -> RouteDecision {
    let none = RouteDecision {
        qualified: None,
        apply: None,
    };
    let Some(mut view) = ticket_view(store, guild, channel, cfg) else {
        return none;
    };
    if view.closed {
        return none;
    }
    let Some(state) = view.state.take() else {
        return none;
    };
    let mut qualified = None;
    let mut routed = Vec::with_capacity(batch.len());
    for reply in batch {
        let participant = match &reply.role {
            Role::Known(p) => *p,
            Role::Deferred { roles, owner } => {
                let staff = q::is_staff(&view.cfg, &state.tier_role_id, roles, false) || *owner;
                let p = q::classify_participant(&reply.author.to_string(), &view.opener_id, staff);
                if p != Participant::Other {
                    qualified = Some(reply.message_id);
                }
                p
            }
        };
        if participant != Participant::Other {
            routed.push((participant, reply.author));
        }
    }
    let actor = routed.last().map(|(_, a)| *a);
    let folded = q::fold_messages(Some(state.status), false, routed.iter().map(|(p, _)| *p));
    let apply = match folded {
        Transition::Set(status) => Some(RouteApply {
            tier: state.tier_role_id.clone(),
            view,
            status,
            actor,
        }),
        _ => None,
    };
    RouteDecision { qualified, apply }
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

/// Why a move or status change did not go through.
#[derive(Debug)]
enum ApplyError {
    /// Nothing changed: no status was saved and the move did not happen (or
    /// was reverted).
    Failed(String),
    /// No status was saved, but the channel may be in another category than
    /// the saved status says; staff has to check.
    NeedsReconciliation(String),
}

impl From<String> for ApplyError {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(e) => f.write_str(e),
            Self::NeedsReconciliation(e) => write!(f, "needs reconciliation: {e}"),
        }
    }
}

/// A successful PATCH only confirms that edit. A conflicting, unobserved
/// earlier PATCH can still arrive. A retry of the same target cannot prove
/// delivery of the original request either. Keep its own journal entry.
async fn request_parent(
    http: &Http,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    previous: Option<ChannelId>,
    parent: Option<ChannelId>,
) -> Result<Option<TicketEdits>, ApplyError> {
    let ch = channel.get();
    with_slots(|slots| {
        if let Some(slot) = slots.get_mut(&ch) {
            slot.pending_clear = None;
        }
    });
    let target = parent.map_or(0, |id| id.get());
    let mut pending = store.ticket_edits(ch)?;
    let mut journal = pending.clone();
    journal.begin(target);
    store.save_ticket_edits(ch, &journal)?;
    let edit = EditChannel::new().category(parent);
    let save = |targets| {
        store.save_ticket_edits(ch, targets).map_err(|e| {
            ApplyError::NeedsReconciliation(format!("could not save pending category edits: {e}"))
        })
    };
    match channel.edit(http, edit).await {
        Ok(edited)
            if edited.id == channel
                && edited.guild_id == guild_id
                && edited.parent_id == parent => {}
        Ok(_) => {
            return Err(ApplyError::NeedsReconciliation(
                "unexpected category response".into(),
            ))
        }
        Err(e) if definitively_rejected(&e) => {
            save(&pending)?;
            return Err(ApplyError::Failed(format!("move failed: {e}")));
        }
        Err(e) => {
            // A no-op repair cannot prove delivery by reading the same value.
            if previous == parent || current_parent(http, guild_id, channel).await != Ok(parent) {
                return Err(ApplyError::NeedsReconciliation(format!(
                    "move not confirmed: {e}"
                )));
            }
            // The read-back establishes the current location for status
            // tracking, never delivery of a particular request. Keep the
            // write-ahead entry, including on the very first lost response.
            return Ok(None);
        }
    }
    pending.confirmed(target);
    // The intent remains durable until the caller commits this receipt.
    Ok(Some(pending))
}

enum Placement {
    Skipped,
    AlreadyThere(ChannelId),
    Moved {
        previous: Option<ChannelId>,
        target: ChannelId,
        after_ack: Option<TicketEdits>,
    },
}

/// Put the channel into the category for `status` when one applies and it
/// isn't there yet. Only the parent changes; overwrites are never synced.
async fn place(
    http: &Http,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    cfg: &TicketsConfig,
    tier: &str,
    status: QueueStatus,
) -> Result<Placement, ApplyError> {
    let Some(target) = q::target_category(cfg, status, tier) else {
        return Ok(Placement::Skipped);
    };
    let target = validate_category(http, guild_id, &target).await?;
    let parent = current_parent(http, guild_id, channel).await?;
    if parent == Some(target) {
        return Ok(Placement::AlreadyThere(target));
    }
    let after_ack = request_parent(http, store, guild_id, channel, parent, Some(target)).await?;
    Ok(Placement::Moved {
        after_ack,
        previous: parent,
        target,
    })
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
) -> Result<(), ApplyError> {
    let placement = place(http, store, guild_id, channel, cfg, tier, status).await?;
    let state = TicketQueueState {
        guild_id: guild_id.get().to_string(),
        channel_id: channel.get().to_string(),
        opener_id: opener_id.to_string(),
        status,
        tier_role_id: tier.to_string(),
        updated_unix: chrono::Utc::now().timestamp(),
        updated_by: actor.map(|u| u.get().to_string()).unwrap_or_default(),
    };
    // A GET can still see the old category while an earlier PATCH is pending.
    // Save the requested status, but only a confirmed edit resolves an incident.
    let saved = if let Placement::Moved { ref after_ack, .. } = placement {
        store.confirm_ticket_placement(channel.get(), Some(&state), after_ack.as_ref())
    } else {
        state.save(store).map(|()| false)
    };
    let confirmed = match saved {
        Ok(cleared) => cleared,
        Err(e) => {
            if let Placement::Moved {
                previous,
                target,
                after_ack,
            } = placement
            {
                // Both edits must have receipts to forget both intents. A crash
                // at any point in compensation keeps the outstanding work.
                match request_parent(http, store, guild_id, channel, Some(target), previous).await {
                    Ok(Some(before_rollback)) => {
                        store
                            .save_ticket_edits(
                                channel.get(),
                                after_ack.as_ref().unwrap_or(&before_rollback),
                            )
                            .map_err(|back| {
                                ApplyError::NeedsReconciliation(format!(
                                    "state save failed: {e}; rollback journal: {back}"
                                ))
                            })?;
                    }
                    Ok(None) => {
                        return Err(ApplyError::NeedsReconciliation(format!(
                            "state save failed: {e}; rollback unconfirmed"
                        )))
                    }
                    Err(back) => {
                        return Err(ApplyError::NeedsReconciliation(format!(
                            "state save failed: {e}; not moved back: {back}"
                        )))
                    }
                }
            }
            if !store
                .ticket_edits(channel.get())
                .is_ok_and(|edits| edits.is_empty())
            {
                return Err(ApplyError::NeedsReconciliation(format!(
                    "state save failed: {e}; an earlier category edit is unresolved"
                )));
            }
            return Err(ApplyError::Failed(format!("state save failed: {e}")));
        }
    };
    if confirmed {
        set_reconciliation_notified(channel.get(), false);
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
    // Close intent first: new routing work is refused from here on, so the
    // wait below only covers work already in flight (never cut short, so the
    // state is not cleared under a running move).
    let _intent = CloseIntent(channel.get());
    let guard = loop {
        if let Some(guard) = ChannelGuard::acquire_for_close(channel.get()) {
            break guard;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let _lifecycle = lifecycle(channel.get()).await;
    let closed_unix = chrono::Utc::now().timestamp();
    if let Err(e) = store.close_support_ticket_by_channel(guild, channel.get(), closed_unix) {
        eprintln!("⚠️ tickets record close failed: {e}");
    }
    if let Err(e) = clear_incident(store, channel.get()) {
        eprintln!("ticket queue: failed to clear incident on close for {channel}: {e}");
    }
    let _ = store.forget_ticket(guild, channel.get());
    let ch = channel.get().to_string();
    if TicketQueueState::load(store, guild, &ch).is_some() {
        if let Err(e) = TicketQueueState::clear(store, guild, &ch) {
            eprintln!("⚠️ ticket queue: state clear failed for #{ch}: {e}");
        }
    }
    // Queued replies of a closed ticket are discarded. The lifecycle lock is
    // separate and stays shared with any waiter.
    guard.forget();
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
    ctx: &impl CacheHttp,
    guild_id: GuildId,
    user: UserId,
    message: Option<&Message>,
) -> Vec<String> {
    if let Some(m) = message.and_then(|m| m.member.as_ref()) {
        return m.roles.iter().map(|r| r.get().to_string()).collect();
    }
    guild_id
        .member(ctx.http(), user)
        .await
        .map(|m| m.roles.iter().map(|r| r.get().to_string()).collect())
        .unwrap_or_default()
}

async fn is_server_owner(ctx: &impl CacheHttp, guild_id: GuildId, user: UserId) -> bool {
    let cached = ctx
        .cache()
        .and_then(|cache| cache.guild(guild_id))
        .map(|g| g.owner_id);
    let owner = match cached {
        Some(o) => Some(o),
        None => ctx
            .http()
            .get_guild(guild_id)
            .await
            .ok()
            .map(|g| g.owner_id),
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

async fn say(ctx: &impl CacheHttp, channel: ChannelId, text: impl Into<String>) {
    let _ = channel.say(ctx.http(), text.into()).await;
}

/// Run under the channel lifecycle lock. Never put message contents, role
/// names or Discord error details into the server-wide inbox.
async fn warn_reconciliation(
    ctx: &impl CacheHttp,
    store: &RedbStore,
    guild: GuildId,
    channel: ChannelId,
    warning: &str,
) {
    if is_closing(channel.get()) {
        return;
    }
    if channel.say(ctx.http(), warning).await.is_err() {
        // A prior Discord warning does not imply a dashboard alert exists.
        // push_ticket_alert deduplicates atomically against the durable marker.
        if is_closing(channel.get()) {
            return;
        }
        let alert = Alert {
            id: format!("{}-{guild}-{channel}-{:016x}", RedbStore::new_alert_id(), rand::random::<u64>()),
            created_unix: chrono::Utc::now().timestamp(),
            scope: format!("guild:{guild}"),
            severity: "warn".into(),
            kind: "ticket_category_unconfirmed".into(),
            title: "Check the Discord ticket category".into(),
            body: format!(
                "ModShield could not confirm the category of ticket channel {channel} or post a warning there. Check the channel in Discord and run !ticket status team, !ticket status user, or !ticket status owner to set the intended queue."
            ),
            href: format!("/servers/{guild}?tab=tickets"),
            read: false,
            meta: serde_json::json!({"guild": guild.to_string(), "channel": channel.to_string()}),
        };
        if let Err(err) = store.push_ticket_alert(channel.get(), &alert) {
            eprintln!(
                "ticket queue: guild {guild} #{channel}: could not save dashboard alert: {err}"
            );
            return;
        }
    }
    // A confirmed move or a close clears the per-channel notification flag.
    set_reconciliation_notified(channel.get(), true);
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
    let guard = match lock_channel(channel.get()).await {
        Ok(guard) => guard,
        Err(LockError::Busy) => {
            say(ctx, channel, "Ticket is busy, try again in a moment.").await;
            return true;
        }
        // The ticket is being closed: consumed, no further effects.
        Err(LockError::Closing) => return true,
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
    ctx: &impl CacheHttp,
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
    let Some(view) = ticket_view(store, &guild, channel.get(), cfg) else {
        return;
    };
    // Current membership (not the message snapshot) and current ownership.
    let roles = member_roles(ctx, guild_id, author, None).await;
    let owner = is_server_owner(ctx, guild_id, author).await;
    let tier = match &view.state {
        Some(s) => s.tier_role_id.clone(),
        None => {
            let opener_roles = match view.opener_id.parse::<u64>().ok().filter(|n| *n != 0) {
                Some(o) => member_roles(ctx, guild_id, UserId::new(o), None).await,
                None => Vec::new(),
            };
            tier_for(&view.cfg, &opener_roles)
        }
    };
    let staff = q::is_staff(&view.cfg, &tier, &roles, owner);
    let escalator = q::is_escalator(&view.cfg, &roles, owner);
    let plan = plan_command(&view, cmd, staff, escalator);
    // Common boundary right before effects: a close that started during the
    // lookups above wins; nothing is posted or moved.
    if is_closing(channel.get()) {
        return;
    }
    let cfg = &view.cfg;
    let opener_id = &view.opener_id;
    match plan {
        CommandPlan::NotStaff => {
            say(ctx, channel, "Only ticket staff can use this command.").await;
        }
        CommandPlan::Usage => say(ctx, channel, q::STATUS_USAGE).await,
        CommandPlan::Show(label) => {
            say(ctx, channel, format!("Ticket status: **{label}**")).await;
        }
        CommandPlan::Closed => {
            say(
                ctx,
                channel,
                "This ticket is closed; its queue status is not changed.",
            )
            .await;
        }
        CommandPlan::NotEscalator => {
            say(
                ctx,
                channel,
                "Only authorized staff can move a ticket into or out of Waiting for Owner.",
            )
            .await;
        }
        CommandPlan::Repair(target) => {
            // Authorized, same status: repair the placement only (e.g.
            // after an admin fixed the category); no state write.
            guard.mark_applied(message.id.get());
            let placed = place(ctx.http(), store, guild_id, channel, cfg, &tier, target).await;
            let mut unconfirmed = matches!(placed, Err(ApplyError::NeedsReconciliation(_)));
            let text = match placed {
                Ok(Placement::Skipped) => format!(
                    "Ticket is already **{}**. No category applies, so placement was not checked.",
                    target.label()
                ),
                Ok(Placement::AlreadyThere(_))
                    if !reconciliation_notified(channel.get())
                        && !store.ticket_alert_active(channel.get())
                        && store
                            .ticket_edits(channel.get())
                            .is_ok_and(|edits| edits.is_empty()) =>
                {
                    format!("Ticket is already **{}**.", target.label())
                }
                Ok(
                    placement @ Placement::Moved { target: parent, .. }
                    | placement @ Placement::AlreadyThere(parent),
                ) => {
                    let retry = with_slots(|slots| {
                        slots
                            .get(&channel.get())
                            .is_some_and(|slot| slot.pending_clear == Some(parent))
                    });
                    // After restart an explicit command may prove placement with
                    // a fresh PATCH. Never treat a category read as proof.
                    // A repair writes no new queue status. The previous status
                    // is already durable, so only its receipt needs saving.
                    let confirmed = if retry {
                        true
                    } else {
                        let after_ack = match placement {
                            Placement::Moved { after_ack, .. } => after_ack,
                            _ => request_parent(
                                ctx.http(),
                                store,
                                guild_id,
                                channel,
                                Some(parent),
                                Some(parent),
                            )
                            .await
                            .ok()
                            .flatten(),
                        };
                        after_ack.is_some_and(|remaining| {
                            store.save_ticket_edits(channel.get(), &remaining).is_ok()
                        })
                    };
                    let confirmed = confirmed
                        && store
                            .ticket_edits(channel.get())
                            .is_ok_and(|edits| edits.is_empty());
                    if !confirmed {
                        unconfirmed = true;
                        format!("Ticket currently appears in **{}**. The repair was not confirmed. An earlier move may still be pending. Check the category in Discord. Unconfirmed edits stay flagged while the Discord channel can still be routed.", target.label())
                    } else if let Err(e) = clear_incident(store, channel.get()) {
                        unconfirmed = true;
                        with_slots(|slots| {
                            slots.entry(channel.get()).or_default().pending_clear = Some(parent)
                        });
                        eprintln!("ticket queue: failed to clear incident for {channel}: {e}");
                        "Category confirmed, but the alert state could not be saved. Please run the command again.".to_string()
                    } else {
                        format!(
                            "Ticket is already **{}**; confirmed its category.",
                            target.label()
                        )
                    }
                }
                Err(e) => {
                    eprintln!("⚠️ ticket queue: guild {guild} #{}: {e}", channel.get());
                    match e {
                        ApplyError::Failed(_) => format!(
                            "Ticket is already **{}**, but it could not be moved to its category. Check the queue categories and the bot's Manage Channels permission.",
                            target.label()
                        ),
                        ApplyError::NeedsReconciliation(_) => format!(
                            "Ticket is already **{}**, but the move to its category could not be confirmed. Check the channel's category and run the command again.",
                            target.label()
                        ),
                    }
                }
            };
            if unconfirmed {
                warn_reconciliation(ctx, store, guild_id, channel, &text).await;
            } else {
                say(ctx, channel, text).await;
            }
        }
        CommandPlan::Apply(status) => {
            // Replies arriving during the move while no state is saved yet are
            // qualified against the tier resolved here (the one saved), so the
            // pending limit keeps the newest qualified replies; they are
            // drained after this command, under the same guard. Withdrawn
            // when the command ends or is canceled.
            let _published = view.state.is_none().then(|| {
                guard.publish(Published {
                    opener_id: opener_id.clone(),
                    staff_roles: q::staff_roles(cfg, &tier)
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                })
            });
            match apply_status(
                ctx.http(),
                store,
                guild_id,
                channel,
                cfg,
                opener_id,
                &tier,
                status,
                Some(author),
            )
            .await
            {
                Ok(()) => {
                    // Replies older than this command must not override it.
                    guard.mark_applied(message.id.get());
                    let text = format!("Ticket status set to **{}**.", status.label());
                    if store
                        .ticket_edits(channel.get())
                        .is_ok_and(|edits| edits.is_empty())
                    {
                        say(ctx, channel, text).await;
                    } else {
                        warn_reconciliation(ctx, store, guild_id, channel, &format!("{text} A previous category edit could still arrive. Check placement in Discord.")).await;
                    }
                }
                Err(e) => {
                    eprintln!("⚠️ ticket queue: guild {guild} #{}: {e}", channel.get());
                    let text = match e {
                        ApplyError::Failed(_) => "Could not update the ticket status. Check the queue categories and the bot's Manage Channels permission.",
                        ApplyError::NeedsReconciliation(_) => "Could not confirm which category this ticket is in, so its status was not changed. Check the channel's category and run the command again.",
                    };
                    if matches!(e, ApplyError::NeedsReconciliation(_)) {
                        warn_reconciliation(ctx, store, guild_id, channel, text).await;
                    } else {
                        say(ctx, channel, text).await;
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
    let guild = guild_id.get().to_string();
    if !admit_reply(store, &guild, &cfg, channel.get(), &message.content) {
        return;
    }
    let author = message.author.id;
    let role = if author.to_string() == opener_id {
        Role::Known(Participant::Opener)
    } else {
        let roles = member_roles(ctx, guild_id, author, Some(message)).await;
        let state = TicketQueueState::load(store, &guild, &channel.get().to_string())
            .filter(|s| s.opener_id == opener_id);
        match state {
            Some(state) => {
                let staff = q::is_staff(&cfg, &state.tier_role_id, &roles, false)
                    || is_server_owner(ctx, guild_id, author).await;
                Role::Known(q::classify_participant(
                    &author.to_string(),
                    &opener_id,
                    staff,
                ))
            }
            // Tracking may be initializing (e.g. a status command awaiting its
            // move): qualify against the saved state when routed.
            None => Role::Deferred {
                owner: is_server_owner(ctx, guild_id, author).await,
                roles,
            },
        }
    };
    let reply = PendingReply {
        message_id: message.id.get(),
        author,
        role,
    };
    let Some(guard) = ChannelGuard::enqueue(channel.get(), reply) else {
        return;
    };
    drain(ctx, store, guild_id, channel, guard).await;
}

/// Route queued replies until none are left (or a close started), then
/// release the channel.
async fn drain(
    ctx: &Context,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    mut guard: ChannelGuard,
) {
    while let Some(batch) = guard.next_batch() {
        if let Some(id) = route_batch(ctx, store, guild_id, channel, &batch).await {
            guard.mark_applied(id);
        }
    }
}

/// Apply one batch of replies (oldest first) as a single transition. Runs under
/// the channel guard and re-reads config and ticket state. Returns the newest
/// deferred reply that qualified against the saved state.
async fn route_batch(
    ctx: &impl CacheHttp,
    store: &RedbStore,
    guild_id: GuildId,
    channel: ChannelId,
    batch: &[PendingReply],
) -> Option<u64> {
    let _lifecycle = lifecycle(channel.get()).await;
    let guild = guild_id.get().to_string();
    let cfg = TicketsConfig::load_for_guild(store, &guild);
    if !q::queue_active(&cfg) {
        return None;
    }
    let decision = plan_route(store, &guild, channel.get(), cfg, batch);
    if let Some(apply) = decision.apply {
        match apply_status(
            ctx.http(),
            store,
            guild_id,
            channel,
            &apply.view.cfg,
            &apply.view.opener_id,
            &apply.tier,
            apply.status,
            apply.actor,
        )
        .await
        {
            Ok(()) => {
                if !reconciliation_notified(channel.get())
                    && !store.ticket_alert_active(channel.get())
                    && !store
                        .ticket_edits(channel.get())
                        .is_ok_and(|edits| edits.is_empty())
                {
                    warn_reconciliation(ctx, store, guild_id, channel,
                        "The ticket status was saved, but an earlier Discord edit could still arrive. Staff: check the channel category.").await;
                }
            }
            Err(e) => {
                eprintln!("⚠️ ticket queue: guild {guild} #{}: {e}", channel.get());
                if matches!(e, ApplyError::NeedsReconciliation(_))
                    && !reconciliation_notified(channel.get())
                    && !store.ticket_alert_active(channel.get())
                {
                    warn_reconciliation(
                        ctx,
                        store,
                        guild_id,
                        channel,
                        "Could not confirm this ticket's category after automatic queue routing, so its status was not changed. Staff: check the channel's category and run `!ticket status team`, `!ticket status user`, or `!ticket status owner` to reconcile.",
                    )
                    .await;
                }
            }
        }
    }
    decision.qualified
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(id: u64, author: u64) -> PendingReply {
        PendingReply {
            message_id: id,
            author: UserId::new(author),
            role: Role::Known(Participant::Staff),
        }
    }

    fn deferred(id: u64, author: u64, owner: bool) -> PendingReply {
        PendingReply {
            message_id: id,
            author: UserId::new(author),
            role: Role::Deferred {
                roles: Vec::new(),
                owner,
            },
        }
    }

    fn save_state(s: &RedbStore, guild: &str, channel: u64, opener: u64, status: QueueStatus) {
        TicketQueueState {
            guild_id: guild.into(),
            channel_id: channel.to_string(),
            opener_id: opener.to_string(),
            status,
            tier_role_id: String::new(),
            updated_unix: 1,
            updated_by: String::new(),
        }
        .save(s)
        .unwrap();
    }

    #[tokio::test]
    async fn close_intent_blocks_new_work_and_lets_in_flight_finish() {
        let ch = 9_000_006;
        let mut holder = ChannelGuard::enqueue(ch, reply(10, 2)).expect("idle channel");
        // Reply 10 is in flight (its move is running).
        assert_eq!(holder.next_batch().as_deref().map(ids), Some(vec![10]));
        assert!(ChannelGuard::enqueue(ch, reply(11, 1)).is_none());
        // `!close` starts: intent first, then it waits for the holder.
        assert!(ChannelGuard::acquire_for_close(ch).is_none());
        assert!(is_closing(ch));
        // New replies and commands are no longer admitted.
        assert!(ChannelGuard::enqueue(ch, reply(12, 2)).is_none());
        assert!(ChannelGuard::try_acquire(ch).is_none());
        assert_eq!(lock_channel(ch).await.err(), Some(LockError::Closing));
        // The holder stops after its in-flight move and releases the channel...
        assert!(holder.next_batch().is_none());
        assert!(with_slots(|s| s
            .get(&ch)
            .is_some_and(|s| s.pending.is_empty())));
        // ...so the close gets it even with replies still arriving.
        assert!(ChannelGuard::enqueue(ch, reply(13, 1)).is_none());
        let close = ChannelGuard::acquire_for_close(ch).expect("drained");
        close.forget();
        assert!(!with_slots(|s| s.contains_key(&ch)));
    }

    #[tokio::test]
    async fn abandoned_close_clears_its_intent() {
        let ch = 9_000_008;
        let db = TempDb::new("abandon");
        db.store.remember_ticket("1", ch, 42).unwrap();
        let holder = ChannelGuard::try_acquire(ch).unwrap();
        {
            let close = on_closed(&db.store, "1", ChannelId::new(ch));
            tokio::pin!(close);
            assert!(tokio::time::timeout(Duration::from_millis(10), &mut close)
                .await
                .is_err());
            assert!(is_closing(ch));
        }
        assert!(!is_closing(ch));
        drop(holder);
        forget_channel(ch);
    }

    #[test]
    fn reply_during_initial_tracking_is_qualified_against_saved_state() {
        let db = TempDb::new("init");
        let s = &db.store;
        let (guild, ch, opener, staff) = ("1", 9_000_009_u64, 42_u64, 7_u64);
        s.remember_ticket(guild, ch, opener).unwrap();
        // `!ticket status team` (id 100) holds the channel; no state saved yet.
        let mut cmd = ChannelGuard::try_acquire(ch).unwrap();
        // A staff reply during the move is deferred, not dropped.
        assert!(ChannelGuard::enqueue(ch, deferred(101, staff, true)).is_none());
        // An unqualified reply cannot advance the watermark by itself.
        save_state(s, guild, ch, opener, QueueStatus::WaitingTeam);
        cmd.mark_applied(100);
        let batch = cmd.next_batch().expect("deferred reply");
        assert_eq!(ids(&batch), vec![101]);
        assert_eq!(
            with_slots(|s| s.get(&ch).map(|s| s.last_applied)),
            Some(100)
        );
        let decision = plan_route(s, guild, ch, TicketsConfig::default(), &batch);
        assert_eq!(decision.qualified, Some(101));
        assert_eq!(
            decision.apply.map(|a| a.status),
            Some(QueueStatus::WaitingUser)
        );
        cmd.mark_applied(101);
        assert!(cmd.next_batch().is_none());

        // A deferred observer never qualifies; without saved state nothing moves.
        let observer = [deferred(102, 8, false)];
        let other = plan_route(s, guild, ch, TicketsConfig::default(), &observer);
        assert_eq!(other.qualified, None);
        assert!(other.apply.is_none());
        assert!(TicketQueueState::clear(s, guild, &ch.to_string()).is_ok());
        let late = [deferred(103, staff, true)];
        let untracked = plan_route(s, guild, ch, TicketsConfig::default(), &late);
        assert_eq!(untracked.qualified, None);
        assert!(untracked.apply.is_none());
        forget_channel(ch);
    }

    #[test]
    fn deferred_replies_are_evicted_before_known_ones() {
        let mut slot = Slot {
            busy: true,
            ..Default::default()
        };
        assert!(!slot.enqueue(reply(1, 1)));
        for id in 2..=(MAX_PENDING as u64 + 5) {
            assert!(!slot.enqueue(deferred(id, 3, false)));
        }
        let batch = slot.take_batch();
        assert_eq!(batch.len(), MAX_PENDING);
        assert_eq!(batch.first().map(|r| r.message_id), Some(1));
        assert_eq!(slot.last_applied, 1);
    }

    #[test]
    fn full_queue_before_membership_lookup_finishes_keeps_staff_reply() {
        let db = TempDb::new("lookup_overflow");
        let s = &db.store;
        let (guild, ch, opener) = ("1", 9_000_019_u64, 42);
        s.remember_ticket(guild, ch, opener).unwrap();
        let mut cmd = ChannelGuard::try_acquire(ch).unwrap();
        for id in 101..=150 {
            let mut r = reply(id, opener);
            r.role = Role::Known(Participant::Opener);
            assert!(ChannelGuard::enqueue(ch, r).is_none());
        }
        let mut staff = deferred(151, 7, false);
        staff.role = Role::Deferred {
            roles: vec!["500".into()],
            owner: false,
        };
        assert!(ChannelGuard::enqueue(ch, staff).is_none());
        assert!(ChannelGuard::enqueue(ch, deferred(152, 8, false)).is_none());
        let published = cmd.publish(Published {
            opener_id: opener.to_string(),
            staff_roles: vec!["500".into()],
        });
        save_state(s, guild, ch, opener, QueueStatus::WaitingTeam);
        cmd.mark_applied(100);
        drop(published);
        let batch = cmd.next_batch().unwrap();
        assert!(batch.len() <= MAX_PENDING);
        assert!(ids(&batch).ends_with(&[150, 151]));
        let cfg = TicketsConfig {
            support_role_id: "500".into(),
            ..Default::default()
        };
        assert_eq!(
            plan_route(s, guild, ch, cfg, &batch).apply.unwrap().status,
            QueueStatus::WaitingUser
        );
        assert!(cmd.next_batch().is_none());
        forget_channel(ch);
    }

    #[test]
    fn overflow_during_initial_tracking_keeps_newer_staff_reply() {
        let db = TempDb::new("overflow");
        let s = &db.store;
        let (guild, ch, opener, staff) = ("1", 9_000_011_u64, 42_u64, 7_u64);
        s.remember_ticket(guild, ch, opener).unwrap();
        let cfg = || TicketsConfig {
            support_role_id: "500".into(),
            ..Default::default()
        };
        let opener_reply = |id: u64| PendingReply {
            message_id: id,
            author: UserId::new(opener),
            role: Role::Known(Participant::Opener),
        };
        let staff_reply = |id: u64, roles: &[&str]| PendingReply {
            message_id: id,
            author: UserId::new(staff),
            role: Role::Deferred {
                roles: roles.iter().map(|r| r.to_string()).collect(),
                owner: false,
            },
        };
        // `!ticket status team` (id 100) holds the channel; no state saved yet.
        let mut cmd = ChannelGuard::try_acquire(ch).unwrap();
        for id in 101..=149 {
            assert!(ChannelGuard::enqueue(ch, opener_reply(id)).is_none());
        }
        // Deferred before publication: qualified when the tier is published.
        assert!(ChannelGuard::enqueue(ch, staff_reply(150, &["500"])).is_none());
        let published = cmd.publish(Published {
            opener_id: opener.to_string(),
            staff_roles: q::staff_roles(&cfg(), "")
                .into_iter()
                .map(str::to_string)
                .collect(),
        });
        assert!(with_slots(|sl| sl
            .get(&ch)
            .is_some_and(|sl| sl.pending.iter().all(|p| !p.is_deferred()))));
        // A newer staff reply behind 50 older ones evicts the oldest, not itself.
        assert!(ChannelGuard::enqueue(ch, staff_reply(151, &["500"])).is_none());
        // A non-staff reply is not queued and evicts nothing.
        assert!(ChannelGuard::enqueue(ch, staff_reply(152, &["999"])).is_none());
        save_state(s, guild, ch, opener, QueueStatus::WaitingTeam);
        cmd.mark_applied(100);
        drop(published);
        assert!(with_slots(|sl| sl
            .get(&ch)
            .is_some_and(|sl| sl.published.is_none())));

        let batch = cmd.next_batch().expect("queued replies");
        assert_eq!(batch.len(), MAX_PENDING);
        assert_eq!(batch.first().map(|r| r.message_id), Some(102));
        assert_eq!(batch.last().map(|r| r.message_id), Some(151));
        assert_eq!(
            batch.last().map(|r| r.role.clone()),
            Some(Role::Known(Participant::Staff))
        );
        let decision = plan_route(s, guild, ch, cfg(), &batch);
        assert_eq!(
            decision.apply.map(|a| a.status),
            Some(QueueStatus::WaitingUser)
        );
        assert!(cmd.next_batch().is_none());
        forget_channel(ch);
    }

    #[tokio::test]
    async fn lifecycle_lock_stays_shared_after_close_removes_the_slot() {
        let ch = 9_000_010;
        let first = lifecycle(ch).await;
        let waiting = lifecycle(ch);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut waiting)
                .await
                .is_err()
        );
        // Close removes the routing slot while a PATCH waits on the lock.
        with_slots(|s| {
            s.entry(ch).or_default();
        });
        forget_channel(ch);
        assert!(Arc::ptr_eq(&lifecycle_mutex(ch), &lifecycle_mutex(ch)));
        let later = lifecycle(ch);
        tokio::pin!(later);
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut later)
            .await
            .is_err());
        drop(first);
        let second = waiting.await;
        // The later PATCH still waits on the same mutex.
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut later)
            .await
            .is_err());
        drop(second);
        let _third = later.await;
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
            ignored.role = Role::Known(Participant::Other);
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

    struct TempPath(std::path::PathBuf);

    struct TempDb {
        store: RedbStore,
        path: TempPath,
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
            Self {
                path: TempPath(path),
                store,
            }
        }

        fn reopen(self) -> Self {
            let Self { store, path } = self;
            drop(store);
            let store = RedbStore::open(path.0.to_str().unwrap()).expect("reopen same database");
            Self { store, path }
        }
    }

    impl Drop for TempPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// Active queue without categories (tracks the status, never moves).
    /// Role 500 is ticket support, role 600 may escalate.
    fn tracking_cfg() -> TicketsConfig {
        let mut cfg = TicketsConfig {
            enabled: true,
            support_role_id: "500".into(),
            ..Default::default()
        };
        cfg.queue.enabled = true;
        cfg.queue.escalation_role_ids = vec!["600".into()];
        cfg
    }

    fn customer_reply(id: u64, opener: u64) -> PendingReply {
        PendingReply {
            role: Role::Known(Participant::Opener),
            ..reply(id, opener)
        }
    }

    fn saved_status(s: &RedbStore, guild: &str, channel: u64) -> Option<QueueStatus> {
        let state = TicketQueueState::load(s, guild, &channel.to_string())?;
        Some(state.status)
    }

    /// What a category edit does in the mock Discord server.
    #[derive(Clone, Copy, PartialEq)]
    enum Edit {
        Confirmed,
        /// Applied, only the answer is lost (500).
        LostAck,
        /// Definitively rejected (403); not applied.
        Rejected,
        /// Ambiguous error (500); the first read-back still sees the old
        /// parent, then Discord finishes applying the move afterward.
        Delayed,
        /// The test releases the edit after a newer PATCH returns.
        Held,
        /// Applied with ambiguous error (500), and read-back also fails.
        Unknown,
    }

    /// Ticket channel of [`MovingDiscord`]; the n-th edit does `script[n]`.
    struct FakeTicket {
        id: String,
        parent: String,
        pending_parent: Option<String>,
        readable: bool,
        script: &'static [Edit],
        moves: Vec<String>,
        answers: Vec<String>,
        reject_messages: bool,
    }

    impl FakeTicket {
        fn respond(
            &mut self,
            method: &axum::http::Method,
            path: &str,
            body: &[u8],
        ) -> (axum::http::StatusCode, serde_json::Value) {
            use axum::http::StatusCode;
            let empty = serde_json::json!({});
            if path.ends_with("/members/7") {
                let mut member = serenity::all::Member::default();
                member.user.id = UserId::new(7);
                member.roles = vec![serenity::all::RoleId::new(500)];
                return (StatusCode::OK, serde_json::to_value(member).unwrap());
            }
            if path.ends_with("/messages") {
                self.answers
                    .push(String::from_utf8_lossy(body).into_owned());
                if self.reject_messages {
                    return (
                        StatusCode::FORBIDDEN,
                        serde_json::json!({"code": 50013, "message": "Missing Permissions"}),
                    );
                }
                return (
                    StatusCode::OK,
                    serde_json::to_value(Message::default()).unwrap(),
                );
            }
            let Some((_, id)) = path.rsplit_once("/channels/") else {
                return (StatusCode::OK, empty);
            };
            let is_ticket = id == self.id;
            if is_ticket && *method == axum::http::Method::PATCH {
                let edit = self.script[self.moves.len()];
                let body: serde_json::Value = serde_json::from_slice(body).unwrap();
                let target = body["parent_id"].as_str().unwrap().to_string();
                self.moves.push(target.clone());
                match edit {
                    Edit::Confirmed => {
                        self.parent = target;
                        self.readable = true;
                    }
                    Edit::LostAck => {
                        self.parent = target;
                        self.readable = true;
                        return (StatusCode::INTERNAL_SERVER_ERROR, empty);
                    }
                    Edit::Rejected => {
                        self.readable = true;
                        return (
                            StatusCode::FORBIDDEN,
                            serde_json::json!({"code": 50013, "message": "Missing Permissions"}),
                        );
                    }
                    Edit::Held => return (StatusCode::INTERNAL_SERVER_ERROR, empty),
                    Edit::Delayed => {
                        self.pending_parent = Some(target);
                        self.readable = true;
                        return (StatusCode::INTERNAL_SERVER_ERROR, empty);
                    }
                    Edit::Unknown => {
                        self.parent = target;
                        self.readable = false;
                        return (StatusCode::INTERNAL_SERVER_ERROR, empty);
                    }
                }
            }
            if is_ticket && !self.readable {
                return (StatusCode::INTERNAL_SERVER_ERROR, empty);
            }
            let channel = serde_json::json!({
                "id": id,
                "guild_id": "1",
                "type": if is_ticket { 0 } else { 4 },
                "name": "channel",
                "position": 0,
                "permission_overwrites": [],
                "parent_id": is_ticket.then_some(&self.parent),
            });
            if is_ticket {
                if let Some(next) = self.pending_parent.take() {
                    self.parent = next;
                }
            }
            (StatusCode::OK, channel)
        }
    }

    /// Discord stand-in for a ticket that starts in the team category 9001.
    /// Member 7 is ticket support.
    struct MovingDiscord {
        http: Http,
        ticket: Arc<Mutex<FakeTicket>>,
        server: tokio::task::JoinHandle<()>,
    }

    impl MovingDiscord {
        async fn start(channel: u64, script: &'static [Edit]) -> Self {
            let ticket = Arc::new(Mutex::new(FakeTicket {
                id: channel.to_string(),
                parent: "9001".into(),
                pending_parent: None,
                readable: true,
                script,
                moves: Vec::new(),
                answers: Vec::new(),
                reject_messages: false,
            }));
            let shared = ticket.clone();
            let mock = axum::Router::new().fallback(
                move |method: axum::http::Method, uri: axum::http::Uri, body: axum::body::Bytes| {
                    let shared = shared.clone();
                    async move {
                        let (status, json) =
                            shared.lock().unwrap().respond(&method, uri.path(), &body);
                        (status, axum::Json(json))
                    }
                },
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let http = serenity::http::HttpBuilder::new("test-only")
                .ratelimiter_disabled(true)
                .proxy(format!("http://{}", listener.local_addr().unwrap()))
                .build();
            let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
            Self {
                http,
                ticket,
                server,
            }
        }
    }

    impl Drop for MovingDiscord {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    fn moving_cfg() -> TicketsConfig {
        let mut cfg = tracking_cfg();
        cfg.queue.team_category_id = "9001".into();
        cfg.queue.user_category_id = "9002".into();
        cfg
    }

    /// Staff sets a Waiting for Team ticket to Waiting for User through the
    /// real executor. Returns the answer, the saved status and the category.
    async fn command_with_edit(
        ch: u64,
        script: &'static [Edit],
    ) -> (String, Option<QueueStatus>, String) {
        let db = TempDb::new(&format!("move-{ch}"));
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord = MovingDiscord::start(ch, script).await;
        let gid = GuildId::new(1);
        let mut message = Message::default();
        message.author.id = UserId::new(7);
        message.id = serenity::all::MessageId::new(401);
        message.channel_id = ChannelId::new(ch);
        message.guild_id = Some(gid);
        let cmd = StatusCommand::Set(QueueStatus::WaitingUser);
        let guard = ChannelGuard::try_acquire(ch).expect("idle channel");
        run_command(&discord.http, s, &message, gid, cmd, &guard).await;
        drop(guard);
        forget_channel(ch);
        let ticket = discord.ticket.lock().unwrap();
        assert_eq!(ticket.moves, ["9002"]);
        assert_eq!(ticket.answers.len(), 1, "{:?}", ticket.answers);
        (
            ticket.answers[0].clone(),
            saved_status(s, "1", ch),
            ticket.parent.clone(),
        )
    }

    #[tokio::test]
    async fn move_with_a_lost_answer_is_saved_after_read_back() {
        let (said, status, parent) = command_with_edit(9_000_030, &[Edit::LostAck]).await;
        assert!(said.contains("set to **Waiting for User**"), "{said}");
        assert_eq!(status, Some(QueueStatus::WaitingUser));
        assert_eq!(parent, "9002");
    }

    #[tokio::test]
    async fn move_that_did_not_happen_keeps_the_status() {
        let (said, status, parent) = command_with_edit(9_000_031, &[Edit::Rejected]).await;
        assert!(said.contains("Could not update the ticket"), "{said}");
        assert_eq!(status, Some(QueueStatus::WaitingTeam));
        assert_eq!(parent, "9001");
    }

    #[tokio::test]
    async fn delayed_move_after_ambiguous_error_is_flagged_for_reconciliation() {
        let (said, status, parent) = command_with_edit(9_000_036, &[Edit::Delayed]).await;
        assert!(said.contains("Could not confirm"), "{said}");
        assert!(!said.contains("Could not update"), "{said}");
        assert!(!said.contains("set to"), "{said}");
        assert_eq!(status, Some(QueueStatus::WaitingTeam));
        // The first read-back saw 9001, then Discord finished applying the move.
        assert_eq!(parent, "9002");
    }

    #[tokio::test]
    async fn automatic_routing_flags_delayed_move_once_until_resolved() {
        let ch = 9_000_038;
        let db = TempDb::new("auto-reconcile");
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);

        // Two ambiguous edits followed by a confirmed move after reconciliation.
        let discord =
            MovingDiscord::start(ch, &[Edit::Delayed, Edit::Unknown, Edit::LostAck]).await;
        let gid = GuildId::new(1);
        let cid = ChannelId::new(ch);

        // First staff reply hits Delayed: read-back sees 9001, then Discord flips to 9002.
        route_batch(&discord.http, s, gid, cid, &[reply(501, 7)]).await;
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingTeam));
        {
            let ticket = discord.ticket.lock().unwrap();
            assert_eq!(ticket.parent, "9002");
            assert_eq!(ticket.answers.len(), 1);
            assert!(
                ticket.answers[0].contains("Could not confirm"),
                "{:?}",
                ticket.answers
            );
            assert!(
                ticket.answers[0].contains("!ticket status team")
                    && ticket.answers[0].contains("!ticket status user")
                    && ticket.answers[0].contains("!ticket status owner"),
                "{:?}",
                ticket.answers
            );
        }

        assert!(
            s.list_alerts(10).is_empty(),
            "Discord delivered the warning"
        );

        // Simulate channel still unconfirmed on a second auto-routing attempt: warning is deduplicated.
        discord.ticket.lock().unwrap().parent = "9001".into();
        route_batch(&discord.http, s, gid, cid, &[reply(502, 7)]).await;
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingTeam));
        assert_eq!(discord.ticket.lock().unwrap().answers.len(), 1);

        // The retry updates status, but cannot retire older outstanding edits.
        discord.ticket.lock().unwrap().readable = true;
        discord.ticket.lock().unwrap().parent = "9001".into();
        route_batch(&discord.http, s, gid, cid, &[reply(503, 7)]).await;
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingUser));
        assert!(reconciliation_notified(ch));
        assert!(s.ticket_edits(ch).unwrap().attempts[&9002] >= 2);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn rejected_warning_falls_back_to_one_guild_alert_until_repaired() {
        let ch = 9_000_041;
        let db = TempDb::new("reconcile-alert");
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord = MovingDiscord::start(
            ch,
            &[Edit::Delayed, Edit::Delayed, Edit::LostAck, Edit::Unknown],
        )
        .await;
        discord.ticket.lock().unwrap().reject_messages = true;
        let gid = GuildId::new(1);
        let cid = ChannelId::new(ch);
        route_batch(&discord.http, s, gid, cid, &[reply(601, 7)]).await;
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingTeam));
        let alerts = s.list_alerts_for_scopes(&["guild:1".into()], 10);
        assert_eq!(alerts.len(), 1);
        let alert = &alerts[0];
        assert!(!alert.read);
        assert_eq!(alert.kind, "ticket_category_unconfirmed");
        assert_eq!(alert.severity, "warn");
        assert_eq!(alert.href, "/servers/1?tab=tickets");
        assert_eq!(alert.meta["channel"], ch.to_string());
        assert!(alert.body.contains("!ticket status team"));
        assert!(!alert.body.contains("Missing Permissions"));
        assert!(s
            .list_alerts_for_scopes(&["guild:2".into(), "operator".into()], 10)
            .is_empty());

        // The next opener reply does not change WaitingTeam. Repeated errors
        // must not flood the inbox or keep trying to post in the channel.
        route_batch(&discord.http, s, gid, cid, &[customer_reply(602, 42)]).await;
        discord.ticket.lock().unwrap().parent = "9001".into();
        route_batch(&discord.http, s, gid, cid, &[reply(603, 7)]).await;
        assert_eq!(discord.ticket.lock().unwrap().answers.len(), 1);
        assert_eq!(s.list_alerts(10).len(), 1);

        // A same-target retry keeps the original incident and suppresses duplicates.
        discord.ticket.lock().unwrap().parent = "9001".into();
        route_batch(&discord.http, s, gid, cid, &[reply(604, 7)]).await;
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingUser));
        assert!(reconciliation_notified(ch));
        assert!(s.ticket_alert_active(ch));
        route_batch(&discord.http, s, gid, cid, &[customer_reply(605, 42)]).await;
        assert_eq!(s.list_alerts(10).len(), 1);
        assert_eq!(discord.ticket.lock().unwrap().answers.len(), 1);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn alert_retry_restart_and_dashboard_reopen() {
        let ch = 9_000_044;
        let db = TempDb::new("retry-alert");
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        let rec = s
            .add_support_ticket("1", ch, 42, "default", 0, "", 1)
            .unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord = MovingDiscord::start(ch, &[Edit::Delayed; 4]).await;
        discord.ticket.lock().unwrap().reject_messages = true;
        let gid = GuildId::new(1);
        let cid = ChannelId::new(ch);
        s.fail_next_commit
            .store(true, std::sync::atomic::Ordering::SeqCst);
        for id in 1..=3 {
            discord.ticket.lock().unwrap().parent = "9001".into();
            route_batch(&discord.http, s, gid, cid, &[reply(700 + id, 7)]).await;
            assert_eq!(s.list_alerts(10).len(), [0, 1, 1][id as usize - 1]);
            assert_eq!(s.ticket_alert_active(ch), id != 1);
            if id == 1 {
                assert!(!reconciliation_notified(ch));
            } else if id == 2 {
                assert!(reconciliation_notified(ch));
                crate::dashboard::test_close_ticket(s, "1", rec.id).await;
                assert!(s.ticket_alert_active(ch));
                assert!(reconciliation_notified(ch));
                crate::dashboard::test_reopen_ticket(s, "1", rec.id).await;
            }
        }
        let ids = |store: &RedbStore| {
            let mut ids = store
                .list_alerts(10)
                .into_iter()
                .map(|a| {
                    assert!(!a.read);
                    a.id
                })
                .collect::<Vec<_>>();
            ids.sort();
            ids
        };
        let before = ids(s);
        forget_channel(ch);
        let reopened = db.reopen();
        let s = &reopened.store;
        assert!(s.ticket_alert_active(ch));
        assert_eq!(ids(s), before);
        discord.ticket.lock().unwrap().parent = "9001".into();
        route_batch(&discord.http, s, gid, cid, &[reply(704, 7)]).await;
        assert_eq!(discord.ticket.lock().unwrap().answers.len(), 2);
        assert!(s.ticket_alert_active(ch));
        assert_eq!(ids(s), before);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn rejected_manual_warning_also_reaches_the_dashboard() {
        for (ch, target) in [
            (9_000_042, QueueStatus::WaitingUser),
            (9_000_043, QueueStatus::WaitingTeam),
        ] {
            let db = TempDb::new("manual-alert");
            let s = &db.store;
            moving_cfg().save_for_guild(s, "1").unwrap();
            s.remember_ticket("1", ch, 42).unwrap();
            save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
            let discord = MovingDiscord::start(ch, &[Edit::Unknown]).await;
            {
                let mut ticket = discord.ticket.lock().unwrap();
                ticket.reject_messages = true;
                ticket.parent = "9003".into();
            }
            let mut message = Message::default();
            message.author.id = UserId::new(7);
            message.id = serenity::all::MessageId::new(701);
            message.channel_id = ChannelId::new(ch);
            message.guild_id = Some(GuildId::new(1));
            let guard = ChannelGuard::try_acquire(ch).unwrap();
            run_command(
                &discord.http,
                s,
                &message,
                GuildId::new(1),
                StatusCommand::Set(target),
                &guard,
            )
            .await;
            assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingTeam));
            assert_eq!(s.list_alerts_for_scopes(&["guild:1".into()], 10).len(), 1);
            drop(guard);
            forget_channel(ch);
        }
    }

    #[tokio::test]
    async fn unconfirmed_move_is_flagged_and_not_reported_as_done() {
        let (said, status, _) = command_with_edit(9_000_032, &[Edit::Unknown]).await;
        assert!(said.contains("Could not confirm"), "{said}");
        assert!(!said.contains("set to"), "{said}");
        assert_eq!(status, Some(QueueStatus::WaitingTeam));
    }

    #[tokio::test]
    async fn late_patch_after_repair_read_keeps_both_markers() {
        let ch = 9_000_046;
        let db = TempDb::new("repair-race");
        let s = &db.store;
        let gid = GuildId::new(1);
        let cid = ChannelId::new(ch);
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord =
            MovingDiscord::start(ch, &[Edit::Delayed, Edit::Rejected, Edit::LostAck]).await;
        discord.ticket.lock().unwrap().reject_messages = true;
        route_batch(&discord.http, s, gid, cid, &[reply(800, 7)]).await;
        assert!(s.ticket_alert_active(ch));
        {
            // Hold the original delayed move until the command's GET returns.
            let mut t = discord.ticket.lock().unwrap();
            t.parent = "9001".into();
            t.pending_parent = Some("9002".into());
            t.reject_messages = false;
        }
        let mut msg = Message::default();
        msg.author.id = UserId::new(7);
        msg.guild_id = Some(gid);
        msg.channel_id = cid;
        msg.id = serenity::all::MessageId::new(801);
        let guard = ChannelGuard::try_acquire(ch).unwrap();
        let repair = StatusCommand::Set(QueueStatus::WaitingTeam);
        run_command(&discord.http, s, &msg, gid, repair, &guard).await;
        assert_eq!(discord.ticket.lock().unwrap().parent, "9002");
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));
        apply_status(
            &discord.http,
            s,
            gid,
            cid,
            &moving_cfg(),
            "42",
            "",
            QueueStatus::WaitingUser,
            None,
        )
        .await
        .unwrap();
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));
        apply_status(
            &discord.http,
            s,
            gid,
            cid,
            &moving_cfg(),
            "42",
            "",
            QueueStatus::WaitingTeam,
            None,
        )
        .await
        .unwrap();
        // Observing a change and losing the repair response cannot identify
        // the original move. Keep its incident even after recording status.
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));
        drop(guard);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn prior_discord_delivery_does_not_suppress_first_fallback() {
        let ch = 9_000_047;
        let db = TempDb::new("warning-retry");
        let s = &db.store;
        let discord = MovingDiscord::start(ch, &[]).await;
        let warn = || {
            warn_reconciliation(
                &discord.http,
                s,
                GuildId::new(1),
                ChannelId::new(ch),
                "unconfirmed",
            )
        };
        warn().await;
        assert!(reconciliation_notified(ch));
        assert!(!s.ticket_alert_active(ch));
        discord.ticket.lock().unwrap().reject_messages = true;
        warn().await;
        warn().await;
        assert!(s.ticket_alert_active(ch));
        assert_eq!(s.list_alerts(10).len(), 1);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn acknowledged_repair_cannot_cancel_an_earlier_delayed_edit() {
        let ch = 9_000_049;
        let gid = GuildId::new(1);
        let db = TempDb::new("repair-overtakes-move");
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        let rec = s
            .add_support_ticket("1", ch, 42, "default", 0, "", 1)
            .unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord =
            MovingDiscord::start(ch, &[Edit::Held, Edit::Confirmed, Edit::Confirmed]).await;
        let cid = ChannelId::new(ch);
        discord.ticket.lock().unwrap().reject_messages = true;
        route_batch(&discord.http, s, gid, cid, &[reply(900, 7)]).await;
        assert!(s.ticket_alert_active(ch));
        assert!(s.ticket_edits(ch).unwrap().attempts.contains_key(&9002));
        forget_channel(ch);
        let reopened = db.reopen();
        let s = &reopened.store;
        crate::dashboard::test_close_ticket(s, "1", rec.id).await;
        assert!(workflow_closed(s, "1", ch));
        crate::dashboard::test_reopen_ticket(s, "1", rec.id).await;
        assert!(!workflow_closed(s, "1", ch));
        assert!(s.ticket_edits(ch).unwrap().attempts.contains_key(&9002));
        let mut msg = Message::default();
        msg.author.id = UserId::new(7);
        msg.guild_id = Some(gid);
        msg.channel_id = cid;
        let repair = StatusCommand::Set(QueueStatus::WaitingTeam);
        let guard = ChannelGuard::try_acquire(ch).unwrap();
        msg.id = serenity::all::MessageId::new(901);
        run_command(&discord.http, s, &msg, gid, repair, &guard).await;
        assert!(s.ticket_alert_active(ch));
        assert!(s.ticket_edits(ch).unwrap().attempts.contains_key(&9002));
        {
            let mut t = discord.ticket.lock().unwrap();
            assert_eq!(t.moves, ["9002", "9001"]);
            assert_eq!(t.parent, "9001");
            // Only now does the original request take effect.
            t.parent = t.moves[0].clone();
        }
        assert_eq!(s.list_alerts(10).len(), 1);
        assert!(s.ticket_alert_active(ch));
        msg.id = serenity::all::MessageId::new(902);
        run_command(&discord.http, s, &msg, gid, repair, &guard).await;
        assert_eq!(discord.ticket.lock().unwrap().parent, "9001");
        assert!(s.ticket_alert_active(ch));
        assert!(s.ticket_edits(ch).unwrap().attempts.contains_key(&9002));
        drop(guard);
        on_closed(s, "1", cid).await;
        assert!(s.ticket_edits(ch).unwrap().is_empty());
        forget_channel(ch);
    }

    #[tokio::test]
    async fn staff_move_to_pending_target_is_not_a_discord_receipt() {
        let ch = 9_000_052;
        let gid = GuildId::new(1);
        let cid = ChannelId::new(ch);
        let db = TempDb::new("manual-move-is-not-a-receipt");
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord = MovingDiscord::start(ch, &[Edit::Held, Edit::Confirmed]).await;
        discord.ticket.lock().unwrap().reject_messages = true;
        route_batch(&discord.http, s, gid, cid, &[reply(960, 7)]).await;
        assert!(s.ticket_alert_active(ch));
        // Staff drag the channel while the original request is still in flight.
        discord.ticket.lock().unwrap().parent = "9002".into();
        let mut msg = Message::default();
        msg.author.id = UserId::new(7);
        msg.guild_id = Some(gid);
        msg.channel_id = cid;
        msg.id = serenity::all::MessageId::new(961);
        let guard = ChannelGuard::try_acquire(ch).unwrap();
        run_command(
            &discord.http,
            s,
            &msg,
            gid,
            StatusCommand::Set(QueueStatus::WaitingTeam),
            &guard,
        )
        .await;
        drop(guard);
        {
            let mut t = discord.ticket.lock().unwrap();
            assert_eq!(t.moves, ["9002", "9001"]);
            assert_eq!(t.parent, "9001");
            t.parent = t.moves[0].clone();
            assert_eq!(t.parent, "9002");
        }
        forget_channel(ch);
        let reopened = db.reopen();
        assert_eq!(reopened.store.ticket_edits(ch).unwrap().attempts[&9002], 1);
        assert!(reopened.store.ticket_alert_active(ch));
        assert_eq!(reopened.store.list_alerts(10).len(), 1);
        on_closed(&reopened.store, "1", cid).await;
        assert!(!reopened.store.ticket_alert_active(ch));
    }

    #[tokio::test]
    async fn retry_to_same_target_and_move_back_preserve_unattributed_attempts() {
        for (ch, legacy) in [(9_000_050, false), (9_000_051, true)] {
            let db = TempDb::new(if legacy {
                "legacy-pending"
            } else {
                "same-target-pending"
            });
            let s = &db.store;
            let gid = GuildId::new(1);
            let cid = ChannelId::new(ch);
            moving_cfg().save_for_guild(s, "1").unwrap();
            s.remember_ticket("1", ch, 42).unwrap();
            let rec = s
                .add_support_ticket("1", ch, 42, "default", 0, "", 1)
                .unwrap();
            save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
            let discord =
                MovingDiscord::start(ch, &[Edit::Held, Edit::Confirmed, Edit::Confirmed]).await;
            discord.ticket.lock().unwrap().reject_messages = true;
            route_batch(&discord.http, s, gid, cid, &[reply(950, 7)]).await;
            assert!(s.ticket_alert_active(ch));
            if legacy {
                s.delete_config_blob(&format!("ticket_pending_parents:{ch}"))
                    .unwrap();
            } else {
                route_batch(&discord.http, s, gid, cid, &[reply(951, 7)]).await;
                assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingUser));
                assert_eq!(s.ticket_edits(ch).unwrap().attempts[&9002], 1);
            }
            assert!(s.ticket_alert_active(ch));
            crate::dashboard::test_close_ticket(s, "1", rec.id).await;
            crate::dashboard::test_reopen_ticket(s, "1", rec.id).await;
            assert!(s.ticket_alert_active(ch));
            forget_channel(ch);
            let db = db.reopen();
            let s = &db.store;
            assert!(s.ticket_edits(ch).unwrap().unknown);
            if legacy {
                let mut msg = Message::default();
                msg.author.id = UserId::new(7);
                msg.guild_id = Some(gid);
                msg.channel_id = cid;
                msg.id = serenity::all::MessageId::new(952);
                let guard = ChannelGuard::try_acquire(ch).unwrap();
                run_command(
                    &discord.http,
                    s,
                    &msg,
                    gid,
                    StatusCommand::Set(QueueStatus::WaitingTeam),
                    &guard,
                )
                .await;
            } else {
                route_batch(&discord.http, s, gid, cid, &[customer_reply(953, 42)]).await;
            }
            assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingTeam));
            {
                let mut t = discord.ticket.lock().unwrap();
                assert_eq!(t.moves.len(), if legacy { 2 } else { 3 });
                assert_eq!(t.parent, "9001");
                t.parent = t.moves[0].clone();
                assert_eq!(t.parent, "9002");
            }
            assert!(s.ticket_alert_active(ch));
            assert!(s.ticket_edits(ch).unwrap().unknown);
            assert_eq!(s.list_alerts(10).len(), 1);
            on_closed(s, "1", cid).await;
            assert!(!s.ticket_alert_active(ch));
            assert!(s.ticket_edits(ch).unwrap().is_empty());
            forget_channel(ch);
        }
    }

    #[tokio::test]
    async fn manual_repair_reconfirms_after_restart_without_changing_parent() {
        let ch = 9_000_048;
        let gid = GuildId::new(1);
        let db = TempDb::new("repair-restart");
        let s = &db.store;
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord =
            MovingDiscord::start(ch, &[Edit::Confirmed, Edit::Rejected, Edit::Confirmed]).await;
        let cid = ChannelId::new(ch);
        discord.ticket.lock().unwrap().reject_messages = true;
        warn_reconciliation(&discord.http, s, gid, cid, "unconfirmed").await;
        assert!(s.ticket_alert_active(ch));
        {
            let mut t = discord.ticket.lock().unwrap();
            t.reject_messages = false;
            t.parent = "9002".into();
        }
        let mut msg = Message::default();
        msg.author.id = UserId::new(7);
        msg.guild_id = Some(gid);
        msg.channel_id = cid;
        let repair = StatusCommand::Set(QueueStatus::WaitingTeam);
        msg.id = serenity::all::MessageId::new(811);
        let guard = ChannelGuard::try_acquire(ch).unwrap();
        s.fail_next_commit
            .store(true, std::sync::atomic::Ordering::SeqCst);
        run_command(&discord.http, s, &msg, gid, repair, &guard).await;
        assert!(s.ticket_alert_active(ch));
        assert_eq!(discord.ticket.lock().unwrap().parent, "9001");
        assert!(discord
            .ticket
            .lock()
            .unwrap()
            .answers
            .last()
            .unwrap()
            .contains("could not be saved"));
        drop(guard);
        forget_channel(ch);
        let reopened = db.reopen();
        let s = &reopened.store;
        let guard = ChannelGuard::try_acquire(ch).unwrap();
        for (id, pending) in [(812, true), (813, false)] {
            msg.id = serenity::all::MessageId::new(id);
            run_command(&discord.http, s, &msg, gid, repair, &guard).await;
            assert_eq!(s.ticket_alert_active(ch), pending);
            assert_eq!(discord.ticket.lock().unwrap().parent, "9001");
        }
        assert_eq!(discord.ticket.lock().unwrap().moves.len(), 3);
        drop(guard);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn only_confirmed_and_committed_placements_clear_incidents() {
        let ch = 9_000_045;
        let db = TempDb::new("confirm-alert");
        let s = &db.store;
        let gid = GuildId::new(1);
        let cid = ChannelId::new(ch);
        moving_cfg().save_for_guild(s, "1").unwrap();
        s.remember_ticket("1", ch, 42).unwrap();
        save_state(s, "1", ch, 42, QueueStatus::WaitingTeam);
        let discord =
            MovingDiscord::start(ch, &[Edit::Confirmed, Edit::Confirmed, Edit::Confirmed]).await;
        discord.ticket.lock().unwrap().reject_messages = true;
        // Storage-only reconciliation can still finish on a confirmed repair.
        // Lost PATCH responses are covered by the persistent-attempt tests.
        warn_reconciliation(&discord.http, s, gid, cid, "state commit failed").await;
        assert!(s.ticket_edits(ch).unwrap().is_empty());
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));
        {
            let mut t = discord.ticket.lock().unwrap();
            t.reject_messages = false;
            t.readable = true;
            t.parent = "9001".into();
        }
        let mut message = Message::default();
        message.author.id = UserId::new(7);
        message.guild_id = Some(gid);
        message.channel_id = cid;
        let guard = ChannelGuard::try_acquire(ch).unwrap();
        let repair = StatusCommand::Set(QueueStatus::WaitingTeam);
        tracking_cfg().save_for_guild(s, "1").unwrap();
        message.id = serenity::all::MessageId::new(772);
        run_command(&discord.http, s, &message, gid, repair, &guard).await;
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));
        apply_status(
            &discord.http,
            s,
            gid,
            cid,
            &tracking_cfg(),
            "42",
            "",
            QueueStatus::WaitingUser,
            None,
        )
        .await
        .unwrap();
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingUser));
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));

        // Force an actual edit, then fail its commit and confirm the rollback.
        discord.ticket.lock().unwrap().parent = "9002".into();
        s.fail_next_commit
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(apply_status(
            &discord.http,
            s,
            gid,
            cid,
            &moving_cfg(),
            "42",
            "",
            QueueStatus::WaitingTeam,
            None
        )
        .await
        .is_err());
        assert_eq!(saved_status(s, "1", ch), Some(QueueStatus::WaitingUser));
        assert!(s.ticket_alert_active(ch));
        assert!(reconciliation_notified(ch));
        assert_eq!(discord.ticket.lock().unwrap().parent, "9002");
        moving_cfg().save_for_guild(s, "1").unwrap();
        discord.ticket.lock().unwrap().parent = "9001".into();
        for (id, fail) in [(773, true), (774, false)] {
            message.id = serenity::all::MessageId::new(id);
            s.fail_next_commit
                .store(fail, std::sync::atomic::Ordering::SeqCst);
            run_command(
                &discord.http,
                s,
                &message,
                gid,
                StatusCommand::Set(QueueStatus::WaitingUser),
                &guard,
            )
            .await;
            assert_eq!(s.ticket_alert_active(ch), fail);
            assert_eq!(reconciliation_notified(ch), fail);
            let t = discord.ticket.lock().unwrap();
            assert_eq!(t.parent, "9002");
            assert_eq!(
                t.moves.len(),
                3,
                "retry only completes the failed database write"
            );
            assert_eq!(
                t.answers.last().unwrap().contains("could not be saved"),
                fail
            );
        }
        drop(guard);
        forget_channel(ch);
    }

    #[tokio::test]
    async fn journal_intent_must_commit_before_dispatch() {
        let ch = 9_000_061;
        let discord = MovingDiscord::start(ch, &[Edit::Confirmed]).await;
        let db = TempDb::new("intent-failed");
        db.store
            .fail_next_journal_commit
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let result = apply_status(
            &discord.http,
            &db.store,
            GuildId::new(1),
            ChannelId::new(ch),
            &moving_cfg(),
            "42",
            "",
            QueueStatus::WaitingUser,
            None,
        )
        .await;
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("journal commit failure"));
        assert!(discord.ticket.lock().unwrap().moves.is_empty());
        assert!(db.reopen().store.ticket_edits(ch).unwrap().is_empty());
        forget_channel(ch);
    }

    #[tokio::test]
    async fn receipt_and_status_survive_or_fail_together() {
        for (ch, fail) in [(9_000_062, true), (9_000_063, false)] {
            let discord = MovingDiscord::start(ch, &[Edit::Confirmed]).await;
            let db = TempDb::new(&format!("receipt-{ch}"));
            save_state(&db.store, "1", ch, 42, QueueStatus::WaitingTeam);
            let placement = place(
                &discord.http,
                &db.store,
                GuildId::new(1),
                ChannelId::new(ch),
                &moving_cfg(),
                "",
                QueueStatus::WaitingUser,
            )
            .await
            .unwrap();
            let Placement::Moved {
                after_ack: Some(residual),
                ..
            } = placement
            else {
                panic!("missing response")
            };
            assert_eq!(discord.ticket.lock().unwrap().parent, "9002");
            assert_eq!(db.store.ticket_edits(ch).unwrap().attempts[&9002], 1);
            let state = TicketQueueState {
                guild_id: "1".into(),
                channel_id: ch.to_string(),
                opener_id: "42".into(),
                status: QueueStatus::WaitingUser,
                tier_role_id: String::new(),
                updated_by: String::new(),
                updated_unix: 2,
            };
            db.store
                .fail_next_commit
                .store(fail, std::sync::atomic::Ordering::SeqCst);
            let saved = db
                .store
                .confirm_ticket_placement(ch, Some(&state), Some(&residual));
            assert_eq!(saved.is_err(), fail);
            let reopened = db.reopen();
            assert_eq!(
                saved_status(&reopened.store, "1", ch),
                Some(if fail {
                    QueueStatus::WaitingTeam
                } else {
                    QueueStatus::WaitingUser
                })
            );
            assert_eq!(reopened.store.ticket_edits(ch).unwrap().is_empty(), !fail);
            forget_channel(ch);
        }
    }

    #[tokio::test]
    async fn failed_save_moves_back_to_the_original_category_or_is_flagged() {
        let cases: [(u64, &'static [Edit], bool); 5] = [
            (9_000_053, &[Edit::Confirmed, Edit::Confirmed], false),
            (9_000_033, &[Edit::LostAck, Edit::LostAck], true),
            (9_000_034, &[Edit::LostAck, Edit::Rejected], true),
            (9_000_035, &[Edit::LostAck, Edit::Unknown], true),
            (9_000_037, &[Edit::LostAck, Edit::Delayed], true),
        ];
        for (ch, script, flagged) in cases {
            let discord = MovingDiscord::start(ch, script).await;
            let db = TempDb::new(&format!("rollback-{ch}"));
            save_state(&db.store, "1", ch, 42, QueueStatus::WaitingTeam);
            db.store
                .fail_next_commit
                .store(true, std::sync::atomic::Ordering::SeqCst);
            let err = apply_status(
                &discord.http,
                &db.store,
                GuildId::new(1),
                ChannelId::new(ch),
                &moving_cfg(),
                "42",
                "",
                QueueStatus::WaitingUser,
                None,
            )
            .await
            .unwrap_err();
            assert!(err.to_string().contains("state save failed"), "{err}");
            assert_eq!(
                matches!(err, ApplyError::NeedsReconciliation(_)),
                flagged,
                "{err}"
            );
            {
                let ticket = discord.ticket.lock().unwrap();
                assert_eq!(ticket.moves, ["9002", "9001"]);
                if !flagged {
                    assert_eq!(ticket.parent, "9001");
                }
            }
            forget_channel(ch);
            let reopened = db.reopen();
            assert_eq!(
                saved_status(&reopened.store, "1", ch),
                Some(QueueStatus::WaitingTeam)
            );
            let outstanding = reopened.store.ticket_edits(ch).unwrap();
            assert_eq!(outstanding.is_empty(), !flagged);
            if flagged {
                assert_eq!(outstanding.attempts.get(&9002), Some(&1));
                if !matches!(script[1], Edit::Rejected) {
                    assert_eq!(outstanding.attempts.get(&9001), Some(&1));
                }
            }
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
        let cfg = || {
            let mut cfg = TicketsConfig {
                enabled: true,
                support_role_id: "500".into(),
                ..Default::default()
            };
            cfg.queue.enabled = true;
            cfg.queue.team_category_id = "9001".into();
            cfg.queue.user_category_id = "9002".into();
            cfg
        };
        cfg().save_for_guild(s, guild).unwrap();
        assert!(q::queue_active(&TicketsConfig::load_for_guild(s, guild)));
        assert!(!admit_reply(s, guild, &cfg(), channel, "hello"));
        let opener_reply = PendingReply {
            message_id: 900,
            author: UserId::new(opener),
            role: Role::Known(Participant::Opener),
        };
        let routed = plan_route(s, guild, channel, cfg(), &[opener_reply]);
        assert!(routed.apply.is_none());
        let staff_reply = deferred(901, 7, true);
        let routed = plan_route(s, guild, channel, cfg(), &[staff_reply]);
        assert!(routed.apply.is_none() && routed.qualified.is_none());
        let view = ticket_view(s, guild, channel, cfg()).expect("still mapped");
        assert!(view.closed);
        assert_eq!(
            plan_command(&view, StatusCommand::Set(WaitingOwner), true, true),
            CommandPlan::Closed
        );
        assert_eq!(
            plan_command(&view, StatusCommand::Set(WaitingTeam), true, false),
            CommandPlan::Closed
        );
        assert_eq!(
            plan_command(&view, StatusCommand::Show, true, false),
            CommandPlan::Show("closed".into())
        );
        assert_eq!(
            plan_command(&view, StatusCommand::Set(WaitingTeam), false, false),
            CommandPlan::NotStaff
        );
        // Exercise both production paths against a local Discord stand-in.
        // Success requires an authorized staff command, no attempted move
        // (not even a channel lookup), and the unchanged full persisted row.
        let (calls, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mock = axum::Router::new().fallback(
            move |method: axum::http::Method, uri: axum::http::Uri, body: axum::body::Bytes| {
                let calls = calls.clone();
                async move {
                    let route = uri.path().to_string();
                    calls
                        .send((
                            method.clone(),
                            route.clone(),
                            String::from_utf8_lossy(&body).into_owned(),
                        ))
                        .unwrap();
                    if route.ends_with("/members/7") {
                        let mut member = serenity::all::Member::default();
                        member.user.id = UserId::new(7);
                        member.roles = vec![serenity::all::RoleId::new(500)];
                        return axum::Json(serde_json::to_value(member).unwrap());
                    }
                    axum::Json(serde_json::json!({}))
                }
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http = serenity::http::HttpBuilder::new("test-only")
            .ratelimiter_disabled(true)
            .proxy(format!("http://{}", listener.local_addr().unwrap()))
            .build();
        let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let before = TicketQueueState::load(s, guild, &channel.to_string()).unwrap();
        let gid = GuildId::new(1);
        let cid = ChannelId::new(channel);
        let mut user_reply = reply(910, opener);
        user_reply.role = Role::Known(Participant::Opener);
        assert!(route_batch(&http, s, gid, cid, &[user_reply])
            .await
            .is_none());
        assert!(rx.try_recv().is_err());
        let mut message = Message::default();
        message.author.id = UserId::new(7);
        message.channel_id = cid;
        message.guild_id = Some(gid);
        let guard = ChannelGuard::try_acquire(channel).unwrap();
        run_command(
            &http,
            s,
            &message,
            gid,
            StatusCommand::Set(WaitingTeam),
            &guard,
        )
        .await;
        drop(guard);
        server.abort();
        let mut closed_reply = false;
        while let Ok((method, path, text)) = rx.try_recv() {
            if path.contains("/channels/") {
                assert_eq!(method, axum::http::Method::POST);
                assert!(path.ends_with("/messages"));
                assert!(text.contains("ticket is closed"), "{text}");
                closed_reply = true;
            }
        }
        assert!(closed_reply);
        assert_eq!(
            TicketQueueState::load(s, guild, &channel.to_string()),
            Some(before)
        );
        // A Discord close in progress blocks the same boundary.
        let close = ChannelGuard::acquire_for_close(channel).expect("idle");
        assert!(ticket_view(s, guild, channel, cfg()).is_none());
        assert!(!admit_reply(s, guild, &cfg(), channel, "hello"));
        close.forget();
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
