//! Public API moderation actions — platform-aware host enforcement.
//!
//! Used by `POST /api/v1/servers/:guild/actions/{action}`. Records Cases and
//! best-effort mod-log posts. Discord uses the bot token (serenity Http);
//! Telegram uses the Bot API (mute / kick / ban); Slack uses chat + kick.

use std::time::Duration;

use airforce_modbot_core::{CaseAction, ModConfig, EVENT_CASE};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use serenity::all::{EditMember, GuildId, Http, Timestamp, UserId};

use crate::store::RedbStore;

#[derive(Debug, Deserialize)]
pub struct ActionBody {
    /// Target user / member id (Discord snowflake, Telegram numeric id, Slack `U…`).
    pub user_id: String,
    #[serde(default)]
    pub reason: String,
    /// Timeout / mute duration in minutes (default 10).
    #[serde(default)]
    pub minutes: Option<u32>,
    /// Ban: optional message-history purge days 0..=7 (Discord only).
    #[serde(default)]
    pub delete_message_days: Option<u8>,
}

#[derive(Debug)]
pub struct ActionResult {
    pub case_id: u64,
    pub action: String,
    pub platform: &'static str,
    pub applied: bool,
    pub detail: String,
}

/// Supported action names (path segment, case-insensitive).
pub fn parse_action(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "note" => Some("note"),
        "warn" => Some("warn"),
        "timeout" | "mute" => Some("timeout"),
        "kick" => Some("kick"),
        "ban" => Some("ban"),
        "unban" => Some("unban"),
        "unjail" => Some("unjail"),
        _ => None,
    }
}

pub async fn execute(
    store: &RedbStore,
    discord_token: &str,
    tg_token: &str,
    slack: Option<&crate::slack::SlackRuntime>,
    guild: &str,
    action: &str,
    actor: &str,
    body: &ActionBody,
) -> Result<ActionResult, String> {
    let uid = body.user_id.trim();
    if uid.is_empty() {
        return Err("user_id is required".into());
    }
    if uid.chars().count() > 64 {
        return Err("user_id too long".into());
    }
    let reason = body.reason.trim();
    if reason.chars().count() > 1000 {
        return Err("reason max 1000 characters".into());
    }
    let reason = if reason.is_empty() { "—" } else { reason };

    if guild.starts_with("tg:") {
        return execute_telegram(
            store,
            tg_token,
            guild,
            action,
            actor,
            uid,
            reason,
            body.minutes,
        )
        .await;
    }
    if guild.starts_with("slack:") {
        return execute_slack(
            store,
            slack,
            guild,
            action,
            actor,
            uid,
            reason,
            body.minutes,
        )
        .await;
    }
    execute_discord(
        store,
        discord_token,
        guild,
        action,
        actor,
        uid,
        reason,
        body.minutes,
        body.delete_message_days,
    )
    .await
}

async fn record_case(
    store: &RedbStore,
    guild: &str,
    user: &str,
    actor: &str,
    action: CaseAction,
    reason: &str,
    duration_secs: Option<u64>,
) -> u64 {
    store
        .add_case(
            guild,
            user,
            actor,
            action,
            reason,
            Utc::now().timestamp(),
            duration_secs,
        )
        .unwrap_or(0)
}

fn emit_case(
    store: &RedbStore,
    guild: &str,
    case_id: u64,
    action: CaseAction,
    user: &str,
    actor: &str,
    reason: &str,
    duration_secs: Option<u64>,
) {
    if case_id == 0 {
        return;
    }
    crate::webhooks_out::emit(
        store,
        guild,
        EVENT_CASE,
        json!({
            "case_id": case_id,
            "action": action.label(),
            "user_id": user,
            "mod_id": actor,
            "reason": reason,
            "duration_secs": duration_secs,
        }),
    );
}

async fn post_modlog_discord(
    http: &Http,
    store: &RedbStore,
    guild: &str,
    case_id: u64,
    action: CaseAction,
    user: &str,
    actor: &str,
    reason: &str,
    duration_secs: Option<u64>,
) {
    if case_id == 0 {
        return;
    }
    let mc = ModConfig::load_for_guild(store, guild);
    let Ok(chan) = mc.mod_log_channel_id.trim().parse::<u64>() else {
        return;
    };
    let mut desc = format!(
        "**Case #{case_id} · {}**\nUser: `{user}` · Moderator: `{actor}`\nReason: {reason}",
        action.label()
    );
    if let Some(d) = duration_secs {
        desc.push_str(&format!("\nDuration: {} min", d / 60));
    }
    let _ = serenity::all::ChannelId::new(chan).say(http, desc).await;
}

async fn execute_discord(
    store: &RedbStore,
    token: &str,
    guild: &str,
    action: &str,
    actor: &str,
    uid: &str,
    reason: &str,
    minutes: Option<u32>,
    delete_message_days: Option<u8>,
) -> Result<ActionResult, String> {
    let gid: u64 = guild
        .parse()
        .map_err(|_| "invalid Discord guild id".to_string())?;
    let user_n: u64 = uid
        .parse()
        .map_err(|_| "user_id must be a Discord snowflake".to_string())?;
    let guild_id = GuildId::new(gid);
    let user_id = UserId::new(user_n);
    let http = Http::new(token);

    let (case_action, applied, detail, duration_secs) = match action {
        "note" => (
            CaseAction::Note,
            true,
            "case note recorded".to_string(),
            None,
        ),
        "warn" => (CaseAction::Warn, true, "warn recorded".to_string(), None),
        "timeout" => {
            let minutes = minutes.unwrap_or(10).clamp(1, 40_320);
            let until = Utc::now().timestamp() + minutes as i64 * 60;
            let ts = Timestamp::from_unix_timestamp(until).map_err(|e| e.to_string())?;
            guild_id
                .edit_member(
                    &http,
                    user_id,
                    EditMember::new()
                        .disable_communication_until_datetime(ts)
                        .audit_log_reason(reason),
                )
                .await
                .map_err(|e| format!("timeout failed: {e}"))?;
            (
                CaseAction::Timeout,
                true,
                format!("timed out for {minutes}m"),
                Some(minutes as u64 * 60),
            )
        }
        "kick" => {
            guild_id
                .kick_with_reason(&http, user_id, reason)
                .await
                .map_err(|e| format!("kick failed: {e}"))?;
            (CaseAction::Kick, true, "kicked".into(), None)
        }
        "ban" => {
            let days = delete_message_days.unwrap_or(0).min(7);
            guild_id
                .ban_with_reason(&http, user_id, days, reason)
                .await
                .map_err(|e| format!("ban failed: {e}"))?;
            (
                CaseAction::Ban,
                true,
                format!("banned (delete_message_days={days})"),
                None,
            )
        }
        "unban" => {
            guild_id
                .unban(&http, user_id)
                .await
                .map_err(|e| format!("unban failed: {e}"))?;
            (CaseAction::Note, true, "unbanned".into(), None)
        }
        "unjail" => {
            let uid = user_id.get().to_string();
            let rec = store.get_jail_in(guild, &uid);
            store
                .remove_jail_in(guild, &uid)
                .map_err(|e| format!("clear jail record: {e}"))?;
            if let Some(rec) = rec {
                let roles: Vec<serenity::all::RoleId> = rec
                    .prior_roles
                    .iter()
                    .filter_map(|s| s.parse::<u64>().ok())
                    .map(serenity::all::RoleId::new)
                    .collect();
                let _ = guild_id
                    .edit_member(
                        &http,
                        user_id,
                        EditMember::new().roles(roles).audit_log_reason("unjail"),
                    )
                    .await;
            }
            (CaseAction::Unjail, true, "unjailed".into(), None)
        }
        _ => return Err("unknown action".into()),
    };

    let case_id = record_case(store, guild, uid, actor, case_action, reason, duration_secs).await;
    post_modlog_discord(
        &http,
        store,
        guild,
        case_id,
        case_action,
        uid,
        actor,
        reason,
        duration_secs,
    )
    .await;
    emit_case(
        store,
        guild,
        case_id,
        case_action,
        uid,
        actor,
        reason,
        duration_secs,
    );

    Ok(ActionResult {
        case_id,
        action: action.to_string(),
        platform: "discord",
        applied,
        detail,
    })
}

async fn execute_telegram(
    store: &RedbStore,
    tg_token: &str,
    guild: &str,
    action: &str,
    actor: &str,
    uid: &str,
    reason: &str,
    minutes: Option<u32>,
) -> Result<ActionResult, String> {
    let chat_id: i64 = guild
        .strip_prefix("tg:")
        .ok_or_else(|| "invalid telegram guild key".to_string())?
        .parse()
        .map_err(|_| "invalid telegram chat id".to_string())?;
    let user_id: i64 = uid
        .parse()
        .map_err(|_| "user_id must be a Telegram numeric id".to_string())?;
    if tg_token.trim().is_empty() {
        return Err("Telegram bot token not configured on this host".into());
    }

    let client = reqwest::Client::new();
    let base = format!("https://api.telegram.org/bot{}", tg_token.trim());

    let (case_action, applied, detail, duration_secs) = match action {
        "note" | "warn" => {
            let ca = if action == "warn" {
                CaseAction::Warn
            } else {
                CaseAction::Note
            };
            (
                ca,
                true,
                format!("{action} recorded (Telegram has no separate warn UX)"),
                None,
            )
        }
        "timeout" | "mute" => {
            let minutes = minutes.unwrap_or(10).clamp(1, 40_320);
            let until = Utc::now().timestamp() + minutes as i64 * 60;
            let body = json!({
                "chat_id": chat_id,
                "user_id": user_id,
                "permissions": {
                    "can_send_messages": false,
                    "can_send_audios": false,
                    "can_send_documents": false,
                    "can_send_photos": false,
                    "can_send_videos": false,
                    "can_send_video_notes": false,
                    "can_send_voice_notes": false,
                    "can_send_polls": false,
                    "can_send_other_messages": false,
                    "can_add_web_page_previews": false,
                },
                "until_date": until,
            });
            tg_call(&client, &base, "restrictChatMember", &body).await?;
            (
                CaseAction::Timeout,
                true,
                format!("muted for {minutes}m"),
                Some(minutes as u64 * 60),
            )
        }
        "kick" => {
            // ban + unban = kick from group
            let ban = json!({ "chat_id": chat_id, "user_id": user_id });
            tg_call(&client, &base, "banChatMember", &ban).await?;
            let _ = tg_call(
                &client,
                &base,
                "unbanChatMember",
                &json!({
                    "chat_id": chat_id,
                    "user_id": user_id,
                    "only_if_banned": true,
                }),
            )
            .await;
            (CaseAction::Kick, true, "kicked (ban+unban)".into(), None)
        }
        "ban" => {
            let body = json!({ "chat_id": chat_id, "user_id": user_id });
            tg_call(&client, &base, "banChatMember", &body).await?;
            (CaseAction::Ban, true, "banned from chat".into(), None)
        }
        "unban" => {
            tg_call(
                &client,
                &base,
                "unbanChatMember",
                &json!({
                    "chat_id": chat_id,
                    "user_id": user_id,
                    "only_if_banned": true,
                }),
            )
            .await?;
            (CaseAction::Note, true, "unbanned".into(), None)
        }
        "unjail" => {
            // Lift permanent mute: restore default permissions
            tg_call(
                &client,
                &base,
                "restrictChatMember",
                &json!({
                    "chat_id": chat_id,
                    "user_id": user_id,
                    "permissions": {
                        "can_send_messages": true,
                        "can_send_audios": true,
                        "can_send_documents": true,
                        "can_send_photos": true,
                        "can_send_videos": true,
                        "can_send_video_notes": true,
                        "can_send_voice_notes": true,
                        "can_send_polls": true,
                        "can_send_other_messages": true,
                        "can_add_web_page_previews": true,
                    },
                }),
            )
            .await?;
            (CaseAction::Unjail, true, "mute lifted".into(), None)
        }
        _ => return Err("unknown action".into()),
    };

    let case_id = record_case(store, guild, uid, actor, case_action, reason, duration_secs).await;
    // Mod-log as plain message to configured chat id
    if case_id > 0 {
        let mc = ModConfig::load_for_guild(store, guild);
        if let Ok(log_ch) = mc.mod_log_channel_id.trim().parse::<i64>() {
            let text = format!(
                "Case #{case_id} · {} · user {uid}\nby {actor}\n{reason}",
                case_action.label()
            );
            let _ = client
                .post(format!("{base}/sendMessage"))
                .json(&json!({ "chat_id": log_ch, "text": text }))
                .timeout(Duration::from_secs(15))
                .send()
                .await;
        }
    }
    emit_case(
        store,
        guild,
        case_id,
        case_action,
        uid,
        actor,
        reason,
        duration_secs,
    );

    Ok(ActionResult {
        case_id,
        action: action.to_string(),
        platform: "telegram",
        applied,
        detail,
    })
}

async fn tg_call(
    client: &reqwest::Client,
    base: &str,
    method: &str,
    body: &Value,
) -> Result<(), String> {
    let res = client
        .post(format!("{base}/{method}"))
        .json(body)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(crate::telegram::sanitize_reqwest_error)?;
    let v: Value = res
        .json()
        .await
        .map_err(crate::telegram::sanitize_reqwest_error)?;
    if v.get("ok").and_then(|o| o.as_bool()) != Some(true) {
        let err = v
            .get("description")
            .and_then(|d| d.as_str())
            .unwrap_or("telegram api error");
        return Err(err.into());
    }
    Ok(())
}

async fn execute_slack(
    store: &RedbStore,
    slack: Option<&crate::slack::SlackRuntime>,
    guild: &str,
    action: &str,
    actor: &str,
    uid: &str,
    reason: &str,
    minutes: Option<u32>,
) -> Result<ActionResult, String> {
    let Some(rt) = slack else {
        return Err("Slack is not enabled on this host".into());
    };
    let _ = minutes; // Slack has no timed mute API comparable to Discord timeout
    let team = guild.strip_prefix("slack:").unwrap_or("");
    let _token = rt.token_for(team); // multi-install aware (mod-log posts use post_channel_text with token_for_guild)

    let (case_action, applied, detail, duration_secs) = match action {
        "note" | "warn" => {
            let ca = if action == "warn" {
                CaseAction::Warn
            } else {
                CaseAction::Note
            };
            // Post ephemeral-style staff note via mod-log only
            (ca, true, format!("{action} recorded"), None)
        }
        "timeout" | "mute" | "kick" => {
            // Best-effort: kick from mod-log channel is not enough; document as note + kick from...
            // We only kick when a channel is provided — without channel id Slack kick needs a channel.
            // Record as kick case and leave applied=false with guidance if we can't kick workspace-wide.
            (
                CaseAction::Kick,
                false,
                "Slack has no workspace kick from API alone — case recorded; remove the user in Slack admin or kick from channels via bot when in-channel".into(),
                None,
            )
        }
        "ban" | "unban" | "unjail" => {
            return Err(
                "ban/unban/unjail are not supported on Slack via this API (use workspace admin)."
                    .into(),
            );
        }
        _ => return Err("unknown action".into()),
    };

    let case_id = record_case(store, guild, uid, actor, case_action, reason, duration_secs).await;
    if case_id > 0 {
        let mc = ModConfig::load_for_guild(store, guild);
        let ch = mc.mod_log_channel_id.trim();
        if !ch.is_empty() {
            let text = format!(
                "*Case #{case_id}* · {} · <@{uid}>\nby `{actor}`\n{reason}",
                case_action.label()
            );
            let _ = crate::slack::post_channel_text_for_guild(rt, guild, ch, &text).await;
        }
    }
    emit_case(
        store,
        guild,
        case_id,
        case_action,
        uid,
        actor,
        reason,
        duration_secs,
    );

    Ok(ActionResult {
        case_id,
        action: action.to_string(),
        platform: "slack",
        applied,
        detail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_names() {
        assert_eq!(parse_action("NOTE"), Some("note"));
        assert_eq!(parse_action("mute"), Some("timeout"));
        assert_eq!(parse_action("timeout"), Some("timeout"));
        assert_eq!(parse_action("ban"), Some("ban"));
        assert_eq!(parse_action("unjail"), Some("unjail"));
        assert_eq!(parse_action("unban"), Some("unban"));
        assert!(parse_action("explode").is_none());
    }

    #[tokio::test]
    async fn tg_call_errors_never_leak_the_bot_token() {
        use crate::telegram::test_support::{
            loopback_client, spawn_bad_json_listener, spawn_closing_listener,
        };

        let secret_token = "0000:synthetic-action-token-sentinel";
        let client = loopback_client();

        let (close_addr, close_server) = spawn_closing_listener().await;
        let close_base = format!("http://{close_addr}/bot{secret_token}");
        let transport_err = tg_call(&client, &close_base, "banChatMember", &json!({}))
            .await
            .expect_err("closing listener drops connection without a response");
        assert!(
            !transport_err.contains(secret_token),
            "tg_call transport error must not leak token: {transport_err}"
        );
        close_server.abort();

        let (json_addr, json_server) = spawn_bad_json_listener().await;
        let json_base = format!("http://{json_addr}/bot{secret_token}");
        let json_err = tg_call(&client, &json_base, "banChatMember", &json!({}))
            .await
            .expect_err("malformed JSON must fail decode");
        assert!(
            !json_err.contains(secret_token),
            "tg_call bad-json error must not leak token: {json_err}"
        );
        assert!(
            json_err.contains("error decoding response body"),
            "tg_call bad-json case must exercise JSON decoding, got: {json_err}"
        );
        json_server.abort();
    }
}
