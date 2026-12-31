//! Staff watchlist — flag users for join/message alerts.
//!
//! Off by default. Host checks membership on join / message and pings
//! `alert_channel_id` (and optional outbound webhook event `watch`).

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "watchlist_config";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchEntry {
    pub user_id: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub added_by: String,
    #[serde(default)]
    pub added_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WatchlistConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Where to post alerts (Discord/Slack channel id or Telegram chat id).
    #[serde(default)]
    pub alert_channel_id: String,
    #[serde(default)]
    pub entries: Vec<WatchEntry>,
    #[serde(default = "d_true")]
    pub alert_on_message: bool,
    #[serde(default = "d_true")]
    pub alert_on_join: bool,
}

fn d_true() -> bool {
    true
}

impl Default for WatchlistConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            alert_channel_id: String::new(),
            entries: Vec::new(),
            alert_on_message: true,
            alert_on_join: true,
        }
    }
}

impl WatchlistConfig {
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
                return Err("guild_id is required when watchlist is enabled".into());
            }
            if self.alert_channel_id.trim().is_empty() {
                return Err("alert_channel_id is required when watchlist is enabled".into());
            }
        }
        if self.entries.len() > 500 {
            return Err("watchlist capped at 500 entries".into());
        }
        for e in &self.entries {
            if e.user_id.trim().is_empty() {
                return Err("each watch entry needs a user_id".into());
            }
            if e.reason.len() > 500 {
                return Err("watch reason max 500 characters".into());
            }
        }
        Ok(())
    }

    pub fn entry(&self, user_id: &str) -> Option<&WatchEntry> {
        if !self.enabled {
            return None;
        }
        self.entries
            .iter()
            .find(|e| e.user_id.trim() == user_id.trim())
    }

    pub fn is_watched(&self, user_id: &str) -> bool {
        self.entry(user_id).is_some()
    }

    /// Add or update a watch. Returns true if newly added.
    pub fn upsert(&mut self, user_id: &str, reason: &str, added_by: &str, now: i64) -> bool {
        let uid = user_id.trim().to_string();
        if let Some(e) = self.entries.iter_mut().find(|e| e.user_id == uid) {
            e.reason = reason.trim().to_string();
            e.added_by = added_by.to_string();
            e.added_unix = now;
            return false;
        }
        self.entries.push(WatchEntry {
            user_id: uid,
            reason: reason.trim().to_string(),
            added_by: added_by.to_string(),
            added_unix: now,
        });
        true
    }

    pub fn remove(&mut self, user_id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.user_id.trim() != user_id.trim());
        self.entries.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_and_lookup() {
        let mut c = WatchlistConfig {
            enabled: true,
            alert_channel_id: "1".into(),
            ..Default::default()
        };
        assert!(c.upsert("u1", "suspicious", "mod", 10));
        assert!(!c.upsert("u1", "updated", "mod", 11));
        assert_eq!(c.entry("u1").unwrap().reason, "updated");
        assert!(c.remove("u1"));
        assert!(!c.is_watched("u1"));
    }
}
