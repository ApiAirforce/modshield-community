//! Member verification (button/reaction gate) — pure config core.
//!
//! New members react on a panel message to receive a "verified" role. Optional
//! unverified role is stripped on verify. Off by default. Discord-oriented.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "verification_config";

fn d_emoji() -> String {
    "✅".to_string()
}

fn d_panel() -> String {
    "React with ✅ to verify and unlock the server.".to_string()
}

/// Per-guild verification settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerificationConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Channel for the panel (informational; host may post the panel).
    #[serde(default)]
    pub channel_id: String,
    /// Message members must react on.
    #[serde(default)]
    pub message_id: String,
    #[serde(default = "d_emoji")]
    pub emoji: String,
    /// Role granted on successful verify.
    #[serde(default)]
    pub verified_role_id: String,
    /// Optional role held until verified (stripped on verify).
    #[serde(default)]
    pub unverified_role_id: String,
    /// When true, removing the reaction removes the verified role.
    #[serde(default)]
    pub strip_on_unreact: bool,
    #[serde(default = "d_panel")]
    pub panel_text: String,
}

impl Default for VerificationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            channel_id: String::new(),
            message_id: String::new(),
            emoji: d_emoji(),
            verified_role_id: String::new(),
            unverified_role_id: String::new(),
            strip_on_unreact: false,
            panel_text: d_panel(),
        }
    }
}

impl VerificationConfig {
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
        if !self.enabled {
            return Ok(());
        }
        if self.verified_role_id.trim().is_empty() {
            return Err("verified_role_id is required when verification is enabled".into());
        }
        if self.emoji.trim().is_empty() {
            return Err("emoji is required when verification is enabled".into());
        }
        // Panel can be auto-posted: need message_id, or channel_id for the poller.
        if self.message_id.trim().is_empty() && self.channel_id.trim().is_empty() {
            return Err("set channel_id (auto panel) or message_id (existing panel)".into());
        }
        Ok(())
    }

    /// Host poller: enabled, has channel, no message yet.
    pub fn needs_panel(&self) -> bool {
        self.enabled
            && !self.channel_id.trim().is_empty()
            && self.message_id.trim().is_empty()
            && !self.verified_role_id.trim().is_empty()
    }

    /// Whether this reaction is the verify action for the panel message.
    pub fn matches_reaction(&self, message_id: &str, emoji_key: &str) -> bool {
        self.enabled
            && !self.message_id.is_empty()
            && self.message_id.trim() == message_id.trim()
            && emoji_keys_equal(&self.emoji, emoji_key)
    }
}

fn emoji_keys_equal(a: &str, b: &str) -> bool {
    a.trim() == b.trim() || a.trim().eq_ignore_ascii_case(b.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_requires_enabled_and_ids() {
        let mut c = VerificationConfig {
            enabled: true,
            message_id: "111".into(),
            emoji: "✅".into(),
            verified_role_id: "9".into(),
            ..Default::default()
        };
        assert!(c.matches_reaction("111", "✅"));
        assert!(!c.matches_reaction("222", "✅"));
        c.enabled = false;
        assert!(!c.matches_reaction("111", "✅"));
    }

    #[test]
    fn validate_needs_role_and_panel_source() {
        let c = VerificationConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(c.validate().is_err());
        let c = VerificationConfig {
            enabled: true,
            channel_id: "1".into(),
            verified_role_id: "2".into(),
            ..Default::default()
        };
        assert!(c.validate().is_ok());
        assert!(c.needs_panel());
        let c = VerificationConfig {
            enabled: true,
            message_id: "1".into(),
            verified_role_id: "2".into(),
            ..Default::default()
        };
        assert!(c.validate().is_ok());
        assert!(!c.needs_panel());
    }
}
