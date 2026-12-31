//! Per-guild presentation brand (Plan 25 Phase B).
//!
//! Operators set a **server nickname** for the shared ModShield bot and optional
//! embed chrome (color / footer / icon). Discord does not support per-guild
//! bot avatars — nickname is the multi-tenant lever.
//!
//! Off by default. Host applies `bot_nickname` via
//! `PATCH /guilds/{id}/members/@me` on save and on gateway ready.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "brand_config";

/// Default Discord blurple for embeds when color is unset/invalid at apply time.
pub const DEFAULT_EMBED_COLOR: u32 = 0x5865F2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BrandConfig {
    /// When true, host applies nickname (and formatters use embed brand fields).
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Display name on this guild only (max 32). Empty + enabled ⇒ clear nick.
    #[serde(default)]
    pub bot_nickname: String,
    /// Embed colour as hex: `5865F2` or `#5865F2`.
    #[serde(default = "d_color")]
    pub embed_color: String,
    /// Optional footer text on mod-log style embeds.
    #[serde(default)]
    pub embed_footer: String,
    /// Optional footer/thumbnail icon URL (`https://…`).
    #[serde(default)]
    pub embed_icon_url: String,
}

fn d_color() -> String {
    "5865F2".into()
}

impl Default for BrandConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            bot_nickname: String::new(),
            embed_color: d_color(),
            embed_footer: String::new(),
            embed_icon_url: String::new(),
        }
    }
}

impl BrandConfig {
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
            return Err("guild_id is required when brand is enabled".into());
        }
        let nick = self.bot_nickname.trim();
        if nick.chars().count() > 32 {
            return Err("bot_nickname must be at most 32 characters".into());
        }
        if self.embed_footer.chars().count() > 200 {
            return Err("embed_footer must be at most 200 characters".into());
        }
        if !self.embed_icon_url.trim().is_empty() {
            let u = self.embed_icon_url.trim();
            if !(u.starts_with("https://") || u.starts_with("http://")) {
                return Err("embed_icon_url must be an http(s) URL".into());
            }
            if u.chars().count() > 500 {
                return Err("embed_icon_url too long".into());
            }
        }
        // Color: allow empty (default) or parseable hex.
        if !self.embed_color.trim().is_empty() && self.color_u32().is_none() {
            return Err("embed_color must be hex like 5865F2 or #5865F2".into());
        }
        Ok(())
    }

    /// Parsed RGB colour for embeds; falls back to blurple.
    pub fn color_u32(&self) -> Option<u32> {
        parse_hex_color(&self.embed_color)
    }

    pub fn color_or_default(&self) -> u32 {
        self.color_u32().unwrap_or(DEFAULT_EMBED_COLOR)
    }

    /// Nickname to apply when `enabled`, or `None` if brand is off (host skips).
    /// `Some("")` means clear the guild nick.
    pub fn nick_to_apply(&self) -> Option<Option<&str>> {
        if !self.enabled {
            return None;
        }
        let n = self.bot_nickname.trim();
        if n.is_empty() {
            Some(None)
        } else {
            Some(Some(n))
        }
    }
}

/// Parse `#RRGGBB` / `RRGGBB` / `0xRRGGBB` into a 24-bit colour.
pub fn parse_hex_color(raw: &str) -> Option<u32> {
    let s = raw
        .trim()
        .trim_start_matches('#')
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if s.len() != 6 {
        return None;
    }
    u32::from_str_radix(s, 16)
        .ok()
        .filter(|&c| c <= 0x00FF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colors() {
        assert_eq!(parse_hex_color("5865F2"), Some(0x5865F2));
        assert_eq!(parse_hex_color("#5865f2"), Some(0x5865F2));
        assert_eq!(parse_hex_color("0x00ff00"), Some(0x00FF00));
        assert!(parse_hex_color("red").is_none());
        assert!(parse_hex_color("FFF").is_none());
    }

    #[test]
    fn nick_limits() {
        let mut c = BrandConfig {
            enabled: true,
            guild_id: "1".into(),
            bot_nickname: "a".repeat(33),
            ..Default::default()
        };
        assert!(c.validate().is_err());
        c.bot_nickname = "Airforce Bot".into();
        assert!(c.validate().is_ok());
        assert_eq!(c.nick_to_apply(), Some(Some("Airforce Bot")));
        c.bot_nickname.clear();
        assert_eq!(c.nick_to_apply(), Some(None));
        c.enabled = false;
        assert_eq!(c.nick_to_apply(), None);
    }
}
