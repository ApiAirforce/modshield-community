//! Member report flow — pure config.
//!
//! Members report another user to staff via slash `/report` (host). Config is
//! off by default; when on, the host posts to `staff_channel_id` and may open a
//! Case note on the reported user.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "reports_config";

/// Per-guild report settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReportsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Channel where staff receive report embeds.
    #[serde(default)]
    pub staff_channel_id: String,
    /// Optional: also write a Case note on the reported user.
    #[serde(default = "d_true")]
    pub log_case: bool,
    /// Minimum reason length (chars).
    #[serde(default = "d_min_reason")]
    pub min_reason_chars: u32,
    /// Cooldown seconds per reporter (host-enforced). 0 = off.
    #[serde(default = "d_cooldown")]
    pub cooldown_secs: u32,
    /// If true, acknowledge the reporter with an ephemeral message only.
    #[serde(default = "d_true")]
    pub ephemeral_ack: bool,
}

fn d_true() -> bool {
    true
}
fn d_min_reason() -> u32 {
    8
}
fn d_cooldown() -> u32 {
    60
}

impl Default for ReportsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            staff_channel_id: String::new(),
            log_case: true,
            min_reason_chars: d_min_reason(),
            cooldown_secs: d_cooldown(),
            ephemeral_ack: true,
        }
    }
}

impl ReportsConfig {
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
        if self.enabled {
            if self.guild_id.trim().is_empty() {
                return Err("guild_id is required when reports are enabled".into());
            }
            if self.staff_channel_id.trim().is_empty() {
                return Err("staff_channel_id is required when reports are enabled".into());
            }
        }
        if !(3..=500).contains(&self.min_reason_chars) {
            return Err("min_reason_chars must be between 3 and 500".into());
        }
        if self.cooldown_secs > 86400 {
            return Err("cooldown_secs must be 0 .. 86400".into());
        }
        Ok(())
    }

    /// Validate a free-text reason against config.
    pub fn reason_ok(&self, reason: &str) -> Result<(), String> {
        let t = reason.trim();
        if t.chars().count() < self.min_reason_chars as usize {
            return Err(format!(
                "reason must be at least {} characters",
                self.min_reason_chars
            ));
        }
        if t.chars().count() > 1000 {
            return Err("reason max 1000 characters".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_requires_channel_when_on() {
        let mut c = ReportsConfig {
            enabled: true,
            guild_id: "1".into(),
            ..Default::default()
        };
        assert!(c.validate().is_err());
        c.staff_channel_id = "99".into();
        assert!(c.validate().is_ok());
    }

    #[test]
    fn reason_length() {
        let c = ReportsConfig::default();
        assert!(c.reason_ok("short").is_err());
        assert!(c.reason_ok("long enough reason text").is_ok());
    }
}
