//! Scheduled / recurring messages — the pure, platform-agnostic config core.
//!
//! A "timer": post a fixed message to a channel every N minutes (a bump
//! reminder, recurring rules notice, event ping …). Same per-guild config-blob
//! shape as every plugin, **off by default**. The core owns only the config and
//! the "is this one due?" math; the actual clock/posting is a **host** concern —
//! the bot runs it on the same low-frequency poller as social alerts. Works on
//! Discord and Telegram (a Telegram guild is the `tg:<chat>` key, like elsewhere).

use serde::{Deserialize, Serialize};

/// Config-blob key for scheduled messages.
pub const CONFIG_BLOB_KEY: &str = "scheduled_messages_config";

fn d_interval() -> u64 {
    60
}

/// One scheduled post — either recurring (`interval_minutes`) or one-shot
/// (`once_at_unix > 0`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScheduledMessage {
    /// Where to post. On Discord a channel id; on Telegram a chat id (empty =
    /// the group the config belongs to).
    #[serde(default)]
    pub channel_id: String,
    /// The message to post (plain text).
    pub text: String,
    /// How often to post, in minutes. Default 60. Ignored when `once_at_unix > 0`.
    #[serde(default = "d_interval")]
    pub interval_minutes: u64,
    /// When > 0, fire **once** at this unix timestamp (and never again). Recurring
    /// cadence is ignored. Default 0 = recurring timer.
    #[serde(default)]
    pub once_at_unix: i64,
}

impl ScheduledMessage {
    /// One-shot (fire-once) timer, as opposed to a recurring interval.
    pub fn is_oneshot(&self) -> bool {
        self.once_at_unix > 0
    }

    /// Stable per-message key for the last-run store. Includes a short digest of
    /// the text so editing a timer's content restarts its clock (re-seeds) rather
    /// than silently inheriting the old cadence.
    pub fn key(&self) -> String {
        let head: String = self.text.chars().take(24).collect();
        if self.is_oneshot() {
            format!(
                "{}:once:{}:{}",
                self.channel_id.trim(),
                self.once_at_unix,
                head
            )
        } else {
            format!(
                "{}:{}:{}",
                self.channel_id.trim(),
                self.interval_minutes,
                head
            )
        }
    }

    /// Is this message due to post now?
    ///
    /// **Recurring:** `last_run_unix == None` seeds silently (returns `false`) so
    /// a timer added today doesn't fire instantly — it fires one full interval
    /// later. Afterwards it's due once the interval has elapsed.
    ///
    /// **One-shot:** due when `now >= once_at_unix` and it has never fired
    /// (`last_run` is `None`). After firing, never due again.
    pub fn due(&self, last_run_unix: Option<i64>, now: i64) -> bool {
        if self.is_oneshot() {
            return last_run_unix.is_none() && now >= self.once_at_unix;
        }
        match last_run_unix {
            None => false,
            Some(t) => now.saturating_sub(t) >= (self.interval_minutes as i64).saturating_mul(60),
        }
    }
}

/// Per-guild scheduled-message settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScheduledMessagesConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    #[serde(default)]
    pub messages: Vec<ScheduledMessage>,
}

impl Default for ScheduledMessagesConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            messages: Vec::new(),
        }
    }
}

impl ScheduledMessagesConfig {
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
            return Err("guild_id is required when scheduled messages are enabled".into());
        }
        if self.messages.len() > 50 {
            return Err("scheduled messages capped at 50 entries".into());
        }
        for m in &self.messages {
            if m.text.trim().is_empty() {
                return Err("a scheduled message has empty text".into());
            }
            if m.text.chars().count() > 2000 {
                return Err("a scheduled message is too long (max 2000 chars)".into());
            }
            if m.is_oneshot() {
                // once_at_unix already > 0 by definition of is_oneshot
                continue;
            }
            // 1 minute … 28 days. A sub-minute timer would just fire every poll
            // tick; a 0 would divide the cadence to "always".
            if m.interval_minutes < 1 || m.interval_minutes > 40_320 {
                return Err("interval_minutes must be between 1 and 40320 (28 days)".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(interval: u64) -> ScheduledMessage {
        ScheduledMessage {
            channel_id: "123".into(),
            text: "bump!".into(),
            interval_minutes: interval,
            once_at_unix: 0,
        }
    }

    #[test]
    fn first_sight_seeds_silently_then_fires_after_interval() {
        let m = msg(60);
        // never run → not due (seed this tick, fire next interval)
        assert!(!m.due(None, 1_000_000));
        // 59 min later → not yet
        assert!(!m.due(Some(1_000_000), 1_000_000 + 59 * 60));
        // 60 min later → due
        assert!(m.due(Some(1_000_000), 1_000_000 + 60 * 60));
    }

    #[test]
    fn oneshot_fires_once_at_timestamp() {
        let m = ScheduledMessage {
            channel_id: "1".into(),
            text: "event!".into(),
            interval_minutes: 60,
            once_at_unix: 1_000_000,
        };
        assert!(m.is_oneshot());
        assert!(!m.due(None, 999_999));
        assert!(m.due(None, 1_000_000));
        // already fired
        assert!(!m.due(Some(1_000_000), 2_000_000));
    }

    #[test]
    fn key_changes_with_text_and_interval() {
        let a = ScheduledMessage {
            channel_id: "1".into(),
            text: "hi".into(),
            interval_minutes: 60,
            once_at_unix: 0,
        };
        let b = ScheduledMessage {
            channel_id: "1".into(),
            text: "bye".into(),
            interval_minutes: 60,
            once_at_unix: 0,
        };
        let c = ScheduledMessage {
            channel_id: "1".into(),
            text: "hi".into(),
            interval_minutes: 30,
            once_at_unix: 0,
        };
        let d = ScheduledMessage {
            channel_id: "1".into(),
            text: "hi".into(),
            interval_minutes: 60,
            once_at_unix: 99,
        };
        assert_ne!(a.key(), b.key());
        assert_ne!(a.key(), c.key());
        assert_ne!(a.key(), d.key());
        assert_eq!(a.key(), a.key());
    }

    #[test]
    fn validate_bounds() {
        let ok = ScheduledMessagesConfig {
            enabled: true,
            guild_id: "g".into(),
            messages: vec![msg(120)],
        };
        assert!(ok.validate().is_ok());
        let no_guild = ScheduledMessagesConfig {
            enabled: true,
            guild_id: String::new(),
            messages: vec![],
        };
        assert!(no_guild.validate().is_err());
        let zero = ScheduledMessagesConfig {
            enabled: true,
            guild_id: "g".into(),
            messages: vec![msg(0)],
        };
        assert!(zero.validate().is_err());
        let empty = ScheduledMessagesConfig {
            enabled: true,
            guild_id: "g".into(),
            messages: vec![ScheduledMessage {
                channel_id: "1".into(),
                text: "  ".into(),
                interval_minutes: 60,
                once_at_unix: 0,
            }],
        };
        assert!(empty.validate().is_err());
        let oneshot = ScheduledMessagesConfig {
            enabled: true,
            guild_id: "g".into(),
            messages: vec![ScheduledMessage {
                channel_id: "1".into(),
                text: "hi".into(),
                interval_minutes: 0, // ignored for oneshot
                once_at_unix: 99,
            }],
        };
        assert!(oneshot.validate().is_ok());
    }
}
