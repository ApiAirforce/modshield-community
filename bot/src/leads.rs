//! Enterprise / business contact leads — types + validation (Plan 22).
//!
//! Storage lives on [`crate::store::RedbStore`]; this module owns the pure
//! shapes and submit/patch validation (mirrors api.airforce enterprise_leads).

use serde::{Deserialize, Serialize};

/// Lead lifecycle status (admin triage).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadStatus {
    New,
    Contacted,
    Qualified,
    Closed,
    Spam,
    /// Soft-deleted / hidden from default list.
    Archived,
}

impl LeadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Contacted => "contacted",
            Self::Qualified => "qualified",
            Self::Closed => "closed",
            Self::Spam => "spam",
            Self::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "new" => Some(Self::New),
            "contacted" => Some(Self::Contacted),
            "qualified" => Some(Self::Qualified),
            "closed" => Some(Self::Closed),
            "spam" => Some(Self::Spam),
            "archived" => Some(Self::Archived),
            _ => None,
        }
    }

    /// Statuses eligible for automatic retention cleanup.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Closed | Self::Spam | Self::Archived)
    }
}

impl Default for LeadStatus {
    fn default() -> Self {
        Self::New
    }
}

/// Message direction in a lead thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadMsgDirection {
    Inbound,
    Outbound,
    System,
}

/// Channel a thread message used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadMsgChannel {
    Form,
    Email,
    Sms,
    Note,
}

/// One business inquiry (Enterprise Lead).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Lead {
    pub id: String,
    pub created_unix: i64,
    pub updated_unix: i64,
    pub company: String,
    pub contact_name: String,
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub website: String,
    pub use_case: String,
    #[serde(default)]
    pub expected_volume: String,
    /// Original form body (also stored as first inbound form message).
    pub message: String,
    pub status: LeadStatus,
    #[serde(default)]
    pub admin_notes: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub ip_hash: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub last_outbound_unix: i64,
    #[serde(default)]
    pub unread_inbound: bool,
}

fn default_source() -> String {
    "site".into()
}

/// One thread entry on a lead.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LeadMessage {
    pub id: String,
    pub lead_id: String,
    pub created_unix: i64,
    pub direction: LeadMsgDirection,
    pub channel: LeadMsgChannel,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub actor_account_id: String,
}

/// Public form submit body.
#[derive(Debug, Clone, Deserialize)]
pub struct LeadSubmit {
    pub company: String,
    #[serde(default)]
    pub contact_name: String,
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub website: String,
    pub use_case: String,
    #[serde(default)]
    pub expected_volume: String,
    pub message: String,
    /// Honeypot — must be empty.
    #[serde(default)]
    pub website_url: String,
    #[serde(default)]
    pub account_id: String,
}

/// Operator PATCH body.
#[derive(Debug, Clone, Deserialize)]
pub struct LeadPatch {
    pub status: Option<String>,
    pub admin_notes: Option<String>,
}

/// Operator reply / note body.
#[derive(Debug, Clone, Deserialize)]
pub struct LeadReplyBody {
    /// `email` | `note` | `sms`.
    pub channel: String,
    pub body: String,
    #[serde(default)]
    pub subject: String,
}

/// Saved reply snippet for the operator inbox.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LeadTemplate {
    pub id: String,
    pub title: String,
    /// Plain-text body; placeholders: `{company}`, `{name}`, `{email}`, `{use_case}`.
    pub body: String,
    #[serde(default)]
    pub channel: String, // "" | email | sms | note
}

/// Apply simple lead placeholders in a template body.
///
/// Not called from a send path yet — `LeadTemplate.body` documents the
/// placeholder contract and the unit test pins this behaviour, so the helper
/// stays until the outreach path is wired to it.
#[allow(dead_code)]
pub fn render_template(body: &str, lead: &Lead) -> String {
    body.replace("{company}", &lead.company)
        .replace("{name}", &lead.contact_name)
        .replace("{email}", &lead.email)
        .replace("{use_case}", &lead.use_case)
        .replace("{phone}", &lead.phone)
        .replace("{id}", &lead.id)
}

/// Built-in templates when none are saved yet.
pub fn default_templates() -> Vec<LeadTemplate> {
    vec![
        LeadTemplate {
            id: "thanks".into(),
            title: "Thanks — we'll follow up".into(),
            body: "Hi {name},\n\nThanks for reaching out about {company}. We've received your inquiry and will get back to you within two business days.\n\nBest regards,\nModShield".into(),
            channel: "email".into(),
        },
        LeadTemplate {
            id: "need_info".into(),
            title: "Need a bit more detail".into(),
            body: "Hi {name},\n\nThanks for your note re: {use_case}. Could you share a bit more about expected server count / platforms (Discord, Telegram, Slack) and timeline?\n\nBest regards,\nModShield".into(),
            channel: "email".into(),
        },
        LeadTemplate {
            id: "sms_ack".into(),
            title: "SMS ack".into(),
            body: "Hi {name}, ModShield here — we got your business inquiry and will email {email} shortly.".into(),
            channel: "sms".into(),
        },
    ]
}

/// Allowed use-case values (public meta + validation).
pub const USE_CASES: &[&str] = &[
    "reselling",
    "community_platform",
    "white_label",
    "volume",
    "agency",
    "other",
];

pub fn validate_submit(s: &LeadSubmit) -> Result<(), String> {
    if !s.website_url.trim().is_empty() {
        return Err("rejected".into()); // honeypot
    }
    let company = s.company.trim();
    if company.len() < 2 || company.chars().count() > 200 {
        return Err("company must be 2–200 characters".into());
    }
    let email = s.email.trim();
    if !email_ok(email) {
        return Err("valid work email required".into());
    }
    if email.chars().count() > 320 {
        return Err("email too long".into());
    }
    let name = s.contact_name.trim();
    if name.chars().count() > 120 {
        return Err("contact_name too long".into());
    }
    let use_case = s.use_case.trim().to_ascii_lowercase();
    if !USE_CASES.iter().any(|u| *u == use_case) {
        return Err(format!("use_case must be one of: {}", USE_CASES.join(", ")));
    }
    let msg = s.message.trim();
    if msg.chars().count() < 40 {
        return Err("message must be at least 40 characters".into());
    }
    if msg.chars().count() > 5000 {
        return Err("message max 5000 characters".into());
    }
    // Low-entropy junk (same idea as airforce enterprise form).
    let unique: std::collections::HashSet<char> = msg
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if unique.len() < 6 {
        return Err("message looks like spam (too uniform)".into());
    }
    if s.website.trim().chars().count() > 500 {
        return Err("website too long".into());
    }
    if s.phone.trim().chars().count() > 40 {
        return Err("phone too long".into());
    }
    if s.expected_volume.trim().chars().count() > 120 {
        return Err("expected_volume too long".into());
    }
    Ok(())
}

fn email_ok(s: &str) -> bool {
    let s = s.trim();
    if s.len() < 5 || !s.contains('@') {
        return false;
    }
    let mut parts = s.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return false;
    }
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

pub fn normalize_submit(s: &LeadSubmit) -> LeadSubmit {
    LeadSubmit {
        company: s.company.trim().to_string(),
        contact_name: {
            let n = s.contact_name.trim();
            if n.is_empty() {
                s.email.split('@').next().unwrap_or("contact").to_string()
            } else {
                n.to_string()
            }
        },
        email: s.email.trim().to_lowercase(),
        phone: s.phone.trim().to_string(),
        website: s.website.trim().to_string(),
        use_case: s.use_case.trim().to_ascii_lowercase(),
        expected_volume: s.expected_volume.trim().to_string(),
        message: s.message.trim().to_string(),
        website_url: String::new(),
        account_id: s.account_id.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_submit() -> LeadSubmit {
        LeadSubmit {
            company: "Example Studio".into(),
            contact_name: "CEO".into(),
            email: "ceo@example.com".into(),
            phone: "".into(),
            website: "https://example.com".into(),
            use_case: "reselling".into(),
            expected_volume: "1000".into(),
            message: "Can I configure separate moderation rules for two community servers on one account?".into(),
            website_url: "".into(),
            account_id: "".into(),
        }
    }

    #[test]
    fn submit_accepts_valid() {
        assert!(validate_submit(&ok_submit()).is_ok());
    }

    #[test]
    fn submit_rejects_honeypot() {
        let mut s = ok_submit();
        s.website_url = "http://spam".into();
        assert!(validate_submit(&s).is_err());
    }

    #[test]
    fn submit_rejects_short_message() {
        let mut s = ok_submit();
        s.message = "too short".into();
        assert!(validate_submit(&s).is_err());
    }

    #[test]
    fn status_roundtrip() {
        assert_eq!(LeadStatus::parse("qualified"), Some(LeadStatus::Qualified));
        assert_eq!(LeadStatus::parse("archived"), Some(LeadStatus::Archived));
        assert_eq!(LeadStatus::Contacted.as_str(), "contacted");
        assert!(LeadStatus::Closed.is_terminal());
        assert!(!LeadStatus::New.is_terminal());
    }

    #[test]
    fn template_placeholders() {
        let lead = Lead {
            id: "abc".into(),
            created_unix: 0,
            updated_unix: 0,
            company: "Acme".into(),
            contact_name: "Ada".into(),
            email: "a@b.c".into(),
            phone: "+1".into(),
            website: String::new(),
            use_case: "reselling".into(),
            expected_volume: String::new(),
            message: "x".into(),
            status: LeadStatus::New,
            admin_notes: String::new(),
            account_id: String::new(),
            source: "site".into(),
            ip_hash: String::new(),
            user_agent: String::new(),
            last_outbound_unix: 0,
            unread_inbound: false,
        };
        assert_eq!(
            render_template("Hi {name} @ {company}", &lead),
            "Hi Ada @ Acme"
        );
    }
}
