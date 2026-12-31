//! Ban / jail appeals — pure config core.
//!
//! Members open an appeal via a panel reaction; the host creates a private
//! channel (same shape as tickets). Off by default. Discord-oriented.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "appeals_config";

/// Unicode reaction that opens an appeal.
pub const OPEN_EMOJI: &str = "📝";

fn d_panel() -> String {
    "React with 📝 to open a ban/jail appeal. Explain your case calmly.".to_string()
}

fn d_name() -> String {
    "appeal-{user}".to_string()
}

fn d_open() -> String {
    "Appeal from {user}. Staff will review. Type `!close` when done.".to_string()
}

/// Per-guild appeals settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppealsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    #[serde(default)]
    pub category_id: String,
    #[serde(default)]
    pub support_role_id: String,
    #[serde(default)]
    pub panel_channel_id: String,
    #[serde(default)]
    pub panel_message_id: String,
    #[serde(default = "d_panel")]
    pub panel_text: String,
    #[serde(default = "d_name")]
    pub channel_name_template: String,
    #[serde(default = "d_open")]
    pub open_message: String,
    #[serde(default)]
    pub log_channel_id: String,
}

impl Default for AppealsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            category_id: String::new(),
            support_role_id: String::new(),
            panel_channel_id: String::new(),
            panel_message_id: String::new(),
            panel_text: d_panel(),
            channel_name_template: d_name(),
            open_message: d_open(),
            log_channel_id: String::new(),
        }
    }
}

impl AppealsConfig {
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
        if self.category_id.trim().is_empty() {
            return Err("category_id is required when appeals are enabled".into());
        }
        Ok(())
    }

    pub fn matches_open_reaction(&self, message_id: &str, emoji: &str) -> bool {
        self.enabled
            && !self.panel_message_id.is_empty()
            && self.panel_message_id.trim() == message_id.trim()
            && (emoji.trim() == OPEN_EMOJI || emoji.contains("📝"))
    }

    pub fn render_name(&self, username: &str) -> String {
        let safe: String = username
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(20)
            .collect();
        self.channel_name_template
            .replace("{user}", &safe.to_lowercase())
    }

    pub fn render_open(&self, mention: &str) -> String {
        self.open_message.replace("{user}", mention)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_sanitizes_user() {
        let c = AppealsConfig::default();
        let n = c.render_name("Cool User!!");
        assert!(n.starts_with("appeal-"));
        assert!(!n.contains('!'));
    }
}
