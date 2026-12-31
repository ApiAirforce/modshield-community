//! Sticky channel messages — pure config core.
//!
//! When someone posts in a sticky channel, the host deletes the previous sticky
//! bot message and re-posts `content`. Off by default. Discord-oriented.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "sticky_config";

/// One sticky binding for a channel.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StickyEntry {
    pub channel_id: String,
    pub content: String,
    /// Last sticky message posted by the bot (host updates after post).
    #[serde(default)]
    pub last_message_id: String,
}

/// Per-guild sticky settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StickyConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    #[serde(default)]
    pub entries: Vec<StickyEntry>,
}

impl Default for StickyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            entries: Vec::new(),
        }
    }
}

impl StickyConfig {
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
        if self.entries.len() > 50 {
            return Err("stickies capped at 50 entries".into());
        }
        for e in &self.entries {
            if e.channel_id.trim().is_empty() {
                return Err("each sticky needs a channel_id".into());
            }
            if e.content.trim().is_empty() {
                return Err("each sticky needs content".into());
            }
            if e.content.len() > 2000 {
                return Err("sticky content max 2000 characters".into());
            }
        }
        Ok(())
    }

    /// Sticky for this channel, if enabled.
    pub fn entry_for_channel(&self, channel_id: &str) -> Option<&StickyEntry> {
        if !self.enabled {
            return None;
        }
        self.entries
            .iter()
            .find(|e| e.channel_id.trim() == channel_id.trim())
    }

    pub fn entry_for_channel_mut(&mut self, channel_id: &str) -> Option<&mut StickyEntry> {
        if !self.enabled {
            return None;
        }
        self.entries
            .iter_mut()
            .find(|e| e.channel_id.trim() == channel_id.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_when_enabled() {
        let mut c = StickyConfig {
            enabled: true,
            entries: vec![StickyEntry {
                channel_id: "1".into(),
                content: "rules here".into(),
                last_message_id: String::new(),
            }],
            ..Default::default()
        };
        assert!(c.entry_for_channel("1").is_some());
        c.enabled = false;
        assert!(c.entry_for_channel("1").is_none());
    }
}
