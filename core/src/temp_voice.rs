//! Temporary voice channels ("join-to-create") — the pure config core.
//!
//! A member joins a designated **hub** voice channel; the bot spins up a fresh
//! voice channel for them and moves them in. When the temp channel empties, the
//! bot deletes it. Same per-guild config-blob shape as every plugin, **off by
//! default**. This is a Discord-only feature (Telegram has no voice channels),
//! so only the Discord adapter wires it. The core owns the config + the channel
//! naming; creating/moving/deleting channels is the host's Discord concern.

use serde::{Deserialize, Serialize};

/// Config-blob key for temporary voice channels.
pub const CONFIG_BLOB_KEY: &str = "temp_voice_config";

fn d_name() -> String {
    "{user}'s channel".to_string()
}

/// Per-guild temp-voice settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TempVoiceConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// The "join to create" hub voice channel. Joining it triggers a new temp
    /// channel; the hub itself is never deleted.
    #[serde(default)]
    pub hub_channel_id: String,
    /// Category to create temp channels under. Empty = same category as the hub
    /// (host decides — the config just carries the id).
    #[serde(default)]
    pub category_id: String,
    /// Name template for the created channel. `{user}` = the creator's display
    /// name.
    #[serde(default = "d_name")]
    pub name_template: String,
    /// Per-channel user cap (Discord: 0 = unlimited, max 99).
    #[serde(default)]
    pub user_limit: u32,
}

impl Default for TempVoiceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            hub_channel_id: String::new(),
            category_id: String::new(),
            name_template: d_name(),
            user_limit: 0,
        }
    }
}

impl TempVoiceConfig {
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
                return Err("guild_id is required when temp voice is enabled".into());
            }
            if self.hub_channel_id.trim().is_empty() {
                return Err("hub_channel_id is required when temp voice is enabled".into());
            }
        }
        if self.name_template.trim().is_empty() {
            return Err("name_template must not be empty".into());
        }
        if self.name_template.chars().count() > 90 {
            return Err("name_template too long (Discord channel names max 100 chars)".into());
        }
        if self.user_limit > 99 {
            return Err("user_limit must be between 0 (unlimited) and 99".into());
        }
        Ok(())
    }

    /// The channel name for a creator, from the template. Trimmed to Discord's
    /// 100-char channel-name limit.
    pub fn channel_name(&self, user: &str) -> String {
        let name = self.name_template.replace("{user}", user);
        name.chars().take(100).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_name_fills_and_truncates() {
        let mut c = TempVoiceConfig {
            enabled: true,
            name_template: "{user}'s room".into(),
            ..Default::default()
        };
        assert_eq!(c.channel_name("Bob"), "Bob's room");
        c.name_template = "x".repeat(150);
        assert_eq!(c.channel_name("Bob").chars().count(), 100);
    }

    #[test]
    fn validate_requires_hub_when_enabled() {
        let on_no_hub = TempVoiceConfig {
            enabled: true,
            guild_id: "g".into(),
            ..Default::default()
        };
        assert!(on_no_hub.validate().is_err());
        let ok = TempVoiceConfig {
            enabled: true,
            guild_id: "g".into(),
            hub_channel_id: "1".into(),
            ..Default::default()
        };
        assert!(ok.validate().is_ok());
        // Off with nothing set is fine (default).
        assert!(TempVoiceConfig::default().validate().is_ok());
    }

    #[test]
    fn validate_user_limit_and_name() {
        let bad_limit = TempVoiceConfig {
            user_limit: 200,
            name_template: "n".into(),
            ..Default::default()
        };
        assert!(bad_limit.validate().is_err());
        let empty_name = TempVoiceConfig {
            name_template: "   ".into(),
            ..Default::default()
        };
        assert!(empty_name.validate().is_err());
    }
}
