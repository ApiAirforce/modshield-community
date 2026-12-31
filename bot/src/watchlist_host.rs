//! Shared staff-watchlist alerts for Discord-adjacent hosts (Telegram / Slack).
//!
//! Discord uses the same core config via [`crate::handler`]; this module supplies
//! cooldown + alert text so TG/Slack don't reimplement the policy.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use airforce_modbot_core::{WatchlistConfig, EVENT_WATCH};

use crate::store::RedbStore;

/// 5 minutes between alerts per (guild, user, kind).
const COOLDOWN_SECS: i64 = 300;

/// If this user is watched and the kind is enabled and cooldown allows, return
/// `(alert_channel_id, human line, reason)`.
pub fn take_alert(
    store: &RedbStore,
    guild: &str,
    user_id: &str,
    kind: &str,
    channel_label: Option<&str>,
) -> Option<(String, String, String)> {
    let cfg = WatchlistConfig::load_for_guild(store, guild);
    let entry = cfg.entry(user_id)?;
    if kind == "join" && !cfg.alert_on_join {
        return None;
    }
    if kind == "message" && !cfg.alert_on_message {
        return None;
    }
    let alert_ch = cfg.alert_channel_id.trim();
    if alert_ch.is_empty() {
        return None;
    }
    if !cooldown_ok(guild, user_id, kind) {
        return None;
    }
    let reason = if entry.reason.is_empty() {
        "no reason".to_string()
    } else {
        entry.reason.clone()
    };
    let ch_txt = channel_label
        .filter(|c| !c.is_empty())
        .map(|c| format!(" in {c}"))
        .unwrap_or_default();
    let line = format!("👀 Watchlist · user {user_id} · {kind}{ch_txt}\nReason: {reason}");
    Some((alert_ch.to_string(), line, reason))
}

/// Fire outbound webhook `watch` if configured for the guild.
pub fn emit_webhook(
    store: &RedbStore,
    guild: &str,
    user_id: &str,
    kind: &str,
    reason: &str,
    channel_id: Option<&str>,
) {
    crate::webhooks_out::emit(
        store,
        guild,
        EVENT_WATCH,
        serde_json::json!({
            "user_id": user_id,
            "kind": kind,
            "reason": reason,
            "channel_id": channel_id,
        }),
    );
}

/// Last-fired timestamp per (guild, user, kind) cooldown bucket.
type CooldownMap = Mutex<HashMap<(String, String, String), i64>>;

fn cooldown_ok(guild: &str, user: &str, kind: &str) -> bool {
    static CD: OnceLock<CooldownMap> = OnceLock::new();
    let now = chrono::Utc::now().timestamp();
    let mut map = CD
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let key = (guild.to_string(), user.to_string(), kind.to_string());
    if let Some(until) = map.get(&key) {
        if *until > now {
            return false;
        }
    }
    map.insert(key, now + COOLDOWN_SECS);
    true
}

/// Admin `/watch add|remove|list` against a guild blob (shared by TG + Slack hosts).
pub fn run_watch_command(store: &RedbStore, guild: &str, by: &str, args: &str) -> String {
    use airforce_modbot_core::ModConfig;
    let mut parts = args.splitn(2, char::is_whitespace);
    let sub = parts.next().unwrap_or("").trim().to_lowercase();
    let rest = parts.next().unwrap_or("").trim();
    let mut cfg = WatchlistConfig::load_for_guild(store, guild);
    match sub.as_str() {
        "add" => {
            let mut p = rest.splitn(2, char::is_whitespace);
            let uid = p
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches("<@")
                .trim_end_matches('>')
                .split('|')
                .next()
                .unwrap_or("")
                .trim_start_matches('!')
                .to_string();
            let reason = p.next().unwrap_or("").trim();
            if uid.is_empty() {
                return "Usage: /watch add <user_id> [reason]".into();
            }
            if !cfg.enabled {
                cfg.enabled = true;
            }
            if cfg.alert_channel_id.trim().is_empty() {
                let mc = ModConfig::load_for_guild(store, guild);
                if !mc.mod_log_channel_id.trim().is_empty() {
                    cfg.alert_channel_id = mc.mod_log_channel_id.clone();
                }
            }
            if cfg.alert_channel_id.trim().is_empty() {
                return "Set watchlist alert_channel_id in the dashboard (or a mod-log channel first)."
                    .into();
            }
            let now = chrono::Utc::now().timestamp();
            let fresh = cfg.upsert(&uid, reason, by, now);
            if let Err(e) = cfg.validate() {
                return format!("❌ {e}");
            }
            if let Err(e) = cfg.save_for_guild(store, guild) {
                return format!("❌ save failed: {e}");
            }
            if fresh {
                format!("✅ watching {uid} — staff alerts on join/message")
            } else {
                format!("✅ updated watch on {uid}")
            }
        }
        "remove" => {
            let uid = rest
                .trim()
                .trim_start_matches("<@")
                .trim_end_matches('>')
                .split('|')
                .next()
                .unwrap_or("")
                .trim_start_matches('!')
                .to_string();
            if uid.is_empty() {
                return "Usage: /watch remove <user_id>".into();
            }
            if !cfg.remove(&uid) {
                return format!("{uid} was not on the watchlist");
            }
            if let Err(e) = cfg.save_for_guild(store, guild) {
                return format!("❌ save failed: {e}");
            }
            format!("✅ stopped watching {uid}")
        }
        "list" | "" => {
            if cfg.entries.is_empty() {
                return "Watchlist is empty.".into();
            }
            let lines: Vec<String> = cfg
                .entries
                .iter()
                .map(|e| {
                    format!(
                        "• {} — {} (by {})",
                        e.user_id,
                        if e.reason.is_empty() {
                            "no reason"
                        } else {
                            e.reason.as_str()
                        },
                        e.added_by
                    )
                })
                .collect();
            format!(
                "Watchlist ({}) {}\n{}",
                cfg.entries.len(),
                if cfg.enabled { "· on" } else { "· off" },
                lines.join("\n")
            )
        }
        _ => "Usage: /watch add <user_id> [reason] | remove <user_id> | list".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airforce_modbot_core::WatchlistConfig;

    #[test]
    fn take_alert_requires_enabled_entry_and_channel() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("wlhost-{}-{}.redb", std::process::id(), "t1"));
        let _ = std::fs::remove_file(&path);
        let store = RedbStore::open(path.to_str().unwrap()).unwrap();
        let guild = "tg:-99";
        assert!(take_alert(&store, guild, "1", "message", None).is_none());
        let mut cfg = WatchlistConfig {
            enabled: true,
            guild_id: guild.into(),
            alert_channel_id: "-100".into(),
            ..Default::default()
        };
        cfg.upsert("42", "suspect", "mod", 1);
        cfg.save_for_guild(&store, guild).unwrap();
        let a = take_alert(&store, guild, "42", "message", Some("chat")).unwrap();
        assert_eq!(a.0, "-100");
        assert!(a.1.contains("42"));
        assert!(a.1.contains("suspect"));
        // cooldown blocks immediate second alert
        assert!(take_alert(&store, guild, "42", "message", None).is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn watch_command_add_list_remove() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("wlcmd-{}-{}.redb", std::process::id(), "t2"));
        let _ = std::fs::remove_file(&path);
        let store = RedbStore::open(path.to_str().unwrap()).unwrap();
        let guild = "slack:T1";
        // need alert channel via mod-log fallback
        let mut mc = airforce_modbot_core::ModConfig::load_for_guild(&store, guild);
        mc.mod_log_channel_id = "Cstaff".into();
        mc.save_for_guild(&store, guild).unwrap();
        let r = run_watch_command(&store, guild, "admin", "add U99 sketchy");
        assert!(r.starts_with('✅'), "{r}");
        let list = run_watch_command(&store, guild, "admin", "list");
        assert!(list.contains("U99"));
        let r = run_watch_command(&store, guild, "admin", "remove U99");
        assert!(r.starts_with('✅'), "{r}");
        let _ = std::fs::remove_file(path);
    }
}
