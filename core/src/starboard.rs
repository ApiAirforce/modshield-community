//! Starboard — the pure, platform-agnostic config core.
//!
//! When a message gathers enough of a configured emoji (default ⭐), the host
//! reposts it to a starboard channel. Same per-guild config-blob shape as every
//! plugin, **off by default**. The core owns config + the "is this enough stars?"
//! / emoji-match helpers; counting reactions and posting embeds is the host's job.
//! Discord only (Telegram has no reaction-star UX like this).

use serde::{Deserialize, Serialize};

/// Config-blob key for starboard.
pub const CONFIG_BLOB_KEY: &str = "starboard_config";

fn d_emoji() -> String {
    "⭐".to_string()
}

fn d_threshold() -> u32 {
    3
}

/// Per-guild starboard settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StarboardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Channel that receives starboard posts.
    #[serde(default)]
    pub channel_id: String,
    /// Unicode emoji or custom emoji id that counts as a "star".
    #[serde(default = "d_emoji")]
    pub emoji: String,
    /// How many reactions are required before a post is made. Default 3.
    #[serde(default = "d_threshold")]
    pub threshold: u32,
    /// When false, the message author starring their own message does not count
    /// toward the threshold (host still has to enforce). Default true = allow.
    #[serde(default = "d_true")]
    pub allow_self_star: bool,
}

fn d_true() -> bool {
    true
}

impl Default for StarboardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            channel_id: String::new(),
            emoji: d_emoji(),
            threshold: d_threshold(),
            allow_self_star: true,
        }
    }
}

impl StarboardConfig {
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
                return Err("guild_id is required when starboard is enabled".into());
            }
            if self.channel_id.trim().is_empty() {
                return Err("channel_id is required when starboard is enabled".into());
            }
        }
        if self.emoji.trim().is_empty() {
            return Err("emoji must not be empty".into());
        }
        if self.threshold < 1 || self.threshold > 100 {
            return Err("threshold must be between 1 and 100".into());
        }
        Ok(())
    }

    /// Does `reaction_key` match the configured star emoji?
    pub fn matches_emoji(&self, reaction_key: &str) -> bool {
        self.enabled && !reaction_key.is_empty() && reaction_key == self.emoji.trim()
    }

    /// Should a message with `count` stars be posted/kept on the board?
    pub fn qualifies(&self, count: u32) -> bool {
        self.enabled && count >= self.threshold
    }
}

/// Effective star count after optional self-star exclusion.
pub fn effective_count(raw: u32, author_starred: bool, allow_self_star: bool) -> u32 {
    if !allow_self_star && author_starred {
        raw.saturating_sub(1)
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualifies_and_matches() {
        let c = StarboardConfig {
            enabled: true,
            channel_id: "1".into(),
            guild_id: "g".into(),
            emoji: "⭐".into(),
            threshold: 3,
            allow_self_star: true,
        };
        assert!(c.matches_emoji("⭐"));
        assert!(!c.matches_emoji("🔥"));
        assert!(!c.qualifies(2));
        assert!(c.qualifies(3));
    }

    #[test]
    fn self_star_subtracts_when_disallowed() {
        assert_eq!(effective_count(3, true, false), 2);
        assert_eq!(effective_count(3, true, true), 3);
        assert_eq!(effective_count(3, false, false), 3);
    }

    #[test]
    fn validate_bounds() {
        assert!(StarboardConfig::default().validate().is_ok());
        let on = StarboardConfig {
            enabled: true,
            guild_id: "g".into(),
            channel_id: "c".into(),
            ..Default::default()
        };
        assert!(on.validate().is_ok());
        let no_chan = StarboardConfig {
            enabled: true,
            guild_id: "g".into(),
            ..Default::default()
        };
        assert!(no_chan.validate().is_err());
        let bad_t = StarboardConfig {
            threshold: 0,
            ..Default::default()
        };
        assert!(bad_t.validate().is_err());
    }
}
