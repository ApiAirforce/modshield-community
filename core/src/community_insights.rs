//! Community activity insights — pure config + aggregation (Plan 23).
//!
//! Tracks **counts only** (no message content). Host persists daily buckets in
//! redb; this module owns the per-guild config shape and window merges so tests
//! need no database.
//!
//! Related: [`crate::insights`] is **moderation** insights (cases). This module
//! is **community activity** (messages, joins/leaves; voice in a later phase).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

/// Config-blob key (sibling of other `*_config`s).
pub const CONFIG_BLOB_KEY: &str = "community_insights_config";

/// Per-guild community activity settings. Off by default.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CommunityInsightsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,

    #[serde(default = "d_true")]
    pub track_messages: bool,
    /// Discord voice hours — wired in Phase 2; config flag ready now.
    #[serde(default = "d_true")]
    pub track_voice: bool,
    #[serde(default = "d_true")]
    pub track_joins: bool,
    /// Public `/stats`-style commands (Phase 2).
    #[serde(default = "d_true")]
    pub public_commands: bool,

    #[serde(default)]
    pub ignore_channel_ids: Vec<String>,
    #[serde(default)]
    pub ignore_role_ids: Vec<String>,

    /// Optional channel id whose name is updated to a member count (Phase 2).
    #[serde(default)]
    pub member_count_channel_id: String,

    /// Default lookback days for user-facing stats (clamped by host tier).
    #[serde(default = "d_lookback")]
    pub lookback_default_days: u32,

    // ── Helper score (Phase 3) ───────────────────────────────────────────────
    /// Thank helpers in threads (reaction or `/thanks`). Off by default.
    #[serde(default)]
    pub helpers_enabled: bool,
    /// Unicode emoji (or custom id string) that counts as “thanks”. Default 🙏.
    #[serde(default = "d_thanks_emoji")]
    pub thanks_emoji: String,
    /// Only allow thanks in thread channels (not regular text).
    #[serde(default = "d_true")]
    pub helpers_threads_only: bool,
    /// Role rewards: grant `role_id` when helper's **given** count reaches `min_helps`.
    #[serde(default)]
    pub helper_role_rewards: Vec<HelperRoleReward>,
}

/// Role granted when a member has helped at least `min_helps` times.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HelperRoleReward {
    pub min_helps: u64,
    pub role_id: String,
}

fn d_true() -> bool {
    true
}
fn d_lookback() -> u32 {
    7
}
fn d_thanks_emoji() -> String {
    "🙏".into()
}

impl Default for CommunityInsightsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            track_messages: true,
            track_voice: true,
            track_joins: true,
            public_commands: true,
            ignore_channel_ids: Vec::new(),
            ignore_role_ids: Vec::new(),
            member_count_channel_id: String::new(),
            lookback_default_days: d_lookback(),
            helpers_enabled: false,
            thanks_emoji: d_thanks_emoji(),
            helpers_threads_only: true,
            helper_role_rewards: Vec::new(),
        }
    }
}

impl CommunityInsightsConfig {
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
            return Err("guild_id is required when community_insights is enabled".into());
        }
        if !(1..=90).contains(&self.lookback_default_days) {
            return Err("lookback_default_days must be between 1 and 90".into());
        }
        for (name, n) in [
            ("ignore_channel_ids", self.ignore_channel_ids.len()),
            ("ignore_role_ids", self.ignore_role_ids.len()),
        ] {
            if n > 1000 {
                return Err(format!("{name} capped at 1000 entries"));
            }
        }
        if self.thanks_emoji.chars().count() > 64 {
            return Err("thanks_emoji too long".into());
        }
        if self.helper_role_rewards.len() > 50 {
            return Err("helper_role_rewards capped at 50".into());
        }
        for r in &self.helper_role_rewards {
            if r.min_helps == 0 {
                return Err("helper_role_rewards.min_helps must be >= 1".into());
            }
            if r.role_id.trim().is_empty() {
                return Err("helper_role_rewards.role_id required".into());
            }
        }
        Ok(())
    }

    pub fn is_channel_ignored(&self, channel_id: &str) -> bool {
        self.ignore_channel_ids.iter().any(|c| c == channel_id)
    }

    pub fn is_role_ignored<'a>(&self, member_role_ids: impl IntoIterator<Item = &'a str>) -> bool {
        let ignore = &self.ignore_role_ids;
        if ignore.is_empty() {
            return false;
        }
        member_role_ids
            .into_iter()
            .any(|r| ignore.iter().any(|e| e == r))
    }

    /// Does this reaction key match the configured thanks emoji?
    pub fn is_thanks_emoji(&self, reaction_key: &str) -> bool {
        let want = self.thanks_emoji.trim();
        if want.is_empty() || reaction_key.is_empty() {
            return false;
        }
        reaction_key == want
    }

    /// Role ids the helper should hold given `given` thank-count.
    pub fn helper_roles_for(&self, given: u64) -> Vec<&HelperRoleReward> {
        let mut v: Vec<&HelperRoleReward> = self
            .helper_role_rewards
            .iter()
            .filter(|r| r.min_helps <= given)
            .collect();
        v.sort_by_key(|r| r.min_helps);
        v
    }
}

/// Lifetime helper score for one member in a guild.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct HelperScore {
    #[serde(default)]
    pub given: u64,
    #[serde(default)]
    pub received: u64,
}

// ── Day-bucket shapes (host stores these as JSON) ────────────────────────────

/// Per-user message totals for one calendar day (UTC).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DayUserMessages {
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub top_channel_id: String,
    #[serde(default)]
    pub top_channel_count: u32,
}

/// Join/leave counters for one calendar day (UTC).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DayJoinLeave {
    #[serde(default)]
    pub joins: u32,
    #[serde(default)]
    pub leaves: u32,
}

/// Per-user privacy flags for activity tracking.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ActivityPrivacy {
    #[serde(default)]
    pub no_messages: bool,
    #[serde(default)]
    pub no_voice: bool,
}

/// One user row fed into a window summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserMsgTotal {
    pub user_id: String,
    pub count: u32,
    pub top_channel_id: String,
    pub top_channel_count: u32,
}

/// One channel row fed into a window summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMsgTotal {
    pub channel_id: String,
    pub count: u32,
}

/// Pure guild activity summary for a lookback window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivitySummary {
    pub days: u32,
    pub messages_total: u64,
    #[serde(default)]
    pub voice_seconds_total: u64,
    pub joins: u64,
    pub leaves: u64,
    pub top_messagers: Vec<UserRank>,
    #[serde(default)]
    pub top_voice: Vec<UserRank>,
    #[serde(default)]
    pub top_helpers: Vec<UserRank>,
    pub top_channels: Vec<ChannelRank>,
    pub messages_by_day: Vec<DayCount>,
    pub joins_by_day: Vec<DayJoinCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserRank {
    pub user_id: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelRank {
    pub channel_id: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayCount {
    pub day: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayJoinCount {
    pub day: String,
    pub joins: u64,
    pub leaves: u64,
}

/// Window summary produced by [`merge_user_message_days`]: the window total,
/// per-user message counts, and per-user `(count, top channel, its count)`.
pub type UserMessageWindow = (
    u64,
    BTreeMap<String, u64>,
    BTreeMap<String, (u64, String, u64)>,
);

/// Merge per-day user message buckets into a window summary piece.
pub fn merge_user_message_days(
    rows: impl IntoIterator<Item = (String, DayUserMessages)>,
) -> UserMessageWindow {
    // returns (total, user_totals, user -> (count, top_ch, top_ch_count) best-effort)
    let mut total = 0u64;
    let mut by_user: BTreeMap<String, u64> = BTreeMap::new();
    let mut user_top: BTreeMap<String, (u64, String, u64)> = BTreeMap::new();
    for (user_id, day) in rows {
        let c = day.count as u64;
        total = total.saturating_add(c);
        *by_user.entry(user_id.clone()).or_insert(0) += c;
        let entry = user_top.entry(user_id).or_insert((0, String::new(), 0));
        entry.0 = entry.0.saturating_add(c);
        // Keep the channel with the highest single-day top count seen (approx).
        if day.top_channel_count as u64 > entry.2 && !day.top_channel_id.is_empty() {
            entry.1 = day.top_channel_id;
            entry.2 = day.top_channel_count as u64;
        }
    }
    (total, by_user, user_top)
}

/// Merge channel-day counts.
pub fn merge_channel_message_days(
    rows: impl IntoIterator<Item = (String, u32)>,
) -> BTreeMap<String, u64> {
    let mut by_ch: BTreeMap<String, u64> = BTreeMap::new();
    for (channel_id, count) in rows {
        *by_ch.entry(channel_id).or_insert(0) += count as u64;
    }
    by_ch
}

/// Build a ranked top-N from a map (desc by count, then id).
pub fn top_n_from_map(map: &BTreeMap<String, u64>, limit: usize) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(limit);
    v
}

/// Assemble a full [`ActivitySummary`] from host-loaded day data.
///
/// `user_days`: `(day, user_id, DayUserMessages)` · `channel_days`: `(day, channel_id, count)` ·
/// `join_days`: `(day, DayJoinLeave)` · `voice_days`: `(day, user_id, seconds)`.
pub fn summarize_activity(
    days: u32,
    user_days: &[(String, String, DayUserMessages)],
    channel_days: &[(String, String, u32)],
    join_days: &[(String, DayJoinLeave)],
    voice_days: &[(String, String, u64)],
    helper_scores: &[(String, u64)],
    top_limit: usize,
) -> ActivitySummary {
    let days = days.clamp(1, 90);
    let msg_rows = user_days.iter().map(|(_, uid, d)| (uid.clone(), d.clone()));
    let (messages_total, by_user, _) = merge_user_message_days(msg_rows);

    let by_channel =
        merge_channel_message_days(channel_days.iter().map(|(_, ch, c)| (ch.clone(), *c)));

    let mut by_voice: BTreeMap<String, u64> = BTreeMap::new();
    let mut voice_seconds_total = 0u64;
    for (_, uid, secs) in voice_days {
        voice_seconds_total = voice_seconds_total.saturating_add(*secs);
        *by_voice.entry(uid.clone()).or_insert(0) += *secs;
    }

    let top_messagers: Vec<UserRank> = top_n_from_map(&by_user, top_limit)
        .into_iter()
        .map(|(user_id, count)| UserRank { user_id, count })
        .collect();
    let top_voice: Vec<UserRank> = top_n_from_map(&by_voice, top_limit)
        .into_iter()
        .map(|(user_id, count)| UserRank { user_id, count })
        .collect();
    let mut by_help: BTreeMap<String, u64> = BTreeMap::new();
    for (uid, given) in helper_scores {
        if *given > 0 {
            by_help.insert(uid.clone(), *given);
        }
    }
    let top_helpers: Vec<UserRank> = top_n_from_map(&by_help, top_limit)
        .into_iter()
        .map(|(user_id, count)| UserRank { user_id, count })
        .collect();
    let top_channels: Vec<ChannelRank> = top_n_from_map(&by_channel, top_limit)
        .into_iter()
        .map(|(channel_id, count)| ChannelRank { channel_id, count })
        .collect();

    // Per-day message totals
    let mut day_msg: BTreeMap<String, u64> = BTreeMap::new();
    for (day, _, d) in user_days {
        *day_msg.entry(day.clone()).or_insert(0) += d.count as u64;
    }
    let messages_by_day: Vec<DayCount> = day_msg
        .into_iter()
        .map(|(day, count)| DayCount { day, count })
        .collect();

    let mut joins = 0u64;
    let mut leaves = 0u64;
    let mut joins_by_day: Vec<DayJoinCount> = Vec::new();
    for (day, jl) in join_days {
        joins = joins.saturating_add(jl.joins as u64);
        leaves = leaves.saturating_add(jl.leaves as u64);
        joins_by_day.push(DayJoinCount {
            day: day.clone(),
            joins: jl.joins as u64,
            leaves: jl.leaves as u64,
        });
    }
    joins_by_day.sort_by(|a, b| a.day.cmp(&b.day));

    ActivitySummary {
        days,
        messages_total,
        voice_seconds_total,
        joins,
        leaves,
        top_messagers,
        top_voice,
        top_helpers,
        top_channels,
        messages_by_day,
        joins_by_day,
    }
}

/// Apply one message increment into a [`DayUserMessages`] bucket (pure).
///
/// Only a single "top channel" is tracked on the user-day row (full channel
/// ranking uses separate channel-day keys on the host).
pub fn bump_user_message_day(prev: &DayUserMessages, channel_id: &str) -> DayUserMessages {
    let count = prev.count.saturating_add(1);
    let (top_channel_id, top_channel_count) = if channel_id.is_empty() {
        (prev.top_channel_id.clone(), prev.top_channel_count)
    } else if prev.top_channel_id.is_empty() || prev.top_channel_id == channel_id {
        let c = if prev.top_channel_id == channel_id {
            prev.top_channel_count.saturating_add(1)
        } else {
            1
        };
        (channel_id.to_string(), c)
    } else {
        // Different channel: keep previous top (no full map here).
        (prev.top_channel_id.clone(), prev.top_channel_count)
    };
    DayUserMessages {
        count,
        top_channel_id,
        top_channel_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off() {
        let c = CommunityInsightsConfig::default();
        assert!(!c.enabled);
        assert!(c.track_messages);
        assert_eq!(c.lookback_default_days, 7);
    }

    #[test]
    fn validate_bounds() {
        let mut c = CommunityInsightsConfig {
            enabled: true,
            guild_id: "g1".into(),
            ..Default::default()
        };
        assert!(c.validate().is_ok());
        c.lookback_default_days = 0;
        assert!(c.validate().is_err());
        c.lookback_default_days = 7;
        c.guild_id.clear();
        assert!(c.validate().is_err());
    }

    #[test]
    fn bump_user_message_increments() {
        let d0 = DayUserMessages::default();
        let d1 = bump_user_message_day(&d0, "ch1");
        assert_eq!(d1.count, 1);
        assert_eq!(d1.top_channel_id, "ch1");
        assert_eq!(d1.top_channel_count, 1);
        let d2 = bump_user_message_day(&d1, "ch1");
        assert_eq!(d2.count, 2);
        assert_eq!(d2.top_channel_count, 2);
        let d3 = bump_user_message_day(&d2, "ch2");
        assert_eq!(d3.count, 3);
        // top stays ch1 (higher count)
        assert_eq!(d3.top_channel_id, "ch1");
    }

    #[test]
    fn summarize_merges_window() {
        let user_days = vec![
            (
                "2026-07-01".into(),
                "u1".into(),
                DayUserMessages {
                    count: 5,
                    top_channel_id: "c1".into(),
                    top_channel_count: 5,
                },
            ),
            (
                "2026-07-02".into(),
                "u1".into(),
                DayUserMessages {
                    count: 3,
                    top_channel_id: "c1".into(),
                    top_channel_count: 3,
                },
            ),
            (
                "2026-07-01".into(),
                "u2".into(),
                DayUserMessages {
                    count: 10,
                    top_channel_id: "c2".into(),
                    top_channel_count: 10,
                },
            ),
        ];
        let channel_days = vec![
            ("2026-07-01".into(), "c1".into(), 5u32),
            ("2026-07-02".into(), "c1".into(), 3u32),
            ("2026-07-01".into(), "c2".into(), 10u32),
        ];
        let join_days = vec![
            (
                "2026-07-01".into(),
                DayJoinLeave {
                    joins: 2,
                    leaves: 1,
                },
            ),
            (
                "2026-07-02".into(),
                DayJoinLeave {
                    joins: 1,
                    leaves: 0,
                },
            ),
        ];
        let voice_days = vec![
            ("2026-07-01".into(), "u1".into(), 3600u64),
            ("2026-07-02".into(), "u2".into(), 7200u64),
        ];
        let helpers = vec![("u1".into(), 3u64), ("u2".into(), 1u64)];
        let s = summarize_activity(
            7,
            &user_days,
            &channel_days,
            &join_days,
            &voice_days,
            &helpers,
            10,
        );
        assert_eq!(s.top_helpers[0].user_id, "u1");
        assert_eq!(s.messages_total, 18);
        assert_eq!(s.joins, 3);
        assert_eq!(s.leaves, 1);
        assert_eq!(s.voice_seconds_total, 10800);
        assert_eq!(s.top_voice[0].user_id, "u2");
        assert_eq!(s.top_messagers[0].user_id, "u2");
        assert_eq!(s.top_messagers[0].count, 10);
        assert_eq!(s.top_messagers[1].user_id, "u1");
        assert_eq!(s.top_messagers[1].count, 8);
        assert_eq!(s.top_channels[0].channel_id, "c2");
        assert_eq!(s.top_channels[0].count, 10);
    }

    #[test]
    fn top_n_stable_order() {
        let mut m = BTreeMap::new();
        m.insert("b".into(), 5u64);
        m.insert("a".into(), 5u64);
        m.insert("c".into(), 1u64);
        let t = top_n_from_map(&m, 2);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].0, "a"); // same count, id asc
        assert_eq!(t[1].0, "b");
    }

    #[test]
    fn channel_and_role_ignore() {
        let c = CommunityInsightsConfig {
            ignore_channel_ids: vec!["x".into()],
            ignore_role_ids: vec!["r1".into()],
            ..Default::default()
        };
        assert!(c.is_channel_ignored("x"));
        assert!(!c.is_channel_ignored("y"));
        assert!(c.is_role_ignored(["r1", "r2"]));
        assert!(!c.is_role_ignored(["r2"]));
    }
}
