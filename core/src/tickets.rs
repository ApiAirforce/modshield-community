//! Tickets — the pure, platform-agnostic config core.
//!
//! Support tickets via a panel message: members react with 🎫, the host opens a
//! private channel under a category. Closing is host-side (`!close` in the
//! ticket channel). Same per-guild config-blob shape, **off by default**.
//! Discord only.
//!
//! Phase-1 access control: optional `allowed_role_ids` (empty = anyone) and
//! `priority_rules` that map Discord roles to channel category / name prefix /
//! support role / priority label.

use serde::{Deserialize, Serialize};

/// Config-blob key for tickets.
pub const CONFIG_BLOB_KEY: &str = "tickets_config";

/// Unicode reaction that opens a ticket.
pub const OPEN_EMOJI: &str = "🎫";

fn d_panel() -> String {
    "React with 🎫 to open a support ticket.".to_string()
}

fn d_name() -> String {
    "ticket-{user}".to_string()
}

fn d_open() -> String {
    "Thanks {user} — staff will be with you shortly. Type `!close` to close this ticket."
        .to_string()
}

fn d_deny() -> String {
    "You don't have permission to open a support ticket on this server.".to_string()
}

fn d_true() -> bool {
    true
}

/// Staff workflow status for a support ticket (dashboard inbox).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TicketStatus {
    #[default]
    Open,
    Claimed,
    Waiting,
    Closed,
}

impl TicketStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TicketStatus::Open => "open",
            TicketStatus::Claimed => "claimed",
            TicketStatus::Waiting => "waiting",
            TicketStatus::Closed => "closed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "open" => Some(Self::Open),
            "claimed" | "claim" => Some(Self::Claimed),
            "waiting" | "wait" | "pending" => Some(Self::Waiting),
            "closed" | "close" | "done" => Some(Self::Closed),
            _ => None,
        }
    }
}

fn default_type_id() -> String {
    "default".into()
}

/// Durable support-ticket row (dashboard inbox + Discord channel link).
///
/// Live channel maps remain in the host store; this record survives close for
/// history and workflow (status / assignee / notes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupportTicket {
    pub id: u64,
    pub guild_id: String,
    /// Discord channel snowflake as string.
    pub channel_id: String,
    /// Opener Discord user snowflake.
    pub opener_id: String,
    /// Config ticket type id (`default` until multi-type phase).
    #[serde(default = "default_type_id")]
    pub type_id: String,
    #[serde(default)]
    pub status: TicketStatus,
    #[serde(default)]
    pub assignee_id: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub label: String,
    pub created_unix: i64,
    #[serde(default)]
    pub updated_unix: i64,
    /// Set when status becomes closed (Discord `!close` or dashboard).
    #[serde(default)]
    pub closed_unix: i64,
    /// Optional linked moderation case id (e.g. appeals).
    #[serde(default)]
    pub case_id: Option<u64>,
}

/// One line of a ticket transcript (host fills from Discord messages).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptLine {
    /// ISO-ish or unix display timestamp from the host.
    pub timestamp: String,
    /// Display name (or username) of the author.
    pub author: String,
    /// Discord snowflake as string (empty if unknown).
    pub author_id: String,
    /// Message body text.
    pub content: String,
    /// Attachment filenames or URLs (host-chosen display).
    pub attachments: Vec<String>,
}

/// Build a plain-text transcript. Pure — no I/O.
///
/// `header` is free-form (channel id, opener, closer, …). Lines are written in
/// the order given (host should pass chronological order).
pub fn format_transcript(header: &str, lines: &[TranscriptLine]) -> String {
    let mut out = String::with_capacity(header.len() + lines.len() * 64 + 64);
    out.push_str(header.trim());
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("Messages: {}\n", lines.len()));
    out.push_str(&"─".repeat(48));
    out.push('\n');
    for line in lines {
        let who = if line.author_id.is_empty() {
            line.author.clone()
        } else {
            format!("{} ({})", line.author, line.author_id)
        };
        out.push_str(&format!("[{}] {}\n", line.timestamp, who));
        let body = line.content.trim();
        if !body.is_empty() {
            for row in body.lines() {
                out.push_str("  ");
                out.push_str(row);
                out.push('\n');
            }
        }
        for att in &line.attachments {
            out.push_str("  [attachment] ");
            out.push_str(att);
            out.push('\n');
        }
        if body.is_empty() && line.attachments.is_empty() {
            out.push_str("  (empty)\n");
        }
        out.push('\n');
    }
    out
}

/// Map a Discord role onto ticket placement / staff visibility.
///
/// When multiple rules match the opener's roles, the **highest** `priority`
/// wins (ties: earlier list entry).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TicketPriorityRule {
    /// Discord role snowflake.
    #[serde(default)]
    pub role_id: String,
    /// Higher = more urgent (e.g. 100 VIP, 10 default).
    #[serde(default)]
    pub priority: i32,
    /// Optional category override (empty = use guild default `category_id`).
    #[serde(default)]
    pub category_id: String,
    /// Prepended to the channel name after sanitize (e.g. `vip`, `p1`).
    #[serde(default)]
    pub name_prefix: String,
    /// Optional support-role override for this tier.
    #[serde(default)]
    pub support_role_id: String,
    /// Short label for open message / logging (e.g. `VIP`, `Partner`).
    #[serde(default)]
    pub label: String,
}

/// Resolved open plan for one opener (pure result of role matching).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketOpenPlan {
    pub priority: i32,
    pub category_id: String,
    pub name_prefix: String,
    pub support_role_id: String,
    pub label: String,
}

/// Per-guild ticket settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TicketsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Category under which ticket channels are created.
    #[serde(default)]
    pub category_id: String,
    /// Role that can see every ticket (support staff). Empty = only the opener + bot.
    #[serde(default)]
    pub support_role_id: String,
    /// Channel where the panel message is posted.
    #[serde(default)]
    pub panel_channel_id: String,
    /// Panel body text.
    #[serde(default = "d_panel")]
    pub panel_message: String,
    /// Set by the host once the panel has been posted.
    #[serde(default)]
    pub panel_message_id: String,
    /// Ticket channel name template. `{user}` = opener display name.
    #[serde(default = "d_name")]
    pub name_template: String,
    /// First message inside a new ticket. `{user}` = opener mention.
    /// Optional `{priority}` / `{label}` when a priority rule matched.
    #[serde(default = "d_open")]
    pub open_message: String,
    /// Optional log channel for close notice (+ transcript file when enabled).
    #[serde(default)]
    pub log_channel_id: String,
    /// When true (default) and `log_channel_id` is set, post a full text
    /// transcript attachment on `!close`.
    #[serde(default = "d_true")]
    pub save_transcript: bool,
    /// If non-empty, opener must hold **at least one** of these Discord roles.
    /// Empty = anyone who can react may open.
    #[serde(default)]
    pub allowed_role_ids: Vec<String>,
    /// Message when open is denied (panel channel mention). `{user}` = mention.
    #[serde(default = "d_deny")]
    pub deny_message: String,
    /// Role → priority / category / prefix / support role. Highest matching wins.
    #[serde(default)]
    pub priority_rules: Vec<TicketPriorityRule>,
    /// Optional queue-status routing (Waiting for Team / User / Owner).
    /// Off by default; absent in older configs.
    #[serde(default)]
    pub queue: crate::ticket_queue::TicketQueueConfig,
}

impl Default for TicketsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            category_id: String::new(),
            support_role_id: String::new(),
            panel_channel_id: String::new(),
            panel_message: d_panel(),
            panel_message_id: String::new(),
            name_template: d_name(),
            open_message: d_open(),
            log_channel_id: String::new(),
            save_transcript: true,
            allowed_role_ids: Vec::new(),
            deny_message: d_deny(),
            priority_rules: Vec::new(),
            queue: Default::default(),
        }
    }
}

impl TicketsConfig {
    pub fn load_for_guild(store: &impl crate::ports::ConfigStore, guild_id: &str) -> Self {
        let mut cfg: Self = store
            .get_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        cfg.guild_id = guild_id.to_string();
        cfg
    }

    pub fn save_for_guild(
        &self,
        store: &impl crate::ports::ConfigStore,
        guild_id: &str,
    ) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        store.set_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY), &json)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.enabled {
            if self.guild_id.trim().is_empty() {
                return Err("guild_id is required when tickets are enabled".into());
            }
            if self.panel_channel_id.trim().is_empty() {
                return Err("panel_channel_id is required when tickets are enabled".into());
            }
            if self.category_id.trim().is_empty() {
                return Err("category_id is required when tickets are enabled".into());
            }
        }
        if self.panel_message.trim().is_empty() {
            return Err("panel_message must not be empty".into());
        }
        if self.panel_message.chars().count() > 2000 {
            return Err("panel_message too long (max 2000 chars)".into());
        }
        if self.name_template.trim().is_empty() {
            return Err("name_template must not be empty".into());
        }
        if self.open_message.chars().count() > 2000 {
            return Err("open_message too long (max 2000 chars)".into());
        }
        if self.deny_message.trim().is_empty() {
            return Err("deny_message must not be empty".into());
        }
        if self.deny_message.chars().count() > 500 {
            return Err("deny_message too long (max 500 chars)".into());
        }
        if self.allowed_role_ids.len() > 50 {
            return Err("allowed_role_ids: max 50 roles".into());
        }
        for (i, id) in self.allowed_role_ids.iter().enumerate() {
            if id.trim().is_empty() {
                return Err(format!("allowed_role_ids[{i}] must not be empty"));
            }
            if id.trim().chars().count() > 32 {
                return Err(format!("allowed_role_ids[{i}] looks invalid"));
            }
        }
        if self.priority_rules.len() > 40 {
            return Err("priority_rules: max 40 rules".into());
        }
        for (i, r) in self.priority_rules.iter().enumerate() {
            if r.role_id.trim().is_empty() {
                return Err(format!("priority_rules[{i}].role_id is required"));
            }
            if r.label.chars().count() > 40 {
                return Err(format!("priority_rules[{i}].label too long (max 40)"));
            }
            if r.name_prefix.chars().count() > 20 {
                return Err(format!("priority_rules[{i}].name_prefix too long (max 20)"));
            }
        }
        self.queue.validate()?;
        Ok(())
    }

    /// Whether the host should (re)post the panel (enabled, no message id yet).
    pub fn needs_panel(&self) -> bool {
        self.enabled
            && self.panel_message_id.trim().is_empty()
            && !self.panel_channel_id.trim().is_empty()
    }

    /// Is this the panel message members react on?
    pub fn is_panel_message(&self, message_id: &str) -> bool {
        self.enabled
            && !self.panel_message_id.trim().is_empty()
            && self.panel_message_id.trim() == message_id.trim()
    }

    /// True when the opener may open a ticket given their Discord role IDs.
    /// Empty `allowed_role_ids` = open to everyone.
    pub fn member_may_open(&self, member_role_ids: &[impl AsRef<str>]) -> bool {
        let allowed: Vec<&str> = self
            .allowed_role_ids
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if allowed.is_empty() {
            return true;
        }
        member_role_ids.iter().any(|r| {
            let id = r.as_ref().trim();
            allowed.contains(&id)
        })
    }

    /// Resolve category / prefix / support role / label from matching priority rules.
    ///
    /// Among rules whose `role_id` the member holds, pick the **highest**
    /// `priority` (stable: first wins ties). Unmatched fields fall back to
    /// guild defaults.
    pub fn plan_for_member(&self, member_role_ids: &[impl AsRef<str>]) -> TicketOpenPlan {
        let best = self.matched_rule(member_role_ids);
        self.plan_from_rule(best)
    }

    /// The priority rule that applies to a member (highest priority, first
    /// wins ties), if any.
    pub fn matched_rule(&self, member_role_ids: &[impl AsRef<str>]) -> Option<&TicketPriorityRule> {
        let member: Vec<&str> = member_role_ids
            .iter()
            .map(|r| r.as_ref().trim())
            .filter(|s| !s.is_empty())
            .collect();

        let mut best: Option<&TicketPriorityRule> = None;
        for rule in &self.priority_rules {
            let rid = rule.role_id.trim();
            if rid.is_empty() {
                continue;
            }
            if !member.contains(&rid) {
                continue;
            }
            match best {
                None => best = Some(rule),
                Some(cur) if rule.priority > cur.priority => best = Some(rule),
                Some(cur) if rule.priority == cur.priority => {
                    // keep earlier (already set)
                    let _ = cur;
                }
                _ => {}
            }
        }
        best
    }

    fn plan_from_rule(&self, best: Option<&TicketPriorityRule>) -> TicketOpenPlan {
        let (priority, name_prefix, label, cat_ov, sup_ov) = match best {
            Some(r) => (
                r.priority,
                r.name_prefix.trim().to_string(),
                r.label.trim().to_string(),
                r.category_id.trim().to_string(),
                r.support_role_id.trim().to_string(),
            ),
            None => (
                0,
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
        };

        let category_id = if cat_ov.is_empty() {
            self.category_id.trim().to_string()
        } else {
            cat_ov
        };
        let support_role_id = if sup_ov.is_empty() {
            self.support_role_id.trim().to_string()
        } else {
            sup_ov
        };

        TicketOpenPlan {
            priority,
            category_id,
            name_prefix,
            support_role_id,
            label,
        }
    }

    /// Channel name for an opener, trimmed to Discord's 100-char limit.
    pub fn channel_name(&self, user: &str) -> String {
        self.channel_name_with_prefix(user, "")
    }

    /// Like [`channel_name`] but prepends a sanitized priority prefix.
    pub fn channel_name_with_prefix(&self, user: &str, prefix: &str) -> String {
        let raw = self.name_template.replace("{user}", user);
        let base = sanitize_channel_fragment(&raw);
        let base = if base.is_empty() {
            "ticket".to_string()
        } else {
            base
        };
        let pref = sanitize_channel_fragment(prefix);
        let combined = if pref.is_empty() {
            base
        } else {
            format!("{pref}-{base}")
        };
        combined.chars().take(100).collect()
    }

    pub fn render_open(&self, user_mention: &str) -> String {
        self.render_open_with_plan(user_mention, None)
    }

    pub fn render_open_with_plan(
        &self,
        user_mention: &str,
        plan: Option<&TicketOpenPlan>,
    ) -> String {
        let mut s = self.open_message.replace("{user}", user_mention);
        let (prio, label) = match plan {
            Some(p) => (p.priority.to_string(), p.label.as_str()),
            None => ("0".into(), ""),
        };
        s = s.replace("{priority}", &prio);
        s = s.replace("{label}", label);
        s
    }

    pub fn render_deny(&self, user_mention: &str) -> String {
        self.deny_message.replace("{user}", user_mention)
    }
}

fn sanitize_channel_fragment(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .trim_matches(|c| c == '-' || c == '_')
        .to_lowercase()
}

/// Is `content` a close command in a ticket channel?
pub fn is_close_command(content: &str) -> bool {
    let t = content.trim().to_ascii_lowercase();
    t == "!close" || t == "/close" || t == "close ticket" || t == "!ticket close"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_name_sanitizes() {
        let c = TicketsConfig {
            name_template: "ticket-{user}".into(),
            ..Default::default()
        };
        assert_eq!(c.channel_name("Bob Smith"), "ticket-bob-smith");
        assert_eq!(c.channel_name("!!!"), "ticket");
        assert_eq!(c.channel_name_with_prefix("Bob", "VIP!!"), "vip-ticket-bob");
    }

    #[test]
    fn needs_panel_and_match() {
        let mut c = TicketsConfig {
            enabled: true,
            panel_channel_id: "1".into(),
            category_id: "2".into(),
            guild_id: "g".into(),
            ..Default::default()
        };
        assert!(c.needs_panel());
        c.panel_message_id = "99".into();
        assert!(!c.needs_panel());
        assert!(c.is_panel_message("99"));
        assert!(!c.is_panel_message("1"));
    }

    #[test]
    fn close_commands() {
        assert!(is_close_command("!close"));
        assert!(is_close_command("  !Close  "));
        assert!(!is_close_command("please close later"));
    }

    #[test]
    fn validate_requires_ids_when_on() {
        assert!(TicketsConfig::default().validate().is_ok());
        let on = TicketsConfig {
            enabled: true,
            guild_id: "g".into(),
            panel_channel_id: "p".into(),
            category_id: "c".into(),
            ..Default::default()
        };
        assert!(on.validate().is_ok());
        let bad = TicketsConfig {
            enabled: true,
            guild_id: "g".into(),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn default_saves_transcript() {
        assert!(TicketsConfig::default().save_transcript);
    }

    #[test]
    fn allowed_roles_empty_means_anyone() {
        let c = TicketsConfig::default();
        assert!(c.member_may_open(&[] as &[&str]));
        assert!(c.member_may_open(&["1"]));
    }

    #[test]
    fn allowed_roles_require_intersection() {
        let c = TicketsConfig {
            allowed_role_ids: vec!["10".into(), "20".into()],
            ..Default::default()
        };
        assert!(!c.member_may_open(&["1", "2"]));
        assert!(c.member_may_open(&["20"]));
        assert!(c.member_may_open(&["99", "10"]));
    }

    #[test]
    fn priority_picks_highest_matching() {
        let c = TicketsConfig {
            category_id: "default-cat".into(),
            support_role_id: "default-staff".into(),
            priority_rules: vec![
                TicketPriorityRule {
                    role_id: "vip".into(),
                    priority: 100,
                    category_id: "vip-cat".into(),
                    name_prefix: "vip".into(),
                    support_role_id: "vip-staff".into(),
                    label: "VIP".into(),
                },
                TicketPriorityRule {
                    role_id: "partner".into(),
                    priority: 50,
                    category_id: String::new(),
                    name_prefix: "p".into(),
                    support_role_id: String::new(),
                    label: "Partner".into(),
                },
            ],
            ..Default::default()
        };
        // VIP wins over Partner
        let plan = c.plan_for_member(&["partner", "vip"]);
        assert_eq!(plan.priority, 100);
        assert_eq!(plan.category_id, "vip-cat");
        assert_eq!(plan.name_prefix, "vip");
        assert_eq!(plan.support_role_id, "vip-staff");
        assert_eq!(plan.label, "VIP");

        // Partner only — keeps default support, uses prefix
        let plan = c.plan_for_member(&["partner"]);
        assert_eq!(plan.priority, 50);
        assert_eq!(plan.category_id, "default-cat");
        assert_eq!(plan.support_role_id, "default-staff");
        assert_eq!(plan.name_prefix, "p");

        // No match
        let plan = c.plan_for_member(&["nobody"]);
        assert_eq!(plan.priority, 0);
        assert_eq!(plan.category_id, "default-cat");
        assert!(plan.label.is_empty());
    }

    #[test]
    fn render_open_placeholders() {
        let c = TicketsConfig {
            open_message: "{user} p={priority} [{label}]".into(),
            ..Default::default()
        };
        let plan = TicketOpenPlan {
            priority: 80,
            category_id: "c".into(),
            name_prefix: String::new(),
            support_role_id: String::new(),
            label: "VIP".into(),
        };
        assert_eq!(
            c.render_open_with_plan("<@1>", Some(&plan)),
            "<@1> p=80 [VIP]"
        );
    }

    #[test]
    fn ticket_status_parse() {
        assert_eq!(TicketStatus::parse("claimed"), Some(TicketStatus::Claimed));
        assert_eq!(TicketStatus::parse("WAIT"), Some(TicketStatus::Waiting));
        assert!(TicketStatus::parse("nope").is_none());
    }

    #[test]
    fn format_transcript_includes_header_and_lines() {
        let text = format_transcript(
            "Ticket #1\nChannel: 99",
            &[
                TranscriptLine {
                    timestamp: "2026-07-11T12:00:00Z".into(),
                    author: "Alice".into(),
                    author_id: "1".into(),
                    content: "hello\nworld".into(),
                    attachments: vec![],
                },
                TranscriptLine {
                    timestamp: "2026-07-11T12:01:00Z".into(),
                    author: "Bob".into(),
                    author_id: "2".into(),
                    content: String::new(),
                    attachments: vec!["shot.png".into()],
                },
            ],
        );
        assert!(text.contains("Ticket #1"));
        assert!(text.contains("Messages: 2"));
        assert!(text.contains("Alice (1)"));
        assert!(text.contains("  hello"));
        assert!(text.contains("  world"));
        assert!(text.contains("[attachment] shot.png"));
    }
}
