//! Telegram transport — a `getUpdates` long-poll loop. **Private chats** are the
//! assistant surface (the same [`SkillRegistry`] Discord DMs use); **groups /
//! supergroups** run the moderation pipeline in [`crate::telegram_mod`] (the
//! same pure core filters as Discord, enforced with Telegram mechanics). Runs
//! as a sibling tokio task next to the Discord gateway, exactly like the
//! dashboard. Raw Bot API over the already-present reqwest client — no new
//! dependency, no framework.
//!
//! Deep-link contract: Telegram sends `/start <payload>` when a user taps
//! `t.me/<bot>?start=<payload>` — a non-empty payload is routed to the `link`
//! skill, which completes the backend channel verification.

use std::sync::Arc;
use std::time::Duration;

use crate::config::BotConfig;
use crate::skills::{split_command, truncate_reply, SkillCtx, SkillRegistry};
use crate::store::RedbStore;
use crate::telegram_mod::TgModState;

/// Telegram caps messages at 4096 chars; leave headroom.
const TG_REPLY_MAX_CHARS: usize = 4000;
/// Long-poll window; the HTTP timeout must exceed it.
const POLL_SECS: u64 = 50;
/// Timeout for ordinary (non-polling) API calls. Keeping this small matters:
/// the update loop is sequential, so a hung enforcement call stalls moderation
/// for every chat.
const CALL_TIMEOUT_SECS: u64 = 15;
/// `deleteMessages` accepts at most 100 ids per call (Bot API 7.0+).
const BULK_DELETE_MAX: usize = 100;
/// On a `429` flood response Telegram tells us exactly how long to wait
/// (`parameters.retry_after`). We honour it and retry, but cap both the single
/// wait and the retry count: the update loop is sequential, so one hostile or
/// pathological `retry_after` must never be able to stall moderation for every
/// chat indefinitely. Real limits are a few seconds; the cap only bounds abuse.
const MAX_RETRY_AFTER_SECS: u64 = 30;
const MAX_FLOOD_RETRIES: u32 = 3;

/// Thin Bot-API handle shared by the loop and the moderation module.
pub struct TgApi<'a> {
    http: &'a reqwest::Client,
    base: &'a str,
}

/// Format a `reqwest::Error` without its request URL so Telegram's
/// `/bot<token>/<method>` path segment never leaks into logs or API responses.
pub(crate) fn sanitize_reqwest_error(err: reqwest::Error) -> String {
    err.without_url().to_string()
}

impl TgApi<'_> {
    /// One Bot API method call; `Ok` only when Telegram answers `"ok": true`.
    /// A `429` flood response is retried after the `retry_after` Telegram gives
    /// us (bounded — see [`MAX_RETRY_AFTER_SECS`] / [`MAX_FLOOD_RETRIES`]); every
    /// other non-`ok` answer is returned as an error for the caller to log.
    pub async fn call(
        &self,
        method: &str,
        body: &serde_json::Value,
        timeout_secs: u64,
    ) -> Result<serde_json::Value, String> {
        let mut attempt: u32 = 0;
        loop {
            let resp = self
                .http
                .post(format!("{}/{method}", self.base))
                .json(body)
                .timeout(Duration::from_secs(timeout_secs))
                .send()
                .await
                .map_err(|e| format!("transport: {}", sanitize_reqwest_error(e)))?;
            let status = resp.status();
            let val: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("bad json: {}", sanitize_reqwest_error(e)))?;
            if val.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                return Ok(val);
            }
            // Flood control: back off for exactly as long as Telegram asks, then
            // retry the same call — but never more than a bounded number of times.
            if let Some(after) = flood_retry_after(&val) {
                if attempt < MAX_FLOOD_RETRIES {
                    attempt += 1;
                    let wait = after.min(MAX_RETRY_AFTER_SECS);
                    eprintln!(
                        "⏳ telegram: {method} rate-limited (429) — waiting {wait}s \
                         (retry {attempt}/{MAX_FLOOD_RETRIES})"
                    );
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    continue;
                }
            }
            let desc = val
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown error");
            return Err(format!("{status}: {desc}"));
        }
    }

    /// Send a plain-text message (errors are logged, not propagated — a failed
    /// notice must never abort the moderation action that preceded it).
    pub async fn send(&self, chat_id: i64, text: &str) {
        let body = serde_json::json!({
            "chat_id": chat_id,
            "text": truncate_reply(text, TG_REPLY_MAX_CHARS),
            "disable_web_page_preview": true,
        });
        if let Err(e) = self.call("sendMessage", &body, CALL_TIMEOUT_SECS).await {
            eprintln!("⚠️ telegram: sendMessage to {chat_id} failed: {e}");
        }
    }

    /// Delete one message (needs the "Delete messages" admin right).
    pub async fn delete_message(&self, chat_id: i64, message_id: i64) {
        let body = serde_json::json!({ "chat_id": chat_id, "message_id": message_id });
        if let Err(e) = self.call("deleteMessage", &body, CALL_TIMEOUT_SECS).await {
            eprintln!("⚠️ telegram: deleteMessage {message_id} in {chat_id} failed: {e}");
        }
    }

    /// Delete a burst with `deleteMessages` (bulk, ≤100 per call) — the analogue
    /// of Discord's bulk delete. Falls back to single deletes only for a batch
    /// the bulk endpoint rejects, so a whole flood costs one round-trip instead
    /// of one per message (the update loop is sequential; this is the difference
    /// between a 1-call and a 100-call stall).
    pub async fn delete_messages(&self, chat_id: i64, message_ids: &[i64]) {
        for chunk in message_ids.chunks(BULK_DELETE_MAX) {
            if chunk.len() == 1 {
                self.delete_message(chat_id, chunk[0]).await;
                continue;
            }
            let body = serde_json::json!({ "chat_id": chat_id, "message_ids": chunk });
            if let Err(e) = self.call("deleteMessages", &body, CALL_TIMEOUT_SECS).await {
                eprintln!(
                    "⚠️ telegram: bulk deleteMessages in {chat_id} failed ({e}) — falling back"
                );
                for id in chunk {
                    self.delete_message(chat_id, *id).await;
                }
            }
        }
    }

    /// Mute a member via `restrictChatMember` (needs the "Ban users" admin
    /// right). `minutes == 0` restricts indefinitely (an admin lifts it in
    /// Telegram's UI); otherwise Telegram expires the restriction itself, so no
    /// sweep is needed on our side.
    ///
    /// Returns whether the mute actually took effect — **`restrictChatMember` is
    /// supergroup-only**, so this is always `false` in a basic group, and callers
    /// must not announce a mute they did not perform.
    pub async fn mute_member(&self, chat_id: i64, user_id: i64, minutes: u32) -> bool {
        let until = if minutes == 0 {
            0
        } else {
            chrono::Utc::now().timestamp() + i64::from(minutes) * 60
        };
        // Every permission explicitly denied + independent permissions, so the
        // mute does not depend on Telegram's implicit coupling between fields.
        let body = serde_json::json!({
            "chat_id": chat_id,
            "user_id": user_id,
            "use_independent_chat_permissions": true,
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
                "can_change_info": false,
                "can_invite_users": false,
                "can_pin_messages": false,
                "can_manage_topics": false
            },
            "until_date": until,
        });
        match self
            .call("restrictChatMember", &body, CALL_TIMEOUT_SECS)
            .await
        {
            Ok(_) => {
                let dur = if minutes == 0 {
                    "∞".to_string()
                } else {
                    format!("{minutes} min")
                };
                println!("🔇 telegram: muted {user_id} in {chat_id} ({dur})");
                true
            }
            Err(e) => {
                eprintln!(
                    "❌ telegram: restrictChatMember {user_id} in {chat_id} failed: {e} \
                     — supergroup + 'Ban users' admin right required"
                );
                false
            }
        }
    }

    /// A member's chat status, or `None` when the lookup itself failed. The
    /// distinction matters: a transient API error must never be recorded as
    /// "not an admin".
    pub async fn chat_member_status(&self, chat_id: i64, user_id: i64) -> Option<String> {
        let body = serde_json::json!({ "chat_id": chat_id, "user_id": user_id });
        match self.call("getChatMember", &body, CALL_TIMEOUT_SECS).await {
            Ok(v) => v
                .pointer("/result/status")
                .and_then(|s| s.as_str())
                .map(str::to_string),
            Err(e) => {
                eprintln!("⚠️ telegram: getChatMember({chat_id},{user_id}) failed: {e}");
                None
            }
        }
    }
}

/// The flood-control wait (seconds) Telegram attaches to a `429` response as
/// `parameters.retry_after`, if present. Kept as a free function so the parse —
/// the part most likely to drift with a Bot API change — is unit-tested without
/// standing up an HTTP mock.
fn flood_retry_after(val: &serde_json::Value) -> Option<u64> {
    val.pointer("/parameters/retry_after")
        .and_then(|v| v.as_u64())
}

pub async fn serve(
    token: String,
    skills: Arc<SkillRegistry>,
    store: Arc<RedbStore>,
    bot_cfg: Arc<BotConfig>,
    ai: Option<Arc<dyn crate::ai::AiClassifier>>,
) {
    let http = match reqwest::Client::builder().build() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("❌ telegram: http client build failed: {e}");
            return;
        }
    };
    let base = format!("https://api.telegram.org/bot{}", token.trim());
    let api = TgApi {
        http: &http,
        base: &base,
    };
    let mod_state = TgModState::new();

    // getMe up front: verifies the token and logs the bot identity.
    match api
        .call("getMe", &serde_json::json!({}), CALL_TIMEOUT_SECS)
        .await
    {
        Ok(me) => {
            let name = me
                .pointer("/result/username")
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            println!("✈️ telegram: connected as @{name}");
        }
        Err(e) => eprintln!("⚠️ telegram: getMe failed ({e}) — token wrong? continuing to retry"),
    }

    let mut offset: i64 = 0;
    loop {
        let body = serde_json::json!({
            "timeout": POLL_SECS,
            "offset": offset,
            // `edited_message` too: a clean post edited to carry spam must be
            // re-moderated, otherwise editing is a trivial filter bypass.
            "allowed_updates": ["message", "edited_message"],
        });
        let updates = match api.call("getUpdates", &body, POLL_SECS + 15).await {
            Ok(v) => v,
            Err(e) => {
                eprintln!("⚠️ telegram: getUpdates failed ({e}) — retrying in 5s");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        let Some(items) = updates.pointer("/result").and_then(|v| v.as_array()) else {
            continue;
        };
        for upd in items {
            if let Some(id) = upd.get("update_id").and_then(|v| v.as_i64()) {
                offset = offset.max(id + 1);
            }
            let (msg, is_edit) = match (upd.get("message"), upd.get("edited_message")) {
                (Some(m), _) => (m, false),
                (None, Some(m)) => (m, true),
                _ => continue,
            };
            if msg.pointer("/from/is_bot").and_then(|v| v.as_bool()) == Some(true) {
                continue; // never react to bots (including ourselves)
            }
            match msg.pointer("/chat/type").and_then(|v| v.as_str()) {
                // Assistant surface. Edits of a private message are ignored:
                // re-running a command on edit would double-charge/re-link.
                Some("private") if !is_edit => {
                    if let Some((chat_id, reply)) = handle_private(msg, &skills).await {
                        api.send(chat_id, &reply).await;
                    }
                }
                Some("group") | Some("supergroup") => {
                    let ai_ref = ai.as_deref();
                    crate::telegram_mod::handle_group_message(
                        &api, &mod_state, &store, &bot_cfg, msg, is_edit, ai_ref,
                    )
                    .await;
                }
                _ => {} // channels, private edits — out of scope
            }
        }
    }
}

/// Turn one private-chat message into `(chat_id, reply)` — or `None` when it's
/// nothing we answer (empty text).
async fn handle_private(msg: &serde_json::Value, skills: &SkillRegistry) -> Option<(i64, String)> {
    let chat_id = msg.pointer("/chat/id").and_then(|v| v.as_i64())?;
    let user_id = msg.pointer("/from/id").and_then(|v| v.as_i64())?;
    let text = msg
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if text.is_empty() {
        return None;
    }

    let (mut cmd, mut args) =
        split_command(text).unwrap_or_else(|| ("help".to_string(), String::new()));
    // Deep link: `/start <token>` carries the verification token for `link`.
    if cmd == "start" && !args.is_empty() {
        cmd = "link".to_string();
        args = args.trim().to_string();
    }

    let user_id_s = user_id.to_string();
    let chat_id_s = chat_id.to_string();
    let username = msg
        .pointer("/from/username")
        .and_then(|v| v.as_str())
        .or_else(|| msg.pointer("/from/first_name").and_then(|v| v.as_str()));
    let ctx = SkillCtx {
        platform: "telegram",
        user_id: &user_id_s,
        chat_id: &chat_id_s,
        username,
    };
    let reply = match skills.dispatch(&cmd, &args, &ctx).await {
        Some(r) => r,
        None => skills.help_text(),
    };
    Some((chat_id, reply))
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::net::SocketAddr;
    use tokio::net::TcpListener;

    /// Build a `reqwest::Client` that bypasses environment proxies so loopback
    /// test requests always reach the test-owned listener directly.
    pub(crate) fn loopback_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("loopback test client")
    }

    /// Bind an ephemeral loopback listener that accepts connections and closes
    /// them immediately without sending an HTTP response (deterministic transport
    /// error).
    pub(crate) async fn spawn_closing_listener() -> (SocketAddr, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener addr");
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                drop(stream);
            }
        });
        (addr, task)
    }

    /// Bind an ephemeral loopback HTTP server (via `axum`) that reads the full
    /// request and replies with HTTP 200 and malformed JSON (deterministic
    /// decode error without raw socket race conditions).
    pub(crate) async fn spawn_bad_json_listener() -> (SocketAddr, tokio::task::JoinHandle<()>) {
        use axum::{http::StatusCode, routing::any, Router};

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener addr");
        let app = Router::new().fallback(any(|| async { (StatusCode::OK, "{{{") }));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, task)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{loopback_client, spawn_bad_json_listener, spawn_closing_listener};
    use super::{flood_retry_after, sanitize_reqwest_error, TgApi};
    use serde_json::json;

    #[test]
    fn retry_after_is_read_from_a_429_flood_body() {
        let body = json!({
            "ok": false,
            "error_code": 429,
            "description": "Too Many Requests: retry after 7",
            "parameters": { "retry_after": 7 }
        });
        assert_eq!(flood_retry_after(&body), Some(7));
    }

    #[test]
    fn an_ordinary_error_carries_no_retry_after() {
        // A 400/403/404 must fall through to the error path, not be retried.
        let body = json!({
            "ok": false,
            "error_code": 400,
            "description": "Bad Request: chat not found"
        });
        assert_eq!(flood_retry_after(&body), None);
    }

    #[test]
    fn a_success_carries_no_retry_after() {
        let body = json!({ "ok": true, "result": { "message_id": 42 } });
        assert_eq!(flood_retry_after(&body), None);
    }

    #[test]
    fn a_non_integer_retry_after_is_ignored_rather_than_trusted() {
        let body = json!({ "ok": false, "parameters": { "retry_after": "soon" } });
        assert_eq!(flood_retry_after(&body), None);
    }

    #[tokio::test]
    async fn transport_errors_never_leak_the_bot_token_url() {
        let secret_token = "0000:synthetic-token-sentinel";
        let (addr, server) = spawn_closing_listener().await;
        let client = loopback_client();
        let base = format!("http://{addr}/bot{secret_token}");
        let raw_err = client
            .post(format!("{base}/getUpdates"))
            .send()
            .await
            .expect_err("closing listener drops connection without a response");
        assert!(
            raw_err.to_string().contains(secret_token),
            "raw reqwest error should carry the URL before sanitization"
        );

        let sanitized = sanitize_reqwest_error(raw_err);
        assert!(
            !sanitized.contains(secret_token),
            "sanitized error must not leak token: {sanitized}"
        );

        let api = TgApi {
            http: &client,
            base: &base,
        };
        let call_err = api
            .call("getUpdates", &json!({}), 2)
            .await
            .expect_err("closing listener drops connection without a response");
        assert!(
            !call_err.contains(secret_token),
            "TgApi::call error must not leak token: {call_err}"
        );
        assert!(call_err.starts_with("transport: "));
        server.abort();
    }

    #[tokio::test]
    async fn bad_json_errors_never_leak_the_bot_token_url() {
        let secret_token = "0000:synthetic-json-token-sentinel";
        let (addr, server) = spawn_bad_json_listener().await;
        let client = loopback_client();
        let base = format!("http://{addr}/bot{secret_token}");
        let api = TgApi {
            http: &client,
            base: &base,
        };
        let call_err = api
            .call("getUpdates", &json!({}), 2)
            .await
            .expect_err("malformed JSON must fail decode");
        assert!(
            !call_err.contains(secret_token),
            "TgApi::call bad-json error must not leak token: {call_err}"
        );
        assert!(call_err.starts_with("bad json: "));
        server.abort();
    }
}
