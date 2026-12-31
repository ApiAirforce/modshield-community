//! Leveling / XP — the pure, platform-agnostic core.
//!
//! An opt-in engagement plugin: members earn XP for chatting, climb levels on a
//! curve, and can be granted roles at milestones. Like every other filter it is
//! a **per-guild config blob** with the same `enabled` / `load` / `save` /
//! `validate` shape, **off by default**, and it deletes/blocks nothing — it only
//! ever *adds* (XP, an optional level-up message, optional reward roles).
//!
//! This module owns only the platform-free pieces:
//!   * [`LevelingConfig`] — the per-guild settings,
//!   * the **XP curve** ([`xp_to_advance`], [`total_xp_for_level`],
//!     [`level_for_xp`]) — the same shape a well-known Discord bot uses, so the
//!     numbers feel familiar,
//!   * [`LevelingConfig::rewards_up_to`] — which reward roles a given level earns.
//!
//! Awarding XP (persisting it, the per-user cooldown, announcing, granting roles)
//! is the host's job — it runs on both Discord and Telegram. XP is earned the
//! same way on either platform; only role rewards are Discord-only (Telegram has
//! no roles), which the host handles.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

/// Config-blob key for leveling (sibling of the other `*_config`s).
pub const CONFIG_BLOB_KEY: &str = "leveling_config";

/// A role granted when a member reaches `level`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoleReward {
    pub level: u32,
    pub role_id: String,
}

/// Per-guild leveling settings. Every field has a serde default so an older
/// (smaller) stored blob still loads.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LevelingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,

    /// Inclusive XP range granted per eligible message (host rolls a value in
    /// `[xp_min, xp_max]`). Defaults 15..=25.
    #[serde(default = "d_xp_min")]
    pub xp_min: u32,
    #[serde(default = "d_xp_max")]
    pub xp_max: u32,
    /// Anti-farm cooldown: at most one XP grant per user per this many seconds.
    #[serde(default = "d_cooldown")]
    pub cooldown_secs: u32,
    /// Server-wide XP multiplier in **percent** (100 = 1×). Lets a server run a
    /// double-XP weekend without touching the range.
    #[serde(default = "d_multiplier")]
    pub multiplier_pct: u32,

    /// Announce level-ups. When off, XP still accrues silently.
    #[serde(default = "d_true")]
    pub announce_level_up: bool,
    /// Where to announce: empty = the channel the member leveled up in; otherwise
    /// a specific channel id. (Telegram always announces in the same chat.)
    #[serde(default)]
    pub announce_channel_id: String,
    /// Message template. `{user}` → a mention/name, `{level}` → the new level.
    #[serde(default = "d_template")]
    pub announce_template: String,

    /// Roles granted at milestones.
    #[serde(default)]
    pub role_rewards: Vec<RoleReward>,
    /// Keep every earned reward role (true) or remove lower ones so a member wears
    /// only their highest (false).
    #[serde(default = "d_true")]
    pub stack_rewards: bool,

    /// Members with any of these roles earn no XP (e.g. muted/bot roles).
    #[serde(default)]
    pub no_xp_role_ids: Vec<String>,
    /// Messages in these channels earn no XP (e.g. spam/bot channels).
    #[serde(default)]
    pub no_xp_channel_ids: Vec<String>,

    /// Award XP for Discord voice time (Plan 23 Phase 4). Off by default.
    #[serde(default)]
    pub voice_xp_enabled: bool,
    /// XP per full minute of voice session (after leave). Default 2.
    #[serde(default = "d_voice_xp_per_min")]
    pub voice_xp_per_minute: u32,
    /// Max XP granted from a single voice session leave (anti-abuse). Default 50.
    #[serde(default = "d_voice_xp_cap")]
    pub voice_xp_session_cap: u32,
}

fn d_xp_min() -> u32 {
    15
}
fn d_xp_max() -> u32 {
    25
}
fn d_cooldown() -> u32 {
    60
}
fn d_multiplier() -> u32 {
    100
}
fn d_true() -> bool {
    true
}
fn d_template() -> String {
    "🎉 GG {user}, you just reached **level {level}**!".to_string()
}
fn d_voice_xp_per_min() -> u32 {
    2
}
fn d_voice_xp_cap() -> u32 {
    50
}

impl Default for LevelingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            xp_min: d_xp_min(),
            xp_max: d_xp_max(),
            cooldown_secs: d_cooldown(),
            multiplier_pct: d_multiplier(),
            announce_level_up: true,
            announce_channel_id: String::new(),
            announce_template: d_template(),
            role_rewards: Vec::new(),
            stack_rewards: true,
            no_xp_role_ids: Vec::new(),
            no_xp_channel_ids: Vec::new(),
            voice_xp_enabled: false,
            voice_xp_per_minute: d_voice_xp_per_min(),
            voice_xp_session_cap: d_voice_xp_cap(),
        }
    }
}

impl LevelingConfig {
    /// Load this guild's leveling config (missing/corrupt => disabled defaults);
    /// stamps `guild_id`.
    pub fn load_for_guild(store: &impl ConfigStore, guild_id: &str) -> Self {
        let mut cfg: Self = store
            .get_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        cfg.guild_id = guild_id.to_string();
        cfg
    }

    /// Persist this guild's leveling config.
    pub fn save_for_guild(&self, store: &impl ConfigStore, guild_id: &str) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        store.set_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY), &json)
    }

    /// Admin-write validation.
    pub fn validate(&self) -> Result<(), String> {
        if self.enabled && self.guild_id.trim().is_empty() {
            return Err("guild_id is required when leveling is enabled".into());
        }
        if self.xp_min == 0 || self.xp_max == 0 {
            return Err("xp_min and xp_max must be > 0".into());
        }
        if self.xp_min > self.xp_max {
            return Err("xp_min must be <= xp_max".into());
        }
        if self.xp_max > 10_000 {
            return Err("xp_max must be <= 10000".into());
        }
        if self.cooldown_secs > 86_400 {
            return Err("cooldown_secs must be <= 86400 (one day)".into());
        }
        if !(1..=10_000).contains(&self.multiplier_pct) {
            return Err("multiplier_pct must be between 1 and 10000".into());
        }
        if self.announce_template.chars().count() > 500 {
            return Err("announce_template too long (max 500 chars)".into());
        }
        if self.role_rewards.len() > 100 {
            return Err("role_rewards capped at 100 entries".into());
        }
        for r in &self.role_rewards {
            if r.level == 0 {
                return Err("a role reward level must be >= 1".into());
            }
            if r.role_id.trim().is_empty() {
                return Err("a role reward is missing its role id".into());
            }
        }
        for cap in [
            ("no_xp_role_ids", self.no_xp_role_ids.len()),
            ("no_xp_channel_ids", self.no_xp_channel_ids.len()),
        ] {
            if cap.1 > 1000 {
                return Err(format!("{} capped at 1000 entries", cap.0));
            }
        }
        if self.voice_xp_per_minute > 100 {
            return Err("voice_xp_per_minute must be <= 100".into());
        }
        if self.voice_xp_session_cap > 10_000 {
            return Err("voice_xp_session_cap must be <= 10000".into());
        }
        Ok(())
    }

    /// XP from a voice session of `seconds` (full minutes only, capped).
    pub fn voice_xp_for_seconds(&self, seconds: u64) -> u32 {
        if !self.voice_xp_enabled || self.voice_xp_per_minute == 0 || seconds < 60 {
            return 0;
        }
        let mins = (seconds / 60) as u32;
        let raw = mins.saturating_mul(self.voice_xp_per_minute);
        let capped = raw.min(self.voice_xp_session_cap);
        self.apply_multiplier(capped)
    }

    /// Apply the server multiplier to a rolled base amount (percent, saturating).
    pub fn apply_multiplier(&self, base: u32) -> u32 {
        ((base as u64 * self.multiplier_pct as u64) / 100) as u32
    }

    pub fn is_channel_exempt(&self, channel_id: &str) -> bool {
        self.no_xp_channel_ids.iter().any(|c| c == channel_id)
    }

    /// Does the member (by their role ids) earn no XP?
    pub fn is_role_exempt<'a>(&self, member_role_ids: impl IntoIterator<Item = &'a str>) -> bool {
        let exempt = &self.no_xp_role_ids;
        if exempt.is_empty() {
            return false;
        }
        member_role_ids
            .into_iter()
            .any(|r| exempt.iter().any(|e| e == r))
    }

    /// Reward roles a member at `level` should HAVE. With `stack_rewards`, every
    /// reward at or below `level`; otherwise only the single highest one earned.
    pub fn rewards_up_to(&self, level: u32) -> Vec<&RoleReward> {
        let mut earned: Vec<&RoleReward> = self
            .role_rewards
            .iter()
            .filter(|r| r.level <= level)
            .collect();
        earned.sort_by_key(|r| r.level);
        if self.stack_rewards {
            earned
        } else {
            earned.pop().into_iter().collect()
        }
    }

    /// Fill the announce template with the member reference and their new level.
    pub fn render_announcement(&self, user_ref: &str, level: u32) -> String {
        self.announce_template
            .replace("{user}", user_ref)
            .replace("{level}", &level.to_string())
    }
}

// ── the XP curve ─────────────────────────────────────────────────────────────
// The per-level step mirrors the widely-known Discord-bot curve so the numbers
// feel familiar: advancing FROM level `l` costs `5*l^2 + 50*l + 100` XP.

/// XP required to advance **from** `level` to `level + 1`.
pub fn xp_to_advance(level: u32) -> u64 {
    let l = level as u64;
    5 * l * l + 50 * l + 100
}

/// Total cumulative XP required to **reach** `level` (level 0 = 0 XP).
pub fn total_xp_for_level(level: u32) -> u64 {
    (0..level).map(xp_to_advance).sum()
}

/// The level a member with `xp` total XP is at.
pub fn level_for_xp(xp: u64) -> u32 {
    let mut level = 0u32;
    let mut acc = 0u64;
    loop {
        let next = acc + xp_to_advance(level);
        if next > xp {
            return level;
        }
        acc = next;
        level += 1;
        if level > 100_000 {
            return level; // hard guard against a pathological xp value
        }
    }
}

/// Progress within the current level: `(xp_into_level, xp_needed_for_level)`.
pub fn level_progress(xp: u64) -> (u64, u64) {
    let level = level_for_xp(xp);
    let base = total_xp_for_level(level);
    (xp - base, xp_to_advance(level))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_is_monotonic_and_roundtrips() {
        // total_xp_for_level is strictly increasing
        for l in 0..200u32 {
            assert!(total_xp_for_level(l + 1) > total_xp_for_level(l));
        }
        // the exact threshold of a level maps back to that level
        for l in 0..200u32 {
            let at = total_xp_for_level(l);
            assert_eq!(level_for_xp(at), l, "xp {at} should be level {l}");
            // one short of the next threshold is still this level
            if l > 0 {
                assert_eq!(level_for_xp(at - 1), l - 1);
            }
        }
    }

    #[test]
    fn level_zero_and_first_step() {
        assert_eq!(level_for_xp(0), 0);
        assert_eq!(xp_to_advance(0), 100);
        assert_eq!(level_for_xp(99), 0);
        assert_eq!(level_for_xp(100), 1);
    }

    #[test]
    fn progress_splits_correctly() {
        // exactly at level 1 => 0 into it, needs xp_to_advance(1)
        let at1 = total_xp_for_level(1);
        assert_eq!(level_progress(at1), (0, xp_to_advance(1)));
        // half-way through level 1
        let need = xp_to_advance(1);
        let (into, total) = level_progress(at1 + need / 2);
        assert_eq!(total, need);
        assert_eq!(into, need / 2);
    }

    #[test]
    fn multiplier_and_exemptions() {
        let mut c = LevelingConfig {
            enabled: true,
            guild_id: "g".into(),
            ..Default::default()
        };
        assert_eq!(c.apply_multiplier(20), 20); // 100%
        c.multiplier_pct = 200;
        assert_eq!(c.apply_multiplier(20), 40); // double XP
        c.no_xp_channel_ids = vec!["chan".into()];
        assert!(c.is_channel_exempt("chan"));
        assert!(!c.is_channel_exempt("other"));
        c.no_xp_role_ids = vec!["muted".into()];
        assert!(c.is_role_exempt(["a", "muted"]));
        assert!(!c.is_role_exempt(["a", "b"]));
    }

    #[test]
    fn rewards_stack_or_single() {
        let mut c = LevelingConfig {
            role_rewards: vec![
                RoleReward {
                    level: 5,
                    role_id: "r5".into(),
                },
                RoleReward {
                    level: 10,
                    role_id: "r10".into(),
                },
                RoleReward {
                    level: 20,
                    role_id: "r20".into(),
                },
            ],
            ..Default::default()
        };
        // stacking: all at or below level 12 => r5 + r10
        c.stack_rewards = true;
        let ids: Vec<&str> = c
            .rewards_up_to(12)
            .iter()
            .map(|r| r.role_id.as_str())
            .collect();
        assert_eq!(ids, vec!["r5", "r10"]);
        // non-stacking: only the highest earned => r10
        c.stack_rewards = false;
        let ids: Vec<&str> = c
            .rewards_up_to(12)
            .iter()
            .map(|r| r.role_id.as_str())
            .collect();
        assert_eq!(ids, vec!["r10"]);
        // below the first reward => none
        assert!(c.rewards_up_to(3).is_empty());
    }

    #[test]
    fn validate_rejects_bad_ranges() {
        let ok = LevelingConfig {
            enabled: true,
            guild_id: "g".into(),
            ..Default::default()
        };
        assert!(ok.validate().is_ok());
        let bad = LevelingConfig {
            xp_min: 30,
            xp_max: 10,
            ..Default::default()
        };
        assert!(bad.validate().is_err());
        let enabled_no_guild = LevelingConfig {
            enabled: true,
            guild_id: String::new(),
            ..Default::default()
        };
        assert!(enabled_no_guild.validate().is_err());
    }

    #[test]
    fn render_fills_placeholders() {
        let c = LevelingConfig::default();
        let s = c.render_announcement("@alice", 7);
        assert!(s.contains("@alice"));
        assert!(s.contains("level 7"));
    }
}
