//! Giveaways — the pure, platform-agnostic config core.
//!
//! Classic reaction-entry giveaway (MEE6-style): bot posts an embed, members
//! react with 🎉, and when `end_unix` arrives the host draws `winner_count`
//! unique winners from the reactor list. Same per-guild config-blob shape as
//! every plugin, **off by default**. The core owns config, eligibility filtering
//! (drop bot / empty / duplicates), and fair winner selection via an injectable
//! RNG callback so this crate stays dependency-clean. Posting the embed,
//! reading reactions, and announcing winners are **host** concerns (Discord
//! only — Telegram has no reaction-entry UX).

use serde::{Deserialize, Serialize};

/// Config-blob key for giveaways.
pub const CONFIG_BLOB_KEY: &str = "giveaways_config";

/// Unicode reaction used for entry. Host and core agree on this constant.
pub const ENTRY_EMOJI: &str = "🎉";

fn d_winners() -> u32 {
    1
}

/// One giveaway instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Giveaway {
    /// Stable id for re-roll targeting. Empty → host may stamp a default.
    #[serde(default)]
    pub id: String,
    /// What is being given away (shown on the embed).
    pub prize: String,
    /// Discord channel to post / announce in.
    #[serde(default)]
    pub channel_id: String,
    /// How many unique winners to draw. Default 1.
    #[serde(default = "d_winners")]
    pub winner_count: u32,
    /// Unix timestamp when the giveaway ends and winners are drawn.
    #[serde(default)]
    pub end_unix: i64,
    /// Optional Discord role id that entrants must hold. Empty = anyone.
    #[serde(default)]
    pub required_role: String,
    /// Set by the host once the giveaway message has been posted. Empty = not
    /// posted yet (poller will post on next tick).
    #[serde(default)]
    pub message_id: String,
    /// True after the end draw (or after a re-roll completes).
    #[serde(default)]
    pub ended: bool,
    /// User ids of the last drawn winners.
    #[serde(default)]
    pub winners: Vec<String>,
    /// When true, the host re-picks winners from current reactors and clears the
    /// flag. Only meaningful after `ended`.
    #[serde(default)]
    pub reroll: bool,
}

impl Giveaway {
    /// Stamp a stable default id when the dashboard left it empty
    /// (`channel_id-end_unix`). Idempotent when already set.
    pub fn ensure_id(&mut self) {
        if self.id.trim().is_empty() {
            self.id = format!("{}-{}", self.channel_id.trim(), self.end_unix);
        }
    }
}

/// Per-guild giveaways settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GiveawaysConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    #[serde(default)]
    pub giveaways: Vec<Giveaway>,
}

impl GiveawaysConfig {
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
            return Err("guild_id is required when giveaways are enabled".into());
        }
        if self.giveaways.len() > 50 {
            return Err("giveaways capped at 50 entries".into());
        }
        for g in &self.giveaways {
            if g.prize.trim().is_empty() {
                return Err("a giveaway has an empty prize".into());
            }
            if g.prize.chars().count() > 200 {
                return Err("a giveaway prize is too long (max 200 chars)".into());
            }
            if g.channel_id.trim().is_empty() {
                return Err("a giveaway is missing channel_id".into());
            }
            if g.winner_count < 1 || g.winner_count > 50 {
                return Err("winner_count must be between 1 and 50".into());
            }
            if g.end_unix <= 0 {
                return Err("end_unix must be a positive unix timestamp".into());
            }
        }
        Ok(())
    }
}

/// Unique entrant user ids, excluding the bot and empty strings. Order is first-
/// seen (stable), so a fixed RNG sequence yields reproducible picks in tests.
pub fn eligible_entrants(
    reactor_ids: impl IntoIterator<Item = impl AsRef<str>>,
    bot_user_id: &str,
) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for id in reactor_ids {
        let id = id.as_ref().trim();
        if id.is_empty() || id == bot_user_id {
            continue;
        }
        if seen.insert(id.to_string()) {
            out.push(id.to_string());
        }
    }
    out
}

/// Drop previous winners from the pool (re-roll should pick *someone else*).
/// Preserves relative order. If that empties the pool (every entrant already
/// won), returns empty — the host then announces "no remaining entrants"
/// rather than silently re-picking the same people.
pub fn without_previous(eligible: &[String], previous: &[String]) -> Vec<String> {
    if previous.is_empty() {
        return eligible.to_vec();
    }
    let prev: std::collections::HashSet<&str> = previous.iter().map(|s| s.as_str()).collect();
    eligible
        .iter()
        .filter(|id| !prev.contains(id.as_str()))
        .cloned()
        .collect()
}

/// Draw up to `count` unique winners from `eligible` using `pick(n) → [0, n)`.
/// The host supplies the RNG so `core` stays dependency-clean. If `count` exceeds
/// the pool size, every eligible entrant wins once.
///
/// `pick` must return a value in `0..n` when `n > 0`; out-of-range values are
/// reduced with `% n` so a sloppy RNG can't panic the draw.
pub fn pick_winners(
    eligible: &[String],
    count: usize,
    mut pick: impl FnMut(usize) -> usize,
) -> Vec<String> {
    if count == 0 || eligible.is_empty() {
        return Vec::new();
    }
    let mut pool: Vec<String> = eligible.to_vec();
    let n = count.min(pool.len());
    let mut winners = Vec::with_capacity(n);
    for _ in 0..n {
        let len = pool.len();
        let i = pick(len) % len;
        winners.push(pool.swap_remove(i));
    }
    winners
}

/// Whether this giveaway should be drawn now (not yet ended, message posted,
/// and `end_unix` reached).
pub fn is_due(g: &Giveaway, now_unix: i64) -> bool {
    !g.ended && !g.message_id.trim().is_empty() && g.end_unix > 0 && now_unix >= g.end_unix
}

/// Whether the host should post the entry message (enabled path: not ended,
/// no message yet).
pub fn needs_post(g: &Giveaway) -> bool {
    !g.ended && g.message_id.trim().is_empty() && !g.channel_id.trim().is_empty()
}

/// Whether a re-roll was requested on an already-ended giveaway that has a
/// posted message.
pub fn needs_reroll(g: &Giveaway) -> bool {
    g.ended && g.reroll && !g.message_id.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(prize: &str, winners: u32, end: i64) -> Giveaway {
        Giveaway {
            id: String::new(),
            prize: prize.into(),
            channel_id: "111".into(),
            winner_count: winners,
            end_unix: end,
            required_role: String::new(),
            message_id: String::new(),
            ended: false,
            winners: Vec::new(),
            reroll: false,
        }
    }

    #[test]
    fn eligible_drops_bot_dupes_and_empty() {
        let ids = vec!["1", "bot", "2", "1", "", "  ", "3", "bot"];
        let got = eligible_entrants(ids, "bot");
        assert_eq!(got, vec!["1", "2", "3"]);
    }

    #[test]
    fn without_previous_drops_prior_winners() {
        let pool = vec!["a".into(), "b".into(), "c".into()];
        assert_eq!(without_previous(&pool, &["b".into()]), vec!["a", "c"]);
        // Everyone already won → empty (don't silently re-pick them).
        assert!(without_previous(&pool, &["a".into(), "b".into(), "c".into()]).is_empty());
        assert_eq!(without_previous(&pool, &[]), pool);
    }

    #[test]
    fn pick_winners_respects_count_and_uniqueness() {
        let pool = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        // Always pick index 0. `swap_remove(0)` yields the head, then the former
        // tail slides into slot 0 — so the sequence is a, then d.
        let winners = pick_winners(&pool, 2, |_| 0);
        assert_eq!(winners, vec!["a", "d"]);
        // Deterministic with a fixed pick stream; all unique.
        let again = pick_winners(&pool, 3, |n| n - 1); // always last → reverse order
        assert_eq!(again, vec!["d", "c", "b"]);
    }

    #[test]
    fn pick_winners_caps_at_pool_size() {
        let pool = vec!["a".into(), "b".into()];
        let winners = pick_winners(&pool, 10, |_| 0);
        assert_eq!(winners.len(), 2);
        assert!(winners.contains(&"a".into()));
        assert!(winners.contains(&"b".into()));
    }

    #[test]
    fn pick_winners_empty_pool() {
        assert!(pick_winners(&[], 3, |_| 0).is_empty());
        assert!(pick_winners(&["a".into()], 0, |_| 0).is_empty());
    }

    #[test]
    fn due_and_post_and_reroll_flags() {
        let mut g = g("Nitro", 1, 1_000);
        assert!(needs_post(&g));
        assert!(!is_due(&g, 2_000)); // no message yet
        g.message_id = "99".into();
        assert!(!needs_post(&g));
        assert!(!is_due(&g, 999));
        assert!(is_due(&g, 1_000));
        g.ended = true;
        assert!(!is_due(&g, 2_000));
        assert!(!needs_reroll(&g));
        g.reroll = true;
        assert!(needs_reroll(&g));
    }

    #[test]
    fn ensure_id_stamps_once() {
        let mut g = g("p", 1, 42);
        g.ensure_id();
        assert_eq!(g.id, "111-42");
        g.ensure_id();
        assert_eq!(g.id, "111-42");
    }

    #[test]
    fn validate_bounds() {
        let ok = GiveawaysConfig {
            enabled: true,
            guild_id: "g".into(),
            giveaways: vec![g("Nitro", 1, 1_700_000_000)],
        };
        assert!(ok.validate().is_ok());

        let no_guild = GiveawaysConfig {
            enabled: true,
            guild_id: String::new(),
            giveaways: vec![],
        };
        assert!(no_guild.validate().is_err());

        let empty_prize = GiveawaysConfig {
            enabled: true,
            guild_id: "g".into(),
            giveaways: vec![g("  ", 1, 1)],
        };
        assert!(empty_prize.validate().is_err());

        let bad_count = GiveawaysConfig {
            enabled: true,
            guild_id: "g".into(),
            giveaways: vec![g("p", 0, 1)],
        };
        assert!(bad_count.validate().is_err());

        assert!(GiveawaysConfig::default().validate().is_ok());
    }
}
