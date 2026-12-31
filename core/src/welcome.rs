//! Welcome / goodbye messages + auto-roles — the pure, platform-agnostic core.
//!
//! Greet members when they join and (optionally) note when they leave, plus grant
//! roles automatically on join. Same per-guild config-blob shape as every plugin,
//! **off by default**. Works on Discord and Telegram; auto-roles and the join DM
//! are Discord-only (Telegram has no roles and the bot can't DM group members),
//! which the host handles — this module owns the config + the template rendering.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

/// Config-blob key for welcome/goodbye.
pub const CONFIG_BLOB_KEY: &str = "welcome_config";

/// Per-guild welcome/goodbye settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WelcomeConfig {
    /// Master switch for the whole plugin.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,

    /// Post a welcome message when a member joins.
    #[serde(default)]
    pub welcome_enabled: bool,
    /// Channel for the welcome. Empty on Discord = off; on Telegram it's always
    /// the group the member joined.
    #[serde(default)]
    pub welcome_channel_id: String,
    #[serde(default = "d_welcome")]
    pub welcome_message: String,

    /// Post a goodbye message when a member leaves.
    #[serde(default)]
    pub goodbye_enabled: bool,
    #[serde(default)]
    pub goodbye_channel_id: String,
    #[serde(default = "d_goodbye")]
    pub goodbye_message: String,

    /// DM the joining member (Discord only).
    #[serde(default)]
    pub dm_enabled: bool,
    #[serde(default = "d_dm")]
    pub dm_message: String,

    /// Roles granted automatically on join (Discord only).
    #[serde(default)]
    pub autorole_ids: Vec<String>,
}

fn d_welcome() -> String {
    "👋 Welcome to {server}, {user}!".to_string()
}
fn d_goodbye() -> String {
    "{user} has left {server}.".to_string()
}
fn d_dm() -> String {
    "👋 Welcome to {server}! Glad to have you.".to_string()
}

impl Default for WelcomeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            welcome_enabled: false,
            welcome_channel_id: String::new(),
            welcome_message: d_welcome(),
            goodbye_enabled: false,
            goodbye_channel_id: String::new(),
            goodbye_message: d_goodbye(),
            dm_enabled: false,
            dm_message: d_dm(),
            autorole_ids: Vec::new(),
        }
    }
}

impl WelcomeConfig {
    pub fn load_for_guild(store: &impl ConfigStore, guild_id: &str) -> Self {
        let mut cfg: Self = store
            .get_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        cfg.guild_id = guild_id.to_string();
        cfg
    }

    pub fn save_for_guild(&self, store: &impl ConfigStore, guild_id: &str) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        store.set_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY), &json)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.enabled && self.guild_id.trim().is_empty() {
            return Err("guild_id is required when the welcome plugin is enabled".into());
        }
        for (name, msg) in [
            ("welcome_message", &self.welcome_message),
            ("goodbye_message", &self.goodbye_message),
            ("dm_message", &self.dm_message),
        ] {
            if msg.chars().count() > 1000 {
                return Err(format!("{name} too long (max 1000 chars)"));
            }
        }
        if self.autorole_ids.len() > 50 {
            return Err("autorole_ids capped at 50 entries".into());
        }
        Ok(())
    }

    /// Fill a template: `{user}` → the member reference (mention or name),
    /// `{server}` → the guild/chat name.
    pub fn render(template: &str, user_ref: &str, server: &str) -> String {
        template
            .replace("{user}", user_ref)
            .replace("{server}", server)
    }

    /// The welcome text for a joining member, or `None` when welcomes are off.
    pub fn welcome_text(&self, user_ref: &str, server: &str) -> Option<String> {
        (self.enabled && self.welcome_enabled)
            .then(|| Self::render(&self.welcome_message, user_ref, server))
    }

    /// The goodbye text for a leaving member, or `None` when goodbyes are off.
    pub fn goodbye_text(&self, user_ref: &str, server: &str) -> Option<String> {
        (self.enabled && self.goodbye_enabled)
            .then(|| Self::render(&self.goodbye_message, user_ref, server))
    }

    /// The DM text for a joining member (Discord), or `None` when DMs are off.
    pub fn dm_text(&self, server: &str) -> Option<String> {
        (self.enabled && self.dm_enabled).then(|| Self::render(&self.dm_message, "", server))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WelcomeConfig {
        WelcomeConfig {
            enabled: true,
            guild_id: "g".into(),
            welcome_enabled: true,
            goodbye_enabled: true,
            dm_enabled: true,
            autorole_ids: vec!["r1".into()],
            ..Default::default()
        }
    }

    #[test]
    fn renders_placeholders() {
        assert_eq!(
            WelcomeConfig::render("hi {user} in {server}", "@a", "S"),
            "hi @a in S"
        );
    }

    #[test]
    fn text_helpers_gate_on_enabled() {
        let c = cfg();
        assert!(c.welcome_text("@a", "S").unwrap().contains("@a"));
        assert!(c.goodbye_text("@a", "S").is_some());
        assert!(c.dm_text("S").is_some());
        // master switch off => nothing
        let mut off = c.clone();
        off.enabled = false;
        assert!(off.welcome_text("@a", "S").is_none());
        assert!(off.goodbye_text("@a", "S").is_none());
        // sub-toggle off => that one is none, others unaffected
        let mut no_bye = cfg();
        no_bye.goodbye_enabled = false;
        assert!(no_bye.welcome_text("@a", "S").is_some());
        assert!(no_bye.goodbye_text("@a", "S").is_none());
    }

    #[test]
    fn validate_bounds() {
        assert!(cfg().validate().is_ok());
        let long = WelcomeConfig {
            welcome_message: "x".repeat(1001),
            ..Default::default()
        };
        assert!(long.validate().is_err());
        let enabled_no_guild = WelcomeConfig {
            enabled: true,
            guild_id: String::new(),
            ..Default::default()
        };
        assert!(enabled_no_guild.validate().is_err());
    }
}
