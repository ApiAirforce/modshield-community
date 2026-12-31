//! Guild moderation insights — pure aggregation over cases (and optional counts).
//!
//! The host loads cases/strikes/jails from storage; this module only summarizes
//! so unit tests do not need redb.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cases::Case;

/// Rolling window summary for a guild's mod activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildInsights {
    pub days: u32,
    pub window_start_unix: i64,
    pub cases_total: u64,
    pub cases_in_window: u64,
    /// Counts keyed by `CaseAction` label (Warn, Ban, …).
    pub by_action: BTreeMap<String, u64>,
    /// Top moderators (or AutoMod) by case count in the window.
    pub top_moderators: Vec<ModeratorStat>,
    pub automated_cases: u64,
    pub human_cases: u64,
    pub active_strikes: u64,
    pub active_jails: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeratorStat {
    pub mod_id: String,
    pub cases: u64,
}

/// Build insights from pre-loaded rows.
///
/// `cases` should be newest-first or unsorted; filtering is by `created_unix`.
/// `active_strikes` / `active_jails` are host-supplied counts (already scoped).
pub fn summarize_guild_activity(
    cases: &[Case],
    now_unix: i64,
    days: u32,
    active_strikes: u64,
    active_jails: u64,
) -> GuildInsights {
    let days = days.clamp(1, 90);
    let window_secs = i64::from(days) * 86_400;
    let window_start = now_unix.saturating_sub(window_secs);

    let mut by_action: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_mod: BTreeMap<String, u64> = BTreeMap::new();
    let mut cases_in_window = 0u64;
    let mut automated = 0u64;
    let mut human = 0u64;

    for c in cases {
        if c.created_unix < window_start {
            continue;
        }
        cases_in_window += 1;
        *by_action.entry(c.action.label().to_string()).or_insert(0) += 1;
        *by_mod.entry(c.mod_id.clone()).or_insert(0) += 1;
        if is_automated_mod(&c.mod_id) {
            automated += 1;
        } else {
            human += 1;
        }
    }

    let mut top: Vec<ModeratorStat> = by_mod
        .into_iter()
        .map(|(mod_id, cases)| ModeratorStat { mod_id, cases })
        .collect();
    top.sort_by(|a, b| b.cases.cmp(&a.cases).then_with(|| a.mod_id.cmp(&b.mod_id)));
    top.truncate(10);

    GuildInsights {
        days,
        window_start_unix: window_start,
        cases_total: cases.len() as u64,
        cases_in_window,
        by_action,
        top_moderators: top,
        automated_cases: automated,
        human_cases: human,
        active_strikes,
        active_jails,
    }
}

fn is_automated_mod(mod_id: &str) -> bool {
    let m = mod_id.trim();
    m.eq_ignore_ascii_case("automod")
        || m.eq_ignore_ascii_case("system")
        || m.starts_with("filter:")
        || m.eq_ignore_ascii_case("ai")
        || m.eq_ignore_ascii_case("link_filter")
        || m.eq_ignore_ascii_case("flood_filter")
}

/// Convenience for tests / docs: action distribution as percent of window cases.
pub fn action_share(insights: &GuildInsights) -> BTreeMap<String, u32> {
    let total = insights.cases_in_window.max(1);
    insights
        .by_action
        .iter()
        .map(|(k, &n)| (k.clone(), ((n * 100) / total) as u32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::CaseAction;

    fn case(id: u64, action: CaseAction, mod_id: &str, created: i64) -> Case {
        Case {
            id,
            guild_id: "g1".into(),
            user_id: "u1".into(),
            mod_id: mod_id.into(),
            action,
            reason: "t".into(),
            created_unix: created,
            duration_secs: None,
            status: Default::default(),
            notes: String::new(),
            assignee_id: String::new(),
            updated_unix: 0,
        }
    }

    #[test]
    fn window_filters_old_cases() {
        let now = 1_000_000;
        let cases = vec![
            case(1, CaseAction::Warn, "modA", now - 100),
            case(2, CaseAction::Ban, "AutoMod", now - 100),
            case(3, CaseAction::Kick, "modB", now - 10 * 86_400), // outside 7d
        ];
        let s = summarize_guild_activity(&cases, now, 7, 2, 1);
        assert_eq!(s.cases_total, 3);
        assert_eq!(s.cases_in_window, 2);
        assert_eq!(s.by_action.get("Warn"), Some(&1));
        assert_eq!(s.by_action.get("Ban"), Some(&1));
        assert_eq!(s.automated_cases, 1);
        assert_eq!(s.human_cases, 1);
        assert_eq!(s.active_strikes, 2);
        assert_eq!(s.active_jails, 1);
        assert_eq!(s.top_moderators.len(), 2);
    }
}
