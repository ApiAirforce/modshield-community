//! Slack transport — HTTP Events + Socket Mode + slash commands + moderation.
//!
//! # Guild keys
//! `slack:{team_id}` — workspace-level config (same core filters as Discord/Telegram).
//! Channel IDs (`C…`) are used for exemptions / social destinations.
//!
//! # Delivery
//! - **HTTP:** `{dashboard}/api/slack/events`, `/api/slack/commands`, `/api/slack/interactions`
//! - **Socket Mode:** when `SLACK_APP_TOKEN` (`xapp-…`) is set — works without a public URL
//!
//! # Enforcement
//! delete → `chat.delete` · warn → `chat.postEphemeral` · jail/timeout →
//! `conversations.kick` + strike · mod-log → `chat.postMessage` when configured
//!
//! # Slash commands (register in Slack app)
//! `/modstatus` `/setfilter` `/whitelist` `/setflood` `/setautomod` `/blocklist`
//! `/setthreat` `/strikes` `/modhelp`

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use tokio_tungstenite::{connect_async, tungstenite::Message};

use airforce_modbot_core::link_filter::{extract_link_hosts, offending_hosts};
use airforce_modbot_core::{
    find_threats, level_for_xp, level_progress, AiModConfig, AutomodAction, AutomodConfig,
    AutomodVerdict, CaseAction, CompiledBlocklist, CustomCommandsConfig, DuplicateTracker,
    FloodAction, FloodFilterConfig, FloodScope, FloodTracker, LevelingConfig, LinkFilterConfig,
    MatchMode, ModConfig, ReportsConfig, ThreatUrlsConfig, WelcomeConfig, EVENT_CASE, EVENT_REPORT,
    EVENT_THREAT,
};

use crate::ai::AiClassifier;
use crate::config::{BotConfig, SlackSecrets};
use crate::store::RedbStore;

type HmacSha256 = Hmac<Sha256>;

pub fn slack_guild(team_id: &str) -> String {
    format!("slack:{team_id}")
}

#[allow(dead_code)]
pub fn is_slack_guild(guild: &str) -> bool {
    guild.starts_with("slack:")
}

const CALL_TIMEOUT_SECS: u64 = 15;
const MAX_SKEW_SECS: i64 = 60 * 5;

#[derive(Clone)]
pub struct SlackRuntime {
    pub bot_token: String,
    pub signing_secret: String,
    /// Optional app-level token for Socket Mode.
    pub app_token: Option<String>,
    /// Extra installs: team_id → xoxb (from `SLACK_EXTRA_BOT_TOKENS`).
    pub team_tokens: Arc<HashMap<String, String>>,
    pub store: Arc<RedbStore>,
    pub config: Arc<BotConfig>,
    pub http: reqwest::Client,
    pub state: Arc<SlackModState>,
    pub bot_user_id: Arc<Mutex<Option<String>>>,
    /// Optional shared AI classifier (same as Discord/Telegram).
    pub ai: Option<Arc<dyn AiClassifier>>,
}

impl SlackRuntime {
    pub fn from_secrets(
        secrets: SlackSecrets,
        store: Arc<RedbStore>,
        config: Arc<BotConfig>,
        ai: Option<Arc<dyn AiClassifier>>,
    ) -> Self {
        if !secrets.team_tokens.is_empty() {
            println!(
                "💬 slack multi-token: {} extra workspace install(s)",
                secrets.team_tokens.len()
            );
        }
        Self {
            bot_token: secrets.bot_token,
            signing_secret: secrets.signing_secret,
            app_token: secrets.app_token,
            team_tokens: Arc::new(secrets.team_tokens),
            store,
            config,
            http: reqwest::Client::new(),
            state: Arc::new(SlackModState::default()),
            bot_user_id: Arc::new(Mutex::new(None)),
            ai,
        }
    }

    /// Bot token for a workspace: extra map, else default env token.
    pub fn token_for(&self, team_id: &str) -> &str {
        if team_id.is_empty() {
            return &self.bot_token;
        }
        self.team_tokens
            .get(team_id)
            .map(|s| s.as_str())
            .unwrap_or(&self.bot_token)
    }

    /// Resolve token for a `slack:TEAM` guild key (pollers / API).
    pub fn token_for_guild(&self, guild: &str) -> &str {
        let team = guild.strip_prefix("slack:").unwrap_or("");
        self.token_for(team)
    }
}

#[derive(Default)]
pub struct SlackModState {
    flood: Mutex<FloodTracker>,
    dup: Mutex<DuplicateTracker>,
    automod_cache: Mutex<HashMap<String, AutomodCacheEntry>>,
    admin_cache: Mutex<HashMap<String, (bool, u64)>>,
    seen_teams: Mutex<HashSet<String>>,
}

struct AutomodCacheEntry {
    blocklist: Vec<String>,
    match_mode: MatchMode,
    case_insensitive: bool,
    compiled: CompiledBlocklist,
}

fn monotonic_ms() -> u64 {
    static EPOCH: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    EPOCH.elapsed().as_millis() as u64
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ── HTTP routes ──────────────────────────────────────────────────────────────

pub fn router(rt: SlackRuntime) -> Router {
    Router::new()
        .route("/api/slack/events", post(events_handler))
        .route("/api/slack/commands", post(commands_handler))
        .route("/api/slack/interactions", post(interactions_handler))
        .with_state(rt)
}

pub async fn serve_standalone(rt: SlackRuntime, bind: &str) {
    if rt.app_token.is_some() {
        let rt_sock = rt.clone();
        tokio::spawn(async move { run_socket_mode(rt_sock).await });
    }
    let app = router(rt);
    match tokio::net::TcpListener::bind(bind).await {
        Ok(listener) => {
            println!("💬 slack HTTP on http://{bind}/api/slack/{{events,commands,interactions}}");
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("❌ slack server error: {e}");
            }
        }
        Err(e) => eprintln!("❌ slack: could not bind {bind}: {e}"),
    }
}

/// Start Socket Mode in the background (if app token present). Call when HTTP is
/// already served by the dashboard.
pub fn spawn_socket_mode_if_configured(rt: &SlackRuntime) {
    if rt.app_token.is_some() {
        let rt = rt.clone();
        tokio::spawn(async move { run_socket_mode(rt).await });
        println!("💬 slack Socket Mode starting (SLACK_APP_TOKEN)");
    }
}

async fn events_handler(
    State(rt): State<SlackRuntime>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle_events_http(rt, headers, body).await
}

pub async fn handle_events_http(rt: SlackRuntime, headers: HeaderMap, body: Bytes) -> Response {
    if !verify_signature(&rt.signing_secret, &headers, &body) {
        return (StatusCode::UNAUTHORIZED, "invalid signature").into_response();
    }
    let v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, "bad json").into_response(),
    };
    if v.get("type").and_then(|t| t.as_str()) == Some("url_verification") {
        let challenge = v.get("challenge").and_then(|c| c.as_str()).unwrap_or("");
        return Json(json!({ "challenge": challenge })).into_response();
    }
    if v.get("type").and_then(|t| t.as_str()) == Some("event_callback") {
        dispatch_event_callback(rt, &v);
    }
    StatusCode::OK.into_response()
}

/// Slash command HTTP (application/x-www-form-urlencoded).
async fn commands_handler(
    State(rt): State<SlackRuntime>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle_commands_http(rt, headers, body).await
}

pub async fn handle_commands_http(rt: SlackRuntime, headers: HeaderMap, body: Bytes) -> Response {
    if !verify_signature(&rt.signing_secret, &headers, &body) {
        return (StatusCode::UNAUTHORIZED, "invalid signature").into_response();
    }
    let form: HashMap<String, String> = match serde_urlencoded::from_bytes(&body) {
        Ok(f) => f,
        Err(_) => return (StatusCode::BAD_REQUEST, "bad form").into_response(),
    };
    let text = handle_slash(&rt, &form).await;
    Json(json!({
        "response_type": "ephemeral",
        "text": text,
    }))
    .into_response()
}

/// Interactivity (buttons / block_actions) — HTTP entry.
async fn interactions_handler(
    State(rt): State<SlackRuntime>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle_interactions_http(rt, headers, body).await
}

/// Public so the dashboard can mount the same handler.
pub async fn handle_interactions_http(
    rt: SlackRuntime,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !verify_signature(&rt.signing_secret, &headers, &body) {
        return (StatusCode::UNAUTHORIZED, "invalid signature").into_response();
    }
    // payload=JSON urlencoded
    let form: HashMap<String, String> = serde_urlencoded::from_bytes(&body).unwrap_or_default();
    let Some(raw) = form.get("payload") else {
        return StatusCode::OK.into_response();
    };
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return StatusCode::OK.into_response();
    };
    // Slack expects a fast 200; process async.
    let rt2 = rt.clone();
    tokio::spawn(async move {
        handle_interaction_payload(&rt2, &v).await;
    });
    StatusCode::OK.into_response()
}

fn dispatch_event_callback(rt: SlackRuntime, v: &Value) {
    let event = v.get("event").cloned().unwrap_or(Value::Null);
    let team_id = v
        .get("team_id")
        .and_then(|t| t.as_str())
        .or_else(|| event.get("team").and_then(|t| t.as_str()))
        .unwrap_or("")
        .to_string();
    tokio::spawn(async move {
        handle_event(&rt, &team_id, &event).await;
    });
}

fn verify_signature(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let ts = headers
        .get("X-Slack-Request-Timestamp")
        .or_else(|| headers.get("x-slack-request-timestamp"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let sig = headers
        .get("X-Slack-Signature")
        .or_else(|| headers.get("x-slack-signature"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ts.is_empty() || sig.is_empty() {
        return false;
    }
    let ts_i: i64 = match ts.parse() {
        Ok(t) => t,
        Err(_) => return false,
    };
    if (now_unix() - ts_i).abs() > MAX_SKEW_SECS {
        return false;
    }
    let base = format!("v0:{ts}:{}", String::from_utf8_lossy(body));
    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(base.as_bytes());
    let digest = mac.finalize().into_bytes();
    let expected: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let expected = format!("v0={expected}");
    if expected.len() != sig.len() {
        return false;
    }
    expected
        .bytes()
        .zip(sig.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

// ── Socket Mode ──────────────────────────────────────────────────────────────

async fn run_socket_mode(rt: SlackRuntime) {
    let Some(app_token) = rt.app_token.clone() else {
        return;
    };
    loop {
        match socket_mode_session(&rt, &app_token).await {
            Ok(()) => eprintln!("💬 slack socket: session ended, reconnecting…"),
            Err(e) => eprintln!("⚠️ slack socket: {e} — retry in 5s"),
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

async fn socket_mode_session(rt: &SlackRuntime, app_token: &str) -> Result<(), String> {
    let open = rt
        .http
        .post("https://slack.com/api/apps.connections.open")
        .bearer_auth(app_token)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let v: Value = open.json().await.map_err(|e| e.to_string())?;
    if v.get("ok").and_then(|o| o.as_bool()) != Some(true) {
        let err = v.get("error").and_then(|e| e.as_str()).unwrap_or("?");
        return Err(format!("apps.connections.open: {err}"));
    }
    let url = v
        .get("url")
        .and_then(|u| u.as_str())
        .ok_or_else(|| "no url".to_string())?;
    let (ws, _) = connect_async(url).await.map_err(|e| e.to_string())?;
    let (mut write, mut read) = ws.split();
    println!("💬 slack Socket Mode connected");

    while let Some(msg) = read.next().await {
        let msg = msg.map_err(|e| e.to_string())?;
        let text = match msg {
            Message::Text(t) => t,
            Message::Ping(p) => {
                let _ = write.send(Message::Pong(p)).await;
                continue;
            }
            Message::Close(_) => break,
            _ => continue,
        };
        let env: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let envelope_id = env
            .get("envelope_id")
            .and_then(|e| e.as_str())
            .unwrap_or("")
            .to_string();
        let etype = env.get("type").and_then(|t| t.as_str()).unwrap_or("");

        // Always ack quickly.
        if !envelope_id.is_empty() {
            let ack = json!({ "envelope_id": envelope_id });
            let _ = write.send(Message::Text(ack.to_string())).await;
        }

        match etype {
            "events_api" => {
                if let Some(payload) = env.get("payload").cloned() {
                    let rt2 = rt.clone();
                    tokio::spawn(async move {
                        if payload.get("type").and_then(|t| t.as_str()) == Some("event_callback") {
                            let event = payload.get("event").cloned().unwrap_or(Value::Null);
                            let team_id = payload
                                .get("team_id")
                                .and_then(|t| t.as_str())
                                .unwrap_or("")
                                .to_string();
                            handle_event(&rt2, &team_id, &event).await;
                        }
                    });
                }
            }
            "slash_commands" => {
                if let Some(payload) = env.get("payload").cloned() {
                    // Convert JSON slash payload to form-like map
                    let mut form = HashMap::new();
                    for (k, v) in payload.as_object().into_iter().flatten() {
                        if let Some(s) = v.as_str() {
                            form.insert(k.clone(), s.to_string());
                        }
                    }
                    let rt2 = rt.clone();
                    let eid = envelope_id.clone();
                    // Respond via response_url if present (HTTP ack already sent empty)
                    tokio::spawn(async move {
                        let text = handle_slash(&rt2, &form).await;
                        if let Some(url) = form.get("response_url") {
                            let _ = rt2
                                .http
                                .post(url)
                                .json(&json!({
                                    "response_type": "ephemeral",
                                    "text": text,
                                }))
                                .send()
                                .await;
                        } else if !eid.is_empty() {
                            // Socket Mode can include payload in ack — already acked; use response_url only.
                            let _ = eid;
                        }
                    });
                }
            }
            "interactive" => {
                if let Some(payload) = env.get("payload").cloned() {
                    let rt2 = rt.clone();
                    tokio::spawn(async move {
                        handle_interaction_payload(&rt2, &payload).await;
                    });
                }
            }
            "hello" | "disconnect" => {}
            _ => {}
        }
    }
    Ok(())
}

// ── Events ───────────────────────────────────────────────────────────────────

async fn handle_event(rt: &SlackRuntime, team_id: &str, event: &Value) {
    if team_id.is_empty() {
        return;
    }
    let etype = event.get("type").and_then(|t| t.as_str()).unwrap_or("");

    match etype {
        "member_joined_channel" => {
            handle_member_join(rt, team_id, event).await;
            return;
        }
        "member_left_channel" => {
            handle_member_leave(rt, team_id, event).await;
            return;
        }
        "app_mention" | "message" => {}
        _ => return,
    }

    if etype == "message" {
        if let Some(sub) = event.get("subtype").and_then(|s| s.as_str()) {
            if matches!(
                sub,
                "bot_message"
                    | "message_changed"
                    | "message_deleted"
                    | "channel_join"
                    | "channel_leave"
                    | "channel_topic"
                    | "channel_purpose"
                    | "message_replied"
            ) {
                // file_share is ok (no early return)
                if sub != "file_share" {
                    return;
                }
            }
        }
    }
    if event.get("bot_id").is_some() {
        return;
    }

    let user = event.get("user").and_then(|u| u.as_str()).unwrap_or("");
    let channel = event.get("channel").and_then(|c| c.as_str()).unwrap_or("");
    let ts = event.get("ts").and_then(|t| t.as_str()).unwrap_or("");
    let text = event.get("text").and_then(|t| t.as_str()).unwrap_or("");
    if user.is_empty() || channel.is_empty() || ts.is_empty() {
        return;
    }

    let bot_id = rt.bot_user_id.lock().unwrap().clone();
    if let Some(bot) = bot_id {
        if bot == user {
            return;
        }
    } else {
        resolve_bot_user(rt).await;
        if rt.bot_user_id.lock().unwrap().as_deref() == Some(user) {
            return;
        }
    }

    remember_team(rt, team_id).await;
    let guild = slack_guild(team_id);
    let user_s = user.to_string();
    let channel_s = channel.to_string();

    // Staff watchlist on message (before filters).
    slack_watchlist_alert(rt, &guild, user, "message", Some(channel)).await;

    // Strip bot mention for command parsing
    let clean_text = strip_bot_mention(rt, text);

    // Channel config commands for admins: !modstatus etc. or / handled by slash
    if clean_text.starts_with('!') || clean_text.starts_with('/') {
        if let Some((cmd, args)) =
            split_cmd(clean_text.trim_start_matches('!').trim_start_matches('/'))
        {
            // Public: member reports
            if cmd == "report" {
                let reply = run_report(rt, &guild, user, channel, &args).await;
                ephemeral(rt, channel, user, &reply).await;
                return;
            }
            if is_mod_command(&cmd) {
                let allowed = rt.config.is_owner(&user_s)
                    || is_workspace_admin(rt, team_id, user).await == Some(true);
                if allowed {
                    let reply = if cmd == "watch" {
                        crate::watchlist_host::run_watch_command(&rt.store, &guild, &user_s, &args)
                    } else if matches!(
                        cmd.as_str(),
                        "warn" | "note" | "timeout" | "mute" | "kick" | "ban" | "unban" | "cases"
                    ) {
                        slack_staff_action(rt, &guild, &user_s, &cmd, &args).await
                    } else {
                        run_mod_command(&rt.store, &guild, &cmd, &args)
                    };
                    ephemeral(rt, channel, user, &reply).await;
                    return;
                }
            }
            // Public leveling
            if matches!(
                cmd.as_str(),
                "rank" | "level" | "xp" | "levels" | "top" | "leaderboard"
            ) {
                let reply = leveling_text(&rt.store, &guild, &user_s, &cmd);
                ephemeral(rt, channel, user, &reply).await;
                return;
            }
        }
    }

    // Custom commands (any user)
    {
        let cc = CustomCommandsConfig::load_for_guild(&*rt.store, &guild);
        if let Some(response) = cc.match_message(&clean_text) {
            let name = user_display(rt, user).await;
            let team_name = team_info_name(rt, team_id)
                .await
                .unwrap_or_else(|| "this workspace".into());
            let out = CustomCommandsConfig::render(response, &name, &team_name);
            channel_say(rt, channel, &out).await;
        }
    }

    // Leveling XP (non-empty human messages)
    if !clean_text.is_empty() {
        award_xp(rt, &guild, user, &clean_text).await;
    }

    if rt.config.is_owner(&user_s) {
        return;
    }
    if is_workspace_admin(rt, team_id, user).await == Some(true) {
        return;
    }

    let flood_cfg = FloodFilterConfig::load_for_guild(&*rt.store, &guild);
    let automod_cfg = AutomodConfig::load_for_guild(&*rt.store, &guild);
    let link_cfg = LinkFilterConfig::load_for_guild(&*rt.store, &guild);
    let threat_cfg = ThreatUrlsConfig::load_for_guild(&*rt.store, &guild);
    let ai_cfg = AiModConfig::load_for_guild(&*rt.store, &guild);
    let ai_live = rt.ai.is_some() && ai_cfg.enabled && !ai_cfg.model.trim().is_empty();
    if !flood_cfg.enabled
        && !automod_cfg.enabled
        && !link_cfg.enabled
        && !threat_cfg.enabled
        && !ai_live
    {
        return;
    }

    let files: Vec<(String, u64)> = event
        .get("files")
        .and_then(|f| f.as_array())
        .map(|arr| {
            arr.iter()
                .map(|f| {
                    let name = f
                        .get("name")
                        .or_else(|| f.get("title"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("file")
                        .to_string();
                    let size = f.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
                    (name, size)
                })
                .collect()
        })
        .unwrap_or_default();
    let has_attachment = !files.is_empty();
    let has_link = !extract_link_hosts(text).is_empty();

    // Flood
    if flood_cfg.enabled
        && flood_cfg.message_counts(has_attachment, has_link)
        && !flood_cfg.exempt_channel_ids.iter().any(|c| c == &channel_s)
        && !flood_cfg.is_user_channel_exempt(&user_s, &channel_s)
    {
        let (ch_thr, msg_thr) = flood_cfg.thresholds_for(&user_s);
        let key = format!("{guild}:{user_s}");
        let verdict = {
            let mut t = rt.state.flood.lock().unwrap();
            t.record_and_check_content(
                &key,
                &channel_s,
                ts,
                Some(text),
                monotonic_ms(),
                &flood_cfg,
                ch_thr,
                msg_thr,
            )
        };
        if let Some(v) = verdict {
            for (ch, mid) in &v.messages_to_delete {
                delete_message(rt, ch, mid).await;
            }
            let reason = format!("flood: {}", v.reason);
            let _ = rt.store.record_link_strike_in(
                &guild,
                &user_s,
                &reason,
                Utc::now().timestamp(),
                flood_cfg.decay_days,
            );
            match flood_cfg.action {
                FloodAction::Warn => {
                    ephemeral(
                        rt,
                        channel,
                        user,
                        "Your messages were removed for flooding.",
                    )
                    .await;
                }
                FloodAction::Delete => {}
                FloodAction::Jail => {
                    kick_from_channel(rt, channel, user).await;
                    ephemeral(
                        rt,
                        channel,
                        user,
                        "You were removed from the channel for flooding.",
                    )
                    .await;
                }
            }
            log_case(rt, &guild, &user_s, &reason).await;
            return;
        }
    }

    // Automod
    if automod_cfg.enabled
        && !automod_cfg
            .exempt_channel_ids
            .iter()
            .any(|c| c == &channel_s)
        && !automod_cfg.is_user_channel_exempt(&user_s, &channel_s)
    {
        let mut verdict = automod_cfg.evaluate_attachments(&files);
        if verdict.is_none() && !text.is_empty() {
            verdict = {
                let mut cache = rt.state.automod_cache.lock().unwrap();
                let stale = cache.get(&guild).is_none_or(|e| {
                    e.blocklist != automod_cfg.blocklist
                        || e.match_mode != automod_cfg.match_mode
                        || e.case_insensitive != automod_cfg.case_insensitive
                });
                if stale {
                    cache.insert(
                        guild.clone(),
                        AutomodCacheEntry {
                            blocklist: automod_cfg.blocklist.clone(),
                            match_mode: automod_cfg.match_mode,
                            case_insensitive: automod_cfg.case_insensitive,
                            compiled: CompiledBlocklist::build(&automod_cfg),
                        },
                    );
                }
                automod_cfg.evaluate(text, &cache.get(&guild).unwrap().compiled)
            };
        }
        if verdict.is_none() && automod_cfg.duplicate_threshold >= 2 {
            let key = format!("{guild}:{user_s}");
            let tripped = {
                let mut t = rt.state.dup.lock().unwrap();
                t.record_and_check(
                    &key,
                    text,
                    monotonic_ms(),
                    automod_cfg.duplicate_threshold,
                    automod_cfg.duplicate_window_secs,
                )
            };
            if tripped {
                verdict = Some(AutomodVerdict {
                    rule: "duplicate",
                    reason: format!(
                        "{}x duplicate in {}s",
                        automod_cfg.duplicate_threshold, automod_cfg.duplicate_window_secs
                    ),
                });
            }
        }
        if let Some(v) = verdict {
            delete_message(rt, channel, ts).await;
            apply_automod_action(rt, &guild, channel, user, &automod_cfg, &v).await;
            return;
        }
    }

    // Threat URLs
    if threat_cfg.enabled
        && !threat_cfg
            .exempt_channel_ids
            .iter()
            .any(|c| c == &channel_s)
    {
        let hits = find_threats(text, &threat_cfg);
        if !hits.is_empty() {
            delete_message(rt, channel, ts).await;
            let detail = hits
                .iter()
                .map(|(h, r)| format!("{h} ({})", r.label()))
                .collect::<Vec<_>>()
                .join(", ");
            if threat_cfg.warn_user {
                ephemeral(
                    rt,
                    channel,
                    user,
                    "Message removed — phishing / brand-abuse link detected.",
                )
                .await;
            }
            crate::webhooks_out::emit(
                &rt.store,
                &guild,
                EVENT_THREAT,
                json!({
                    "user_id": user_s,
                    "detail": detail,
                    "channel_id": channel_s,
                }),
            );
            if threat_cfg.log_case {
                log_case(rt, &guild, &user_s, &format!("threat URL: {detail}")).await;
            }
            if threat_cfg.count_strike {
                let n = rt
                    .store
                    .record_link_strike_in(
                        &guild,
                        &user_s,
                        &format!("threat URL: {detail}"),
                        Utc::now().timestamp(),
                        threat_cfg.decay_days,
                    )
                    .unwrap_or(0);
                if n >= threat_cfg.strike_threshold {
                    kick_from_channel(rt, channel, user).await;
                }
            }
            return;
        }
    }

    // AI moderation (after threat, before link — same order as Discord/TG)
    if ai_live {
        if let Some(classifier) = rt.ai.as_ref() {
            if !ai_cfg.exempt_channel_ids.iter().any(|c| c == &channel_s)
                && !ai_cfg.is_user_channel_exempt(&user_s, &channel_s)
                && ai_cfg.should_classify(text)
                && crate::billing::model_allowed_for_tier(
                    &ai_cfg.model,
                    rt.store.guild_has_premium(&guild, Utc::now().timestamp()),
                )
            {
                let today = Utc::now().format("%Y%m%d").to_string();
                let premium = rt.store.guild_has_premium(&guild, Utc::now().timestamp());
                let cap = crate::billing::effective_ai_daily_cap(ai_cfg.daily_call_cap, premium);
                if rt
                    .store
                    .try_incr_ai_calls_today(&guild, &today, cap)
                    .is_some()
                {
                    let truncated = ai_cfg.truncate_for_call(text);
                    let verdict = classifier
                        .classify(truncated.as_ref(), &ai_cfg.policy, &ai_cfg.model)
                        .await;
                    if let Some(action) = ai_cfg.action_for(&verdict) {
                        delete_message(rt, channel, ts).await;
                        let detail = if verdict.reason.trim().is_empty() {
                            verdict.category.clone()
                        } else {
                            format!("{} — {}", verdict.category, verdict.reason)
                        };
                        let reason = format!("ai-mod: {detail}");
                        println!("🤖 slack-ai: {user_s} in {guild} — {reason}");
                        if action != AutomodAction::Warn {
                            let _ = rt.store.record_link_strike_in(
                                &guild,
                                &user_s,
                                &reason,
                                Utc::now().timestamp(),
                                0,
                            );
                        }
                        log_case(rt, &guild, &user_s, &reason).await;
                        match action {
                            AutomodAction::Timeout | AutomodAction::Jail => {
                                kick_from_channel(rt, channel, user).await;
                            }
                            AutomodAction::Warn | AutomodAction::Delete => {}
                        }
                        if ai_cfg.warn_user {
                            ephemeral(
                                rt,
                                channel,
                                user,
                                &format!("Message removed (AI: {}).", verdict.category),
                            )
                            .await;
                        }
                        return;
                    }
                }
            }
        }
    }

    // Link filter
    if link_cfg.enabled
        && !link_cfg.exempt_channel_ids.iter().any(|c| c == &channel_s)
        && !link_cfg.is_user_channel_exempt(&user_s, &channel_s)
    {
        let offenders = offending_hosts(text, &link_cfg.whitelist);
        if !offenders.is_empty() {
            delete_message(rt, channel, ts).await;
            let reason = format!("ad link: {}", offenders.join(", "));
            let thr = link_cfg.threshold_for(&user_s);
            let n = rt
                .store
                .record_link_strike_in(
                    &guild,
                    &user_s,
                    &reason,
                    Utc::now().timestamp(),
                    link_cfg.decay_days,
                )
                .unwrap_or(0);
            if link_cfg.warn_user {
                ephemeral(
                    rt,
                    channel,
                    user,
                    &format!("Non-approved links aren't allowed. Strike {n}/{thr}."),
                )
                .await;
            }
            if n >= thr {
                kick_from_channel(rt, channel, user).await;
            }
            log_case(rt, &guild, &user_s, &reason).await;
        }
    }
}

async fn handle_member_join(rt: &SlackRuntime, team_id: &str, event: &Value) {
    remember_team(rt, team_id).await;
    let guild = slack_guild(team_id);
    let user = event.get("user").and_then(|u| u.as_str()).unwrap_or("");
    let channel = event.get("channel").and_then(|c| c.as_str()).unwrap_or("");
    if user.is_empty() || channel.is_empty() {
        return;
    }
    let cfg = WelcomeConfig::load_for_guild(&*rt.store, &guild);
    let name = user_display(rt, user).await;
    let team = team_info_name(rt, team_id)
        .await
        .unwrap_or_else(|| "this workspace".into());
    if let Some(text) = cfg.welcome_text(&name, &team) {
        channel_say(rt, channel, &text.replace("**", "*")).await;
    }
    // Channel join is the closest Slack equivalent of "join" for watch alerts.
    slack_watchlist_alert(rt, &guild, user, "join", Some(channel)).await;
}

async fn slack_watchlist_alert(
    rt: &SlackRuntime,
    guild: &str,
    user: &str,
    kind: &str,
    channel: Option<&str>,
) {
    let Some((alert_ch, line, reason)) =
        crate::watchlist_host::take_alert(&rt.store, guild, user, kind, channel)
    else {
        return;
    };
    channel_say(rt, &alert_ch, &line).await;
    crate::watchlist_host::emit_webhook(&rt.store, guild, user, kind, &reason, channel);
}

async fn handle_member_leave(rt: &SlackRuntime, team_id: &str, event: &Value) {
    let guild = slack_guild(team_id);
    let user = event.get("user").and_then(|u| u.as_str()).unwrap_or("");
    let channel = event.get("channel").and_then(|c| c.as_str()).unwrap_or("");
    if user.is_empty() || channel.is_empty() {
        return;
    }
    let cfg = WelcomeConfig::load_for_guild(&*rt.store, &guild);
    let name = user_display(rt, user).await;
    let team = team_info_name(rt, team_id)
        .await
        .unwrap_or_else(|| "this workspace".into());
    if let Some(text) = cfg.goodbye_text(&name, &team) {
        channel_say(rt, channel, &text.replace("**", "*")).await;
    }
}

async fn award_xp(rt: &SlackRuntime, guild: &str, user: &str, _text: &str) {
    let cfg = LevelingConfig::load_for_guild(&*rt.store, guild);
    if !cfg.enabled {
        return;
    }
    let name = user_display(rt, user).await;
    let base = {
        use rand::Rng;
        rand::thread_rng().gen_range(cfg.xp_min..=cfg.xp_max)
    };
    let amount = cfg.apply_multiplier(base).max(1);
    if let Ok(Some(gain)) = rt.store.add_xp_in(
        guild,
        user,
        &name,
        amount,
        Utc::now().timestamp(),
        cfg.cooldown_secs,
    ) {
        if gain.leveled_up && cfg.announce_level_up {
            let ch = cfg.announce_channel_id.trim();
            if !ch.is_empty() {
                let msg = cfg.render_announcement(&name, gain.new_level);
                channel_say(rt, ch, &msg.replace("**", "*")).await;
            }
        }
    }
}

fn leveling_text(store: &RedbStore, guild: &str, user: &str, cmd: &str) -> String {
    let cfg = LevelingConfig::load_for_guild(store, guild);
    if !cfg.enabled {
        return "Leveling is not enabled in this workspace.".into();
    }
    if matches!(cmd, "levels" | "top" | "leaderboard") {
        let top = store.top_levels_in(guild, 10);
        if top.is_empty() {
            return "No XP yet.".into();
        }
        let lines: Vec<String> = top
            .iter()
            .enumerate()
            .map(|(i, r)| {
                format!(
                    "{}. <@{}> — L{} ({} XP)",
                    i + 1,
                    r.user_id,
                    level_for_xp(r.xp),
                    r.xp
                )
            })
            .collect();
        return format!("*Leaderboard*\n{}", lines.join("\n"));
    }
    match store.get_level_in(guild, user) {
        Some(rec) => {
            let level = level_for_xp(rec.xp);
            let (into, need) = level_progress(rec.xp);
            let rank = store.rank_in(guild, user).unwrap_or(0);
            format!(
                "Level *{level}* · {into}/{need} XP · total {} · rank #{rank}",
                rec.xp
            )
        }
        None => "You haven't earned XP yet — keep chatting!".into(),
    }
}

// ── Slash commands ───────────────────────────────────────────────────────────

async fn handle_slash(rt: &SlackRuntime, form: &HashMap<String, String>) -> String {
    let team = form.get("team_id").map(|s| s.as_str()).unwrap_or("");
    let user = form.get("user_id").map(|s| s.as_str()).unwrap_or("");
    let channel = form.get("channel_id").map(|s| s.as_str()).unwrap_or("");
    let cmd = form
        .get("command")
        .map(|s| s.trim_start_matches('/').to_string())
        .unwrap_or_default();
    let text = form.get("text").map(|s| s.as_str()).unwrap_or("").trim();
    if team.is_empty() || user.is_empty() {
        return "Missing team/user.".into();
    }
    remember_team(rt, team).await;
    let guild = slack_guild(team);

    if cmd == "report" {
        return run_report(rt, &guild, user, channel, text).await;
    }

    if matches!(
        cmd.as_str(),
        "rank" | "level" | "xp" | "levels" | "top" | "leaderboard" | "modhelp"
    ) {
        if cmd == "modhelp" {
            return mod_help();
        }
        return leveling_text(&rt.store, &guild, user, &cmd);
    }

    if !is_mod_command(&cmd) {
        return format!("Unknown command `/{cmd}`. Try `/modhelp`.");
    }
    let allowed =
        rt.config.is_owner(user) || is_workspace_admin(rt, team, user).await == Some(true);
    if !allowed {
        return "⛔ Workspace admins only (or bot owner_ids).".into();
    }
    if cmd == "watch" {
        return crate::watchlist_host::run_watch_command(&rt.store, &guild, user, text);
    }
    if matches!(
        cmd.as_str(),
        "warn" | "note" | "timeout" | "mute" | "kick" | "ban" | "unban" | "cases"
    ) {
        return slack_staff_action(rt, &guild, user, &cmd, text).await;
    }
    run_mod_command(&rt.store, &guild, &cmd, text)
}

async fn slack_staff_action(
    rt: &SlackRuntime,
    guild: &str,
    actor: &str,
    cmd: &str,
    args: &str,
) -> String {
    if cmd == "cases" {
        let uid = args.trim();
        let rows = if uid.is_empty() {
            rt.store.list_cases_for_guild(guild, 10)
        } else {
            rt.store.list_cases_for_user(guild, uid, 10)
        };
        if rows.is_empty() {
            return "No cases.".into();
        }
        let lines: Vec<String> = rows
            .iter()
            .map(|c| {
                format!(
                    "• #{} {} · <@{}> · {}",
                    c.id,
                    c.action.label(),
                    c.user_id,
                    if c.reason.is_empty() {
                        "—"
                    } else {
                        c.reason.as_str()
                    }
                )
            })
            .collect();
        return format!("*Cases*\n{}", lines.join("\n"));
    }
    let action = if cmd == "mute" { "timeout" } else { cmd };
    let mut parts = args.splitn(2, char::is_whitespace);
    let uid = parts.next().unwrap_or("").trim();
    if uid.is_empty() {
        return format!("Usage: /{cmd} @user reason");
    }
    let uid = uid
        .trim_start_matches("<@")
        .trim_end_matches('>')
        .split('|')
        .next()
        .unwrap_or(uid)
        .trim_start_matches('!')
        .to_string();
    let reason = parts.next().unwrap_or("").trim().to_string();
    let body = crate::api_actions::ActionBody {
        user_id: uid,
        reason,
        minutes: None,
        delete_message_days: None,
    };
    match crate::api_actions::execute(&rt.store, "", "", Some(rt), guild, action, actor, &body)
        .await
    {
        Ok(r) => format!("✅ {} · case #{} · {}", r.action, r.case_id, r.detail),
        Err(e) => format!("❌ {e}"),
    }
}

fn is_mod_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "modstatus"
            | "setfilter"
            | "whitelist"
            | "setflood"
            | "setautomod"
            | "blocklist"
            | "setthreat"
            | "setmodlog"
            | "setai"
            | "strikes"
            | "watch"
            | "warn"
            | "note"
            | "timeout"
            | "mute"
            | "kick"
            | "ban"
            | "unban"
            | "cases"
            | "modhelp"
    )
}

fn mod_help() -> String {
    "\
*ModShield Slack commands*
• `/report @user reason` — report a member to staff (if enabled)
• `/watch add|remove|list` — staff watchlist (admins)
• `/modstatus` — filter overview
• `/setfilter enabled=true threshold=3 decay_days=0 warn=true`
• `/whitelist add|remove|list <domain>`
• `/setflood enabled=true msg_threshold=5 msg_window=15 action=jail`
• `/setautomod enabled=true max_mentions=8 action=delete`
• `/blocklist add|remove|list <term>`
• `/setthreat enabled=true`
• `/strikes` — recent strikes
• `/rank` · `/levels` — XP (if leveling on)
Also works in-channel as `!report`, `!watch`, `!modstatus` (admins), etc."
        .into()
}

/// Parse `@user` / `<@U…>` then free-text reason from command text.
fn parse_user_and_reason(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(rest) = t.strip_prefix("<@") {
        let (id_part, after) = rest.split_once('>')?;
        let id = id_part
            .split('|')
            .next()?
            .trim()
            .trim_start_matches('!')
            .to_string();
        if id.is_empty() {
            return None;
        }
        let reason = after.trim().to_string();
        return Some((id, reason));
    }
    let mut parts = t.splitn(2, char::is_whitespace);
    let first = parts.next()?.trim();
    if first.is_empty() {
        return None;
    }
    // Bare Slack user id (U… / W…) or leftover mention junk
    let id = first
        .trim_start_matches('<')
        .trim_start_matches('@')
        .to_string();
    if id.len() < 2 {
        return None;
    }
    let reason = parts.next().unwrap_or("").trim().to_string();
    Some((id, reason))
}

fn report_cooldown_ok(guild: &str, user: &str, secs: u32) -> Result<(), u64> {
    use std::sync::{Mutex, OnceLock};
    static CD: OnceLock<Mutex<HashMap<(String, String), i64>>> = OnceLock::new();
    if secs == 0 {
        return Ok(());
    }
    let now = now_unix();
    let mut map = CD
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let key = (guild.to_string(), user.to_string());
    if let Some(until) = map.get(&key) {
        if *until > now {
            return Err((*until - now) as u64);
        }
    }
    map.insert(key, now + secs as i64);
    Ok(())
}

/// Public `/report` / `!report` — posts to staff channel with action buttons.
async fn run_report(
    rt: &SlackRuntime,
    guild: &str,
    reporter: &str,
    from_channel: &str,
    args: &str,
) -> String {
    let cfg = ReportsConfig::load_for_guild(&*rt.store, guild);
    if !cfg.enabled {
        return "Reports are not enabled in this workspace. Enable them in the dashboard.".into();
    }
    let Some((target, reason)) = parse_user_and_reason(args) else {
        return "Usage: `/report @user reason` (reason required).".into();
    };
    if target == reporter {
        return "You can't report yourself.".into();
    }
    if let Err(e) = cfg.reason_ok(&reason) {
        return format!("❌ {e}");
    }
    if let Err(wait) = report_cooldown_ok(guild, reporter, cfg.cooldown_secs) {
        return format!("Slow down — try again in {wait}s.");
    }
    let staff = cfg.staff_channel_id.trim();
    if staff.is_empty() {
        return "Staff channel is misconfigured.".into();
    }

    let reason_t = reason.trim();
    let mut case_id = 0u64;
    if cfg.log_case {
        let detail = format!("report by {reporter}: {reason_t}");
        if let Ok(id) = rt.store.add_case(
            guild,
            &target,
            reporter,
            CaseAction::Note,
            &detail,
            Utc::now().timestamp(),
            None,
        ) {
            case_id = id;
            let mc = ModConfig::load_for_guild(&*rt.store, guild);
            let log_ch = mc.mod_log_channel_id.trim();
            if !log_ch.is_empty() {
                channel_say(
                    rt,
                    log_ch,
                    &format!("*Case #{id}* · Note · <@{target}>\n{detail}"),
                )
                .await;
            }
        }
    }

    let ch_line = if from_channel.is_empty() {
        "_(slash)_".to_string()
    } else {
        format!("<#{from_channel}>")
    };
    let body = format!(
        "*Member report*\n• Reported: <@{target}> (`{target}`)\n• Reporter: <@{reporter}> (`{reporter}`)\n• Channel: {ch_line}\n• Reason: {reason_t}"
    );
    let value = format!("{target}|{reporter}|{case_id}");
    let blocks = json!([
        {
            "type": "section",
            "text": { "type": "mrkdwn", "text": body }
        },
        {
            "type": "actions",
            "elements": [
                {
                    "type": "button",
                    "text": { "type": "plain_text", "text": "Mark handled", "emoji": true },
                    "style": "primary",
                    "action_id": "report_handled",
                    "value": value
                },
                {
                    "type": "button",
                    "text": { "type": "plain_text", "text": "Acknowledge", "emoji": true },
                    "action_id": "report_ack",
                    "value": value
                }
            ]
        }
    ]);
    let posted = channel_say_blocks(rt, staff, &body, &blocks).await;
    if !posted {
        return "Could not deliver the report to staff — check bot channel access.".into();
    }

    crate::webhooks_out::emit(
        &rt.store,
        guild,
        EVENT_REPORT,
        json!({
            "reporter_id": reporter,
            "target_id": target,
            "reason": reason_t,
            "channel_id": from_channel,
            "case_id": case_id,
        }),
    );

    if cfg.ephemeral_ack {
        if case_id > 0 {
            format!("✅ Report sent to staff (case #{case_id}). Thank you.")
        } else {
            "✅ Report sent to staff. Thank you.".into()
        }
    } else {
        "✅ Report sent.".into()
    }
}

async fn handle_interaction_payload(rt: &SlackRuntime, v: &Value) {
    let team = v.pointer("/team/id").and_then(|t| t.as_str()).unwrap_or("");
    if !team.is_empty() {
        remember_team(rt, team).await;
    }
    let itype = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    if itype != "block_actions" {
        return;
    }
    let user = v.pointer("/user/id").and_then(|u| u.as_str()).unwrap_or("");
    let channel = v
        .pointer("/channel/id")
        .and_then(|c| c.as_str())
        .unwrap_or("");
    let message_ts = v
        .pointer("/message/ts")
        .and_then(|t| t.as_str())
        .unwrap_or("");
    let actions = v.get("actions").and_then(|a| a.as_array());
    let Some(actions) = actions else {
        return;
    };
    for act in actions {
        let aid = act.get("action_id").and_then(|a| a.as_str()).unwrap_or("");
        match aid {
            "report_handled" => {
                if user.is_empty() || channel.is_empty() || message_ts.is_empty() {
                    continue;
                }
                // Only workspace admins / owners mark handled (staff gate).
                let allowed = rt.config.is_owner(user)
                    || is_workspace_admin(rt, team, user).await == Some(true);
                if !allowed {
                    ephemeral(
                        rt,
                        channel,
                        user,
                        "Only workspace admins can mark reports handled.",
                    )
                    .await;
                    continue;
                }
                let old_text = v
                    .pointer("/message/text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("*Member report*");
                let new_text = format!("{old_text}\n\n✅ *Handled* by <@{user}>");
                let _ = slack_api(
                    rt,
                    "chat.update",
                    &json!({
                        "channel": channel,
                        "ts": message_ts,
                        "text": new_text,
                        "blocks": [{
                            "type": "section",
                            "text": { "type": "mrkdwn", "text": new_text }
                        }]
                    }),
                )
                .await;
            }
            "report_ack" if !user.is_empty() && !channel.is_empty() => {
                ephemeral(rt, channel, user, "Acknowledged — you're on it.").await;
            }
            _ => {}
        }
    }
}

fn run_mod_command(store: &RedbStore, guild: &str, cmd: &str, args: &str) -> String {
    match cmd {
        "modhelp" => mod_help(),
        "modstatus" => {
            let l = LinkFilterConfig::load_for_guild(store, guild);
            let f = FloodFilterConfig::load_for_guild(store, guild);
            let a = AutomodConfig::load_for_guild(store, guild);
            let t = ThreatUrlsConfig::load_for_guild(store, guild);
            let m = ModConfig::load_for_guild(store, guild);
            format!(
                "*Moderation* (`{guild}`)\n\
                 • link: {} thr={} whitelist={} decay={}d\n\
                 • flood: {} burst={}/{}s action={:?}\n\
                 • automod: {} blocklist={} action={:?} att_ext={}\n\
                 • threat: {} lookalike_discord={} steam={}\n\
                 • mod-log channel: {}",
                onoff(l.enabled),
                l.strike_threshold,
                l.whitelist.len(),
                l.decay_days,
                onoff(f.enabled),
                f.msg_threshold,
                f.msg_window_secs,
                f.action,
                onoff(a.enabled),
                a.blocklist.len(),
                a.action,
                a.block_extensions.len(),
                onoff(t.enabled),
                t.discord_lookalike,
                t.steam_lookalike,
                if m.mod_log_channel_id.is_empty() {
                    "(unset)"
                } else {
                    m.mod_log_channel_id.as_str()
                },
            )
        }
        "setfilter" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setfilter enabled=true threshold=3 decay_days=30 warn=true".into();
            }
            let mut cfg = LinkFilterConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("threshold").and_then(|v| v.parse().ok()) {
                cfg.strike_threshold = v;
            }
            if let Some(v) = kv.get("decay_days").and_then(|v| v.parse().ok()) {
                cfg.decay_days = v;
            }
            if let Some(v) = kv.get("warn").and_then(|v| parse_bool(v)) {
                cfg.warn_user = v;
            }
            save_cfg(
                cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "link filter updated",
            )
        }
        "whitelist" => {
            let mut cfg = LinkFilterConfig::load_for_guild(store, guild);
            match args
                .split_once(char::is_whitespace)
                .map(|(a, b)| (a, b.trim()))
            {
                Some(("add", dom)) if !dom.is_empty() => {
                    let dom = dom.to_lowercase();
                    if !cfg.whitelist.contains(&dom) {
                        cfg.whitelist.push(dom);
                    }
                    save_cfg(
                        cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "domain added",
                    )
                }
                Some(("remove", dom)) if !dom.is_empty() => {
                    let dom = dom.to_lowercase();
                    cfg.whitelist.retain(|d| d != &dom);
                    save_cfg(
                        cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "domain removed",
                    )
                }
                _ if args.trim() == "list" || args.trim().is_empty() => {
                    if cfg.whitelist.is_empty() {
                        "Whitelist is empty.".into()
                    } else {
                        format!("Whitelisted:\n{}", cfg.whitelist.join("\n"))
                    }
                }
                _ => "Usage: /whitelist add <domain> | remove <domain> | list".into(),
            }
        }
        "setflood" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setflood enabled=true msg_threshold=5 msg_window=15 action=jail"
                    .into();
            }
            let mut cfg = FloodFilterConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("msg_threshold").and_then(|v| v.parse().ok()) {
                cfg.msg_threshold = v;
            }
            if let Some(v) = kv.get("msg_window").and_then(|v| v.parse().ok()) {
                cfg.msg_window_secs = v;
            }
            if let Some(v) = kv.get("channel_threshold").and_then(|v| v.parse().ok()) {
                cfg.channel_threshold = v;
            }
            if let Some(v) = kv.get("channel_window").and_then(|v| v.parse().ok()) {
                cfg.channel_window_secs = v;
            }
            if let Some(v) = kv.get("same_content").and_then(|v| v.parse().ok()) {
                cfg.same_content_threshold = v;
            }
            if let Some(v) = kv.get("action") {
                cfg.action = match v.to_lowercase().as_str() {
                    "warn" => FloodAction::Warn,
                    "delete" => FloodAction::Delete,
                    "jail" | "kick" | "mute" => FloodAction::Jail,
                    other => return format!("unknown action '{other}'"),
                };
            }
            if let Some(v) = kv.get("scope") {
                cfg.scope = match v.to_lowercase().as_str() {
                    "all" => FloodScope::All,
                    "attachments" => FloodScope::Attachments,
                    "attachments_or_links" | "links" => FloodScope::AttachmentsOrLinks,
                    other => return format!("unknown scope '{other}'"),
                };
            }
            save_cfg(
                cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "flood updated",
            )
        }
        "setautomod" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setautomod enabled=true max_mentions=8 action=delete".into();
            }
            let mut cfg = AutomodConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("max_mentions").and_then(|v| v.parse().ok()) {
                cfg.max_mentions = v;
            }
            if let Some(v) = kv.get("max_emojis").and_then(|v| v.parse().ok()) {
                cfg.max_emojis = v;
            }
            if let Some(v) = kv.get("caps").and_then(|v| v.parse().ok()) {
                cfg.max_caps_ratio = v;
            }
            if let Some(v) = kv.get("dup").and_then(|v| v.parse().ok()) {
                cfg.duplicate_threshold = v;
            }
            if let Some(v) = kv.get("action") {
                cfg.action = match v.to_lowercase().as_str() {
                    "warn" => AutomodAction::Warn,
                    "delete" => AutomodAction::Delete,
                    "timeout" => AutomodAction::Timeout,
                    "jail" | "kick" => AutomodAction::Jail,
                    other => return format!("unknown action '{other}'"),
                };
            }
            if let Some(v) = kv.get("warn").and_then(|v| parse_bool(v)) {
                cfg.warn_user = v;
            }
            save_cfg(
                cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "automod updated",
            )
        }
        "blocklist" => {
            let mut cfg = AutomodConfig::load_for_guild(store, guild);
            match args
                .split_once(char::is_whitespace)
                .map(|(a, b)| (a, b.trim()))
            {
                Some(("add", term)) if !term.is_empty() => {
                    if !cfg.blocklist.iter().any(|t| t == term) {
                        cfg.blocklist.push(term.to_string());
                    }
                    save_cfg(
                        cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "term added",
                    )
                }
                Some(("remove", term)) if !term.is_empty() => {
                    cfg.blocklist.retain(|t| t != term);
                    save_cfg(
                        cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "term removed",
                    )
                }
                _ if args.trim() == "list" || args.trim().is_empty() => {
                    if cfg.blocklist.is_empty() {
                        "Blocklist empty.".into()
                    } else {
                        format!("Blocklist:\n{}", cfg.blocklist.join("\n"))
                    }
                }
                _ => "Usage: /blocklist add|remove|list <term>".into(),
            }
        }
        "setthreat" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setthreat enabled=true".into();
            }
            let mut cfg = ThreatUrlsConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            save_cfg(
                cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "threat-url updated",
            )
        }
        "strikes" => {
            let list = store.list_link_strikes_for_guild(guild, 15);
            if list.is_empty() {
                "No strikes recorded.".into()
            } else {
                let lines: Vec<String> = list
                    .iter()
                    .map(|s| {
                        let reason = s.last_reason.as_deref().unwrap_or("—");
                        format!("• <@{}> ×{} — {}", s.discord_user_id, s.count, reason)
                    })
                    .collect();
                format!("*Recent strikes*\n{}", lines.join("\n"))
            }
        }
        "setmodlog" => {
            let ch = args.trim();
            if ch.is_empty() {
                return "Usage: /setmodlog <channel_id>".into();
            }
            let mut mc = ModConfig::load_for_guild(store, guild);
            mc.mod_log_channel_id = ch.to_string();
            save_cfg(
                mc.validate(),
                || mc.save_for_guild(store, guild),
                "mod-log channel set",
            )
        }
        "setai" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setai enabled=true model=gpt-4o-mini".into();
            }
            let mut cfg = AiModConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("model") {
                cfg.model = v.clone();
            }
            save_cfg(
                cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "AI moderation updated",
            )
        }
        other => format!("Unknown `/{other}` — try `/modhelp`."),
    }
}

fn save_cfg(v: Result<(), String>, save: impl FnOnce() -> Result<(), String>, ok: &str) -> String {
    match v {
        Err(e) => format!("❌ {e}"),
        Ok(()) => match save() {
            Ok(()) => format!("✅ {ok}"),
            Err(e) => format!("❌ save failed: {e}"),
        },
    }
}

fn onoff(b: bool) -> &'static str {
    if b {
        "ON"
    } else {
        "off"
    }
}

fn parse_kv(args: &str) -> HashMap<String, String> {
    args.split_whitespace()
        .filter_map(|tok| {
            let (k, v) = tok.split_once('=')?;
            (!k.is_empty() && !v.is_empty()).then(|| (k.to_lowercase(), v.to_string()))
        })
        .collect()
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.to_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

fn split_cmd(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut parts = s.splitn(2, char::is_whitespace);
    let cmd = parts.next()?.to_lowercase();
    let args = parts.next().unwrap_or("").trim().to_string();
    Some((cmd, args))
}

fn strip_bot_mention(rt: &SlackRuntime, text: &str) -> String {
    let bot = rt.bot_user_id.lock().unwrap().clone();
    let Some(id) = bot else {
        return text.to_string();
    };
    text.replace(&format!("<@{id}>"), "")
        .replace(&format!("<@!{id}>"), "")
        .trim()
        .to_string()
}

// ── API helpers ──────────────────────────────────────────────────────────────

async fn apply_automod_action(
    rt: &SlackRuntime,
    guild: &str,
    channel: &str,
    user: &str,
    cfg: &AutomodConfig,
    v: &AutomodVerdict,
) {
    let reason = format!("automod/{}: {}", v.rule, v.reason);
    if cfg.action != AutomodAction::Warn {
        let _ = rt
            .store
            .record_link_strike_in(guild, user, &reason, Utc::now().timestamp(), 0);
    }
    match cfg.action {
        AutomodAction::Warn | AutomodAction::Delete => {
            if cfg.warn_user {
                ephemeral(
                    rt,
                    channel,
                    user,
                    &format!("Message removed ({})", v.reason),
                )
                .await;
            }
        }
        AutomodAction::Timeout | AutomodAction::Jail => {
            kick_from_channel(rt, channel, user).await;
            if cfg.warn_user {
                ephemeral(
                    rt,
                    channel,
                    user,
                    &format!("Removed from channel ({})", v.reason),
                )
                .await;
            }
        }
    }
    log_case(rt, guild, user, &reason).await;
}

async fn log_case(rt: &SlackRuntime, guild: &str, user: &str, reason: &str) {
    let id = rt
        .store
        .add_case(
            guild,
            user,
            "AutoMod",
            CaseAction::Note,
            reason,
            Utc::now().timestamp(),
            None,
        )
        .unwrap_or(0);
    if id == 0 {
        return;
    }
    let mc = ModConfig::load_for_guild(&*rt.store, guild);
    let ch = mc.mod_log_channel_id.trim();
    if !ch.is_empty() {
        channel_say(
            rt,
            ch,
            &format!("*Case #{id}* · Note · <@{user}>\n{reason}"),
        )
        .await;
    }
    crate::webhooks_out::emit(
        &rt.store,
        guild,
        EVENT_CASE,
        json!({
            "case_id": id,
            "user_id": user,
            "action": "note",
            "reason": reason,
            "moderator_id": "AutoMod",
        }),
    );
}

async fn remember_team(rt: &SlackRuntime, team_id: &str) {
    let newly = rt
        .state
        .seen_teams
        .lock()
        .unwrap()
        .insert(team_id.to_string());
    if !newly {
        return;
    }
    let name = team_info_name(rt, team_id)
        .await
        .unwrap_or_else(|| format!("Slack {team_id}"));
    if let Err(e) = rt.store.record_slack_team(team_id, &name, now_unix()) {
        eprintln!("⚠️ slack: record team {team_id}: {e}");
    } else {
        println!("💬 slack: registered workspace {name} ({team_id})");
    }
}

async fn resolve_bot_user(rt: &SlackRuntime) {
    let v = slack_api(rt, "auth.test", &json!({})).await;
    if let Some(id) = v.and_then(|v| v.get("user_id").and_then(|u| u.as_str()).map(String::from)) {
        *rt.bot_user_id.lock().unwrap() = Some(id);
    }
}

async fn team_info_name(rt: &SlackRuntime, team_id: &str) -> Option<String> {
    let v = slack_api(rt, "auth.test", &json!({})).await?;
    if v.get("team_id").and_then(|t| t.as_str()) == Some(team_id) {
        return v.get("team").and_then(|t| t.as_str()).map(String::from);
    }
    None
}

async fn user_display(rt: &SlackRuntime, user: &str) -> String {
    let v = slack_api(rt, "users.info", &json!({ "user": user })).await;
    v.and_then(|v| {
        v.pointer("/user/profile/display_name")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| v.pointer("/user/real_name").and_then(|s| s.as_str()))
            .or_else(|| v.pointer("/user/name").and_then(|s| s.as_str()))
            .map(String::from)
    })
    .unwrap_or_else(|| user.to_string())
}

async fn is_workspace_admin(rt: &SlackRuntime, team_id: &str, user: &str) -> Option<bool> {
    let key = format!("{team_id}:{user}");
    let now = monotonic_ms();
    {
        let cache = rt.state.admin_cache.lock().unwrap();
        if let Some((is_adm, at)) = cache.get(&key) {
            if now.saturating_sub(*at) < 60_000 {
                return Some(*is_adm);
            }
        }
    }
    let v = slack_api(rt, "users.info", &json!({ "user": user })).await?;
    let user_obj = v.get("user")?;
    let is_adm = user_obj
        .get("is_admin")
        .and_then(|b| b.as_bool())
        .unwrap_or(false)
        || user_obj
            .get("is_owner")
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
        || user_obj
            .get("is_primary_owner")
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
    let mut cache = rt.state.admin_cache.lock().unwrap();
    if cache.len() > 4096 {
        cache.clear();
    }
    cache.insert(key, (is_adm, now));
    Some(is_adm)
}

async fn delete_message(rt: &SlackRuntime, channel: &str, ts: &str) {
    let _ = slack_api(rt, "chat.delete", &json!({ "channel": channel, "ts": ts })).await;
}

async fn ephemeral(rt: &SlackRuntime, channel: &str, user: &str, text: &str) {
    let _ = slack_api(
        rt,
        "chat.postEphemeral",
        &json!({ "channel": channel, "user": user, "text": text }),
    )
    .await;
}

async fn channel_say(rt: &SlackRuntime, channel: &str, text: &str) {
    let _ = slack_api(
        rt,
        "chat.postMessage",
        &json!({ "channel": channel, "text": text }),
    )
    .await;
}

async fn channel_say_blocks(rt: &SlackRuntime, channel: &str, text: &str, blocks: &Value) -> bool {
    slack_api(
        rt,
        "chat.postMessage",
        &json!({ "channel": channel, "text": text, "blocks": blocks }),
    )
    .await
    .is_some()
}

/// Post plain text to a Slack channel (pollers / hosts without full [`SlackRuntime`]).
pub async fn post_channel_text(bot_token: &str, channel: &str, text: &str) -> bool {
    if bot_token.trim().is_empty() || channel.trim().is_empty() {
        return false;
    }
    let client = reqwest::Client::new();
    let res = client
        .post("https://slack.com/api/chat.postMessage")
        .bearer_auth(bot_token)
        .header("Content-Type", "application/json; charset=utf-8")
        .json(&json!({ "channel": channel, "text": text }))
        .timeout(Duration::from_secs(CALL_TIMEOUT_SECS))
        .send()
        .await;
    match res {
        Ok(r) => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v.get("ok").and_then(|o| o.as_bool()))
            .unwrap_or(false),
        Err(e) => {
            eprintln!("⚠️ slack post_channel_text: {e}");
            false
        }
    }
}

async fn kick_from_channel(rt: &SlackRuntime, channel: &str, user: &str) {
    let _ = slack_api(
        rt,
        "conversations.kick",
        &json!({ "channel": channel, "user": user }),
    )
    .await;
}

/// List public channels for dashboard pickers.
pub async fn list_channels(rt: &SlackRuntime) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cursor = String::new();
    for _ in 0..10 {
        let mut body = json!({
            "types": "public_channel,private_channel",
            "exclude_archived": true,
            "limit": 200,
        });
        if !cursor.is_empty() {
            body["cursor"] = json!(cursor);
        }
        let Some(v) = slack_api(rt, "conversations.list", &body).await else {
            break;
        };
        if let Some(arr) = v.get("channels").and_then(|c| c.as_array()) {
            for c in arr {
                let id = c.get("id").and_then(|i| i.as_str()).unwrap_or("");
                let name = c.get("name").and_then(|n| n.as_str()).unwrap_or("?");
                if id.is_empty() {
                    continue;
                }
                out.push(json!({ "id": id, "name": name, "type": 0 }));
            }
        }
        cursor = v
            .pointer("/response_metadata/next_cursor")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        if cursor.is_empty() {
            break;
        }
    }
    out.sort_by(|a, b| {
        let na = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let nb = b.get("name").and_then(|n| n.as_str()).unwrap_or("");
        na.cmp(nb)
    });
    out
}

async fn slack_api(rt: &SlackRuntime, method: &str, body: &Value) -> Option<Value> {
    // Default token (primary install). Prefer `slack_api_team` when team is known.
    slack_api_team(rt, "", method, body).await
}

async fn slack_api_team(
    rt: &SlackRuntime,
    team_id: &str,
    method: &str,
    body: &Value,
) -> Option<Value> {
    let token = rt.token_for(team_id);
    let res = rt
        .http
        .post(format!("https://slack.com/api/{method}"))
        .bearer_auth(token)
        .header("Content-Type", "application/json; charset=utf-8")
        .json(body)
        .timeout(Duration::from_secs(CALL_TIMEOUT_SECS))
        .send()
        .await
        .ok()?;
    let v: Value = res.json().await.ok()?;
    if v.get("ok").and_then(|o| o.as_bool()) != Some(true) {
        let err = v.get("error").and_then(|e| e.as_str()).unwrap_or("?");
        if method != "conversations.list" {
            eprintln!("⚠️ slack api {method}: {err}");
        }
        return None;
    }
    Some(v)
}

/// Post using the correct install token for a `slack:TEAM` guild (pollers).
pub async fn post_channel_text_for_guild(
    rt: &SlackRuntime,
    guild: &str,
    channel: &str,
    text: &str,
) -> bool {
    let token = rt.token_for_guild(guild);
    post_channel_text(token, channel, text).await
}

// ── tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guild_key() {
        assert_eq!(slack_guild("T123"), "slack:T123");
        assert!(is_slack_guild("slack:T1"));
    }

    #[test]
    fn signature_roundtrip() {
        let secret = "test_secret";
        let ts = now_unix().to_string();
        let body = br#"{"type":"url_verification","challenge":"abc"}"#;
        let base = format!("v0:{ts}:{}", String::from_utf8_lossy(body));
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(base.as_bytes());
        let digest = mac.finalize().into_bytes();
        let sig: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let sig = format!("v0={sig}");
        let mut headers = HeaderMap::new();
        headers.insert("X-Slack-Request-Timestamp", ts.parse().unwrap());
        headers.insert("X-Slack-Signature", sig.parse().unwrap());
        assert!(verify_signature(secret, &headers, body));
        assert!(!verify_signature("wrong", &headers, body));
    }

    #[test]
    fn parse_kv_and_commands() {
        let m = parse_kv("enabled=true threshold=3");
        assert_eq!(m.get("enabled").map(|s| s.as_str()), Some("true"));
        assert!(is_mod_command("modstatus"));
        assert!(is_mod_command("watch"));
        assert!(is_mod_command("ban"));
        assert!(is_mod_command("setmodlog"));
        assert!(!is_mod_command("explode"));
    }

    #[test]
    fn parse_user_and_reason_slack_mention() {
        let (u, r) = parse_user_and_reason("<@U0123ABC> spam links here").unwrap();
        assert_eq!(u, "U0123ABC");
        assert_eq!(r, "spam links here");
        let (u2, r2) = parse_user_and_reason("<@U99|nick> bad actor").unwrap();
        assert_eq!(u2, "U99");
        assert_eq!(r2, "bad actor");
        let (u3, r3) = parse_user_and_reason("U0123XYZ harassment").unwrap();
        assert_eq!(u3, "U0123XYZ");
        assert_eq!(r3, "harassment");
        assert!(parse_user_and_reason("").is_none());
    }
}
