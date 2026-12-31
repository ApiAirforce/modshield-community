//! Server onboarding checklist — pure progress scoring from config flags.
//!
//! Host fills booleans from live config; this ranks what's still missing.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChecklistItem {
    pub id: &'static str,
    pub label: &'static str,
    pub ok: bool,
    pub hint: &'static str,
}

/// Inputs the host derives from stored config (and optional Discord presence).
#[derive(Debug, Clone, Default)]
pub struct OnboardingSnapshot {
    pub is_discord: bool,
    pub mod_log_set: bool,
    pub link_filter_on: bool,
    pub flood_on: bool,
    pub automod_on: bool,
    pub jail_on: bool,
    pub antinuke_on: bool,
    pub verification_on: bool,
    pub threat_urls_on: bool,
    pub reports_on: bool,
    /// True when a structure snapshot exists (Discord).
    pub has_structure_snapshot: bool,
    pub webhooks_on: bool,
}

/// Build ordered checklist items from a snapshot.
pub fn checklist(s: &OnboardingSnapshot) -> Vec<ChecklistItem> {
    let mut items = vec![
        ChecklistItem {
            id: "mod_log",
            label: "Mod-log channel",
            ok: s.mod_log_set,
            hint: "Settings → Mod-log & escalation → set the log channel so actions are visible.",
        },
        ChecklistItem {
            id: "link_filter",
            label: "Link filter enabled",
            ok: s.link_filter_on,
            hint: "Turn on Link filter and whitelist domains you trust.",
        },
        ChecklistItem {
            id: "flood",
            label: "Flood / raid filter enabled",
            ok: s.flood_on,
            hint: "Enable Flood filter for burst and cross-channel spam.",
        },
        ChecklistItem {
            id: "automod",
            label: "Content automod enabled",
            ok: s.automod_on,
            hint: "Enable Automod for blocklist, caps, mentions, and attachments.",
        },
        ChecklistItem {
            id: "threat_urls",
            label: "Threat-URL intel",
            ok: s.threat_urls_on,
            hint: "Enable Threat-URL intel to catch phishing lookalikes.",
        },
        ChecklistItem {
            id: "reports",
            label: "Member reports",
            ok: s.reports_on,
            hint: "Enable /report (or !report) and set a staff channel.",
        },
    ];
    // Role jail, anti-nuke, verification, structure recovery are Discord-only.
    if s.is_discord {
        items.push(ChecklistItem {
            id: "jail",
            label: "Jail configured",
            ok: s.jail_on,
            hint: "Enable Jail and set the jail role (and channel if you use one).",
        });
        items.push(ChecklistItem {
            id: "antinuke",
            label: "Anti-nuke enabled",
            ok: s.antinuke_on,
            hint: "Enable Anti-nuke; Premium can add auto structure snapshots.",
        });
        items.push(ChecklistItem {
            id: "verification",
            label: "Verification gate (optional)",
            ok: s.verification_on,
            hint: "Optional: reaction verification for new members.",
        });
        items.push(ChecklistItem {
            id: "structure_snapshot",
            label: "Structure snapshot taken",
            ok: s.has_structure_snapshot,
            hint: "Settings → Structure recovery → Take snapshot (or Premium auto_snapshot).",
        });
    }
    items.push(ChecklistItem {
        id: "webhooks",
        label: "Outbound webhooks (optional)",
        ok: s.webhooks_on,
        hint: "Optional: POST case/report/threat events to your automation stack.",
    });
    items
}

pub fn score(items: &[ChecklistItem]) -> (usize, usize) {
    let total = items.len();
    let ok = items.iter().filter(|i| i.ok).count();
    (ok, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_scores_low() {
        let items = checklist(&OnboardingSnapshot {
            is_discord: true,
            ..Default::default()
        });
        let (ok, total) = score(&items);
        assert_eq!(ok, 0);
        assert!(total >= 8);
    }

    #[test]
    fn partial_progress() {
        let items = checklist(&OnboardingSnapshot {
            is_discord: true,
            mod_log_set: true,
            link_filter_on: true,
            ..Default::default()
        });
        let (ok, _) = score(&items);
        assert_eq!(ok, 2);
    }

    #[test]
    fn non_discord_includes_threat_reports_skips_jail_antinuke() {
        let items = checklist(&OnboardingSnapshot {
            is_discord: false,
            ..Default::default()
        });
        let ids: Vec<&str> = items.iter().map(|i| i.id).collect();
        assert!(ids.contains(&"threat_urls"));
        assert!(ids.contains(&"reports"));
        assert!(ids.contains(&"webhooks"));
        assert!(!ids.contains(&"jail"));
        assert!(!ids.contains(&"antinuke"));
        assert!(!ids.contains(&"structure_snapshot"));
    }
}
