//! Social alerts — the pure, platform-agnostic config core.
//!
//! Watch a creator on an external platform (YouTube, Reddit, …) and post to a
//! channel when they publish something new. Same per-guild config-blob shape as
//! every plugin, **off by default**. This module owns only the config + the
//! template rendering + the "is this the same item as last time" dedup key; the
//! actual polling (HTTP to YouTube/Reddit) is a **host** concern — it needs an
//! HTTP client, which this dependency-clean crate deliberately doesn't have. The
//! host implements a small provider per platform, so new platforms dock on
//! without touching the core (the same ports-&-adapters seam as everything else).

use serde::{Deserialize, Serialize};

/// Config-blob key for social alerts.
pub const CONFIG_BLOB_KEY: &str = "social_alerts_config";

/// One watched source → destination.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Watch {
    /// Which provider: `"youtube"` or `"reddit"` today (host-resolved). Unknown
    /// values are skipped by the poller.
    pub platform: String,
    /// The source id the provider understands: a YouTube **channel id** (`UC…`)
    /// or a subreddit name (`rust`, without `r/`).
    pub source: String,
    /// Where to post. On Discord a channel id; on Telegram a chat id (empty =
    /// the group the config belongs to).
    #[serde(default)]
    pub channel_id: String,
    /// Announcement template. Placeholders: `{title}`, `{url}`, `{author}`,
    /// `{source}`.
    #[serde(default = "d_message")]
    pub message: String,
}

fn d_message() -> String {
    "📢 New from {author}: {title}\n{url}".to_string()
}

/// Per-guild social-alerts settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SocialAlertsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    #[serde(default)]
    pub watches: Vec<Watch>,
}

impl Default for SocialAlertsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            watches: Vec::new(),
        }
    }
}

impl Watch {
    /// A stable per-watch key for the last-seen dedup store (`platform:source`).
    pub fn key(&self) -> String {
        format!(
            "{}:{}",
            self.platform.to_lowercase(),
            self.source.to_lowercase()
        )
    }
}

impl SocialAlertsConfig {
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
        if self.enabled && self.guild_id.trim().is_empty() {
            return Err("guild_id is required when social alerts are enabled".into());
        }
        if self.watches.len() > 100 {
            return Err("watches capped at 100 entries".into());
        }
        for w in &self.watches {
            let p = w.platform.to_lowercase();
            if p != "youtube" && p != "reddit" {
                return Err(format!(
                    "unsupported platform `{}` (use youtube or reddit)",
                    w.platform
                ));
            }
            if w.source.trim().is_empty() {
                return Err("a watch is missing its source".into());
            }
            if w.message.chars().count() > 1000 {
                return Err("a watch message is too long (max 1000 chars)".into());
            }
        }
        Ok(())
    }
}

/// Fill an announcement template. Kept free-standing so the host can call it with
/// whatever a provider returned.
pub fn render_alert(template: &str, title: &str, url: &str, author: &str, source: &str) -> String {
    template
        .replace("{title}", title)
        .replace("{url}", url)
        .replace("{author}", author)
        .replace("{source}", source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_key_is_normalized() {
        let w = Watch {
            platform: "YouTube".into(),
            source: "UC_AbC".into(),
            channel_id: "1".into(),
            message: String::new(),
        };
        assert_eq!(w.key(), "youtube:uc_abc");
    }

    #[test]
    fn render_fills_all_placeholders() {
        let s = render_alert(
            "{author}: {title} {url} ({source})",
            "Vid",
            "http://x",
            "Bob",
            "yt",
        );
        assert_eq!(s, "Bob: Vid http://x (yt)");
    }

    #[test]
    fn validate_platform_and_bounds() {
        let ok = SocialAlertsConfig {
            enabled: true,
            guild_id: "g".into(),
            watches: vec![Watch {
                platform: "reddit".into(),
                source: "rust".into(),
                channel_id: "c".into(),
                message: d_message(),
            }],
        };
        assert!(ok.validate().is_ok());
        let bad = SocialAlertsConfig {
            enabled: true,
            guild_id: "g".into(),
            watches: vec![Watch {
                platform: "twitter".into(),
                source: "x".into(),
                channel_id: "c".into(),
                message: String::new(),
            }],
        };
        assert!(bad.validate().is_err());
        let no_guild = SocialAlertsConfig {
            enabled: true,
            guild_id: String::new(),
            watches: vec![],
        };
        assert!(no_guild.validate().is_err());
    }
}
