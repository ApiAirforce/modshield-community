//! Outbound webhooks — pure config for staff / automation notifications.
//!
//! When enabled, the host POSTs JSON events (cases, anti-nuke, reports, threats)
//! to `url`. Off by default.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "webhooks_config";

/// Known event names the host may emit.
pub const EVENT_CASE: &str = "case";
pub const EVENT_ANTINUKE: &str = "antinuke";
pub const EVENT_REPORT: &str = "report";
pub const EVENT_THREAT: &str = "threat";
pub const EVENT_WATCH: &str = "watch";

/// Per-guild outbound webhook settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WebhooksConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// HTTPS endpoint (Discord webhook URL or generic).
    #[serde(default)]
    pub url: String,
    /// Optional shared secret; host may send as `X-ModShield-Signature` (HMAC-SHA256 hex of body).
    #[serde(default)]
    pub secret: String,
    /// Which events to send. Empty = all supported when enabled.
    #[serde(default)]
    pub events: Vec<String>,
}

impl Default for WebhooksConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            url: String::new(),
            secret: String::new(),
            events: Vec::new(),
        }
    }
}

impl WebhooksConfig {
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
                return Err("guild_id is required when webhooks are enabled".into());
            }
            let u = self.url.trim();
            if u.is_empty() {
                return Err("url is required when webhooks are enabled".into());
            }
            if !(u.starts_with("https://") || u.starts_with("http://")) {
                return Err("url must start with http:// or https://".into());
            }
            if u.len() > 2000 {
                return Err("url too long".into());
            }
        }
        if self.events.len() > 50 {
            return Err("events capped at 50 entries".into());
        }
        for e in &self.events {
            let t = e.trim().to_ascii_lowercase();
            if !matches!(
                t.as_str(),
                "case" | "antinuke" | "report" | "threat" | "watch" | "*"
            ) {
                return Err(format!(
                    "unknown webhook event `{e}` (case, antinuke, report, threat, watch)"
                ));
            }
        }
        if self.secret.len() > 256 {
            return Err("secret max 256 characters".into());
        }
        Ok(())
    }

    /// Whether this config should emit `event`.
    pub fn wants(&self, event: &str) -> bool {
        if !self.enabled || self.url.trim().is_empty() {
            return false;
        }
        if self.events.is_empty() {
            return true;
        }
        let ev = event.trim().to_ascii_lowercase();
        self.events.iter().any(|e| {
            let t = e.trim().to_ascii_lowercase();
            t == "*" || t == ev
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wants_all_when_empty() {
        let mut c = WebhooksConfig {
            enabled: true,
            url: "https://example.com/hook".into(),
            ..Default::default()
        };
        assert!(c.wants("case"));
        c.events = vec!["report".into()];
        assert!(!c.wants("case"));
        assert!(c.wants("report"));
    }

    #[test]
    fn validate_url() {
        let mut c = WebhooksConfig {
            enabled: true,
            guild_id: "1".into(),
            url: "ftp://x".into(),
            ..Default::default()
        };
        assert!(c.validate().is_err());
        c.url = "https://hooks.example/x".into();
        assert!(c.validate().is_ok());
    }
}
