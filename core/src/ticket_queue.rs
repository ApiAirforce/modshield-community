//! Ticket queue status — pure, platform-agnostic routing rules.
//!
//! An optional add-on to [`crate::tickets`]: each open ticket carries a queue
//! status (Waiting for Team / Waiting for User / Waiting for Owner) and the host
//! moves the ticket channel into the category configured for that status.
//!
//! Rules (see [`next_status`]):
//! - a new ticket starts in **Waiting for Team**;
//! - a regular message from the opener → **Waiting for Team**;
//! - a public message from ticket staff → **Waiting for User**;
//! - **Waiting for Owner** is only entered by an explicit, authorized manual
//!   transition and is sticky: regular messages never leave it;
//! - bots, webhooks, non-participants, internal notes/commands and closed
//!   tickets never change status.
//!
//! The queue status is independent of the dashboard workflow status
//! ([`crate::tickets::TicketStatus`]: claim / close). Off by default; the config
//! lives nested in the tickets blob under `queue` with `#[serde(default)]`, so
//! existing configs load unchanged.

use serde::{Deserialize, Serialize};

use crate::tickets::TicketsConfig;

/// Per-channel queue state key base (guild-scoped via [`crate::guild_blob_key`]).
pub const STATE_KEY_BASE: &str = "ticket_queue";

/// Queue status of one open ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueStatus {
    WaitingTeam,
    WaitingUser,
    WaitingOwner,
}

impl QueueStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            QueueStatus::WaitingTeam => "waiting_team",
            QueueStatus::WaitingUser => "waiting_user",
            QueueStatus::WaitingOwner => "waiting_owner",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            QueueStatus::WaitingTeam => "Waiting for Team",
            QueueStatus::WaitingUser => "Waiting for User",
            QueueStatus::WaitingOwner => "Waiting for Owner",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "team" | "waiting_team" | "staff" => Some(Self::WaitingTeam),
            "user" | "waiting_user" | "customer" => Some(Self::WaitingUser),
            "owner" | "waiting_owner" | "escalate" => Some(Self::WaitingOwner),
            _ => None,
        }
    }
}

fn d_internal_prefixes() -> Vec<String> {
    vec!["//".to_string()]
}

/// Queue settings, nested in [`TicketsConfig`] as `queue`. Off by default.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TicketQueueConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Category for **Waiting for Team** (empty = track status, don't move).
    #[serde(default)]
    pub team_category_id: String,
    /// Category for **Waiting for User** (empty = track status, don't move).
    #[serde(default)]
    pub user_category_id: String,
    /// Category for **Waiting for Owner** (empty = track status, don't move).
    #[serde(default)]
    pub owner_category_id: String,
    /// Extra staff roles (in addition to the ticket support roles) whose
    /// messages count as staff replies and who may use `!ticket status`.
    #[serde(default)]
    pub staff_role_ids: Vec<String>,
    /// Staff roles allowed to move a ticket into or out of Waiting for Owner.
    /// Empty = only the server owner.
    #[serde(default)]
    pub escalation_role_ids: Vec<String>,
    /// When false (default), tickets placed in a priority-rule category stay in
    /// that category; their status is still tracked.
    #[serde(default)]
    pub move_priority_tickets: bool,
    /// Messages starting with one of these are internal notes (no transition).
    /// Messages starting with `!` are always treated as commands.
    #[serde(default = "d_internal_prefixes")]
    pub internal_prefixes: Vec<String>,
}

impl Default for TicketQueueConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            team_category_id: String::new(),
            user_category_id: String::new(),
            owner_category_id: String::new(),
            staff_role_ids: Vec::new(),
            escalation_role_ids: Vec::new(),
            move_priority_tickets: false,
            internal_prefixes: d_internal_prefixes(),
        }
    }
}

fn valid_snowflake(s: &str) -> bool {
    let t = s.trim();
    t.bytes().all(|b| b.is_ascii_digit()) && !t.starts_with('0') && t.parse::<u64>().is_ok()
}

fn validate_roles(field: &str, ids: &[String]) -> Result<(), String> {
    if ids.len() > 50 {
        return Err(format!("queue.{field}: max 50 roles"));
    }
    for (i, id) in ids.iter().enumerate() {
        if !valid_snowflake(id) {
            return Err(format!("queue.{field}[{i}] looks invalid"));
        }
    }
    Ok(())
}

impl TicketQueueConfig {
    pub fn validate(&self) -> Result<(), String> {
        let mut categories = std::collections::BTreeSet::new();
        for (field, id) in [
            ("team_category_id", &self.team_category_id),
            ("user_category_id", &self.user_category_id),
            ("owner_category_id", &self.owner_category_id),
        ] {
            if !id.trim().is_empty() && !valid_snowflake(id) {
                return Err(format!("queue.{field} looks invalid"));
            }
            if !id.trim().is_empty() && !categories.insert(id.trim()) {
                return Err("Choose a different category for each ticket queue".into());
            }
        }
        validate_roles("staff_role_ids", &self.staff_role_ids)?;
        validate_roles("escalation_role_ids", &self.escalation_role_ids)?;
        if self.internal_prefixes.len() > 10 {
            return Err("queue.internal_prefixes: max 10".into());
        }
        for (i, p) in self.internal_prefixes.iter().enumerate() {
            let p = p.trim();
            if p.is_empty() || p.chars().count() > 16 {
                return Err(format!("queue.internal_prefixes[{i}] must be 1-16 chars"));
            }
        }
        Ok(())
    }

    /// Configured category for `status` (trimmed), if any.
    pub fn category_for(&self, status: QueueStatus) -> Option<&str> {
        let id = match status {
            QueueStatus::WaitingTeam => &self.team_category_id,
            QueueStatus::WaitingUser => &self.user_category_id,
            QueueStatus::WaitingOwner => &self.owner_category_id,
        }
        .trim();
        (!id.is_empty()).then_some(id)
    }

    /// Internal note or command — never a public reply.
    pub fn is_internal(&self, content: &str) -> bool {
        let t = content.trim_start();
        t.starts_with('!')
            || self
                .internal_prefixes
                .iter()
                .map(|p| p.trim())
                .any(|p| !p.is_empty() && t.starts_with(p))
    }
}

/// True when the queue runs for this guild (tickets and queue both enabled).
pub fn queue_active(cfg: &TicketsConfig) -> bool {
    cfg.enabled && cfg.queue.enabled
}

fn holds_any(member_roles: &[impl AsRef<str>], wanted: &[&str]) -> bool {
    member_roles
        .iter()
        .map(|r| r.as_ref().trim())
        .any(|r| !r.is_empty() && wanted.contains(&r))
}

/// Staff roles for a ticket: queue staff roles + guild support role + the
/// support role of the ticket's priority tier (if any).
pub fn staff_roles<'a>(cfg: &'a TicketsConfig, tier_role_id: &str) -> Vec<&'a str> {
    let mut out: Vec<&str> = cfg.queue.staff_role_ids.iter().map(|s| s.trim()).collect();
    out.push(cfg.support_role_id.trim());
    if let Some(rule) = tier_rule(cfg, tier_role_id) {
        out.push(rule.support_role_id.trim());
    }
    out.retain(|s| !s.is_empty());
    out
}

/// Is a member (roles + server-owner flag) ticket staff?
pub fn is_staff(
    cfg: &TicketsConfig,
    tier_role_id: &str,
    member_roles: &[impl AsRef<str>],
    is_server_owner: bool,
) -> bool {
    is_server_owner || holds_any(member_roles, &staff_roles(cfg, tier_role_id))
}

/// May a member move a ticket into / out of Waiting for Owner?
pub fn is_escalator(
    cfg: &TicketsConfig,
    member_roles: &[impl AsRef<str>],
    is_server_owner: bool,
) -> bool {
    if is_server_owner {
        return true;
    }
    let roles: Vec<&str> = cfg
        .queue
        .escalation_role_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    holds_any(member_roles, &roles)
}

fn tier_rule<'a>(
    cfg: &'a TicketsConfig,
    tier_role_id: &str,
) -> Option<&'a crate::tickets::TicketPriorityRule> {
    let tier = tier_role_id.trim();
    if tier.is_empty() {
        return None;
    }
    // Same selection as at open (highest priority, first on ties), so duplicate
    // role ids resolve to the rule that actually placed the ticket.
    cfg.matched_rule(&[tier])
}

/// Category the ticket should sit in for `status`, or `None` = don't move.
///
/// Tickets of a priority tier with its own category keep that placement unless
/// `move_priority_tickets` is on.
pub fn target_category(
    cfg: &TicketsConfig,
    status: QueueStatus,
    tier_role_id: &str,
) -> Option<String> {
    if !queue_active(cfg) {
        return None;
    }
    if let Some(rule) = tier_rule(cfg, tier_role_id) {
        if !rule.category_id.trim().is_empty() && !cfg.queue.move_priority_tickets {
            return None;
        }
    }
    cfg.queue.category_for(status).map(str::to_string)
}

/// Who wrote a message, relative to one ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Participant {
    /// The ticket opener (customer). Takes precedence over staff.
    Opener,
    /// Ticket staff (not the opener).
    Staff,
    /// Anyone else (ignored).
    Other,
}

pub fn classify_participant(author_id: &str, opener_id: &str, is_staff: bool) -> Participant {
    let a = author_id.trim();
    if !a.is_empty() && a == opener_id.trim() {
        Participant::Opener
    } else if is_staff {
        Participant::Staff
    } else {
        Participant::Other
    }
}

/// Authority of the actor of a manual transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Authority {
    pub staff: bool,
    pub escalator: bool,
}

/// An input to the state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueEvent {
    /// The ticket was just created.
    Opened,
    /// A regular (non-bot, non-webhook, non-system) message in the ticket.
    Message {
        participant: Participant,
        internal: bool,
    },
    /// `!ticket status <target>` (or another manual correction).
    Manual {
        target: QueueStatus,
        authority: Authority,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    NotStaff,
    NotEscalator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// No write needed.
    Unchanged,
    /// Persist (and route to) this status.
    Set(QueueStatus),
    /// Manual request refused.
    Denied(Denial),
}

/// Pure transition function. `current = None` means the ticket is not tracked
/// (e.g. opened before the queue was enabled): only `Opened` or an authorized
/// manual transition starts tracking — regular messages never do, so old
/// tickets are never moved in bulk.
pub fn next_status(current: Option<QueueStatus>, closed: bool, event: QueueEvent) -> Transition {
    if closed {
        return Transition::Unchanged;
    }
    let want = match event {
        QueueEvent::Opened => {
            if current.is_some() {
                return Transition::Unchanged;
            }
            QueueStatus::WaitingTeam
        }
        QueueEvent::Message {
            participant,
            internal,
        } => {
            let Some(cur) = current else {
                return Transition::Unchanged;
            };
            if internal || cur == QueueStatus::WaitingOwner {
                return Transition::Unchanged;
            }
            match participant {
                Participant::Opener => QueueStatus::WaitingTeam,
                Participant::Staff => QueueStatus::WaitingUser,
                Participant::Other => return Transition::Unchanged,
            }
        }
        QueueEvent::Manual { target, authority } => {
            if !authority.staff {
                return Transition::Denied(Denial::NotStaff);
            }
            let touches_owner =
                target == QueueStatus::WaitingOwner || current == Some(QueueStatus::WaitingOwner);
            if touches_owner && !authority.escalator {
                return Transition::Denied(Denial::NotEscalator);
            }
            target
        }
    };
    if current == Some(want) {
        Transition::Unchanged
    } else {
        Transition::Set(want)
    }
}

/// Fold queued regular messages (oldest first) into one transition, so a burst
/// of replies results in at most one move and one write. Rules per message are
/// those of [`next_status`] (Waiting for Owner stays sticky, closed tickets and
/// untracked tickets never change).
pub fn fold_messages(
    current: Option<QueueStatus>,
    closed: bool,
    participants: impl IntoIterator<Item = Participant>,
) -> Transition {
    let mut status = current;
    for participant in participants {
        let event = QueueEvent::Message {
            participant,
            internal: false,
        };
        if let Transition::Set(next) = next_status(status, closed, event) {
            status = Some(next);
        }
    }
    match status {
        Some(s) if status != current => Transition::Set(s),
        _ => Transition::Unchanged,
    }
}

/// Parsed `!ticket status …` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusCommand {
    Show,
    Set(QueueStatus),
    Usage,
}

pub const STATUS_USAGE: &str = "Usage: `!ticket status` · `!ticket status team|user|owner`";

/// Parse `!ticket status [team|user|owner]`. `None` = not this command.
pub fn parse_status_command(content: &str) -> Option<StatusCommand> {
    let mut parts = content.split_whitespace();
    if !parts.next()?.eq_ignore_ascii_case("!ticket") {
        return None;
    }
    if !parts.next()?.eq_ignore_ascii_case("status") {
        return None;
    }
    let arg = parts.next();
    if parts.next().is_some() {
        return Some(StatusCommand::Usage);
    }
    Some(match arg {
        None => StatusCommand::Show,
        Some(a) => QueueStatus::parse(a)
            .map(StatusCommand::Set)
            .unwrap_or(StatusCommand::Usage),
    })
}

/// Persisted queue state of one ticket channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketQueueState {
    pub guild_id: String,
    pub channel_id: String,
    pub opener_id: String,
    pub status: QueueStatus,
    /// Role id of the priority rule matched at open (empty = none).
    #[serde(default)]
    pub tier_role_id: String,
    #[serde(default)]
    pub updated_unix: i64,
    #[serde(default)]
    pub updated_by: String,
}

impl TicketQueueState {
    pub fn key(guild_id: &str, channel_id: &str) -> String {
        crate::guild_blob_key(guild_id, &format!("{STATE_KEY_BASE}:{channel_id}"))
    }

    /// Load state; rejects records whose stored guild/channel don't match the
    /// key (never trusts state copied across tenants).
    pub fn load(
        store: &impl crate::ports::ConfigStore,
        guild_id: &str,
        channel_id: &str,
    ) -> Option<Self> {
        let raw = store.get_config_blob(&Self::key(guild_id, channel_id))?;
        if raw.trim().is_empty() {
            return None;
        }
        let st: Self = serde_json::from_str(&raw).ok()?;
        (st.guild_id == guild_id && st.channel_id == channel_id).then_some(st)
    }

    pub fn save(&self, store: &impl crate::ports::ConfigStore) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        store.set_config_blob(&Self::key(&self.guild_id, &self.channel_id), &json)
    }

    /// Clear state (ticket closed). Stored as an empty blob.
    pub fn clear(
        store: &impl crate::ports::ConfigStore,
        guild_id: &str,
        channel_id: &str,
    ) -> Result<(), String> {
        store.set_config_blob(&Self::key(guild_id, channel_id), "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tickets::TicketPriorityRule;
    use QueueStatus::*;

    const STAFF: Authority = Authority {
        staff: true,
        escalator: false,
    };
    const ESC: Authority = Authority {
        staff: true,
        escalator: true,
    };

    fn msg(p: Participant) -> QueueEvent {
        QueueEvent::Message {
            participant: p,
            internal: false,
        }
    }

    #[test]
    fn opened_starts_waiting_team_once() {
        assert_eq!(
            next_status(None, false, QueueEvent::Opened),
            Transition::Set(WaitingTeam)
        );
        assert_eq!(
            next_status(Some(WaitingUser), false, QueueEvent::Opened),
            Transition::Unchanged
        );
    }

    #[test]
    fn customer_and_staff_replies_route() {
        use Participant::*;
        assert_eq!(
            next_status(Some(WaitingTeam), false, msg(Staff)),
            Transition::Set(WaitingUser)
        );
        assert_eq!(
            next_status(Some(WaitingUser), false, msg(Opener)),
            Transition::Set(WaitingTeam)
        );
        // Same status: no duplicate write.
        assert_eq!(
            next_status(Some(WaitingTeam), false, msg(Opener)),
            Transition::Unchanged
        );
        assert_eq!(
            next_status(Some(WaitingUser), false, msg(Staff)),
            Transition::Unchanged
        );
    }

    #[test]
    fn ignored_inputs() {
        use Participant::*;
        assert_eq!(
            next_status(Some(WaitingTeam), false, msg(Other)),
            Transition::Unchanged
        );
        let internal = QueueEvent::Message {
            participant: Staff,
            internal: true,
        };
        assert_eq!(
            next_status(Some(WaitingTeam), false, internal),
            Transition::Unchanged
        );
        // Closed ticket.
        assert_eq!(
            next_status(Some(WaitingTeam), true, msg(Staff)),
            Transition::Unchanged
        );
        // Untracked (old) ticket is never picked up by messages.
        assert_eq!(next_status(None, false, msg(Staff)), Transition::Unchanged);
    }

    #[test]
    fn owner_is_sticky_and_gated() {
        use Participant::*;
        assert_eq!(
            next_status(Some(WaitingOwner), false, msg(Opener)),
            Transition::Unchanged
        );
        assert_eq!(
            next_status(Some(WaitingOwner), false, msg(Staff)),
            Transition::Unchanged
        );
        let to_owner = |a| QueueEvent::Manual {
            target: WaitingOwner,
            authority: a,
        };
        assert_eq!(
            next_status(Some(WaitingTeam), false, to_owner(STAFF)),
            Transition::Denied(Denial::NotEscalator)
        );
        assert_eq!(
            next_status(Some(WaitingTeam), false, to_owner(ESC)),
            Transition::Set(WaitingOwner)
        );
        let leave = |a| QueueEvent::Manual {
            target: WaitingUser,
            authority: a,
        };
        assert_eq!(
            next_status(Some(WaitingOwner), false, leave(STAFF)),
            Transition::Denied(Denial::NotEscalator)
        );
        assert_eq!(
            next_status(Some(WaitingOwner), false, leave(ESC)),
            Transition::Set(WaitingUser)
        );
    }

    #[test]
    fn manual_requires_staff_and_skips_noop() {
        let ev = |a| QueueEvent::Manual {
            target: WaitingUser,
            authority: a,
        };
        assert_eq!(
            next_status(Some(WaitingTeam), false, ev(Authority::default())),
            Transition::Denied(Denial::NotStaff)
        );
        assert_eq!(
            next_status(Some(WaitingTeam), false, ev(STAFF)),
            Transition::Set(WaitingUser)
        );
        assert_eq!(
            next_status(Some(WaitingUser), false, ev(STAFF)),
            Transition::Unchanged
        );
        assert_eq!(
            next_status(Some(WaitingUser), true, ev(STAFF)),
            Transition::Unchanged
        );
    }

    #[test]
    fn opener_precedes_staff() {
        assert_eq!(classify_participant("1", "1", true), Participant::Opener);
        assert_eq!(classify_participant("2", "1", true), Participant::Staff);
        assert_eq!(classify_participant("2", "1", false), Participant::Other);
        assert_eq!(classify_participant("", "", true), Participant::Staff);
    }

    #[test]
    fn parse_command() {
        assert_eq!(
            parse_status_command("!ticket status"),
            Some(StatusCommand::Show)
        );
        assert_eq!(
            parse_status_command("  !Ticket STATUS owner "),
            Some(StatusCommand::Set(WaitingOwner))
        );
        assert_eq!(
            parse_status_command("!ticket status waiting-user"),
            Some(StatusCommand::Set(WaitingUser))
        );
        assert_eq!(
            parse_status_command("!ticket status nope"),
            Some(StatusCommand::Usage)
        );
        assert_eq!(parse_status_command("!ticket close"), None);
        assert_eq!(parse_status_command("ticket status"), None);
    }

    #[test]
    fn internal_detection() {
        let q = TicketQueueConfig::default();
        assert!(q.is_internal("// note for staff"));
        assert!(q.is_internal("!ticket status"));
        assert!(!q.is_internal("hello"));
    }

    fn cfg() -> TicketsConfig {
        TicketsConfig {
            enabled: true,
            support_role_id: "100".into(),
            priority_rules: vec![
                TicketPriorityRule {
                    role_id: "7".into(),
                    priority: 100,
                    category_id: "70".into(),
                    support_role_id: "700".into(),
                    ..Default::default()
                },
                TicketPriorityRule {
                    role_id: "8".into(),
                    priority: 50,
                    ..Default::default()
                },
            ],
            queue: TicketQueueConfig {
                enabled: true,
                team_category_id: "11".into(),
                user_category_id: "12".into(),
                staff_role_ids: vec!["200".into()],
                escalation_role_ids: vec!["300".into()],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn target_category_respects_disabled_and_priority() {
        let mut c = cfg();
        assert_eq!(target_category(&c, WaitingTeam, ""), Some("11".into()));
        assert_eq!(target_category(&c, WaitingOwner, ""), None);
        // Tier without own category moves normally.
        assert_eq!(target_category(&c, WaitingUser, "8"), Some("12".into()));
        // Tier with own category stays put by default.
        assert_eq!(target_category(&c, WaitingUser, "7"), None);
        c.queue.move_priority_tickets = true;
        assert_eq!(target_category(&c, WaitingUser, "7"), Some("12".into()));
        c.queue.enabled = false;
        assert_eq!(target_category(&c, WaitingUser, ""), None);
        c.queue.enabled = true;
        c.enabled = false;
        assert_eq!(target_category(&c, WaitingUser, ""), None);
    }

    #[test]
    fn duplicate_tier_role_ids_use_the_winning_rule() {
        let mut c = cfg();
        c.priority_rules = vec![
            TicketPriorityRule {
                role_id: "9".into(),
                priority: 10,
                support_role_id: "901".into(),
                ..Default::default()
            },
            TicketPriorityRule {
                role_id: "9".into(),
                priority: 90,
                category_id: "90".into(),
                support_role_id: "902".into(),
                ..Default::default()
            },
        ];
        // Opening picks the priority-90 rule; routing must agree.
        let opened = c.matched_rule(&["9"]).map(|r| r.support_role_id.clone());
        assert_eq!(opened.as_deref(), Some("902"));
        assert_eq!(target_category(&c, WaitingUser, "9"), None);
        assert!(is_staff(&c, "9", &["902"], false));
        assert!(!is_staff(&c, "9", &["901"], false));
        c.queue.move_priority_tickets = true;
        assert_eq!(target_category(&c, WaitingUser, "9"), Some("12".into()));

        // Ties: the earlier rule wins, both at open and when routing.
        c.queue.move_priority_tickets = false;
        c.priority_rules[1].priority = 10;
        assert_eq!(target_category(&c, WaitingUser, "9"), Some("12".into()));
        assert!(is_staff(&c, "9", &["901"], false));
        assert!(!is_staff(&c, "9", &["902"], false));
    }

    #[test]
    fn fold_applies_queued_replies_in_order() {
        use Participant::*;
        // Staff reply then opener reply: the ticket ends up Waiting for Team.
        assert_eq!(
            fold_messages(Some(WaitingTeam), false, [Staff, Opener]),
            Transition::Unchanged
        );
        assert_eq!(
            fold_messages(Some(WaitingTeam), false, [Opener, Staff]),
            Transition::Set(WaitingUser)
        );
        assert_eq!(
            fold_messages(Some(WaitingUser), false, [Staff, Other, Opener]),
            Transition::Set(WaitingTeam)
        );
        // Sticky owner, closed and untracked tickets never change.
        assert_eq!(
            fold_messages(Some(WaitingOwner), false, [Opener, Staff]),
            Transition::Unchanged
        );
        assert_eq!(
            fold_messages(Some(WaitingUser), true, [Opener]),
            Transition::Unchanged
        );
        assert_eq!(fold_messages(None, false, [Staff]), Transition::Unchanged);
        assert_eq!(
            fold_messages(Some(WaitingTeam), false, std::iter::empty()),
            Transition::Unchanged
        );
    }

    #[test]
    fn staff_and_escalators() {
        let c = cfg();
        assert!(is_staff(&c, "", &["200"], false));
        assert!(is_staff(&c, "", &["100"], false));
        assert!(!is_staff(&c, "", &["700"], false));
        assert!(is_staff(&c, "7", &["700"], false));
        assert!(is_staff(&c, "", &[] as &[&str], true));
        assert!(is_escalator(&c, &["300"], false));
        assert!(!is_escalator(&c, &["200"], false));
        assert!(is_escalator(&c, &[] as &[&str], true));
    }

    #[test]
    fn category_ids_are_distinct_and_valid_discord_ids() {
        let mut queue = TicketQueueConfig {
            team_category_id: "123".into(),
            user_category_id: " 123 ".into(),
            ..Default::default()
        };
        assert!(queue.validate().is_err());
        for broken in ["0123", "0", "18446744073709551616"] {
            queue.user_category_id = broken.into();
            assert!(queue.validate().is_err());
        }
        queue.user_category_id = "456".into();
        assert!(queue.validate().is_ok());
    }

    #[test]
    fn config_compat_and_validation() {
        let old: TicketsConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(!old.queue.enabled);
        assert_eq!(old.queue.internal_prefixes, vec!["//".to_string()]);
        let mut q = TicketQueueConfig::default();
        assert!(q.validate().is_ok());
        q.team_category_id = "abc".into();
        assert!(q.validate().is_err());
        q.team_category_id = "123".into();
        q.internal_prefixes = vec![" ".into()];
        assert!(q.validate().is_err());
    }

    #[test]
    fn state_rejects_foreign_records() {
        use crate::ports::ConfigStore;
        use std::collections::HashMap;
        use std::sync::Mutex;
        #[derive(Default)]
        struct M(Mutex<HashMap<String, String>>);
        impl ConfigStore for M {
            fn get_config_blob(&self, k: &str) -> Option<String> {
                self.0.lock().unwrap().get(k).cloned()
            }
            fn set_config_blob(&self, k: &str, v: &str) -> Result<(), String> {
                self.0.lock().unwrap().insert(k.into(), v.into());
                Ok(())
            }
        }
        let m = M::default();
        let st = TicketQueueState {
            guild_id: "1".into(),
            channel_id: "5".into(),
            opener_id: "9".into(),
            status: WaitingTeam,
            tier_role_id: String::new(),
            updated_unix: 0,
            updated_by: String::new(),
        };
        st.save(&m).unwrap();
        assert_eq!(TicketQueueState::load(&m, "1", "5"), Some(st.clone()));
        assert_eq!(TicketQueueState::load(&m, "2", "5"), None);
        // A record copied under another guild's key is rejected.
        let json = m.get_config_blob(&TicketQueueState::key("1", "5")).unwrap();
        m.set_config_blob(&TicketQueueState::key("2", "5"), &json)
            .unwrap();
        assert_eq!(TicketQueueState::load(&m, "2", "5"), None);
        TicketQueueState::clear(&m, "1", "5").unwrap();
        assert_eq!(TicketQueueState::load(&m, "1", "5"), None);
    }
}
