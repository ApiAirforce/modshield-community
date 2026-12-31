//! Scheduled / recurring messages — the host side: a small clock that reposts.
//!
//! The [`airforce_modbot_core::ScheduledMessagesConfig`] core holds the per-guild
//! timers and the "is this due?" math; this poller supplies the clock and the
//! posting the core can't. It runs next to the gateway (spawned from `main`),
//! polling once a minute so a 1-minute timer is honoured and longer ones fire
//! within a minute of their mark. Posts to Discord, Telegram, or Slack — same
//! delivery model as the social-alerts poller. It never blocks moderation.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serenity::all::{ChannelId, Http};

use airforce_modbot_core::scheduled::CONFIG_BLOB_KEY;
use airforce_modbot_core::{ScheduledMessage, ScheduledMessagesConfig};

use crate::store::RedbStore;

/// Poll once a minute — the finest timer we allow — so cadence is accurate to
/// within a minute without being a chatty caller.
const POLL_INTERVAL: Duration = Duration::from_secs(60);

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Spawn point: forever, post any scheduled message that has come due.
pub async fn run_poller(
    store: Arc<RedbStore>,
    http: Arc<Http>,
    tg_token: Option<String>,
    slack: Option<crate::slack::SlackRuntime>,
) {
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        let now = now_unix();
        for (guild, json) in store.configs_with_suffix(CONFIG_BLOB_KEY) {
            let cfg: ScheduledMessagesConfig = match serde_json::from_str(&json) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.enabled {
                continue;
            }
            let premium = store.guild_has_premium(&guild, now);
            let max_m = if premium {
                crate::billing::PREMIUM_SCHEDULED_MESSAGES
            } else {
                crate::billing::FREE_SCHEDULED_MESSAGES
            };
            for m in cfg.messages.iter().take(max_m) {
                let key = m.key();
                let last = store.sched_last_run(&guild, &key);
                if !m.due(last, now) {
                    // Recurring only: never seen → seed silently so it fires one
                    // interval from now (not instantly). One-shots must NOT be
                    // seeded — they wait for `once_at_unix`.
                    if last.is_none() && !m.is_oneshot() {
                        let _ = store.set_sched_last_run(&guild, &key, now);
                    }
                    continue;
                }
                // Record before posting so a transient failure doesn't double-fire.
                let _ = store.set_sched_last_run(&guild, &key, now);
                post(&http, tg_token.as_deref(), slack.as_ref(), &guild, m).await;
            }
        }
    }
}

/// Post to Discord, Telegram, or Slack (`slack:TEAM` + channel `C…`).
async fn post(
    http: &Http,
    tg_token: Option<&str>,
    slack: Option<&crate::slack::SlackRuntime>,
    guild: &str,
    m: &ScheduledMessage,
) {
    if let Some(guild_chat) = guild.strip_prefix("tg:") {
        let chat_id = if m.channel_id.trim().is_empty() {
            guild_chat
        } else {
            m.channel_id.trim()
        };
        if let Some(token) = tg_token {
            let url = format!("https://api.telegram.org/bot{token}/sendMessage");
            let _ = reqwest::Client::new()
                .post(&url)
                .json(&serde_json::json!({ "chat_id": chat_id, "text": m.text }))
                .send()
                .await;
        }
    } else if guild.starts_with("slack:") {
        let ch = m.channel_id.trim();
        if !ch.is_empty() {
            if let Some(rt) = slack {
                let _ = crate::slack::post_channel_text_for_guild(rt, guild, ch, &m.text).await;
            }
        }
    } else if let Ok(id) = m.channel_id.trim().parse::<u64>() {
        let _ = ChannelId::new(id).say(http, &m.text).await;
    }
}
