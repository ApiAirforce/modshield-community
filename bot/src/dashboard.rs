//! Optional web dashboard — a small `axum` HTTP service run **inside the bot
//! process**, sharing the very same `redb` store as the gateway (so there is one
//! source of truth and no second database to keep in sync).
//!
//! It does what the slash commands do, in a browser: log in with Discord
//! (OAuth2), pick a server you manage, and view/edit every per-guild setting plus
//! the recent cases / strikes / jails. Writes go through the **same**
//! `core`-side `validate()` the slash commands use, so the two paths can't drift.
//!
//! Security model: Discord OAuth gives us the user's id + the guilds they're in
//! with their permission bitmask. A guild is editable only if the user has
//! **Manage Server** there (or is a configured bot owner) AND the bot is actually
//! in that guild. Sessions are opaque random tokens mirrored into redb
//! (`dash_session:{token}`) so a bot restart / deploy does **not** force
//! re-login. An in-memory map is a hot cache only. The dashboard stays OFF
//! unless `[dashboard]` is enabled with OAuth credentials.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{AppendHeaders, Html, IntoResponse, Redirect, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tower_http::services::ServeDir;

use airforce_modbot_core::{
    AiModConfig, AntinukeConfig, AppealsConfig, AutomodConfig, BrandConfig,
    CommunityInsightsConfig, ConfigStore, CustomCommandsConfig, FloodFilterConfig, GiveawaysConfig,
    JailConfig, LevelingConfig, LinkFilterConfig, ModConfig, RaidConfig, ReactionRolesConfig,
    ReportsConfig, ScheduledMessagesConfig, SocialAlertsConfig, StarboardConfig, StickyConfig,
    TempVoiceConfig, ThreatUrlsConfig, TicketsConfig, VerificationConfig, WatchlistConfig,
    WebhooksConfig, WelcomeConfig,
};

use crate::billing::{
    self, apply_webhook, verify_webhook_signature, BillingPlan, DeloPayClient, DeloPayConfig,
    SubStatus,
};
use crate::config::{BotConfig, PanelKind};
use crate::store::{
    Account, AckError, Alert, AlertAccess, ApiKey, ConfigAuditEntry, GuildClaim, LinkedIdentity,
    RedbStore, TeamInvite, TeamRole,
};

const DISCORD_API: &str = "https://discord.com/api/v10";
/// Discord `MANAGE_GUILD` permission bit.
const MANAGE_GUILD: u64 = 1 << 5;
/// Fallback defaults when operator settings blob is missing. Overridable via
/// `GET/PUT /api/admin/settings` and per-account `operator.session_ttl_secs`.
const DEFAULT_SESSION_TTL_SECS: i64 = 60 * 60 * 24 * 14; // 14 days
const DEFAULT_SESSION_SLIDE_REMAINING_SECS: i64 = 60 * 60 * 24 * 2; // 2 days
const DEFAULT_SESSION_GUILD_REFRESH_SECS: i64 = 60 * 60 * 6; // 6 hours
const DEFAULT_MAX_SESSIONS_PER_ACCOUNT: u32 = 20;
const SESSION_TTL_MIN_SECS: i64 = 60 * 15; // 15 minutes
const SESSION_TTL_MAX_SECS: i64 = 60 * 60 * 24 * 365; // 1 year
const OPERATOR_SETTINGS_KEY: &str = "operator_settings";

/// Global operator-tunable instance settings (persisted in redb).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct OperatorSettings {
    /// Default session lifetime in seconds for accounts without an override.
    #[serde(default = "default_session_ttl")]
    session_ttl_secs: i64,
    /// When remaining TTL drops below this, slide back to full TTL.
    #[serde(default = "default_session_slide")]
    session_slide_remaining_secs: i64,
    /// How often `/api/me` rebuilds the platform-admin guild snapshot.
    #[serde(default = "default_guild_refresh")]
    session_guild_refresh_secs: i64,
    /// Soft cap on concurrent sessions per account (0 = unlimited).
    #[serde(default = "default_max_sessions")]
    max_sessions_per_account: u32,
    /// When true, minting a new session kills the oldest if over the cap.
    #[serde(default = "default_true")]
    enforce_max_sessions: bool,
    /// Free-form operator notes about this instance (admin UI only).
    #[serde(default)]
    notes: String,
}

fn default_session_ttl() -> i64 {
    DEFAULT_SESSION_TTL_SECS
}
fn default_session_slide() -> i64 {
    DEFAULT_SESSION_SLIDE_REMAINING_SECS
}
fn default_guild_refresh() -> i64 {
    DEFAULT_SESSION_GUILD_REFRESH_SECS
}
fn default_max_sessions() -> u32 {
    DEFAULT_MAX_SESSIONS_PER_ACCOUNT
}
fn default_true() -> bool {
    true
}

impl Default for OperatorSettings {
    fn default() -> Self {
        Self {
            session_ttl_secs: DEFAULT_SESSION_TTL_SECS,
            session_slide_remaining_secs: DEFAULT_SESSION_SLIDE_REMAINING_SECS,
            session_guild_refresh_secs: DEFAULT_SESSION_GUILD_REFRESH_SECS,
            max_sessions_per_account: DEFAULT_MAX_SESSIONS_PER_ACCOUNT,
            enforce_max_sessions: true,
            notes: String::new(),
        }
    }
}

impl OperatorSettings {
    fn clamp(mut self) -> Self {
        self.session_ttl_secs = self
            .session_ttl_secs
            .clamp(SESSION_TTL_MIN_SECS, SESSION_TTL_MAX_SECS);
        self.session_slide_remaining_secs = self
            .session_slide_remaining_secs
            .clamp(60, self.session_ttl_secs);
        self.session_guild_refresh_secs =
            self.session_guild_refresh_secs.clamp(60, 60 * 60 * 24 * 7);
        self.max_sessions_per_account = self.max_sessions_per_account.min(200);
        self
    }
}

fn load_operator_settings(st: &AppState) -> OperatorSettings {
    st.store
        .get_config_blob(OPERATOR_SETTINGS_KEY)
        .and_then(|s| serde_json::from_str::<OperatorSettings>(&s).ok())
        .unwrap_or_default()
        .clamp()
}

fn save_operator_settings(st: &AppState, settings: &OperatorSettings) -> Result<(), String> {
    let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    st.store.set_config_blob(OPERATOR_SETTINGS_KEY, &json)
}

/// Effective session TTL for an account (per-user override → global → clamp).
fn effective_session_ttl(st: &AppState, account_id: &str) -> i64 {
    let global = load_operator_settings(st);
    let override_ttl = st
        .store
        .get_account(account_id)
        .and_then(|a| a.operator.session_ttl_secs);
    override_ttl
        .unwrap_or(global.session_ttl_secs)
        .clamp(SESSION_TTL_MIN_SECS, SESSION_TTL_MAX_SECS)
}

fn effective_max_sessions(st: &AppState, account_id: &str) -> u32 {
    let global = load_operator_settings(st);
    st.store
        .get_account(account_id)
        .and_then(|a| a.operator.max_sessions)
        .unwrap_or(global.max_sessions_per_account)
}

fn effective_guild_refresh_secs(st: &AppState) -> i64 {
    load_operator_settings(st).session_guild_refresh_secs
}

fn effective_slide_remaining(st: &AppState, account_id: &str) -> i64 {
    let global = load_operator_settings(st);
    let ttl = effective_session_ttl(st, account_id);
    global.session_slide_remaining_secs.min(ttl)
}

// ── shared state ─────────────────────────────────────────────────────────────

#[derive(Clone)]
struct AppState {
    #[cfg(test)]
    alert_origin: Option<String>,
    alert_budget: Arc<AlertBudget>,
    scoped_budget: Arc<AlertBudget>,
    store: Arc<RedbStore>,
    config: Arc<BotConfig>,
    /// Discord bot token — Discord API calls (guild list on OAuth login).
    bot_token: String,
    /// Telegram bot token — Telegram API (`getMe`/`getChatMember`) and the shared
    /// secret the Login-Widget HMAC is verified against. Empty = Telegram off.
    tg_token: String,
    /// The bot's Telegram @username (from `getMe`), needed to render the Telegram
    /// Login Widget. Empty if `getMe` failed — then Telegram login is offered off.
    bot_username: String,
    /// Whether email verification + password reset are on (env-gated SMTP). OFF
    /// by default: register stays frictionless, verify/reset are benign no-ops.
    email_enabled: bool,
    /// Sends verification / reset / invite mail. `NullMailer` (no-op) unless
    /// `email_enabled`.
    mailer: Arc<dyn Mailer>,
    /// Provider-agnostic SMS (Twilio / Vonage / HTTP webhook / off).
    sms: Arc<dyn crate::messaging::SmsGateway>,
    /// Validated external operator-dashboard panels (Plan 11); empty = none.
    panels: Arc<Vec<crate::config::PanelConfig>>,
    /// Dedicated no-redirect client for the panel API-proxy (SSRF hardening).
    panel_http: reqwest::Client,
    http: reqwest::Client,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    /// DeloPay client (disabled when DELOPAY_API_KEY unset).
    delopay: DeloPayClient,
    /// Optional Slack Events runtime (mounted at `/api/slack/events`).
    slack: Option<crate::slack::SlackRuntime>,
}

#[derive(Clone, Serialize, Deserialize)]
struct GuildInfo {
    id: String,
    name: String,
    icon: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    /// The dashboard account this session belongs to (effective user; may be
    /// the impersonation target).
    account_id: String,
    display_name: String,
    /// Manageable servers = union over the account's linked identities, computed
    /// at login (Telegram live via getChatMember, Discord from the login cache).
    guilds: Vec<GuildInfo>,
    expires_unix: i64,
    /// When set, this session is an impersonation: `account_id` is the target and
    /// these fields identify the real operator / team owner who started it.
    #[serde(default)]
    impersonator_id: Option<String>,
    #[serde(default)]
    impersonator_name: Option<String>,
    /// `"operator"` (global) or `"team"` (team-owner scoped).
    #[serde(default)]
    impersonation_via: Option<String>,
    /// Unix time when `guilds` was last rebuilt (for periodic refresh).
    #[serde(default)]
    guilds_refreshed_unix: i64,
}

impl Session {
    fn manages(&self, guild_id: &str) -> bool {
        self.guilds.iter().any(|g| g.id == guild_id)
    }

    fn is_impersonating(&self) -> bool {
        self.impersonator_id.is_some()
    }
}

/// Sends transactional mail (email verification, password reset, team invites).
/// Behind a trait so email stays opt-in: [`NullMailer`] (the default) drops
/// everything, and a real SMTP impl is selected at boot only when configured, so
/// a deploy without SMTP pays no send cost and leaks no address.
/// Result of a successful outbound email (for thread / provider_id).
pub struct MailReceipt {
    pub message_id: String,
}

pub trait Mailer: Send + Sync {
    fn send(&self, to: &str, subject: &str, body: &str) -> Result<(), String>;
    /// Plain + optional HTML multipart; returns Message-ID when known.
    fn send_rich(
        &self,
        to: &str,
        subject: &str,
        text: &str,
        _html: Option<&str>,
        _reply_to: Option<&str>,
    ) -> Result<MailReceipt, String> {
        self.send(to, subject, text)?;
        Ok(MailReceipt {
            message_id: String::new(),
        })
    }
}

/// Default mailer: succeeds without sending (email disabled).
struct NullMailer;
impl Mailer for NullMailer {
    fn send(&self, _to: &str, _subject: &str, _body: &str) -> Result<(), String> {
        Ok(())
    }
    fn send_rich(
        &self,
        to: &str,
        subject: &str,
        text: &str,
        html: Option<&str>,
        reply_to: Option<&str>,
    ) -> Result<MailReceipt, String> {
        let _ = (to, subject, text, html, reply_to);
        Ok(MailReceipt {
            message_id: format!("null-{}", crate::store::RedbStore::random_hex16()),
        })
    }
}

/// Select the mailer at boot from the environment. Email is ON only when
/// `DASHBOARD_EMAIL` is truthy AND every `SMTP_*` var is present; otherwise the
/// no-op [`NullMailer`] is used and verify/reset become benign no-ops.
fn build_mailer() -> (bool, Arc<dyn Mailer>) {
    match SmtpMailer::from_env() {
        Some(m) => (true, Arc::new(m)),
        None => (false, Arc::new(NullMailer)),
    }
}

/// A blocking SMTP mailer (lettre). Built once at boot from the environment;
/// `send` is called off the async runtime (see `send_mail_bg`).
struct SmtpMailer {
    from: String,
    transport: lettre::SmtpTransport,
}

impl SmtpMailer {
    /// Build from the environment, or `None` if email is off / a var is missing.
    /// `DASHBOARD_EMAIL` must be truthy AND `SMTP_HOST/PORT/USER/PASS/FROM` set.
    /// Port 465 → implicit TLS; anything else → STARTTLS.
    fn from_env() -> Option<Self> {
        let on = std::env::var("DASHBOARD_EMAIL")
            .ok()
            .map(|v| {
                matches!(
                    v.trim().to_lowercase().as_str(),
                    "1" | "on" | "true" | "yes"
                )
            })
            .unwrap_or(false);
        if !on {
            return None;
        }
        let get = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let host = get("SMTP_HOST")?;
        let port: u16 = get("SMTP_PORT")?.parse().ok()?;
        let user = get("SMTP_USER")?;
        let pass = get("SMTP_PASS")?;
        let from = get("SMTP_FROM")?;
        let creds = lettre::transport::smtp::authentication::Credentials::new(user, pass);
        let builder = if port == 465 {
            lettre::SmtpTransport::relay(&host).ok()?
        } else {
            lettre::SmtpTransport::starttls_relay(&host).ok()?
        };
        let transport = builder.port(port).credentials(creds).build();
        Some(Self { from, transport })
    }
}

impl Mailer for SmtpMailer {
    fn send(&self, to: &str, subject: &str, body: &str) -> Result<(), String> {
        self.send_rich(to, subject, body, None, None).map(|_| ())
    }

    fn send_rich(
        &self,
        to: &str,
        subject: &str,
        text: &str,
        html: Option<&str>,
        reply_to: Option<&str>,
    ) -> Result<MailReceipt, String> {
        use lettre::message::{header::ContentType, MultiPart, SinglePart};
        use lettre::Transport;
        let message_id = format!("<ms.{}@modshield>", crate::store::RedbStore::random_hex16());
        let mut builder = lettre::Message::builder()
            .from(
                self.from
                    .parse()
                    .map_err(|e| format!("bad SMTP_FROM: {e}"))?,
            )
            .to(to.parse().map_err(|e| format!("bad recipient: {e}"))?)
            .subject(subject)
            .message_id(Some(message_id.clone()));
        if let Some(rt) = reply_to.filter(|s| !s.trim().is_empty()) {
            builder = builder.reply_to(rt.parse().map_err(|e| format!("bad reply-to: {e}"))?);
        }
        let email = if let Some(html_body) = html.filter(|h| !h.trim().is_empty()) {
            builder
                .multipart(
                    MultiPart::alternative()
                        .singlepart(
                            SinglePart::builder()
                                .header(ContentType::TEXT_PLAIN)
                                .body(text.to_string()),
                        )
                        .singlepart(
                            SinglePart::builder()
                                .header(ContentType::TEXT_HTML)
                                .body(html_body.to_string()),
                        ),
                )
                .map_err(|e| e.to_string())?
        } else {
            builder
                .header(ContentType::TEXT_PLAIN)
                .body(text.to_string())
                .map_err(|e| e.to_string())?
        };
        self.transport.send(&email).map_err(|e| e.to_string())?;
        Ok(MailReceipt { message_id })
    }
}

/// Escape plain text for a simple HTML email body.
fn text_to_simple_html(text: &str) -> String {
    let esc = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!DOCTYPE html><html><body style=\"font-family:system-ui,sans-serif;line-height:1.5;color:#111\">{}</body></html>",
        esc.replace('\n', "<br>\n")
    )
}

/// Fire-and-forget a mail off the async runtime (blocking SMTP would otherwise
/// stall a worker). No-op when email is disabled. Errors are logged, not surfaced
/// — the caller's flow (register / forgot) never blocks on delivery.
fn send_mail_bg(st: &AppState, to: String, subject: String, body: String) {
    if !st.email_enabled {
        return;
    }
    let mailer = st.mailer.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(e) = mailer.send(&to, &subject, &body) {
            eprintln!("⚠️ dashboard: email send failed: {e}");
        }
    });
}

/// Start the dashboard HTTP server. Returns when the server stops (it normally
/// runs for the bot's lifetime). The caller spawns this alongside the gateway.
/// When `slack` is `Some`, Events API routes are mounted at `/api/slack/events`.
pub async fn serve(
    store: Arc<RedbStore>,
    config: Arc<BotConfig>,
    bot_token: String,
    tg_token: Option<String>,
    slack: Option<crate::slack::SlackRuntime>,
) {
    let http = reqwest::Client::new();
    let tg_token = tg_token.unwrap_or_default();
    // The Telegram Login Widget needs the bot's @username; fetch it once (with
    // the TELEGRAM token — not the Discord one). Empty token → Telegram off.
    // Fetch the bot's @username for the Login Widget, retrying a few times: at
    // startup the Telegram transport also calls getMe, and two getMe hits within
    // seconds can trip a transient rate-limit — a single failure would otherwise
    // hide the Telegram login button until the next restart.
    let bot_username = if tg_token.trim().is_empty() {
        String::new()
    } else {
        let mut name = String::new();
        for attempt in 0..3 {
            if let Some(u) = tg_get_me_username(&http, &tg_token).await {
                name = u;
                break;
            }
            if attempt < 2 {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
        if name.is_empty() {
            eprintln!("⚠️ dashboard: getMe for the Telegram @username failed after retries — the Telegram login button stays hidden until a restart succeeds");
        }
        name
    };
    let (email_enabled, mailer) = build_mailer();
    if email_enabled {
        println!("✉️  dashboard: email verification + password reset ON (SMTP configured)");
    }
    let panels = Arc::new(crate::panels::validate_panels(config.panels.clone()));
    if !panels.is_empty() {
        println!(
            "🔌 dashboard: {} external operator panel(s) configured",
            panels.len()
        );
    }
    let delopay_cfg = DeloPayConfig::from_env();
    if delopay_cfg.enabled {
        println!(
            "💳 dashboard: DeloPay billing ON ({})",
            delopay_cfg.base_url
        );
    } else {
        println!("💳 dashboard: DeloPay billing off (set DELOPAY_API_KEY to enable checkout)");
    }
    let delopay = DeloPayClient::new(http.clone(), delopay_cfg);
    // Path B renewals: every 6h charge mandates for subs nearing period end.
    if delopay.enabled() {
        let renew_store = store.clone();
        let renew_client = delopay.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(6 * 3600));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let n = billing::run_renewal_sweep(&renew_store, &renew_client).await;
                if n > 0 {
                    println!("💳 billing: renewal sweep charged {n} account(s)");
                }
            }
        });
    }
    let sms = crate::messaging::build_sms_gateway();
    // Lead retention: purge closed/spam/archived older than N days (0 = off).
    {
        let days: i64 = std::env::var("LEADS_RETENTION_DAYS")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(365);
        if days > 0 {
            let store_ret = store.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(6 * 3600));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tick.tick().await;
                    let now = billing::now_unix();
                    match store_ret.retain_old_leads(now, days * 86_400) {
                        Ok(n) if n > 0 => {
                            println!("📩 leads retention: deleted {n} old terminal lead(s)")
                        }
                        Err(e) => eprintln!("⚠️ leads retention: {e}"),
                        _ => {}
                    }
                }
            });
        }
    }
    // Weekly digests (email when SMTP on + always alerts inbox).
    {
        let store_d = store.clone();
        let mailer_d = mailer.clone();
        let email_d = email_enabled;
        let base = config.dashboard.base_url.clone();
        tokio::spawn(async move {
            println!("📊 dashboard: weekly digest poller started");
            crate::reports::run_digest_poller(store_d, mailer_d, email_d, base).await;
        });
    }
    let state = AppState {
        #[cfg(test)]
        alert_origin: None,
        alert_budget: Arc::new(AlertBudget::default()),
        scoped_budget: Arc::new(AlertBudget::default()),
        store,
        config: config.clone(),
        bot_token,
        tg_token,
        bot_username,
        email_enabled,
        mailer,
        sms,
        panels,
        panel_http: crate::panels::build_panel_client(),
        http,
        sessions: Arc::new(Mutex::new(HashMap::new())),
        delopay,
        slack,
    };

    let ui_dir = next_ui_requested().then(resolve_next_ui_dir).flatten();
    if let Some(dir) = &ui_dir {
        println!(
            "🖥️  dashboard UI: next · dist={} · classic at /legacy",
            dir.display()
        );
    } else {
        println!(
            "🖥️  dashboard UI: classic · set DASHBOARD_UI=next and build dashboard-web to switch"
        );
    }
    let has_slack = state.slack.is_some();
    let app = dashboard_router(state, ui_dir);

    let bind = &config.dashboard.bind;
    match tokio::net::TcpListener::bind(bind).await {
        Ok(listener) => {
            println!(
                "🖥️  dashboard listening on http://{bind} (login at {}/api/login)",
                config.dashboard.base_url
            );
            if has_slack {
                println!(
                    "💬 slack events: {}/api/slack/events",
                    config.dashboard.base_url.trim_end_matches('/')
                );
            }
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("❌ dashboard server error: {e}");
            }
        }
        Err(e) => eprintln!("❌ dashboard: could not bind {bind}: {e}"),
    }
}

fn dashboard_router(state: AppState, ui_dir: Option<PathBuf>) -> Router {
    // UI routes: static dashboard (`DASHBOARD_UI=next` + dashboard-web/dist) or classic vanilla.
    // Classic always available at /legacy for rollback during cutover.
    let app = Router::new()
        .route("/", get(ui_index))
        .route("/legacy", get(legacy_index))
        .route("/legacy/app.js", get(app_js))
        .route("/legacy/style.css", get(style_css))
        .route("/app.js", get(app_js))
        .route("/style.css", get(style_css))
        .route("/theme.js", get(theme_js))
        .route("/theme-presets.css", get(theme_presets_css))
        .route("/legacy/theme.js", get(theme_js))
        .route("/legacy/theme-presets.css", get(theme_presets_css))
        .route("/api/pubconfig", get(pubconfig))
        .route("/api/slack/events", post(slack_events))
        .route("/api/slack/commands", post(slack_commands))
        .route("/api/slack/interactions", post(slack_interactions))
        .route("/api/login", get(login))
        .route("/api/callback", get(callback))
        .route("/api/oauth/:provider/login", get(oauth_login))
        // Google/GitHub use GET ?code=…; Apple Sign In uses form_post → POST body.
        .route(
            "/api/oauth/:provider/callback",
            get(oauth_callback).post(oauth_callback_form),
        )
        .route("/api/tg-callback", get(tg_callback))
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/forgot", post(forgot_password))
        .route("/api/auth/reset", post(reset_password))
        .route("/api/verify", get(verify_email))
        .route("/api/logout", post(logout))
        .route("/api/me", get(me))
        // alerts / notifications inbox
        .route("/api/alerts", get(list_alerts))
        .route("/api/alerts/unread-count", get(alerts_unread_count))
        .route("/api/alerts/read-all", post(alerts_read_all))
        .route("/api/alerts/:id/read", post(alert_mark_read))
        // account self-service (name / password / email)
        .route("/api/me/name", put(set_display_name))
        .route("/api/me/password", put(set_password))
        .route("/api/me/email", put(set_email))
        .route("/api/me/theme", put(set_ui_theme))
        .route(
            "/api/me/digest",
            get(get_digest_prefs).put(put_digest_prefs),
        )
        .route("/api/me/digest/preview", get(preview_digest))
        .route("/api/me/digest/send", post(send_digest_now))
        .route("/api/me/resend-verification", post(resend_verification))
        // account: link / unlink providers to the current account
        .route("/api/link/:provider", get(link_start))
        .route("/api/tg-link", get(tg_link))
        .route("/api/me/identities/:provider/:uid", delete(unlink_identity))
        // billing (Plan 21 — DeloPay)
        .route("/api/billing/status", get(billing_status))
        .route("/api/billing/checkout", post(billing_checkout))
        .route("/api/billing/cancel", post(billing_cancel))
        .route("/api/billing/webhook", post(billing_webhook))
        // teams (Plan 10)
        .route("/api/teams", get(list_teams).post(create_team))
        .route(
            "/api/teams/:tid",
            get(team_detail).patch(rename_team).delete(delete_team),
        )
        .route("/api/teams/:tid/guilds", post(claim_guild))
        .route("/api/teams/:tid/guilds/:guild", delete(unclaim_guild))
        .route("/api/teams/:tid/members", get(list_members))
        .route(
            "/api/teams/:tid/members/:aid",
            patch(change_member_role).delete(remove_member),
        )
        .route(
            "/api/teams/:tid/members/:aid/impersonate",
            post(team_impersonate_member),
        )
        .route("/api/teams/:tid/transfer", post(transfer_ownership))
        .route(
            "/api/teams/:tid/invites",
            get(list_invites).post(create_invite),
        )
        .route("/api/teams/:tid/invites/:token", delete(revoke_invite))
        .route("/api/invites/:token", get(preview_invite))
        .route("/api/invites/:token/accept", post(accept_invite))
        // operator panel (bot owner only)
        .route("/api/admin/overview", get(admin_overview))
        .route("/api/admin/metrics", get(admin_metrics))
        .route(
            "/api/admin/dashboard-layout",
            get(admin_get_dashboard_layout).put(admin_put_dashboard_layout),
        )
        .route("/api/admin/accounts", get(admin_accounts))
        .route("/api/admin/teams", get(admin_teams))
        .route("/api/admin/servers", get(admin_servers))
        .route(
            "/api/admin/settings",
            get(admin_get_settings).put(admin_put_settings),
        )
        .route(
            "/api/admin/accounts/:aid",
            get(admin_get_account).patch(admin_patch_account),
        )
        .route(
            "/api/admin/accounts/:aid/kill-sessions",
            post(admin_kill_sessions),
        )
        .route("/api/admin/accounts/:aid/disabled", put(admin_set_disabled))
        .route(
            "/api/admin/accounts/:aid/impersonate",
            post(admin_impersonate),
        )
        .route("/api/impersonation/stop", post(stop_impersonation))
        .route("/api/admin/teams/:tid", delete(admin_delete_team))
        .route("/api/admin/panels", get(admin_panels))
        .route("/api/admin/panels/:id/data", get(admin_panel_data))
        // Enterprise leads inbox (Plan 22)
        .route("/api/admin/leads", get(admin_list_leads))
        .route(
            "/api/admin/leads/:id",
            get(admin_get_lead)
                .patch(admin_patch_lead)
                .delete(admin_delete_lead),
        )
        .route("/api/admin/leads/:id/messages", post(admin_lead_message))
        .route("/api/admin/leads/:id/invite", post(admin_lead_team_invite))
        .route(
            "/api/admin/leads/templates",
            get(admin_list_lead_templates).put(admin_put_lead_templates),
        )
        // Public contact form (CORS + rate limit; no session)
        .route(
            "/api/public/leads",
            post(public_create_lead).options(public_leads_options),
        )
        .route(
            "/api/public/leads/meta",
            get(public_leads_meta).options(public_leads_options),
        )
        // Inbound email / SMS webhooks (provider-normalized)
        .route("/api/webhooks/inbound-email", post(inbound_email_webhook))
        .route("/api/webhooks/inbound-sms", post(inbound_sms_webhook))
        .route("/api/guilds/:id/config", get(get_config))
        .route("/api/guilds/:id/config/export", get(export_config))
        .route("/api/guilds/:id/config/import", post(import_config))
        .route("/api/guilds/:id/config/clone", post(clone_config))
        .route("/api/guilds/:id/config/audit", get(list_config_audit))
        .route("/api/guilds/:id/config/:section", put(put_config))
        .route(
            "/api/guilds/:id/structure-snapshot",
            get(get_structure_snapshot).post(take_structure_snapshot),
        )
        .route(
            "/api/guilds/:id/structure-snapshot/restore",
            post(restore_structure_snapshot),
        )
        .route("/api/guilds/:id/discord/channels", get(list_guild_channels))
        .route("/api/guilds/:id/discord/roles", get(list_guild_roles))
        .route("/api/guilds/:id/slack/channels", get(list_slack_channels))
        .route(
            "/api/guilds/:id/onboarding",
            get(guild_onboarding).put(put_onboarding_meta),
        )
        .route("/api/guilds/:id/health", get(guild_health))
        .route("/api/guilds/:id/cases", get(list_cases))
        .route("/api/guilds/:id/cases/export", get(export_cases_csv))
        .route("/api/guilds/:id/cases/:case_id", patch(patch_case))
        .route("/api/guilds/:id/tickets", get(list_support_tickets))
        .route(
            "/api/guilds/:id/tickets/:ticket_id",
            patch(patch_support_ticket),
        )
        // Named config templates (save from a server, apply to others)
        .route("/api/templates", get(list_templates).post(create_template))
        .route("/api/templates/:id", delete(delete_template))
        .route("/api/templates/:id/apply", post(apply_template))
        .route("/api/guilds/:id/strikes", get(list_strikes))
        .route(
            "/api/guilds/:id/strikes/:user_id",
            delete(reset_guild_strike),
        )
        .route("/api/guilds/:id/jails", get(list_jails))
        .route(
            "/api/guilds/:id/jails/:user_id/unjail",
            post(unjail_guild_member),
        )
        .route("/api/guilds/:id/insights", get(guild_insights))
        .route(
            "/api/guilds/:id/community-insights",
            get(guild_community_insights),
        )
        .route("/api/guilds/:id/metrics", get(guild_metrics))
        .route(
            "/api/guilds/:id/widget-layout",
            get(guild_get_widget_layout).put(guild_put_widget_layout),
        )
        // API-key management (team owner/admin) — mints/lists/revokes keys for the
        // public /api/v1 surface. The plaintext key is returned only from POST.
        .route(
            "/api/teams/:tid/keys",
            get(list_team_keys).post(create_team_key),
        )
        .route("/api/teams/:tid/keys/:kid", delete(revoke_team_key))
        // Public, versioned, Bearer-key-authed API (Plan 12). Same store + same
        // validation as the dashboard; a key acts only on its team's servers.
        .route("/api/v1/me", get(v1_me))
        .route("/api/v1/servers", get(v1_servers))
        .route("/api/v1/servers/:guild/config", get(v1_get_config))
        .route(
            "/api/v1/servers/:guild/config/export",
            get(v1_export_config),
        )
        .route(
            "/api/v1/servers/:guild/config/import",
            post(v1_import_config),
        )
        .route("/api/v1/servers/:guild/config/clone", post(v1_clone_config))
        .route("/api/v1/servers/:guild/config/audit", get(v1_config_audit))
        .route("/api/v1/servers/:guild/config/:section", put(v1_put_config))
        .route(
            "/api/v1/servers/:guild/structure-snapshot",
            get(v1_get_structure_snapshot).post(v1_take_structure_snapshot),
        )
        .route(
            "/api/v1/servers/:guild/structure-snapshot/restore",
            post(v1_restore_structure_snapshot),
        )
        .route("/api/v1/servers/:guild/onboarding", get(v1_onboarding))
        .route("/api/v1/servers/:guild/insights", get(v1_insights))
        .route(
            "/api/v1/servers/:guild/community-insights",
            get(v1_community_insights),
        )
        .route("/api/v1/servers/:guild/cases", get(v1_cases))
        .route("/api/v1/servers/:guild/cases/:case_id", get(v1_case_one))
        .route("/api/v1/servers/:guild/strikes", get(v1_strikes))
        .route(
            "/api/v1/servers/:guild/strikes/:user_id",
            delete(v1_reset_strike),
        )
        .route("/api/v1/servers/:guild/jails", get(v1_jails))
        .route(
            "/api/v1/servers/:guild/actions/:action",
            post(v1_mod_action),
        )
        .route(
            "/api/v1/servers/:guild/webhooks/test",
            post(v1_webhook_test),
        );

    let app = match ui_dir {
        Some(dir) => app
            .nest_service("/assets", ServeDir::new(dir.join("assets")))
            .fallback(get(move |uri: Uri| next_spa_fallback(uri, dir))),
        None => app,
    };
    app.with_state(state).layer(axum::middleware::from_fn(
        crate::security_headers::security_headers_layer,
    ))
}

/// `DASHBOARD_UI=next` enables the Astro/Svelte app from `dashboard-web/dist` when present.
fn next_ui_requested() -> bool {
    std::env::var("DASHBOARD_UI")
        .map(|v| {
            let v = v.trim().to_ascii_lowercase();
            v == "next" || v == "svelte" || v == "react" || v == "1" || v == "true"
        })
        .unwrap_or(false)
}

fn next_ui_active() -> bool {
    next_ui_requested()
        && resolve_next_ui_dir()
            .map(|d| d.join("index.html").is_file())
            .unwrap_or(false)
}

/// Resolve the dashboard build output. Override with `DASHBOARD_NEXT_DIR`.
fn resolve_next_ui_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("DASHBOARD_NEXT_DIR") {
        let pb = PathBuf::from(p.trim());
        if pb.join("index.html").is_file() {
            return Some(pb);
        }
    }
    let path = PathBuf::from("dashboard-web/dist");
    path.join("index.html").is_file().then_some(path)
}

async fn ui_index() -> Response {
    if next_ui_active() {
        if let Some(dist) = resolve_next_ui_dir() {
            return disk_file_response(&dist.join("index.html"));
        }
    }
    legacy_index().await.into_response()
}

/// SPA fallback for nested dashboard paths (`/teams`, `/servers/…`). Never hijacks `/api/*`.
async fn next_spa_fallback(uri: Uri, dist: PathBuf) -> Response {
    let path = uri.path();
    if path.starts_with("/api") {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    }
    let rel = path.trim_start_matches('/');
    if !rel.is_empty() && !rel.contains("..") {
        let candidate = dist.join(rel);
        if candidate.is_file() {
            return disk_file_response(&candidate);
        }
    }
    disk_file_response(&dist.join("index.html"))
}

fn disk_file_response(path: &FsPath) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => {
            let ct = match path.extension().and_then(|e| e.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("js") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("svg") => "image/svg+xml",
                Some("json") => "application/json",
                Some("png") => "image/png",
                Some("woff2") => "font/woff2",
                _ => "application/octet-stream",
            };
            (
                [
                    (header::CONTENT_TYPE, ct),
                    (header::CACHE_CONTROL, "no-cache"),
                    (
                        header::CONTENT_SECURITY_POLICY,
                        crate::security_headers::FRAME_ANCESTORS_SELF,
                    ),
                    (
                        header::X_FRAME_OPTIONS,
                        crate::security_headers::X_FRAME_OPTIONS_SAMEORIGIN,
                    ),
                ],
                bytes,
            )
                .into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

// The error IS the ready-made 503 response — that is the point of the helper,
// and it is what the three call sites hand straight back to axum. Boxing it
// would buy an allocation on a cold path and cost every caller a deref.
#[allow(clippy::result_large_err)]
fn slack_rt_or_503(st: &AppState) -> Result<crate::slack::SlackRuntime, Response> {
    st.slack.clone().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Slack transport is not enabled on this host",
        )
            .into_response()
    })
}

/// Slack Events API (signature-verified). No session cookie — Slack signs the body.
async fn slack_events(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    match slack_rt_or_503(&st) {
        Ok(rt) => crate::slack::handle_events_http(rt, headers, body).await,
        Err(r) => r,
    }
}

async fn slack_commands(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    match slack_rt_or_503(&st) {
        Ok(rt) => crate::slack::handle_commands_http(rt, headers, body).await,
        Err(r) => r,
    }
}

async fn slack_interactions(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    match slack_rt_or_503(&st) {
        Ok(rt) => crate::slack::handle_interactions_http(rt, headers, body).await,
        Err(r) => r,
    }
}

// ── static assets (embedded — single self-contained binary) ──────────────────

/// Content fingerprint so CDN/browser caches cannot serve a stale app.js after
/// deploy. Origin already sends `Cache-Control: no-cache`, but Cloudflare on
/// app.modshield.xyz has been observed to rewrite that to `max-age=14400`.
fn asset_v(body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut h);
    h.finish()
}

// HTML always revalidated; script/css URLs carry `?v=<hash>` of their body.
async fn legacy_index() -> impl IntoResponse {
    // Protect the dashboard itself from being framed (clickjacking). We do NOT add
    // a script-src/default-src CSP: app.js loads the Telegram login widget from
    // telegram.org and Discord icons from cdn.discordapp.com, which a strict CSP
    // would silently break. `frame-ancestors` only restricts who may frame US — it
    // does not affect the external panels WE embed via <iframe>.
    let js = include_str!("web/app.js");
    let css = include_str!("web/style.css");
    let theme_js = include_str!("web/theme.js");
    // When served under /legacy, still load assets from root /app.js + /style.css
    // (also mirrored at /legacy/app.js for convenience).
    let html = include_str!("web/index.html")
        .replace(
            r#"href="/style.css""#,
            &format!(r#"href="/style.css?v={}""#, asset_v(css)),
        )
        .replace(
            r#"src="/theme.js""#,
            &format!(r#"src="/theme.js?v={}""#, asset_v(theme_js)),
        )
        .replace(
            r#"src="/app.js""#,
            &format!(r#"src="/app.js?v={}""#, asset_v(js)),
        );
    (
        [
            (header::CACHE_CONTROL, "no-cache"),
            (
                header::CONTENT_SECURITY_POLICY,
                crate::security_headers::FRAME_ANCESTORS_SELF,
            ),
            (
                header::X_FRAME_OPTIONS,
                crate::security_headers::X_FRAME_OPTIONS_SAMEORIGIN,
            ),
        ],
        Html(html),
    )
}
async fn app_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            // Prefer origin revalidation; `?v=` on the URL is the real CDN bust.
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        include_str!("web/app.js"),
    )
}
async fn style_css() -> impl IntoResponse {
    // Inline theme presets so @import is not required (single-file cache bust).
    let css = format!(
        "{}\n{}",
        include_str!("web/theme-presets.css"),
        include_str!("web/style.css")
            .replace("@import \"./theme-presets.css\";", "/* presets inlined */")
    );
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        css,
    )
}

async fn theme_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        include_str!("web/theme.js"),
    )
}

async fn theme_presets_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        include_str!("web/theme-presets.css"),
    )
}

// ── OAuth login flow ─────────────────────────────────────────────────────────

async fn login(State(st): State<AppState>) -> Response {
    if !oauth_provider_active(&st, "discord") {
        return (StatusCode::NOT_FOUND, "Discord login is not enabled").into_response();
    }
    let Some((client_id, _)) = provider_creds(&st, "discord") else {
        return (StatusCode::NOT_FOUND, "Discord login is not configured").into_response();
    };
    let redirect = format!(
        "{}/api/callback",
        st.config.dashboard.base_url.trim_end_matches('/')
    );
    let state = random_token();
    let url = format!(
        "{DISCORD_API}/oauth2/authorize?client_id={}&response_type=code&scope=identify%20guilds&redirect_uri={}&state={}&prompt=none",
        urlencode(&client_id),
        urlencode(&redirect),
        state,
    );
    // Stash the CSRF state in a short-lived cookie, then bounce to Discord.
    let cookie = format!("oauth_state={state}; Max-Age=600; Path=/; HttpOnly; SameSite=Lax");
    ([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response()
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

async fn callback(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let (Some(code), Some(state)) = (q.code, q.state) else {
        return (StatusCode::BAD_REQUEST, "missing code/state").into_response();
    };
    if cookie_value(&headers, "oauth_state").as_deref() != Some(state.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            "state mismatch — please retry login",
        )
            .into_response();
    }

    let Some((client_id, client_secret)) = provider_creds(&st, "discord") else {
        return (StatusCode::NOT_FOUND, "Discord login is not configured").into_response();
    };
    let redirect = format!(
        "{}/api/callback",
        st.config.dashboard.base_url.trim_end_matches('/')
    );

    // 1) exchange the code for a user access token.
    let token_res = st
        .http
        .post(format!("{DISCORD_API}/oauth2/token"))
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect.as_str()),
        ])
        .send()
        .await;
    let access_token = match token_res {
        Ok(r) if r.status().is_success() => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v["access_token"].as_str().map(String::from)),
        Ok(r) => {
            eprintln!("⚠️ dashboard oauth: token exchange returned {}", r.status());
            None
        }
        Err(e) => {
            eprintln!("⚠️ dashboard oauth: token exchange failed: {e}");
            None
        }
    };
    let Some(access_token) = access_token else {
        return (StatusCode::BAD_GATEWAY, "Discord login failed").into_response();
    };

    // 2) who is this + which guilds do they manage? Both guild lists are paged
    //    (`?after=`) so a user or bot in >200 guilds isn't silently truncated.
    let user = discord_get(&st.http, "/users/@me", &format!("Bearer {access_token}")).await;
    let Some(user) = user else {
        return (
            StatusCode::BAD_GATEWAY,
            "could not read your Discord profile",
        )
            .into_response();
    };
    let user_guilds = discord_all_guilds(&st.http, &format!("Bearer {access_token}")).await;
    let user_id = user["id"].as_str().unwrap_or_default().to_string();
    let username = user["username"].as_str().unwrap_or("user").to_string();

    // 3) which guilds is the BOT in? (only those are editable).
    let bot_guilds = discord_all_guilds(&st.http, &format!("Bot {}", st.bot_token)).await;
    let bot_guild_ids: std::collections::HashSet<String> = bot_guilds
        .iter()
        .filter_map(|g| g["id"].as_str().map(String::from))
        .collect();

    // editable = the user has Manage Server (or owns it, or is a bot owner) AND
    // the bot is in the guild.
    let is_bot_owner = st.config.is_owner(&user_id);
    let guilds: Vec<GuildInfo> = user_guilds
        .iter()
        .filter_map(|g| {
            let id = g["id"].as_str()?.to_string();
            if !bot_guild_ids.contains(&id) {
                return None;
            }
            let owner = g["owner"].as_bool().unwrap_or(false);
            let perms = g["permissions"]
                .as_str()
                .and_then(|p| p.parse::<u64>().ok())
                .unwrap_or(0);
            if owner || is_bot_owner || perms & MANAGE_GUILD != 0 {
                Some(GuildInfo {
                    id,
                    name: g["name"].as_str().unwrap_or("server").to_string(),
                    icon: g["icon"].as_str().map(String::from),
                })
            } else {
                None
            }
        })
        .collect();

    // 4) cache the guilds this identity manages, then either LINK it to the
    //    account that started an in-flight link, or resolve/create the account
    //    for this Discord identity and mint a session.
    cache_discord_guilds(&st, &user_id, &guilds);
    if let Some(acct_id) = take_link_state(&st, &state) {
        return link_identity_response(&st, &acct_id, "discord", &user_id, Some(&username)).await;
    }
    let acct = account_for_identity(&st, "discord", &user_id, Some(&username));
    if acct.disabled {
        return Redirect::to("/?login_error=disabled").into_response();
    }
    let session_cookie = mint_account_session(&st, &acct).await;
    // The CSRF state nonce is single-use — clear it now that it has been consumed.
    let clear_state = "oauth_state=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax".to_string();
    // NOTE: must be `AppendHeaders`, not a plain `[(K, V); N]` array — the array
    // impl of `IntoResponseParts` *inserts* (overwrites) per key, so a second
    // `Set-Cookie` would clobber the session cookie. `AppendHeaders` appends, so
    // both the session cookie and the state-clearing cookie survive.
    (
        AppendHeaders([
            (header::SET_COOKIE, session_cookie),
            (header::SET_COOKIE, clear_state),
        ]),
        Redirect::to("/"),
    )
        .into_response()
}

// ── Telegram login (Login Widget) ────────────────────────────────────────────
// The Telegram Login Widget redirects here with signed user fields. We verify
// the HMAC (key = SHA-256(bot_token)) exactly like Telegram documents, then mint
// a session whose server list is the chats the bot knows AND the user administers.
// No OAuth round-trip and no user token — the bot token is the shared secret.

/// Maximum age of a Login-Widget payload we accept (replay window).
const TG_LOGIN_MAX_AGE_SECS: i64 = 24 * 60 * 60;

async fn tg_callback(
    State(st): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let now = chrono::Utc::now().timestamp();
    let Some(tg_user_id) = verify_tg_login(&params, &st.tg_token, now) else {
        return (
            StatusCode::BAD_REQUEST,
            "Telegram login could not be verified — please retry",
        )
            .into_response();
    };
    let username = params
        .get("username")
        .or_else(|| params.get("first_name"))
        .map(String::as_str);
    let acct = account_for_identity(&st, "telegram", &tg_user_id.to_string(), username);
    if acct.disabled {
        return Redirect::to("/?login_error=disabled").into_response();
    }
    let session_cookie = mint_account_session(&st, &acct).await;
    ([(header::SET_COOKIE, session_cookie)], Redirect::to("/")).into_response()
}

/// Verify a Telegram Login Widget payload; returns the authenticated Telegram
/// user id iff the HMAC checks out and the login is fresh. Per Telegram's spec:
/// `secret = SHA256(bot_token)`, then `HMAC-SHA256` over the `\n`-joined,
/// key-sorted `key=value` pairs of every field except `hash`.
fn verify_tg_login(
    params: &HashMap<String, String>,
    bot_token: &str,
    now_unix: i64,
) -> Option<i64> {
    let hash = params.get("hash")?;
    let auth_date: i64 = params.get("auth_date")?.parse().ok()?;
    // Reject stale payloads (replay) and ones dated in the future (clock skew).
    if now_unix - auth_date > TG_LOGIN_MAX_AGE_SECS || auth_date - now_unix > 300 {
        return None;
    }
    let mut fields: Vec<(&String, &String)> = params
        .iter()
        .filter(|(k, _)| k.as_str() != "hash")
        .collect();
    fields.sort_by(|a, b| a.0.cmp(b.0));
    let data_check = fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let secret_key = Sha256::digest(bot_token.trim().as_bytes());
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&secret_key).ok()?;
    mac.update(data_check.as_bytes());
    // Constant-time verification: decode the received hex hash and let the MAC
    // compare (never string-compare a secret-derived value).
    let expected = hex_decode(hash)?;
    mac.verify_slice(&expected).ok()?;

    params.get("id")?.parse().ok()
}

/// The chats the bot knows AND `tg_user_id` administers → the session's server
/// list, keyed `tg:{chat_id}` so the config/read routes work unchanged. A
/// configured bot owner sees every known chat; everyone else is gated by
/// `getChatMember` (fail-closed on a lookup error).
async fn tg_admin_guilds(st: &AppState, tg_user_id: i64) -> Vec<GuildInfo> {
    let is_owner = st.config.is_owner(&tg_user_id.to_string());
    let mut out = Vec::new();
    for chat in st.store.known_tg_chats() {
        let manages =
            is_owner || tg_is_admin(&st.http, &st.tg_token, chat.chat_id, tg_user_id).await;
        if manages {
            // A config-only chat (never seen since restart) has no stored title —
            // ask Telegram for it so the picker shows the real group name.
            let name = if !chat.title.is_empty() {
                chat.title
            } else {
                tg_get_chat_title(&st.http, &st.tg_token, chat.chat_id)
                    .await
                    .unwrap_or_else(|| format!("Chat {}", chat.chat_id))
            };
            out.push(GuildInfo {
                id: format!("tg:{}", chat.chat_id),
                name,
                icon: None,
            });
        }
    }
    out
}

/// A Telegram chat's title via `getChat` (for config-only chats with no stored
/// title yet).
async fn tg_get_chat_title(
    http: &reqwest::Client,
    bot_token: &str,
    chat_id: i64,
) -> Option<String> {
    let url = format!("https://api.telegram.org/bot{}/getChat", bot_token.trim());
    let v = http
        .get(&url)
        .query(&[("chat_id", chat_id.to_string())])
        .send()
        .await
        .ok()?
        .json::<Value>()
        .await
        .ok()?;
    v.pointer("/result/title")
        .and_then(|s| s.as_str())
        .map(String::from)
}

/// Is `user_id` an admin/creator of `chat_id`? `false` on any API error
/// (fail-closed: never grant access on a failed lookup).
async fn tg_is_admin(http: &reqwest::Client, bot_token: &str, chat_id: i64, user_id: i64) -> bool {
    let url = format!(
        "https://api.telegram.org/bot{}/getChatMember",
        bot_token.trim()
    );
    let res = http
        .get(&url)
        .query(&[
            ("chat_id", chat_id.to_string()),
            ("user_id", user_id.to_string()),
        ])
        .send()
        .await;
    match res {
        Ok(r) => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| {
                v.pointer("/result/status")
                    .and_then(|s| s.as_str())
                    .map(String::from)
            })
            .map(|s| s == "administrator" || s == "creator")
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// The bot's Telegram `@username` via `getMe` (for the Login Widget).
async fn tg_get_me_username(http: &reqwest::Client, bot_token: &str) -> Option<String> {
    let url = format!("https://api.telegram.org/bot{}/getMe", bot_token.trim());
    let v = http
        .get(&url)
        .send()
        .await
        .ok()?
        .json::<Value>()
        .await
        .ok()?;
    v.pointer("/result/username")
        .and_then(|s| s.as_str())
        .map(String::from)
}

/// Decode an even-length hex string to bytes. Operates on raw bytes (never
/// slices the `&str`), so a non-ASCII / multi-byte input from an attacker-
/// controlled `hash` field returns `None` instead of panicking on a non-char
/// boundary. Any non-hex byte → `None`.
fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    (0..b.len())
        .step_by(2)
        .map(|i| {
            let hi = (b[i] as char).to_digit(16)?;
            let lo = (b[i + 1] as char).to_digit(16)?;
            Some((hi << 4 | lo) as u8)
        })
        .collect()
}

async fn logout(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie_value(&headers, "session") {
        drop_session(&st, &token);
    }
    let cookie = "session=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax";
    ([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response()
}

/// Public (pre-login) config the SPA needs to render the login screen: which
/// login methods are available. No secrets, no auth.
async fn pubconfig(State(st): State<AppState>) -> Response {
    let tg_user = if st.bot_username.is_empty() {
        Value::Null
    } else {
        json!(st.bot_username)
    };
    // A ready-made "invite the bot" link (bot + slash-command scope, the mod
    // permission bitmask from the README) — shown to a user with no servers yet.
    // Only when Discord OAuth is configured (its client id == the app id).
    let discord_invite = if oauth_provider_active(&st, "discord") {
        provider_creds(&st, "discord").map(|(id, _)| {
            // Prefer nick-capable invite bitmask (Plan 25).
            format!(
                "https://discord.com/oauth2/authorize?client_id={id}&scope=bot+applications.commands&permissions=1099981466758"
            )
        })
    } else {
        None
    };
    Json(json!({
        "telegram_bot_username": tg_user,
        "discord": oauth_provider_active(&st, "discord"),
        "google": oauth_provider_active(&st, "google"),
        "github": oauth_provider_active(&st, "github"),
        "apple": oauth_provider_active(&st, "apple"),
        "email": st.email_enabled,
        "discord_invite": discord_invite,
    }))
    .into_response()
}

async fn me(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(mut s) = session_of(&st, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not logged in"})),
        )
            .into_response();
    };
    // Periodically refresh the platform-admin guild snapshot (not on every call).
    let now = chrono::Utc::now().timestamp();
    if !s.is_impersonating()
        && now.saturating_sub(s.guilds_refreshed_unix) >= effective_guild_refresh_secs(&st)
    {
        if let Some(acct) = st.store.get_account(&s.account_id) {
            if let Some(token) = cookie_value(&headers, "session") {
                s.guilds = build_guilds_for_account(&st, &acct).await;
                s.guilds_refreshed_unix = now;
                s.display_name = acct.display_name.clone();
                put_session(&st, &token, s.clone());
            }
        }
    }
    let acct = st.store.get_account(&s.account_id);
    // Linked identities (provider + the id, so the account screen can unlink one).
    let providers: Vec<Value> = acct
        .as_ref()
        .map(|a| a.identities.iter().map(|i| json!({"provider": i.provider, "user_id": i.provider_user_id, "username": i.username})).collect())
        .unwrap_or_default();
    let email = acct.as_ref().and_then(|a| a.email.clone());
    let email_verified = acct.as_ref().map(|a| a.email_verified).unwrap_or(false);
    let has_password = acct
        .as_ref()
        .map(|a| a.password_hash.is_some())
        .unwrap_or(false);
    let is_operator = acct
        .as_ref()
        .map(|a| account_is_operator(&st, a))
        .unwrap_or(false);

    // Teams grouped with the caller's role + each team's claimed servers.
    let teams_roles = st.store.teams_for_account(&s.account_id);
    let teams: Vec<Value> = teams_roles
        .iter()
        .map(|(t, role)| {
            let guilds: Vec<Value> = st
                .store
                .guilds_for_team(&t.id)
                .into_iter()
                .map(|c| json!({"id": c.guild, "name": c.name, "icon": c.icon, "platform": c.platform}))
                .collect();
            json!({"id": t.id, "name": t.name, "role": role.as_str(), "guilds": guilds})
        })
        .collect();
    // Derived "team owner vs plain user" badge — never a stored account field.
    let account_type = if teams_roles.iter().any(|(_, r)| *r == TeamRole::Owner) {
        "owner"
    } else if teams_roles.iter().any(|(_, r)| *r == TeamRole::Admin) {
        "admin"
    } else if !teams_roles.is_empty() {
        "member"
    } else {
        "user"
    };

    // "Servers you administer" that no team of yours has claimed — today's flat
    // derived list, minus anything already grouped under one of your teams.
    let mut unclaimed: Vec<GuildInfo> = s
        .guilds
        .iter()
        .filter(|g| match st.store.team_for_guild(&g.id) {
            None => true,
            Some(c) => st.store.member_role(&c.team_id, &s.account_id).is_none(),
        })
        .cloned()
        .collect();
    // Slack workspaces the bot has seen (Events API). Shown to operators and
    // to any account that can already manage something (non-empty guild list or
    // team membership) so staff can claim/configure without Slack OAuth.
    if is_operator || !teams_roles.is_empty() || !s.guilds.is_empty() {
        for team in st.store.known_slack_teams() {
            let id = format!("slack:{}", team.team_id);
            if st.store.team_for_guild(&id).is_some() {
                continue;
            }
            if unclaimed.iter().any(|g| g.id == id) {
                continue;
            }
            let name = if team.name.is_empty() {
                format!("Slack {}", team.team_id)
            } else {
                team.name
            };
            unclaimed.push(GuildInfo {
                id,
                name,
                icon: None,
            });
        }
    }

    let impersonation = match (
        &s.impersonator_id,
        &s.impersonator_name,
        &s.impersonation_via,
    ) {
        (Some(id), name, via) => Some(json!({
            "actor_id": id,
            "actor_name": name.as_deref().unwrap_or(""),
            "via": via.as_deref().unwrap_or("operator"),
            "target_id": s.account_id,
            "target_name": s.display_name,
        })),
        _ => None,
    };

    let ui_theme = acct.as_ref().and_then(|a| a.ui_theme.clone());

    Json(json!({
        "user": {
            "id": s.account_id,
            "name": s.display_name,
            "email": email,
            "email_verified": email_verified,
            "has_password": has_password,
            "providers": providers,
            "account_type": account_type,
            "is_operator": is_operator,
            "ui_theme": ui_theme,
        },
        "teams": teams,
        "unclaimed": unclaimed,
        "email_enabled": st.email_enabled,
        "billing": billing_status_json(&st, &s.account_id),
        "billing_enabled": st.delopay.enabled(),
        "impersonation": impersonation,
    }))
    .into_response()
}

fn billing_status_json(st: &AppState, account_id: &str) -> Value {
    let now = billing::now_unix();
    let sub = st.store.get_subscription(account_id);
    let premium = billing::is_premium(&sub, now);
    json!({
        "plan": sub.plan.as_str(),
        "status": sub.status.as_str(),
        "premium": premium,
        "current_period_end_unix": sub.current_period_end_unix,
        "cancel_at_period_end": sub.cancel_at_period_end,
        "prices": {
            "premium_monthly_cents": billing::PRICE_MONTHLY_CENTS,
            "premium_yearly_cents": billing::PRICE_YEARLY_CENTS,
            "currency": "USD",
        },
    })
}

async fn billing_status(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(s) = session_of(&st, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not logged in"})),
        )
            .into_response();
    };
    Json(billing_status_json(&st, &s.account_id)).into_response()
}

#[derive(Deserialize)]
struct CheckoutBody {
    plan: String,
}

async fn billing_checkout(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CheckoutBody>,
) -> Response {
    let Some(s) = session_of(&st, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not logged in"})),
        )
            .into_response();
    };
    if let Err((_, Json(err))) = deny_if_impersonating(&s) {
        return (StatusCode::FORBIDDEN, Json(err)).into_response();
    }
    if !st.delopay.enabled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "billing is not configured yet (DELOPAY_API_KEY)"})),
        )
            .into_response();
    }
    let plan = match BillingPlan::parse(&body.plan) {
        Some(p) if p.is_premium() => p,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "plan must be premium_monthly or premium_yearly"})),
            )
                .into_response();
        }
    };
    let acct = match st.store.get_account(&s.account_id) {
        Some(a) => a,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "account not found"})),
            )
                .into_response();
        }
    };
    let email = acct
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| e.contains('@'))
        .unwrap_or("");
    if email.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "add an email on your account before upgrading"})),
        )
            .into_response();
    }

    // Ensure DeloPay customer
    let customer_id = match st.store.get_billing_customer(&s.account_id) {
        Some(c) => c.delopay_customer_id,
        None => match st.delopay.create_customer(email, &acct.display_name).await {
            Ok(id) => {
                let c = billing::BillingCustomer {
                    account_id: s.account_id.clone(),
                    delopay_customer_id: id.clone(),
                    created_unix: billing::now_unix(),
                };
                if let Err(e) = st.store.put_billing_customer(&c) {
                    return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e})))
                        .into_response();
                }
                id
            }
            Err(e) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error": format!("DeloPay customer: {e}")})),
                )
                    .into_response();
            }
        },
    };

    let return_url = format!(
        "{}/?billing=success#account",
        st.config.dashboard.base_url.trim_end_matches('/')
    );
    match st
        .delopay
        .create_checkout_link(&customer_id, plan, &s.account_id, &return_url)
        .await
    {
        Ok((payment_id, url)) => {
            // Mark incomplete until webhook confirms.
            let mut sub = st.store.get_subscription(&s.account_id);
            sub.account_id = s.account_id.clone();
            sub.plan = plan;
            sub.status = SubStatus::Incomplete;
            sub.delopay_payment_id = Some(payment_id.clone());
            sub.updated_unix = billing::now_unix();
            let _ = st.store.put_subscription(&sub);
            Json(json!({"url": url, "payment_id": payment_id, "plan": plan.as_str()}))
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": format!("checkout failed: {e}")})),
        )
            .into_response(),
    }
}

async fn billing_cancel(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(s) = session_of(&st, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not logged in"})),
        )
            .into_response();
    };
    let mut sub = st.store.get_subscription(&s.account_id);
    if !sub.plan.is_premium() {
        return Json(json!({"ok": true, "message": "already free"})).into_response();
    }
    sub.cancel_at_period_end = true;
    sub.updated_unix = billing::now_unix();
    if let Some(mid) = sub.delopay_mandate_id.clone() {
        let _ = st.delopay.revoke_mandate(&mid).await;
        sub.delopay_mandate_id = None;
    }
    if let Err(e) = st.store.put_subscription(&sub) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response();
    }
    Json(json!({
        "ok": true,
        "cancel_at_period_end": true,
        "current_period_end_unix": sub.current_period_end_unix,
    }))
    .into_response()
}

async fn billing_webhook(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let sig = headers
        .get("x-webhook-signature-512")
        .or_else(|| headers.get("X-Webhook-Signature-512"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let secret = st.delopay.webhook_secret();
    if secret.is_empty() {
        // If no secret configured, still accept in dev only when API key also empty — otherwise require sig.
        if st.delopay.enabled() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "webhook secret not configured",
            )
                .into_response();
        }
    } else if !verify_webhook_signature(secret, &body, sig) {
        return (StatusCode::BAD_REQUEST, "invalid signature").into_response();
    }
    let event: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, format!("bad json: {e}")).into_response();
        }
    };
    match apply_webhook(&st.store, &event) {
        Ok(msg) => {
            println!("💳 billing webhook: {msg}");
            Json(json!({"received": true, "result": msg})).into_response()
        }
        Err(e) => {
            eprintln!("⚠️ billing webhook error: {e}");
            // 200 so DeloPay does not hammer retries on permanent mapping errors
            Json(json!({"received": true, "error": e})).into_response()
        }
    }
}

// ── email / password auth ────────────────────────────────────────────────────

#[derive(Deserialize)]
struct RegisterBody {
    email: String,
    password: String,
    #[serde(default)]
    display_name: Option<String>,
}

async fn register(State(st): State<AppState>, Json(body): Json<RegisterBody>) -> Response {
    let email = body.email.trim().to_lowercase();
    if !email.contains('@') || email.len() < 3 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "enter a valid email"})),
        )
            .into_response();
    }
    if body.password.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "password must be at least 8 characters"})),
        )
            .into_response();
    }
    if st.store.find_account_by_email(&email).is_some() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "an account with that email already exists"})),
        )
            .into_response();
    }
    let Some(hash) = hash_password(&body.password) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "could not hash password"})),
        )
            .into_response();
    };
    let display = body
        .display_name
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| email.split('@').next().unwrap_or("user").to_string());
    // When email is ON the account starts unverified and gets a verification
    // link; when OFF (the default) it's verified immediately so registration
    // stays frictionless and costs nothing.
    let acct = Account {
        id: random_token(),
        email: Some(email.clone()),
        email_verified: !st.email_enabled,
        password_hash: Some(hash),
        display_name: display,
        identities: Vec::new(),
        created_unix: chrono::Utc::now().timestamp(),
        disabled: false,
        ui_theme: None,
        operator: Default::default(),
    };
    if let Err(e) = st.store.save_account(&acct) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response();
    }
    if st.email_enabled {
        send_verification_email(&st, &acct.id, &email);
    }
    let cookie = mint_account_session(&st, &acct).await;
    ([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response()
}

/// Mint a single-use verification token (~24h) and mail its link. No-op if the
/// token write fails (the user can re-request via the resend flow later).
fn send_verification_email(st: &AppState, account_id: &str, email: &str) {
    let token = random_token();
    let exp = chrono::Utc::now().timestamp() + 24 * 60 * 60;
    if st
        .store
        .set_config_blob(&format!("verify:{token}"), &format!("{account_id}\n{exp}"))
        .is_err()
    {
        return;
    }
    let url = format!(
        "{}/api/verify?token={}",
        st.config.dashboard.base_url.trim_end_matches('/'),
        token
    );
    send_mail_bg(
        st,
        email.to_string(),
        "Verify your modbot dashboard email".to_string(),
        format!("Welcome! Confirm this address to finish setting up your account (link valid 24 hours):\n\n{url}\n\nIf you didn't sign up, you can ignore this email."),
    );
}

#[derive(Deserialize)]
struct LoginBody {
    email: String,
    password: String,
}

async fn auth_login(State(st): State<AppState>, Json(body): Json<LoginBody>) -> Response {
    let email = body.email.trim().to_lowercase();
    // One generic error for both "no such email" and "wrong password" — never
    // reveal which emails exist. On every miss path we still run one argon2
    // verify against a fixed dummy hash so the response time doesn't distinguish
    // a registered address (which would run argon2) from an unregistered one.
    let bad = || {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "wrong email or password"})),
        )
            .into_response()
    };
    let Some(acct) = st.store.find_account_by_email(&email) else {
        let _ = verify_password(&body.password, dummy_password_hash());
        return bad();
    };
    let Some(hash) = acct.password_hash.as_deref() else {
        let _ = verify_password(&body.password, dummy_password_hash());
        return bad();
    };
    if !verify_password(&body.password, hash) {
        return bad();
    }
    if acct.disabled {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "this account has been disabled"})),
        )
            .into_response();
    }
    let cookie = mint_account_session(&st, &acct).await;
    ([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response()
}

// ── config read / write (the same blobs the slash commands manage) ───────────

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

fn deny(code: StatusCode, msg: &str) -> (StatusCode, Json<Value>) {
    (code, Json(json!({ "error": msg })))
}

/// Whether a request needs read (GET), config write (PUT), or moderation rights
/// (forgive strikes / unjail) on a guild.
#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    Write,
    /// Cases list is Read; mutating moderation (strikes reset, unjail) is Moderate.
    Moderate,
}

/// The pure authz-union decision, factored out so it can be unit-tested without
/// an HTTP stack. `plat` = the caller is a platform-admin of the guild (today's
/// derived snapshot). `claim` = None when the guild is unclaimed, or Some(role)
/// where `role` is the caller's role in the claiming team (None = not a member).
/// Unclaimed → today's path exactly (platform-admin gets all). Claimed →
/// platform-admin OR a team role: Viewer read-only, Moderator read+mod actions,
/// Admin/Owner full write. A platform-admin is NEVER fenced out by a claim
/// (anti-lockout).
fn access_decision(plat: bool, claim: Option<Option<TeamRole>>, need: Access) -> bool {
    match claim {
        None => plat,
        Some(role) => match need {
            Access::Read => plat || role.is_some(),
            Access::Write => plat || role.is_some_and(|r| r.can_edit_guild()),
            Access::Moderate => plat || role.is_some_and(|r| r.can_moderate()),
        },
    }
}

/// Pure decision: may this account treat a known Slack workspace as "platform-admin"?
/// (Slack is not in Discord OAuth / TG getChatMember snapshots.)
///
/// Known workspace + (operator OR team Owner/Admin OR already manages another server).
fn slack_platform_admin(
    is_known: bool,
    is_operator: bool,
    has_team_edit: bool,
    manages_other_servers: bool,
) -> bool {
    is_known && (is_operator || has_team_edit || manages_other_servers)
}

/// Live check: account may configure this `slack:TEAM` workspace.
fn can_manage_slack_workspace(st: &AppState, s: &Session, guild: &str) -> bool {
    if !guild.starts_with("slack:") {
        return false;
    }
    let is_known = st.store.is_known_slack_guild(guild);
    let is_operator = st
        .store
        .get_account(&s.account_id)
        .is_some_and(|a| account_is_operator(st, &a));
    let has_team_edit = st
        .store
        .teams_for_account(&s.account_id)
        .iter()
        .any(|(_, r)| r.can_edit_guild());
    let manages_other = !s.guilds.is_empty();
    slack_platform_admin(is_known, is_operator, has_team_edit, manages_other)
}

/// Resolve the session and confirm it may access `guild` at `need`. The check is
/// the union of the derived platform-admin snapshot and (if the guild is claimed)
/// the caller's team role — resolved live from the store, so a role/claim change
/// takes effect without re-login. On a fresh DB every guild is unclaimed, so this
/// is byte-identical to the old "must be in session.guilds" gate for Discord/TG.
///
/// Slack workspaces (`slack:TEAM`) are not in the OAuth snapshot; they use
/// [`can_manage_slack_workspace`] as the platform-admin bit when the bot has seen them.
fn authorize(
    st: &AppState,
    headers: &HeaderMap,
    guild: &str,
    need: Access,
) -> Result<Session, (StatusCode, Json<Value>)> {
    let Some(s) = session_of(st, headers) else {
        return Err(deny(StatusCode::UNAUTHORIZED, "not logged in"));
    };
    let plat = s.manages(guild) || can_manage_slack_workspace(st, &s, guild);
    let claim = st
        .store
        .team_for_guild(guild)
        .map(|c| st.store.member_role(&c.team_id, &s.account_id));
    if !access_decision(plat, claim, need) {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "you don't manage that server (or the bot isn't in it)",
        ));
    }
    Ok(s)
}

/// Resolve the session, or a 401. For routes that aren't guild-scoped.
fn require_session(
    st: &AppState,
    headers: &HeaderMap,
) -> Result<Session, (StatusCode, Json<Value>)> {
    session_of(st, headers).ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "not logged in"))
}

/// Resolve the session AND the caller's role in team `tid`, or a 401/403.
fn require_team_role(
    st: &AppState,
    headers: &HeaderMap,
    tid: &str,
) -> Result<(Session, TeamRole), (StatusCode, Json<Value>)> {
    let s = require_session(st, headers)?;
    let role = st
        .store
        .member_role(tid, &s.account_id)
        .ok_or_else(|| deny(StatusCode::FORBIDDEN, "you are not a member of that team"))?;
    Ok((s, role))
}

/// Is this account a bot **operator** (super-admin of the hosted instance)? True
/// when any of its linked identities is a configured `owner_ids` entry. This is
/// the global authority, orthogonal to per-team roles.
fn account_is_operator(st: &AppState, acct: &Account) -> bool {
    acct.identities
        .iter()
        .any(|i| st.config.is_owner(&i.provider_user_id))
}

/// Resolve the session and confirm the account is an operator, or a 401/403.
fn require_operator(
    st: &AppState,
    headers: &HeaderMap,
) -> Result<Session, (StatusCode, Json<Value>)> {
    let s = require_session(st, headers)?;
    let acct = st
        .store
        .get_account(&s.account_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "account not found"))?;
    if !account_is_operator(st, &acct) {
        return Err(deny(StatusCode::FORBIDDEN, "operator access required"));
    }
    Ok(s)
}

/// Drop every live session belonging to `account_id`. Returns how many were cut.
/// Also drops sessions where this account is the *impersonator* (stop mid-view).
fn kill_account_sessions(st: &AppState, account_id: &str) -> usize {
    let mut killed = 0usize;
    // Durable rows first.
    for (key, raw) in st.store.config_pairs_with_prefix(SESSION_KEY_PREFIX) {
        let Ok(s) = serde_json::from_str::<Session>(&raw) else {
            continue;
        };
        if s.account_id == account_id || s.impersonator_id.as_deref() == Some(account_id) {
            let _ = st.store.delete_config_blob(&key);
            killed += 1;
        }
    }
    // Hot cache.
    let mut sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner());
    let before = sessions.len();
    sessions.retain(|_, s| {
        s.account_id != account_id && s.impersonator_id.as_deref() != Some(account_id)
    });
    killed += before - sessions.len();
    // Dedup count is fine as upper bound for logging; exact unique tokens
    // may be double-counted memory+disk — return durable kills preferentially.
    killed
}

/// Refuse account-security mutations while viewing as another user.
fn deny_if_impersonating(s: &Session) -> Result<(), (StatusCode, Json<Value>)> {
    if s.is_impersonating() {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "not available while impersonating — stop first",
        ));
    }
    Ok(())
}

/// Swap the current cookie's session to `target` while remembering the actor.
async fn begin_impersonation(
    st: &AppState,
    headers: &HeaderMap,
    actor: &Session,
    target: &Account,
    via: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    if actor.is_impersonating() {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "already impersonating — stop first",
        ));
    }
    if actor.account_id == target.id {
        return Err(deny(StatusCode::BAD_REQUEST, "cannot impersonate yourself"));
    }
    if target.disabled {
        return Err(deny(StatusCode::FORBIDDEN, "target account is disabled"));
    }
    if target.operator.block_impersonation {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "impersonation blocked for this account",
        ));
    }
    let token = cookie_value(headers, "session")
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "not logged in"))?;
    // Must already have a live session cookie (memory or durable).
    if session_of(st, headers).is_none() {
        return Err(deny(StatusCode::UNAUTHORIZED, "not logged in"));
    }
    let now = chrono::Utc::now().timestamp();
    let ttl = effective_session_ttl(st, &target.id);
    let guilds = build_guilds_for_account(st, target).await;
    let new_sess = Session {
        account_id: target.id.clone(),
        display_name: target.display_name.clone(),
        guilds,
        expires_unix: now + ttl,
        impersonator_id: Some(actor.account_id.clone()),
        impersonator_name: Some(actor.display_name.clone()),
        impersonation_via: Some(via.to_string()),
        guilds_refreshed_unix: now,
    };
    put_session(st, &token, new_sess);
    println!(
        "🎭 impersonate: {} ({}) → {} ({}) via={via}",
        actor.display_name, actor.account_id, target.display_name, target.id
    );
    Ok(())
}

/// Operator: view the dashboard as any non-operator account.
async fn admin_impersonate(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(aid): Path<String>,
) -> ApiResult {
    let actor = require_operator(&st, &headers)?;
    let target = st
        .store
        .get_account(&aid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "account not found"))?;
    if account_is_operator(&st, &target) {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "cannot impersonate another operator",
        ));
    }
    begin_impersonation(&st, &headers, &actor, &target, "operator").await?;
    Ok(Json(json!({
        "ok": true,
        "target_id": target.id,
        "target_name": target.display_name,
    })))
}

/// Team owner: view the dashboard as a member of that team (same powers as them).
async fn team_impersonate_member(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((tid, aid)): Path<(String, String)>,
) -> ApiResult {
    let (actor, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the team owner can impersonate members",
        ));
    }
    // Target must be a member of this team (including the owner themselves is blocked above).
    let _member_role = st
        .store
        .member_role(&tid, &aid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "not a member of this team"))?;
    let target = st
        .store
        .get_account(&aid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "account not found"))?;
    // Never let a team owner escalate into a global operator account.
    if account_is_operator(&st, &target) {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "cannot impersonate an operator account",
        ));
    }
    begin_impersonation(&st, &headers, &actor, &target, "team").await?;
    Ok(Json(json!({
        "ok": true,
        "target_id": target.id,
        "target_name": target.display_name,
    })))
}

/// End impersonation and restore the actor's normal session (same cookie).
async fn stop_impersonation(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let actor_id = s
        .impersonator_id
        .clone()
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "not impersonating"))?;
    let token = cookie_value(&headers, "session")
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "not logged in"))?;
    let actor = st
        .store
        .get_account(&actor_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "actor account not found"))?;
    if actor.disabled {
        // Drop the session entirely if the actor was disabled mid-impersonation.
        drop_session(&st, &token);
        return Err(deny(StatusCode::FORBIDDEN, "your account is disabled"));
    }
    let now = chrono::Utc::now().timestamp();
    let ttl = effective_session_ttl(&st, &actor.id);
    let guilds = build_guilds_for_account(&st, &actor).await;
    let restored = Session {
        account_id: actor.id.clone(),
        display_name: actor.display_name.clone(),
        guilds,
        expires_unix: now + ttl,
        impersonator_id: None,
        impersonator_name: None,
        impersonation_via: None,
        guilds_refreshed_unix: now,
    };
    if session_of(&st, &headers).is_none() {
        return Err(deny(StatusCode::UNAUTHORIZED, "not logged in"));
    }
    put_session(&st, &token, restored);
    println!(
        "🎭 impersonate stop: back to {} ({})",
        actor.display_name, actor.id
    );
    Ok(Json(json!({
        "ok": true,
        "account_id": actor.id,
        "display_name": actor.display_name,
    })))
}

/// The full per-guild configuration as one JSON object. Shared by the
/// session-authed dashboard read and the Bearer-keyed `/api/v1` read, so the two
/// never drift.
fn guild_config_json(s: &RedbStore, guild: &str) -> Value {
    json!({
        "link": LinkFilterConfig::load_for_guild(s, guild),
        "flood": FloodFilterConfig::load_for_guild(s, guild),
        "automod": AutomodConfig::load_for_guild(s, guild),
        "jail": JailConfig::load_for_guild(s, guild),
        "raid": RaidConfig::load_for_guild(s, guild),
        "antinuke": AntinukeConfig::load_for_guild(s, guild),
        "ai": AiModConfig::load_for_guild(s, guild),
        "mod": ModConfig::load_for_guild(s, guild),
        "leveling": LevelingConfig::load_for_guild(s, guild),
        "community_insights": CommunityInsightsConfig::load_for_guild(s, guild),
        "reaction_roles": ReactionRolesConfig::load_for_guild(s, guild),
        "welcome": WelcomeConfig::load_for_guild(s, guild),
        "custom_commands": CustomCommandsConfig::load_for_guild(s, guild),
        "social_alerts": SocialAlertsConfig::load_for_guild(s, guild),
        "scheduled_messages": ScheduledMessagesConfig::load_for_guild(s, guild),
        "temp_voice": TempVoiceConfig::load_for_guild(s, guild),
        "giveaways": GiveawaysConfig::load_for_guild(s, guild),
        "starboard": StarboardConfig::load_for_guild(s, guild),
        "tickets": TicketsConfig::load_for_guild(s, guild),
        "verification": VerificationConfig::load_for_guild(s, guild),
        "appeals": AppealsConfig::load_for_guild(s, guild),
        "sticky": StickyConfig::load_for_guild(s, guild),
        "threat_urls": ThreatUrlsConfig::load_for_guild(s, guild),
        "reports": ReportsConfig::load_for_guild(s, guild),
        "webhooks": WebhooksConfig::load_for_guild(s, guild),
        "watchlist": WatchlistConfig::load_for_guild(s, guild),
        "brand": BrandConfig::load_for_guild(s, guild),
    })
}

/// Deserialize `body` into the right config type, stamp the guild, validate via
/// the SAME `core` logic the slash commands use, then persist. One source of
/// truth for every write path (dashboard + `/api/v1`).
fn save_guild_section(
    s: &RedbStore,
    guild: &str,
    section: &str,
    body: Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    macro_rules! save {
        ($ty:ty) => {{
            let mut cfg: $ty = serde_json::from_value(body)
                .map_err(|e| deny(StatusCode::BAD_REQUEST, &format!("bad config: {e}")))?;
            cfg.guild_id = guild.to_string();
            cfg.validate()
                .map_err(|e| deny(StatusCode::BAD_REQUEST, &e))?;
            cfg.save_for_guild(s, guild)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        }};
    }
    match section {
        // Plan 24 Phase 2: normalize whitelist like AF admin / slash `/whitelist`.
        "link" => {
            let mut cfg: LinkFilterConfig = serde_json::from_value(body)
                .map_err(|e| deny(StatusCode::BAD_REQUEST, &format!("bad config: {e}")))?;
            cfg.guild_id = guild.to_string();
            cfg.normalize_whitelist();
            cfg.validate()
                .map_err(|e| deny(StatusCode::BAD_REQUEST, &e))?;
            cfg.save_for_guild(s, guild)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        }
        "flood" => save!(FloodFilterConfig),
        "automod" => save!(AutomodConfig),
        "jail" => save!(JailConfig),
        "raid" => save!(RaidConfig),
        "antinuke" => save!(AntinukeConfig),
        "ai" => save!(AiModConfig),
        "mod" => save!(ModConfig),
        "leveling" => save!(LevelingConfig),
        "community_insights" => save!(CommunityInsightsConfig),
        "reaction_roles" => save!(ReactionRolesConfig),
        "welcome" => save!(WelcomeConfig),
        "custom_commands" => save!(CustomCommandsConfig),
        "social_alerts" => save!(SocialAlertsConfig),
        "scheduled_messages" => save!(ScheduledMessagesConfig),
        "temp_voice" => save!(TempVoiceConfig),
        "giveaways" => save!(GiveawaysConfig),
        "starboard" => save!(StarboardConfig),
        "tickets" => save!(TicketsConfig),
        "verification" => save!(VerificationConfig),
        "appeals" => save!(AppealsConfig),
        "sticky" => save!(StickyConfig),
        "threat_urls" => save!(ThreatUrlsConfig),
        "reports" => save!(ReportsConfig),
        "webhooks" => save!(WebhooksConfig),
        "watchlist" => save!(WatchlistConfig),
        "brand" => save!(BrandConfig),
        other => {
            return Err(deny(
                StatusCode::NOT_FOUND,
                &format!("unknown section `{other}`"),
            ))
        }
    }
    Ok(())
}

async fn get_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    Ok(Json(guild_config_json(&st.store, &guild)))
}

/// Full config export (backup). Same shape as GET config.
async fn export_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!({
        "version": 1,
        "guild_id": guild,
        "exported_unix": billing::now_unix(),
        "config": guild_config_json(&st.store, &guild),
    })))
}

/// Restore config sections from a previous export. Unknown keys are ignored.
async fn import_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let sess = authorize(&st, &headers, &guild, Access::Write)?;
    let config = body
        .get("config")
        .cloned()
        .or_else(|| {
            // Allow raw section map as body.
            if body.get("link").is_some() || body.get("mod").is_some() {
                Some(body.clone())
            } else {
                None
            }
        })
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "missing config object"))?;
    let result = apply_guild_config_map(&st.store, &guild, &config)?;
    let sections = config
        .as_object()
        .map(|o| o.keys().cloned().collect::<Vec<_>>().join(","))
        .unwrap_or_else(|| "*".into());
    record_config_audit(
        &st.store,
        &guild,
        &sess.account_id,
        &sess.display_name,
        "import",
        &sections,
        "import",
    );
    Ok(result)
}

/// Copy all (or selected) config sections from another guild the caller can read.
/// Channel/role snowflakes are server-specific — re-map them on the target after clone.
async fn clone_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let from = body
        .get("from")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            deny(
                StatusCode::BAD_REQUEST,
                "body.from (source guild id) is required",
            )
        })?;
    if from == guild {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "cannot clone a server onto itself",
        ));
    }
    authorize(&st, &headers, from, Access::Read)?;
    let sess = authorize(&st, &headers, &guild, Access::Write)?;

    let full = guild_config_json(&st.store, from);
    let config = if let Some(sections) = body.get("sections").and_then(|v| v.as_array()) {
        let keys: Vec<&str> = sections.iter().filter_map(|v| v.as_str()).collect();
        if keys.is_empty() {
            return Err(deny(
                StatusCode::BAD_REQUEST,
                "sections must be a non-empty array of section names",
            ));
        }
        let mut filtered = serde_json::Map::new();
        for k in keys {
            if let Some(val) = full.get(k) {
                filtered.insert(k.to_string(), val.clone());
            }
        }
        if filtered.is_empty() {
            return Err(deny(
                StatusCode::BAD_REQUEST,
                "no matching sections found on source",
            ));
        }
        Value::Object(filtered)
    } else {
        full
    };

    let result = apply_guild_config_map(&st.store, &guild, &config)?;
    let sections = config
        .as_object()
        .map(|o| o.keys().cloned().collect::<Vec<_>>().join(","))
        .unwrap_or_else(|| "*".into());
    record_config_audit(
        &st.store,
        &guild,
        &sess.account_id,
        &sess.display_name,
        "clone",
        &format!("{from}→{sections}"),
        "clone",
    );
    println!("🖥️  dashboard: config clone {from} → {guild}");
    Ok(result)
}

fn record_config_audit(
    store: &RedbStore,
    guild: &str,
    actor_id: &str,
    actor_label: &str,
    source: &str,
    section: &str,
    action: &str,
) {
    let entry = ConfigAuditEntry {
        unix: billing::now_unix(),
        actor_id: actor_id.to_string(),
        actor_label: actor_label.to_string(),
        source: source.to_string(),
        section: section.to_string(),
        action: action.to_string(),
    };
    if let Err(e) = store.push_config_audit(guild, entry) {
        eprintln!("⚠️ config audit {guild}: {e}");
    }
}

async fn list_config_audit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    let limit = q.limit.unwrap_or(50).min(200);
    Ok(Json(json!({
        "entries": st.store.list_config_audit(&guild, limit),
    })))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct OnboardingMeta {
    /// Checklist item ids the user chose to skip.
    #[serde(default)]
    skipped: Vec<String>,
    /// User explicitly marked setup complete (even if items remain).
    #[serde(default)]
    complete_ack: bool,
}

fn onboarding_meta_key(guild: &str) -> String {
    format!("onboarding_meta:{guild}")
}

fn load_onboarding_meta(store: &RedbStore, guild: &str) -> OnboardingMeta {
    store
        .get_config_blob(&onboarding_meta_key(guild))
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_onboarding_meta(
    store: &RedbStore,
    guild: &str,
    meta: &OnboardingMeta,
) -> Result<(), String> {
    let j = serde_json::to_string(meta).map_err(|e| e.to_string())?;
    store.set_config_blob(&onboarding_meta_key(guild), &j)
}

fn onboarding_for_guild(store: &RedbStore, guild: &str) -> Value {
    use airforce_modbot_core::{
        onboarding_checklist, AntinukeConfig, AutomodConfig, FloodFilterConfig, JailConfig,
        LinkFilterConfig, ModConfig, OnboardingSnapshot, ReportsConfig, ThreatUrlsConfig,
        VerificationConfig, WebhooksConfig,
    };
    let modc = ModConfig::load_for_guild(store, guild);
    let snap = OnboardingSnapshot {
        is_discord: !guild.starts_with("tg:") && !guild.starts_with("slack:"),
        mod_log_set: !modc.mod_log_channel_id.trim().is_empty(),
        link_filter_on: LinkFilterConfig::load_for_guild(store, guild).enabled,
        flood_on: FloodFilterConfig::load_for_guild(store, guild).enabled,
        automod_on: AutomodConfig::load_for_guild(store, guild).enabled,
        jail_on: JailConfig::load_for_guild(store, guild).enabled,
        antinuke_on: AntinukeConfig::load_for_guild(store, guild).enabled,
        verification_on: VerificationConfig::load_for_guild(store, guild).enabled,
        threat_urls_on: ThreatUrlsConfig::load_for_guild(store, guild).enabled,
        reports_on: ReportsConfig::load_for_guild(store, guild).enabled,
        has_structure_snapshot: store.get_structure_snapshot(guild).is_some(),
        webhooks_on: WebhooksConfig::load_for_guild(store, guild).enabled,
    };
    let meta = load_onboarding_meta(store, guild);
    let skipped: std::collections::HashSet<&str> =
        meta.skipped.iter().map(|s| s.as_str()).collect();
    let items = onboarding_checklist(&snap);
    let total = items.len() as u32;
    let mut configured = 0u32;
    let mut resolved = 0u32;
    let item_json: Vec<Value> = items
        .iter()
        .map(|i| {
            let is_skipped = skipped.contains(i.id);
            if i.ok {
                configured += 1;
                resolved += 1;
            } else if is_skipped {
                resolved += 1;
            }
            json!({
                "id": i.id,
                "label": i.label,
                "ok": i.ok,
                "skipped": is_skipped,
                "resolved": i.ok || is_skipped,
                "hint": i.hint,
                "settings_section": settings_section_for_onboarding(i.id),
            })
        })
        .collect();
    // No steps to resolve counts as fully done, hence 100 on the zero case.
    let percent = (resolved * 100).checked_div(total).unwrap_or(100);
    let fully_done = resolved >= total || meta.complete_ack;
    json!({
        "done": configured,
        "resolved": resolved,
        "total": total,
        "percent": percent,
        "complete_ack": meta.complete_ack,
        "fully_done": fully_done,
        "skipped": meta.skipped,
        "items": item_json,
    })
}

fn settings_section_for_onboarding(id: &str) -> Option<&'static str> {
    Some(match id {
        "mod_log" => "mod",
        "link_filter" => "link",
        "flood" => "flood",
        "automod" => "automod",
        "threat_urls" => "threat_urls",
        "reports" => "reports",
        "jail" => "jail",
        "antinuke" => "antinuke",
        "verification" => "verification",
        "structure_snapshot" => "structure",
        "webhooks" => "webhooks",
        _ => return None,
    })
}

async fn guild_onboarding(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    Ok(Json(onboarding_for_guild(&st.store, &guild)))
}

#[derive(Deserialize)]
struct OnboardingPutBody {
    /// Skip a checklist item id.
    #[serde(default)]
    skip: Option<String>,
    /// Un-skip a checklist item id.
    #[serde(default)]
    unskip: Option<String>,
    /// Mark whole setup as complete (ack).
    #[serde(default)]
    complete_ack: Option<bool>,
}

async fn put_onboarding_meta(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Json(b): Json<OnboardingPutBody>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Write)?;
    let mut meta = load_onboarding_meta(&st.store, &guild);
    if let Some(id) = b.skip {
        let id = id.trim().to_string();
        if !id.is_empty() && !meta.skipped.iter().any(|s| s == &id) {
            meta.skipped.push(id);
        }
    }
    if let Some(id) = b.unskip {
        let id = id.trim().to_string();
        meta.skipped.retain(|s| s != &id);
    }
    if let Some(v) = b.complete_ack {
        meta.complete_ack = v;
    }
    save_onboarding_meta(&st.store, &guild, &meta)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(onboarding_for_guild(&st.store, &guild)))
}

/// Server health score: onboarding + slash access + moderation volume.
async fn guild_health(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    Ok(Json(compute_guild_health(&st, &guild)))
}

fn compute_guild_health(st: &AppState, guild: &str) -> Value {
    let onboard = onboarding_for_guild(&st.store, guild);
    let percent = onboard.get("percent").and_then(|v| v.as_u64()).unwrap_or(0) as i32;
    let mut score = percent;
    let mut issues: Vec<Value> = Vec::new();

    let slash = st.store.guild_slash_ok(guild);
    let is_discord = !guild.starts_with("tg:") && !guild.starts_with("slack:");
    if is_discord {
        match slash {
            Some(false) => {
                score -= 25;
                issues.push(json!({
                    "id": "slash_missing_access",
                    "severity": "critical",
                    "title": "Slash commands: Missing Access",
                    "body": "Re-invite the bot with scopes bot + applications.commands (use the dashboard invite link).",
                    "href": null,
                }));
            }
            Some(true) => {}
            None => {
                issues.push(json!({
                    "id": "slash_unknown",
                    "severity": "info",
                    "title": "Slash command status unknown",
                    "body": "No recent guild command registration probe for this server.",
                }));
            }
        }
    }

    let cases = st.store.list_cases_for_guild(guild, 200);
    let now = billing::now_unix();
    let week = now - 7 * 86_400;
    let cases_7d = cases.iter().filter(|c| c.created_unix >= week).count();
    if cases_7d > 50 {
        score -= 10;
        issues.push(json!({
            "id": "high_case_volume",
            "severity": "warn",
            "title": format!("High case volume ({cases_7d} in 7d)"),
            "body": "Review automod / filters or staff coverage.",
        }));
    }

    let strikes = st.store.list_link_strikes_for_guild(guild, 500);
    let active_strikes = strikes.len();
    if active_strikes > 100 {
        score -= 5;
        issues.push(json!({
            "id": "many_strikes",
            "severity": "warn",
            "title": format!("{active_strikes} active strike records"),
            "body": "Consider cleanup or filter tuning.",
        }));
    }

    // Onboarding gaps as issues
    if let Some(items) = onboard.get("items").and_then(|v| v.as_array()) {
        for it in items {
            if it.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                issues.push(json!({
                    "id": it.get("id"),
                    "severity": "info",
                    "title": it.get("label"),
                    "body": it.get("hint"),
                }));
            }
        }
    }

    score = score.clamp(0, 100);
    let grade = match score {
        90..=100 => "A",
        75..=89 => "B",
        60..=74 => "C",
        40..=59 => "D",
        _ => "F",
    };

    // Optionally emit low-health operator alert (deduped).
    if score < 50 {
        let alert = Alert {
            id: RedbStore::new_alert_id(),
            created_unix: now,
            scope: format!("guild:{guild}"),
            severity: "warn".into(),
            kind: "health_low".into(),
            title: format!("Low server health ({score})"),
            body: format!("Health grade {grade}. Open the server Health panel to fix issues."),
            href: format!("/servers/{}?tab=setup", guild),
            read: false,
            meta: json!({ "guild": guild, "score": score }),
        };
        let _ = st
            .store
            .push_alert_deduped(&alert, &format!("health_low:{guild}"), 86_400 * 3);
    }

    json!({
        "score": score,
        "grade": grade,
        "onboarding": onboard,
        "slash_ok": slash,
        "cases_7d": cases_7d,
        "active_strikes": active_strikes,
        "issues": issues,
    })
}

/// Scopes the signed-in user may read (operator + account + claimed guilds).
fn alert_scopes_for_session(st: &AppState, s: &Session) -> Vec<String> {
    let mut scopes = vec![format!("account:{}", s.account_id)];
    let acct = st.store.get_account(&s.account_id);
    if acct.as_ref().is_some_and(|a| account_is_operator(st, a)) {
        scopes.push("operator".into());
    }
    for (team, _) in st.store.teams_for_account(&s.account_id) {
        for c in st.store.guilds_for_team(&team.id) {
            scopes.push(format!("guild:{}", c.guild));
        }
    }
    // Unclaimed platform-admin guilds from session snapshot
    for g in &s.guilds {
        let key = format!("guild:{}", g.id);
        if !scopes.contains(&key) {
            scopes.push(key);
        }
    }
    scopes
}

// Only these clients handle page_reset. A missing or unknown version is an
// ordinary older client.
fn is_v2_client(q: &HashMap<String, String>) -> bool {
    q.get("cursor_version").is_some_and(|v| v == "2")
}

// Ticket warnings also need a client that handles pending checks and names
// the scope of an alert it acknowledges. The cursor alone doesn't say so.
fn takes_ticket_alerts(q: &HashMap<String, String>) -> bool {
    is_v2_client(q) && q.get("ticket_alerts").is_some_and(|v| v == "1")
}

// A selector only narrows the scopes of a session. It never adds one.
fn select_scopes(scopes: &[String], selected: Option<&str>) -> Vec<String> {
    scopes
        .iter()
        .filter(|scope| selected.is_none_or(|wanted| wanted == scope.as_str()))
        .cloned()
        .collect()
}

async fn list_alerts(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    // Sort by created_unix descending, then ID ascending. A boundary is
    // valid even if the previous page's last row is no longer visible.
    // A v2 cursor carries scheduling hints, never authorization. Only a
    // client that asks for cursor_version=2 gets one and handles page_reset.
    // All others keep timestamp:id and are never sent back to page one.
    let v2_client = is_v2_client(&q);
    let mut previous_visibility = None;
    let mut start = q.get("start").and_then(|v| v.parse::<usize>().ok());
    let mut after = None;
    if let Some(raw) = q.get("after").filter(|v| !v.is_empty()) {
        let invalid = || deny(StatusCode::BAD_REQUEST, "invalid alert cursor");
        let boundary = if let Some(rest) = raw.strip_prefix("v2:") {
            let (offset, rest) = rest.split_once(':').ok_or_else(invalid)?;
            let (visibility, boundary) = rest.split_once(':').ok_or_else(invalid)?;
            start = Some(offset.parse().map_err(|_| invalid())?);
            previous_visibility = v2_client.then_some(visibility);
            boundary
        } else {
            raw.as_str()
        };
        let (time, id) = boundary.split_once(':').ok_or_else(invalid)?;
        after = Some((time.parse::<i64>().map_err(|_| invalid())?, id));
    }
    // A selected server gets a separate verification budget, even if it is
    // beyond the deadline of the multi-server lookup. Only existing scopes
    // are eligible, and a filter never grants access.
    let requested = q.get("guild").map(|id| format!("guild:{id}"));
    let selected = requested.as_deref();
    let (current, scopes, mut verified) = if takes_ticket_alerts(&q) {
        let query = if requested.is_some() {
            AlertQuery::Scoped
        } else {
            AlertQuery::Inbox
        };
        verify_and_refresh(&st, &headers, &s, selected, query, start).await?
    } else {
        let scopes = alert_scopes_for_session(&st, &s);
        (s, scopes, AlertAuthority::default())
    };
    // Filter the refreshed scopes, not those from before the check. A team
    // joined meanwhile belongs in the rows and the cursor, or neither. A
    // server Discord refused is in neither, unless a team shows it.
    let rows = st.store.scoped_alerts(&select_scopes(&scopes, selected));
    let (page_scopes, open) =
        readable_alert_scopes(&st, &headers, &current, &scopes, selected, &mut verified)?;
    // Evaluate visibility once per request. Rows and fingerprint share this
    // snapshot, which is independent of the stored alert rows.
    let visible: std::collections::BTreeMap<&str, bool> = page_scopes
        .iter()
        .map(|scope| {
            let ticket_read = scope
                .strip_prefix("guild:")
                .is_some_and(|guild| can_view_ticket_alerts(guild, &verified));
            (scope.as_str(), ticket_read)
        })
        .collect();
    let mut digest = Sha256::new();
    for (scope, ticket_read) in &visible {
        digest.update((scope.len() as u64).to_be_bytes());
        digest.update(scope.as_bytes());
        digest.update([*ticket_read as u8]);
    }
    let visibility = format!("{:x}", digest.finalize());
    let page_reset = previous_visibility.is_some_and(|prior| prior != visibility);
    if page_reset {
        after = None;
    }
    let alerts: Vec<_> = rows
        .into_iter()
        .filter(|a| {
            visible
                .get(a.scope.as_str())
                .is_some_and(|ticket_read| *ticket_read || a.kind != "ticket_category_unconfirmed")
        })
        .collect();
    let can_mark_all = requested.is_none()
        && alerts
            .iter()
            .any(|a| !a.read && can_ack_alert(a, &verified));
    // Covers the selected server or the whole inbox. Never derived from
    // alert rows, so it reveals nothing about a hidden warning.
    let verification_pending = open || !verified.pending.is_empty();
    let mut page: Vec<_> = alerts
        .into_iter()
        .filter(|a| {
            after.is_none_or(|(time, id)| {
                a.created_unix < time || (a.created_unix == time && a.id.as_str() > id)
            })
        })
        .take(limit + 1)
        .collect();
    let has_more = page.len() > limit;
    page.truncate(limit);
    let next_cursor = page.last().filter(|_| has_more).map(|a| {
        let boundary = format!("{}:{}", a.created_unix, a.id);
        if v2_client {
            format!("v2:{}:{visibility}:{boundary}", verified.start)
        } else {
            boundary
        }
    });
    let alerts: Vec<_> = page
        .into_iter()
        .map(|alert| {
            let allowed = !alert.read && can_ack_alert(&alert, &verified);
            let retry = !allowed
                && !alert.read
                && alert.kind == "ticket_category_unconfirmed"
                && alert
                    .scope
                    .strip_prefix("guild:")
                    .is_some_and(|guild| verified.pending.contains(guild));
            let mut item = json!(alert);
            item["can_retry_check"] = json!(retry);
            item["can_acknowledge"] = json!(allowed);
            item
        })
        .collect();
    // The server filter is built from `scopes`. They are all of the last
    // snapshot, also if the rows are those of a selected server.
    let mut body = json!({
        "alerts": alerts,
        "scopes": verified.scopes,
        "can_mark_all": can_mark_all,
        "has_more": has_more,
        "next_cursor": next_cursor,
        "page_reset": page_reset,
        "verification_start": verified.start,
        "verification_pending": verification_pending,
    });
    // Older servers send verification_pending=false even for an unfinished
    // check. Only with this marker does false mean that it is complete.
    if takes_ticket_alerts(&q) {
        body["verification_version"] = json!(1);
    }
    Ok(Json(body))
}

async fn alerts_unread_count(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let (current, scopes, verified) = if takes_ticket_alerts(&q) {
        verify_and_refresh(&st, &headers, &s, None, AlertQuery::Count, None).await?
    } else {
        let scopes = alert_scopes_for_session(&st, &s);
        (s, scopes, AlertAuthority::default())
    };
    let unread = st.store.scoped_unread(&scopes);
    let (n, verification_pending) =
        count_unread(&st, &headers, &current, &scopes, unread, verified)?;
    let mut body = json!({ "unread": n, "verification_pending": verification_pending });
    // As in the list, only the marker makes false a completed check.
    if takes_ticket_alerts(&q) {
        body["verification_version"] = json!(1);
    }
    Ok(Json(body))
}

fn count_unread(
    st: &AppState,
    headers: &HeaderMap,
    session: &Session,
    scopes: &[String],
    unread: Vec<Alert>,
    mut verified: AlertAuthority,
) -> Result<(usize, bool), (StatusCode, Json<Value>)> {
    let (scopes, pending) =
        readable_alert_scopes(st, headers, session, scopes, None, &mut verified)?;
    let visible = visible_alerts(&scopes, unread, &verified);
    Ok((visible.len(), pending))
}

// Access can change once more after the refresh. List and count decide last,
// with the rows loaded. If the session or its delegation has ended by now, the
// rows go to nobody. The same snapshot has the access of the account, so
// nothing can end between the two decisions. Without a snapshot there is no
// answer at all.
// `/api/me` can store a new server list for the same session meanwhile. The
// stored one counts, not that of `session`.
fn readable_alert_scopes(
    st: &AppState,
    headers: &HeaderMap,
    session: &Session,
    scopes: &[String],
    selected: Option<&str>,
    verified: &mut AlertAuthority,
) -> Result<(Vec<String>, bool), (StatusCode, Json<Value>)> {
    let key = session_store_key(&cookie_value(headers, "session").unwrap_or_default());
    let actor = session.impersonator_id.as_deref();
    let (account, roles, row) = st
        .store
        .alert_session_snapshot(&key, &session.account_id, actor, |a| {
            account_is_operator(st, a)
        })
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "not logged in"))?;
    // The store has just accepted this row, so only a damaged one fails here.
    let stored: Session =
        serde_json::from_str(&row).map_err(|_| deny(StatusCode::UNAUTHORIZED, "not logged in"))?;
    let access = (Some(account), roles);
    Ok(alert_scopes_with(
        st, &stored, access, scopes, selected, verified,
    ))
}

// A scope lost since the refresh shows nothing, not even ordinary alerts.
// `session`, `account` and `roles`, by server of its teams, come from one
// snapshot, so ordinary alerts and warnings follow the same roles. Reading a
// role twice could hide a warning and still call the answer complete, or show
// one without saying that a check could still allow to acknowledge it.
// A server known from the session alone shows nothing either once Discord has
// refused every linked user. Until then its check is open: its ordinary alerts
// are visible, and the answer says that it is incomplete.
// Returns those of the refreshed `scopes` that remain, only the `selected` one
// if set, and whether reading any of them is open. Sets `scopes`, `readable`,
// `writable` and `pending` of `verified`.
fn alert_scopes_with(
    st: &AppState,
    session: &Session,
    (account, roles): (Option<Account>, HashMap<String, TeamRole>),
    scopes: &[String],
    selected: Option<&str>,
    verified: &mut AlertAuthority,
) -> (Vec<String>, bool) {
    let users = discord_users(account.as_ref());
    let granted = |guild: &str| {
        let uid = verified.granted.get(guild);
        uid.is_some_and(|uid| users.contains(uid))
    };
    let refused = |guild: &str| verified.settles(guild, &users) && !granted(guild);
    let mut all = vec![format!("account:{}", session.account_id)];
    if account.as_ref().is_some_and(|a| account_is_operator(st, a)) {
        all.push("operator".into());
    }
    let own = session.guilds.iter().map(|g| &g.id);
    let servers = own.filter(|guild| !refused(guild)).chain(roles.keys());
    // A server can be in both. Sorted, because `roles` has no fixed order.
    let servers: std::collections::BTreeSet<_> = servers.collect();
    all.extend(servers.iter().map(|guild| format!("guild:{guild}")));
    let current = select_scopes(&all, selected);
    // The rows cover the scopes of the refresh. Those of a scope added since
    // then are missing, so the answer stays open. Leaving out those of a lost
    // scope doesn't make it incomplete.
    let mut open = verified.tickets && current.iter().any(|scope| !scopes.contains(scope));
    let mut scopes = scopes.to_vec();
    scopes.retain(|scope| current.contains(scope));
    if verified.tickets {
        let active = account.as_ref().is_some_and(|a| !a.disabled);
        let can_check = !st.bot_token.is_empty() && !users.is_empty();
        let mut readable = std::collections::HashSet::new();
        let mut writable = std::collections::HashSet::new();
        let mut pending = std::collections::HashSet::new();
        for guild in scopes.iter().filter_map(|s| s.strip_prefix("guild:")) {
            let role = roles.get(guild).copied();
            let manager = active && granted(guild);
            // Nothing is left to check on a server that left the list.
            let unchecked = can_check
                && session.manages(guild)
                && guild.parse::<u64>().is_ok_and(|id| id > 0)
                && !verified.settles(guild, &users);
            if role.is_some() || manager {
                readable.insert(guild.to_owned());
            } else if unchecked {
                open = true;
            }
            // As in `ack_rights`, a viewer role doesn't settle this check.
            if manager || access_decision(false, Some(role), Access::Moderate) {
                writable.insert(guild.to_owned());
            } else if unchecked {
                pending.insert(guild.to_owned());
            }
        }
        verified.readable = readable;
        verified.writable = writable;
        verified.pending = pending;
    }
    verified.scopes = all;
    (scopes, open)
}

// Never serialize a ticket channel or count its warning based only on the
// OAuth snapshot. Team viewers retain read access without gaining write access.
fn visible_alerts(scopes: &[String], alerts: Vec<Alert>, verified: &AlertAuthority) -> Vec<Alert> {
    let allowed: std::collections::HashSet<_> = scopes.iter().map(String::as_str).collect();
    alerts
        .into_iter()
        .filter(|a| {
            if !allowed.contains(a.scope.as_str()) {
                return false;
            }
            if a.kind != "ticket_category_unconfirmed" {
                return true;
            }
            let guild = a.scope.strip_prefix("guild:");
            guild.is_some_and(|guild| can_view_ticket_alerts(guild, verified))
        })
        .collect()
}

// A Discord OAuth guild list is only a way to narrow the lookup. A ticket
// acknowledgement changes a shared flag. Check current membership and roles
// using the bot on every request, independently of dashboard team rights.
fn discord_can_manage(guild: &str, user: &str, server: &Value, member: &Value) -> bool {
    if server["id"].as_str() != Some(guild)
        || member["user"]["id"].as_str() != Some(user)
        || member["pending"].as_bool() == Some(true)
    {
        return false;
    }
    if server["owner_id"].as_str() == Some(user) {
        return true;
    }
    let (Some(roles), Some(assigned)) = (server["roles"].as_array(), member["roles"].as_array())
    else {
        return false;
    };
    // A communication timeout suspends Manage Server, but not ownership
    // or Administrator. Fail closed on malformed timeout timestamps.
    let timed_out = match &member["communication_disabled_until"] {
        Value::Null => false,
        Value::String(until) => chrono::DateTime::parse_from_rfc3339(until)
            .map_or(true, |expiry| expiry > chrono::Utc::now()),
        _ => true,
    };
    roles.iter().any(|role| {
        let Some(id) = role["id"].as_str() else {
            return false;
        };
        let applies = id == guild || assigned.iter().any(|r| r.as_str() == Some(id));
        let mask = serenity::all::Permissions::ADMINISTRATOR.bits()
            | if timed_out { 0 } else { MANAGE_GUILD };
        applies
            && role["permissions"]
                .as_str()
                .and_then(|p| p.parse::<u64>().ok())
                .is_some_and(|p| p & mask != 0)
    })
}

// Decided by `alert_scopes_with`, like `can_ack_alert`. Before it nothing is
// visible or writable.
fn can_view_ticket_alerts(guild: &str, verified: &AlertAuthority) -> bool {
    verified.tickets && verified.readable.contains(guild)
}

// Any role in the team of a server shows its ticket warnings.
fn team_can_view_tickets(st: &AppState, session: &Session, guild: &str) -> bool {
    st.store
        .team_for_guild(guild)
        .and_then(|claim| st.store.member_role(&claim.team_id, &session.account_id))
        .is_some()
}

fn team_can_ack(st: &AppState, session: &Session, guild: &str) -> bool {
    let claim = st
        .store
        .team_for_guild(guild)
        .map(|c| st.store.member_role(&c.team_id, &session.account_id));
    access_decision(false, claim, Access::Moderate)
}

// Partition the shared ceiling (16 calls/s, 8 per actor and 8 in flight)
// evenly between single-server checks (a selected server or one
// acknowledgement) and combined ones. Hidden rows in the combined inbox
// must not consume any capacity for a selected server.
// Only scheduling offsets survive a refresh, never Discord permissions.
struct AlertBudget {
    active: tokio::sync::Semaphore,
    batches: tokio::sync::Semaphore,
    actors: std::sync::Mutex<HashMap<String, usize>>,
    offsets: std::sync::Mutex<HashMap<(String, String, AlertQuery), usize>>,
    identity_starts: std::sync::Mutex<HashMap<(String, String, String), Arc<usize>>>,
    recent: std::sync::Mutex<std::collections::VecDeque<(std::time::Instant, String)>>,
    total: usize,
    per_account: usize,
}

impl Default for AlertBudget {
    fn default() -> Self {
        Self::new(8, 4)
    }
}

impl AlertBudget {
    fn new(total: usize, per_account: usize) -> Self {
        Self {
            active: tokio::sync::Semaphore::new(4),
            batches: tokio::sync::Semaphore::new(8),
            actors: Default::default(),
            offsets: Default::default(),
            identity_starts: Default::default(),
            recent: Default::default(),
            total,
            per_account,
        }
    }

    fn reserve(&self, account: &str) -> Option<tokio::sync::SemaphorePermit<'_>> {
        let permit = self.active.try_acquire().ok()?;
        let mut recent = self.recent.lock().ok()?;
        let now = std::time::Instant::now();
        while recent
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) >= std::time::Duration::from_secs(1))
        {
            recent.pop_front();
        }
        if recent.len() >= self.total
            || recent.iter().filter(|(_, id)| id == account).count() >= self.per_account
        {
            return None;
        }
        recent.push_back((now, account.to_owned()));
        Some(permit)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum AlertQuery {
    Scoped,
    Inbox,
    Count,
    Acknowledge,
}

// All exits, including cancellation while waiting for an HTTP slot,
// release the per-actor count as well as the shared permit.
struct AlertBatch<'a> {
    budget: &'a AlertBudget,
    actor: &'a str,
    _slot: tokio::sync::SemaphorePermit<'a>,
}

impl Drop for AlertBatch<'_> {
    fn drop(&mut self) {
        if let Ok(mut actors) = self.budget.actors.lock() {
            if let Some(count) = actors.get_mut(self.actor) {
                *count -= 1;
                if *count == 0 {
                    actors.remove(self.actor);
                }
            }
        }
    }
}

impl AlertBudget {
    fn admit<'a>(&'a self, actor: &'a str) -> Option<AlertBatch<'a>> {
        let mut actors = self.actors.lock().ok()?;
        if actors.get(actor).copied().unwrap_or_default() >= 3 {
            return None;
        }
        let slot = self.batches.try_acquire().ok()?;
        *actors.entry(actor.to_owned()).or_default() += 1;
        Some(AlertBatch {
            budget: self,
            actor,
            _slot: slot,
        })
    }

    // Rotate fresh inboxes for fairness. Paging and the bulk action
    // repeat the inbox order but never reuse its authorization.
    fn next_start(&self, actor: &str, effective: &str, op: AlertQuery) -> usize {
        let Ok(mut offsets) = self.offsets.lock() else {
            return 0;
        };
        let key = (actor.to_owned(), effective.to_owned(), op);
        if offsets.len() >= 1024 && !offsets.contains_key(&key) {
            offsets.clear();
        }
        let offset = offsets.entry(key).or_default();
        let start = *offset;
        *offset = offset.wrapping_add(1);
        start
    }
}

struct AlertReads<'a> {
    st: &'a AppState,
    budget: &'a AlertBudget,
    actor: &'a str,
}

impl AlertReads<'_> {
    async fn get(&self, url: &str, auth: &str) -> Result<Value, DiscordReadError> {
        // All checks may cross a rolling-window boundary within their
        // existing per-server and whole-request deadlines. At most eight
        // batches per lane can wait. No HTTP slot or lock spans the pause.
        let _permit = loop {
            if let Some(permit) = self.budget.reserve(self.actor) {
                break permit;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        };
        discord_get_url(&self.st.http, url, auth).await
    }
}

#[derive(Default)]
struct AlertAuthority {
    // False by default: without a check for a client that takes ticket alerts
    // no warning is visible or writable, not even through a team role.
    tickets: bool,
    start: usize,
    granted: HashMap<String, String>,
    // The identities each finished check refused. After a grant, those after
    // the granted one are in neither map.
    refused: HashMap<String, Vec<String>>,
    // Only candidates whose check timed out or never completed. This is
    // display state for a scoped retry, never authorization for a write.
    // `alert_scopes_with` decides it anew for the access it has read.
    pending: std::collections::HashSet<String>,
    // Raw IDs of the servers where Discord answered 403 with code 50001. The
    // bot has no access there, so the check grants and refuses nobody. Its
    // server stays in `pending`, this only tells the reason.
    bot_missing_access: std::collections::HashSet<String>,
    // Set by `alert_scopes_with` only, from one snapshot: every scope of the
    // session, whatever is selected, and the raw IDs of the servers whose
    // warnings are visible and of those where they can be acknowledged.
    scopes: Vec<String>,
    readable: std::collections::HashSet<String>,
    writable: std::collections::HashSet<String>,
}

impl AlertAuthority {
    // Identities can be linked or removed during a check. A grant is final
    // while its identity is linked, a refusal once it covers all linked ones.
    fn settles(&self, guild: &str, users: &[String]) -> bool {
        let granted = self.granted.get(guild);
        let refused = self.refused.get(guild);
        granted.is_some_and(|uid| users.contains(uid))
            || refused.is_some_and(|ids| users.iter().all(|user| ids.contains(user)))
    }
}

// The linked Discord identities the bot can look up.
fn discord_users(account: Option<&Account>) -> Vec<String> {
    account
        .into_iter()
        .flat_map(|a| &a.identities)
        .filter(|i| {
            i.provider == "discord" && i.provider_user_id.parse::<u64>().is_ok_and(|id| id > 0)
        })
        .map(|i| i.provider_user_id.clone())
        .collect()
}

// The linked Discord identities and the servers where only a live check can
// settle the ticket access this query needs. Both are empty if the bot can't
// check at all.
fn plan_alert_checks(
    st: &AppState,
    session: &Session,
    scopes: &[String],
    query: AlertQuery,
) -> (Vec<String>, Vec<String>) {
    if scopes.is_empty() || st.bot_token.is_empty() {
        return Default::default();
    }
    let users = discord_users(st.store.get_account(&session.account_id).as_ref());
    if users.is_empty() {
        return Default::default();
    }
    // A count only reads. Where a team role already shows the warnings, an
    // unclear right to acknowledge them must not leave the count open.
    let team_suffices = |guild: &str| match query {
        AlertQuery::Count => team_can_view_tickets(st, session, guild),
        _ => team_can_ack(st, session, guild),
    };
    let mut servers: Vec<_> = scopes
        .iter()
        .filter_map(|scope| {
            let guild = scope.strip_prefix("guild:")?;
            (session.manages(guild)
                && !team_suffices(guild)
                && guild.parse::<u64>().is_ok_and(|id| id > 0))
            .then(|| guild.to_owned())
        })
        .collect();
    servers.sort_unstable();
    servers.dedup();
    (users, servers)
}

// Roles, scopes, linked identities and the session itself can change while
// Discord answers. Continue with the refreshed session and all of its scopes.
// Plan again for them: a server that needs a check only now, for example after
// losing a moderator role, is as open as one whose check didn't finish.
async fn verify_and_refresh(
    st: &AppState,
    headers: &HeaderMap,
    session: &Session,
    selected: Option<&str>,
    query: AlertQuery,
    start: Option<usize>,
) -> Result<(Session, Vec<String>, AlertAuthority), (StatusCode, Json<Value>)> {
    let scopes = select_scopes(&alert_scopes_for_session(st, session), selected);
    let mut verified = verify_alert_servers(st, session, scopes, query, start).await;
    let current = require_session(st, headers)?;
    if current.account_id != session.account_id {
        return Err(deny(StatusCode::FORBIDDEN, "session changed"));
    }
    let scopes = alert_scopes_for_session(st, &current);
    if query == AlertQuery::Count {
        // `count_unread` decides what is pending together with what it shows.
        return Ok((current, scopes, verified));
    }
    let (users, servers) =
        plan_alert_checks(st, &current, &select_scopes(&scopes, selected), query);
    verified.pending = servers
        .into_iter()
        .filter(|guild| !verified.settles(guild, &users))
        .collect();
    Ok((current, scopes, verified))
}

// Map a guild to its verified Discord identity, scoped to this request only.
// Never hold a storage lock across a Discord call. Outages and timeouts must
// leave unverified alerts unread without blocking ordinary notifications.
async fn verify_alert_servers(
    st: &AppState,
    session: &Session,
    scopes: Vec<String>,
    query: AlertQuery,
    start: Option<usize>,
) -> AlertAuthority {
    use futures_util::{stream, StreamExt};
    let mut verified = AlertAuthority {
        tickets: true,
        ..Default::default()
    };
    // Plan the same reads for empty, read, unread and hidden histories.
    // Rotate only eligible servers. No alert row influences the schedule.
    let (users, mut candidates) = plan_alert_checks(st, session, &scopes, query);
    if candidates.is_empty() {
        return verified;
    }
    let auth = format!("Bot {}", st.bot_token);
    let origin = DISCORD_API;
    #[cfg(test)]
    let origin = st.alert_origin.as_deref().unwrap_or(origin);
    let actor = session
        .impersonator_id
        .as_deref()
        .unwrap_or(&session.account_id);
    if candidates.len() > 1 {
        verified.start = start.unwrap_or_else(|| {
            st.alert_budget
                .next_start(actor, &session.account_id, query)
        }) % candidates.len();
        candidates.rotate_left(verified.start);
    }
    verified.pending.extend(candidates.iter().cloned());
    let budget = if query == AlertQuery::Scoped {
        &st.scoped_budget
    } else {
        &st.alert_budget
    };
    let Some(_batch) = budget.admit(actor) else {
        return verified;
    };
    let reads = &AlertReads { st, budget, actor };
    // A six-server batch needs twelve calls. With the actor's current
    // window spent, the last window opens at t+3s. Allow one extra
    // second for multi-server contention within the same 5s total cap.
    let guild_deadline = std::time::Duration::from_secs(if candidates.len() > 1 { 4 } else { 3 });
    let lookups = stream::iter(candidates).map(|guild| {
        let auth = &auth;
        let users = &users;
        async move {
            // Remember only where to start in the current identity list.
            // Neither the index nor any previous response can grant access.
            let key = (
                reads.actor.to_owned(),
                session.account_id.clone(),
                guild.clone(),
            );
            let starts = &st.alert_budget.identity_starts;
            // Each Arc identifies one generation, including two consecutive
            // successes at index zero. Hold the snapshot, never the mutex,
            // while Discord is queried. An evicted snapshot cannot rotate a
            // newer entry for the same key.
            let snapshot = if users.len() > 1 {
                starts.lock().ok().map(|mut map| {
                    if map.len() >= 1024 && !map.contains_key(&key) {
                        map.clear();
                    }
                    map.entry(key.clone()).or_default().clone()
                })
            } else {
                None
            };
            let first = snapshot.as_deref().copied().unwrap_or(0) % users.len();
            let lookup = async {
                let path = format!("{origin}/guilds/{guild}");
                let server = match reads.get(&path, auth).await {
                    Ok(value) => value,
                    Err(DiscordReadError::Missing) => return Ok((None, users.clone())),
                    Err(error) => return Err(error),
                };
                if server["id"].as_str() != Some(guild.as_str())
                    || server["owner_id"].as_str().is_none()
                    || !server["roles"].as_array().is_some_and(|roles| {
                        roles.iter().all(|role| {
                            role["id"].is_string()
                                && role["permissions"]
                                    .as_str()
                                    .is_some_and(|p| p.parse::<u64>().is_ok())
                        })
                    })
                {
                    return Err(DiscordReadError::Unavailable);
                }
                let mut refused = Vec::new();
                let mut unavailable = false;
                for user in users.iter().cycle().skip(first).take(users.len()) {
                    let member = match reads.get(&format!("{path}/members/{user}"), auth).await {
                        Ok(value) => value,
                        Err(DiscordReadError::Missing) => {
                            refused.push(user.clone());
                            continue;
                        }
                        Err(DiscordReadError::Unavailable) => {
                            unavailable = true;
                            continue;
                        }
                        // Without access the bot can't check the others either.
                        Err(error) => return Err(error),
                    };
                    if member["user"]["id"].as_str() != Some(user.as_str())
                        || !member["roles"]
                            .as_array()
                            .is_some_and(|assigned| assigned.iter().all(Value::is_string))
                    {
                        unavailable = true;
                        continue;
                    }
                    if discord_can_manage(&guild, user, &server, &member) {
                        return Ok((Some(user.clone()), refused));
                    }
                    refused.push(user.clone());
                }
                if unavailable {
                    Err(DiscordReadError::Unavailable)
                } else {
                    Ok((None, refused))
                }
            };
            // Pending entries stay retryable on deadline, network failure,
            // rate limit or bad payload. Only verified results leave pending.
            let result = tokio::time::timeout(guild_deadline, lookup)
                .await
                .unwrap_or(Err(DiscordReadError::Unavailable));
            if let Some(snapshot) = snapshot {
                if let Ok(mut map) = starts.lock() {
                    if let Some(current) = map.get_mut(&key) {
                        match &result {
                            Ok((Some(uid), _)) => {
                                let index =
                                    users.iter().position(|u| *u == uid.as_str()).unwrap_or(0);
                                *current = Arc::new(index);
                            }
                            // Only advance a still-current incomplete pass. A
                            // late timeout cannot displace a newer live grant.
                            Err(_) if Arc::ptr_eq(current, &snapshot) => {
                                *current = Arc::new((first + 1) % users.len());
                            }
                            _ => {}
                        }
                    }
                }
            }
            (guild, result)
        }
    });
    // Bound the *whole* request as well as each guild. Retain all completed
    // verifications and cancel queued and in-flight work on deadline.
    let mut results = lookups.buffer_unordered(4);
    let collect = async {
        while let Some((guild, result)) = results.next().await {
            match result {
                Ok((uid, refused)) => {
                    verified.pending.remove(&guild);
                    verified.refused.insert(guild.clone(), refused);
                    if let Some(uid) = uid {
                        verified.granted.insert(guild, uid);
                    }
                }
                Err(DiscordReadError::BotMissingAccess) => {
                    verified.bot_missing_access.insert(guild);
                }
                Err(_) => {}
            }
        }
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), collect).await;
    verified
}

fn can_ack_alert(alert: &Alert, verified: &AlertAuthority) -> bool {
    if alert.kind != "ticket_category_unconfirmed" {
        return true;
    }
    let Some(guild) = alert.scope.strip_prefix("guild:") else {
        return false;
    };
    verified.tickets && verified.writable.contains(guild)
}

fn verified_manager(
    st: &AppState,
    session: &Session,
    guild: &str,
    verified: &AlertAuthority,
) -> bool {
    verified.granted.get(guild).is_some_and(|uid| {
        st.store
            .get_account(&session.account_id)
            .is_some_and(|a| !a.disabled && a.has_identity("discord", uid))
    })
}

async fn alert_mark_read(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    // The check depends on the request and the session alone. Looking up the
    // alert first would tell from the delay whether a hidden one exists.
    let tickets = takes_ticket_alerts(&q);
    let sent = q.get("scope").map(String::as_str);
    let selected = sent.filter(|scope| scope.starts_with("guild:") && tickets);
    let (current, verified) = if selected.is_some() {
        let (current, _, verified) =
            verify_and_refresh(&st, &headers, &s, selected, AlertQuery::Scoped, None).await?;
        (current, verified)
    } else {
        (s, AlertAuthority::default())
    };
    // With this marker every client names the scope of a server alert. Dashboards
    // from before it that take ticket warnings may leave it out for an ordinary
    // alert, but a scope they do send must match, even an empty one.
    let exact = q.get("ack_scope").is_some_and(|v| v == "1") || (tickets && sent.is_some());
    ack_one_alert(&st, &headers, &current, &id, sent, exact, &verified)
}

// What a session may acknowledge. Comes from the state its write transaction
// has read and the Discord checks before that, never from the store itself.
struct AckRights {
    scopes: std::collections::HashSet<String>,
    // Raw IDs of the servers whose ticket warnings are visible, and whether the
    // session may acknowledge them.
    warnings: HashMap<String, bool>,
    // Raw IDs of the servers where an unfinished check could still allow that.
    open: std::collections::HashSet<String>,
}

impl AckRights {
    // A missing alert and one that is not visible must look the same.
    fn check(&self, kind: &str, scope: &str) -> Result<(), AckError> {
        if !self.scopes.contains(scope) {
            return Err(AckError::NotFound);
        }
        if kind != "ticket_category_unconfirmed" {
            return Ok(());
        }
        let Some(guild) = scope.strip_prefix("guild:") else {
            return Err(AckError::NotFound);
        };
        match self.warnings.get(guild).copied() {
            None => Err(AckError::NotFound),
            Some(true) => Ok(()),
            Some(false) if self.open.contains(guild) => Err(AckError::Unverified),
            Some(false) => Err(AckError::Denied),
        }
    }
}

// The scopes follow the rules of `current_alert_scopes`: the read flag is
// shared, so after a refusal not even an ordinary alert of that server is
// found. A check stays open until there is a right to acknowledge. Unlike for
// a list, a viewer role that shows the warnings doesn't settle it.
fn ack_rights(
    st: &AppState,
    access: &AlertAccess,
    verified: &AlertAuthority,
) -> Result<AckRights, AckError> {
    // The store has just accepted this row, so only a damaged one fails here.
    let session: Session =
        serde_json::from_str(&access.session).map_err(|_| AckError::SessionGone)?;
    let account = access.account.as_ref();
    let users = discord_users(account);
    let active = account.is_some_and(|a| !a.disabled);
    let can_check = !st.bot_token.is_empty() && !users.is_empty();
    let mut scopes = std::collections::HashSet::from([format!("account:{}", session.account_id)]);
    if account.is_some_and(|a| account_is_operator(st, a)) {
        scopes.insert("operator".into());
    }
    let mut warnings = HashMap::new();
    let mut open = std::collections::HashSet::new();
    let own = session.guilds.iter().map(|g| &g.id);
    for guild in own.chain(access.roles.keys()) {
        let uid = verified.granted.get(guild);
        let granted = uid.is_some_and(|uid| users.contains(uid));
        let settled = verified.settles(guild, &users);
        let role = access.roles.get(guild).copied();
        if role.is_none() && settled && !granted {
            continue;
        }
        scopes.insert(format!("guild:{guild}"));
        if !verified.tickets {
            continue;
        }
        let team_can_ack = access_decision(false, Some(role), Access::Moderate);
        let manager = active && granted;
        if role.is_some() || manager {
            warnings.insert(guild.clone(), team_can_ack || manager);
        }
        if can_check
            && !team_can_ack
            && !settled
            && session.manages(guild)
            && guild.parse::<u64>().is_ok_and(|id| id > 0)
        {
            open.insert(guild.clone());
        }
    }
    Ok(AckRights {
        scopes,
        warnings,
        open,
    })
}

fn ack_refused(e: AckError) -> (StatusCode, Json<Value>) {
    let (status, error) = match &e {
        AckError::SessionGone => (StatusCode::UNAUTHORIZED, "not logged in"),
        AckError::NotFound => (StatusCode::NOT_FOUND, "alert not found"),
        AckError::Denied => (StatusCode::FORBIDDEN, "not your alert"),
        AckError::Unverified => (
            StatusCode::SERVICE_UNAVAILABLE,
            "Discord access could not be verified. Please try again.",
        ),
        AckError::Store(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.as_str()),
    };
    deny(status, error)
}

// The end of `alert_mark_read`, with nothing left to wait for. `sent` is the scope
// in the request. A ticket warning is found only through its own scope, and only
// if `verified` comes from a client that takes them. With `exact` every other
// alert of a server needs its own scope as well.
fn ack_one_alert(
    st: &AppState,
    headers: &HeaderMap,
    session: &Session,
    id: &str,
    sent: Option<&str>,
    exact: bool,
    verified: &AlertAuthority,
) -> ApiResult {
    let token = cookie_value(headers, "session").unwrap_or_default();
    st.store
        .acknowledge_alert(
            id,
            &session_store_key(&token),
            &session.account_id,
            session.impersonator_id.as_deref(),
            |account| account_is_operator(st, account),
            |access, alert| {
                let scope = alert.scope.as_str();
                let exact = exact || alert.kind == "ticket_category_unconfirmed";
                if exact && scope.starts_with("guild:") && sent != Some(scope) {
                    return Err(AckError::NotFound);
                }
                ack_rights(st, access, verified)?.check(&alert.kind, scope)
            },
        )
        .map_err(ack_refused)?;
    Ok(Json(json!({ "ok": true })))
}

async fn alerts_read_all(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let (current, verified) = if takes_ticket_alerts(&q) {
        let start = q.get("start").and_then(|v| v.parse::<usize>().ok());
        let (current, _, verified) =
            verify_and_refresh(&st, &headers, &s, None, AlertQuery::Acknowledge, start).await?;
        (current, verified)
    } else {
        (s, AlertAuthority::default())
    };
    ack_all_alerts(&st, &headers, &current, &verified)
}

// The end of `alerts_read_all`, with nothing left to wait for.
fn ack_all_alerts(
    st: &AppState,
    headers: &HeaderMap,
    session: &Session,
    verified: &AlertAuthority,
) -> ApiResult {
    let token = cookie_value(headers, "session").unwrap_or_default();
    let key = session_store_key(&token);
    let selection = st
        .store
        .select_unread(&key, &session.account_id, verified.tickets, |access| {
            Ok(ack_rights(st, access, verified)?.scopes)
        })
        .map_err(ack_refused)?;
    ack_selected_alerts(st, &key, session, &selection, verified)
}

// The writing half of `ack_all_alerts`. Access can change after the selection,
// so the rights read with the write alone decide what is marked and what is open.
fn ack_selected_alerts(
    st: &AppState,
    key: &str,
    session: &Session,
    selection: &crate::store::AckSelection,
    verified: &AlertAuthority,
) -> ApiResult {
    let (n, rights) = st
        .store
        .acknowledge_alerts(
            selection,
            key,
            &session.account_id,
            session.impersonator_id.as_deref(),
            |account| account_is_operator(st, account),
            |access, due| {
                let rights = ack_rights(st, access, verified)?;
                due.retain(|alert| rights.check(&alert.kind, &alert.scope).is_ok());
                Ok(rights)
            },
        )
        .map_err(ack_refused)?;
    // This says only whether eligible servers could be verified, even
    // when no warning exists. Return the number actually acknowledged.
    // A scope added since the selection wasn't searched, so it is open as well.
    let incomplete = !rights.open.is_empty() || !rights.scopes.is_subset(&selection.scopes);
    Ok(Json(
        json!({ "ok": !incomplete, "marked": n, "incomplete": incomplete }),
    ))
}

/// Apply a JSON object of section → config values onto `guild`. Shared by import + clone.
fn apply_guild_config_map(
    store: &RedbStore,
    guild: &str,
    config: &Value,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let obj = config
        .as_object()
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "config must be an object"))?;
    let mut applied = Vec::new();
    let mut errors = Vec::new();
    for (section, val) in obj {
        match save_guild_section(store, guild, section, val.clone()) {
            Ok(()) => applied.push(section.clone()),
            Err((_, Json(e))) => {
                let msg = e.get("error").and_then(|x| x.as_str()).unwrap_or("error");
                errors.push(format!("{section}: {msg}"));
            }
        }
    }
    println!(
        "🖥️  dashboard: config apply for guild {guild} applied={} errors={}",
        applied.len(),
        errors.len()
    );
    Ok(Json(json!({
        "ok": errors.is_empty(),
        "applied": applied,
        "errors": errors,
    })))
}

/// Metadata for the latest structure snapshot (roles + channels) used for anti-nuke recovery.
async fn get_structure_snapshot(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    if guild.starts_with("tg:") {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "structure snapshots are Discord-only",
        ));
    }
    match st.store.get_structure_snapshot(&guild) {
        Some(snap) => Ok(Json(json!({
            "exists": true,
            "guild_id": snap.guild_id,
            "taken_unix": snap.taken_unix,
            "roles": snap.role_count(),
            "channels": snap.channel_count(),
        }))),
        None => Ok(Json(json!({
            "exists": false,
            "guild_id": guild,
            "taken_unix": null,
            "roles": 0,
            "channels": 0,
        }))),
    }
}

/// Capture a live roles/channels snapshot from Discord and store it.
async fn take_structure_snapshot(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Write)?;
    if guild.starts_with("tg:") {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "structure snapshots are Discord-only",
        ));
    }
    let gid: u64 = guild
        .parse()
        .map_err(|_| deny(StatusCode::BAD_REQUEST, "invalid guild id"))?;
    let http = serenity::all::Http::new(&st.bot_token);
    let snap = crate::structure::capture_snapshot(&http, serenity::all::GuildId::new(gid))
        .await
        .map_err(|e| deny(StatusCode::BAD_GATEWAY, &format!("capture failed: {e}")))?;
    st.store
        .put_structure_snapshot(&snap)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    println!(
        "🖥️  dashboard: structure snapshot guild={guild} roles={} channels={}",
        snap.role_count(),
        snap.channel_count()
    );
    Ok(Json(json!({
        "ok": true,
        "exists": true,
        "guild_id": snap.guild_id,
        "taken_unix": snap.taken_unix,
        "roles": snap.role_count(),
        "channels": snap.channel_count(),
    })))
}

/// Best-effort recreate missing roles/channels from the stored snapshot.
async fn restore_structure_snapshot(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Write)?;
    if guild.starts_with("tg:") {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "structure restore is Discord-only",
        ));
    }
    let snap = st.store.get_structure_snapshot(&guild).ok_or_else(|| {
        deny(
            StatusCode::NOT_FOUND,
            "no structure snapshot stored for this server",
        )
    })?;
    let gid: u64 = guild
        .parse()
        .map_err(|_| deny(StatusCode::BAD_REQUEST, "invalid guild id"))?;
    let http = serenity::all::Http::new(&st.bot_token);
    let result = crate::structure::restore_snapshot(&http, serenity::all::GuildId::new(gid), &snap)
        .await
        .map_err(|e| deny(StatusCode::BAD_GATEWAY, &format!("restore failed: {e}")))?;
    println!("🖥️  dashboard: structure restore guild={guild} result={result}");
    Ok(Json(json!({
        "ok": true,
        "result": result,
    })))
}

/// Discord channel list for dashboard pickers (bot must be in the guild).
async fn list_guild_channels(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    if guild.starts_with("tg:") {
        return Err(deny(StatusCode::BAD_REQUEST, "Discord channels only"));
    }
    let path = format!("/guilds/{guild}/channels");
    let raw = discord_get(&st.http, &path, &format!("Bot {}", st.bot_token))
        .await
        .ok_or_else(|| {
            deny(
                StatusCode::BAD_GATEWAY,
                "could not list channels from Discord",
            )
        })?;
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mut channels: Vec<Value> = arr
        .into_iter()
        .filter_map(|c| {
            let id = c.get("id")?.as_str()?.to_string();
            let name = c
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("?")
                .to_string();
            let kind = c.get("type").and_then(|t| t.as_u64()).unwrap_or(0);
            let parent_id = c
                .get("parent_id")
                .and_then(|p| p.as_str())
                .map(|s| s.to_string());
            Some(json!({
                "id": id,
                "name": name,
                "type": kind,
                "parent_id": parent_id,
            }))
        })
        .collect();
    channels.sort_by(|a, b| {
        let na = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let nb = b.get("name").and_then(|n| n.as_str()).unwrap_or("");
        na.cmp(nb)
    });
    Ok(Json(json!({ "channels": channels })))
}

/// Slack channel list for workspace pickers (`slack:TEAM` guilds).
async fn list_slack_channels(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    if !guild.starts_with("slack:") {
        return Err(deny(StatusCode::BAD_REQUEST, "Slack workspaces only"));
    }
    let Some(rt) = st.slack.clone() else {
        return Err(deny(
            StatusCode::SERVICE_UNAVAILABLE,
            "Slack transport is not enabled",
        ));
    };
    let channels = crate::slack::list_channels(&rt).await;
    Ok(Json(json!({ "channels": channels })))
}

/// Discord role list for dashboard pickers.
async fn list_guild_roles(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    if guild.starts_with("tg:") {
        return Err(deny(StatusCode::BAD_REQUEST, "Discord roles only"));
    }
    let path = format!("/guilds/{guild}/roles");
    let raw = discord_get(&st.http, &path, &format!("Bot {}", st.bot_token))
        .await
        .ok_or_else(|| deny(StatusCode::BAD_GATEWAY, "could not list roles from Discord"))?;
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mut roles: Vec<Value> = arr
        .into_iter()
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?.to_string();
            let name = r
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("?")
                .to_string();
            if name == "@everyone" {
                return None;
            }
            let managed = r.get("managed").and_then(|m| m.as_bool()).unwrap_or(false);
            let position = r.get("position").and_then(|p| p.as_i64()).unwrap_or(0);
            Some(json!({
                "id": id,
                "name": name,
                "managed": managed,
                "position": position,
            }))
        })
        .collect();
    roles.sort_by(|a, b| {
        let pa = a.get("position").and_then(|p| p.as_i64()).unwrap_or(0);
        let pb = b.get("position").and_then(|p| p.as_i64()).unwrap_or(0);
        pb.cmp(&pa)
    });
    Ok(Json(json!({ "roles": roles })))
}

async fn put_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, section)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult {
    let sess = authorize(&st, &headers, &guild, Access::Write)?;
    // Soft premium limits (AI is hard-capped at runtime; these guide config saves).
    enforce_premium_section_limits(&st, &guild, &section, &body)?;
    // Snapshot when anti-nuke + auto_snapshot are both on so the first recovery
    // point exists without waiting for the 6h poller.
    let want_structure_snap = section == "antinuke"
        && !guild.starts_with("tg:")
        && body
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        && body
            .get("auto_snapshot")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    save_guild_section(&st.store, &guild, &section, body)?;
    record_config_audit(
        &st.store,
        &guild,
        &sess.account_id,
        &sess.display_name,
        "dashboard",
        &section,
        "put",
    );
    println!("🖥️  dashboard: {section} config for guild {guild} updated");
    if want_structure_snap {
        if let Ok(gid) = guild.parse::<u64>() {
            let store = st.store.clone();
            let token = st.bot_token.clone();
            let guild_log = guild.clone();
            tokio::spawn(async move {
                let http = serenity::all::Http::new(&token);
                match crate::structure::capture_snapshot(&http, serenity::all::GuildId::new(gid))
                    .await
                {
                    Ok(snap) => {
                        if let Err(e) = store.put_structure_snapshot(&snap) {
                            eprintln!("⚠️ structure snapshot after antinuke save {guild_log}: {e}");
                        } else {
                            println!(
                                "💾 structure snapshot after antinuke save guild={guild_log} roles={} channels={}",
                                snap.role_count(),
                                snap.channel_count()
                            );
                        }
                    }
                    Err(e) => {
                        eprintln!("⚠️ structure snapshot after antinuke save {guild_log}: {e}");
                    }
                }
            });
        }
        // Plan 25 Phase B: apply Discord nick immediately after brand save.
        if section == "brand" && !guild.starts_with("tg:") && !guild.starts_with("slack:") {
            let token = st.bot_token.clone();
            let store = st.store.clone();
            let guild_log = guild.clone();
            tokio::spawn(async move {
                let http = serenity::all::Http::new(&token);
                crate::brand::apply_guild_nickname(&http, &store, &guild_log).await;
            });
        }
    }
    Ok(Json(json!({
        "ok": true,
        "structure_snapshot_queued": want_structure_snap,
    })))
}

/// Soft gates: free tier caps on high-volume community plugins; Premium lifts them.
fn enforce_premium_section_limits(
    st: &AppState,
    guild: &str,
    section: &str,
    body: &Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    let premium = st.store.guild_has_premium(guild, billing::now_unix());
    if premium {
        return Ok(());
    }
    match section {
        "social_alerts" => {
            let n = body
                .get("watches")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            if n > billing::FREE_SOCIAL_WATCHES {
                return Err(deny(
                    StatusCode::PAYMENT_REQUIRED,
                    &format!(
                        "Free plan: max {} social watches (Premium: {}). Upgrade under Account → Billing.",
                        billing::FREE_SOCIAL_WATCHES,
                        billing::PREMIUM_SOCIAL_WATCHES
                    ),
                ));
            }
        }
        "scheduled_messages" => {
            let n = body
                .get("messages")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            if n > billing::FREE_SCHEDULED_MESSAGES {
                return Err(deny(
                    StatusCode::PAYMENT_REQUIRED,
                    &format!(
                        "Free plan: max {} scheduled messages (Premium: {}). Upgrade under Account → Billing.",
                        billing::FREE_SCHEDULED_MESSAGES,
                        billing::PREMIUM_SCHEDULED_MESSAGES
                    ),
                ));
            }
        }
        "sticky" => {
            let n = body
                .get("entries")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            if n > billing::FREE_STICKY_ENTRIES {
                return Err(deny(
                    StatusCode::PAYMENT_REQUIRED,
                    &format!(
                        "Free plan: max {} sticky channels (Premium: {}). Upgrade under Account → Billing.",
                        billing::FREE_STICKY_ENTRIES,
                        billing::PREMIUM_STICKY_ENTRIES
                    ),
                ));
            }
        }
        "antinuke"
            // auto_snapshot is Premium (structure recovery).
            if body
                .get("auto_snapshot")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            => {
                return Err(deny(
                    StatusCode::PAYMENT_REQUIRED,
                    "Structure auto_snapshot is a Premium feature. Upgrade under Account → Billing, or take a manual snapshot once free tools allow.",
                ));
            }
        _ => {}
    }
    Ok(())
}

// ── case / strike / jail reads ───────────────────────────────────────────────

#[derive(Deserialize)]
struct LimitQuery {
    limit: Option<u32>,
}

async fn list_cases(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    let cases = st
        .store
        .list_cases_for_guild(&guild, q.limit.unwrap_or(100).min(1000));
    // Serialize with string status for the SPA.
    let out: Vec<Value> = cases
        .into_iter()
        .map(|c| {
            json!({
                "id": c.id,
                "guild_id": c.guild_id,
                "user_id": c.user_id,
                "mod_id": c.mod_id,
                "action": c.action,
                "reason": c.reason,
                "created_unix": c.created_unix,
                "duration_secs": c.duration_secs,
                "status": c.status.as_str(),
                "notes": c.notes,
                "assignee_id": c.assignee_id,
                "updated_unix": c.updated_unix,
            })
        })
        .collect();
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct CasePatchBody {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    assignee_id: Option<String>,
}

async fn patch_case(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, case_id)): Path<(String, u64)>,
    Json(b): Json<CasePatchBody>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Moderate)?;
    let mut c = st
        .store
        .get_case(&guild, case_id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "case not found"))?;
    if let Some(st_s) = b.status {
        c.status = airforce_modbot_core::CaseStatus::parse(&st_s).ok_or_else(|| {
            deny(
                StatusCode::BAD_REQUEST,
                "invalid status (open|reviewing|closed)",
            )
        })?;
    }
    if let Some(notes) = b.notes {
        c.notes = notes.chars().take(4000).collect();
    }
    if let Some(a) = b.assignee_id {
        c.assignee_id = a.chars().take(80).collect();
    }
    c.updated_unix = billing::now_unix();
    st.store
        .update_case(&c)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({
        "ok": true,
        "id": c.id,
        "status": c.status.as_str(),
        "notes": c.notes,
        "assignee_id": c.assignee_id,
        "updated_unix": c.updated_unix,
    })))
}

fn support_ticket_json(t: &airforce_modbot_core::SupportTicket) -> Value {
    json!({
        "id": t.id,
        "guild_id": t.guild_id,
        "channel_id": t.channel_id,
        "opener_id": t.opener_id,
        "type_id": t.type_id,
        "status": t.status.as_str(),
        "assignee_id": t.assignee_id,
        "notes": t.notes,
        "priority": t.priority,
        "label": t.label,
        "created_unix": t.created_unix,
        "updated_unix": t.updated_unix,
        "closed_unix": t.closed_unix,
        "case_id": t.case_id,
    })
}

async fn list_support_tickets(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    let tickets = st
        .store
        .list_support_tickets_for_guild(&guild, q.limit.unwrap_or(100).min(1000));
    let out: Vec<Value> = tickets.iter().map(support_ticket_json).collect();
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct TicketPatchBody {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    assignee_id: Option<String>,
}

async fn patch_support_ticket(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, ticket_id)): Path<(String, u64)>,
    Json(b): Json<TicketPatchBody>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Moderate)?;
    apply_ticket_patch(&st.store, &guild, ticket_id, b).await
}

#[cfg(test)]
pub(crate) async fn test_close_ticket(store: &RedbStore, guild: &str, ticket_id: u64) {
    let body: TicketPatchBody = serde_json::from_str(r#"{"status":"closed"}"#).unwrap();
    let _ = apply_ticket_patch(store, guild, ticket_id, body)
        .await
        .unwrap();
}

#[cfg(test)]
pub(crate) async fn test_reopen_ticket(store: &RedbStore, guild: &str, ticket_id: u64) {
    let body: TicketPatchBody = serde_json::from_str(r#"{"status":"open"}"#).unwrap();
    let _ = apply_ticket_patch(store, guild, ticket_id, body)
        .await
        .unwrap();
}

async fn apply_ticket_patch(
    store: &RedbStore,
    guild: &str,
    ticket_id: u64,
    b: TicketPatchBody,
) -> ApiResult {
    let lookup = || {
        store
            .get_support_ticket(guild, ticket_id)
            .ok_or_else(|| deny(StatusCode::NOT_FOUND, "ticket not found"))
    };
    let channel = lookup()?
        .channel_id
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| *n != 0);
    let _lifecycle = match channel {
        Some(id) => Some(crate::ticket_queue::lifecycle(id).await),
        None => None,
    };
    // Reload after waiting so a concurrent close cannot be overwritten by stale fields.
    let mut t = lookup()?;
    let now = billing::now_unix();
    if let Some(st_s) = b.status {
        let status = airforce_modbot_core::TicketStatus::parse(&st_s).ok_or_else(|| {
            deny(
                StatusCode::BAD_REQUEST,
                "invalid status (open|claimed|waiting|closed)",
            )
        })?;
        t.status = status;
        if status == airforce_modbot_core::TicketStatus::Closed && t.closed_unix == 0 {
            t.closed_unix = now;
        }
        if status != airforce_modbot_core::TicketStatus::Closed {
            t.closed_unix = 0;
        }
    }
    if let Some(notes) = b.notes {
        t.notes = notes.chars().take(4000).collect();
    }
    if let Some(a) = b.assignee_id {
        t.assignee_id = a.chars().take(80).collect();
        // Claiming via assignee without status change → mark claimed if still open
        if !t.assignee_id.is_empty() && t.status == airforce_modbot_core::TicketStatus::Open {
            t.status = airforce_modbot_core::TicketStatus::Claimed;
        }
    }
    t.updated_unix = now;
    store
        .update_support_ticket(&t)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    if t.status == airforce_modbot_core::TicketStatus::Closed {
        if let Some(ch) = channel {
            if store.ticket_edits(ch).is_ok_and(|edits| edits.is_empty()) {
                crate::ticket_queue::dashboard_closed(ch);
            }
        }
    }
    Ok(Json(json!({
        "ok": true,
        "ticket": support_ticket_json(&t),
    })))
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Download cases as CSV (workflow fields included).
async fn export_cases_csv(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    authorize(&st, &headers, &guild, Access::Read)?;
    let cases = st.store.list_cases_for_guild(&guild, 5000);
    let mut out = String::from(
        "id,user_id,mod_id,action,status,reason,notes,assignee_id,created_unix,updated_unix,duration_secs\n",
    );
    for c in cases {
        let action = format!("{:?}", c.action).to_lowercase();
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{}\n",
            c.id,
            csv_escape(&c.user_id),
            csv_escape(&c.mod_id),
            csv_escape(&action),
            c.status.as_str(),
            csv_escape(&c.reason),
            csv_escape(&c.notes),
            csv_escape(&c.assignee_id),
            c.created_unix,
            c.updated_unix,
            c.duration_secs.map(|d| d.to_string()).unwrap_or_default(),
        ));
    }
    let fname = format!("modshield-cases-{guild}.csv");
    let mut h = HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        "text/csv; charset=utf-8".parse().unwrap(),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{fname}\"").parse().unwrap(),
    );
    Ok((h, out).into_response())
}

// ── Config templates (named snapshots applyable to other servers) ────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConfigTemplate {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    owner_account_id: String,
    created_unix: i64,
    /// Section map (same shape as export `config`).
    config: Value,
    #[serde(default)]
    source_guild: String,
}

fn template_key(account_id: &str, id: &str) -> String {
    format!("cfg_template:{account_id}:{id}")
}

fn list_account_templates(store: &RedbStore, account_id: &str) -> Vec<ConfigTemplate> {
    let prefix = format!("cfg_template:{account_id}:");
    let mut out: Vec<ConfigTemplate> = store
        .config_pairs_with_prefix(&prefix)
        .into_iter()
        .filter_map(|(_, v)| serde_json::from_str(&v).ok())
        .collect();
    out.sort_by_key(|x| Reverse(x.created_unix));
    out
}

async fn list_templates(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let tpls = list_account_templates(&st.store, &s.account_id);
    let slim: Vec<Value> = tpls
        .into_iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "description": t.description,
                "created_unix": t.created_unix,
                "source_guild": t.source_guild,
                "sections": t.config.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
            })
        })
        .collect();
    Ok(Json(json!({ "templates": slim })))
}

#[derive(Deserialize)]
struct CreateTemplateBody {
    name: String,
    #[serde(default)]
    description: String,
    from_guild: String,
    /// Optional section allow-list; empty = all.
    #[serde(default)]
    sections: Vec<String>,
}

async fn create_template(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<CreateTemplateBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let from = b.from_guild.trim();
    if from.is_empty() {
        return Err(deny(StatusCode::BAD_REQUEST, "from_guild required"));
    }
    authorize(&st, &headers, from, Access::Read)?;
    let name = b.name.trim().chars().take(80).collect::<String>();
    if name.is_empty() {
        return Err(deny(StatusCode::BAD_REQUEST, "name required"));
    }
    let full = guild_config_json(&st.store, from);
    let config = if b.sections.is_empty() {
        full
    } else {
        let mut filtered = serde_json::Map::new();
        if let Some(obj) = full.as_object() {
            for k in &b.sections {
                if let Some(v) = obj.get(k) {
                    filtered.insert(k.clone(), v.clone());
                }
            }
        }
        if filtered.is_empty() {
            return Err(deny(StatusCode::BAD_REQUEST, "no matching sections"));
        }
        Value::Object(filtered)
    };
    let id = format!("{:x}", billing::now_unix());
    let tpl = ConfigTemplate {
        id: id.clone(),
        name,
        description: b.description.chars().take(400).collect(),
        owner_account_id: s.account_id.clone(),
        created_unix: billing::now_unix(),
        config,
        source_guild: from.to_string(),
    };
    let raw = serde_json::to_string(&tpl)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
    st.store
        .set_config_blob(&template_key(&s.account_id, &id), &raw)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({ "ok": true, "id": id, "name": tpl.name })))
}

async fn delete_template(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let key = template_key(&s.account_id, &id);
    if st.store.get_config_blob(&key).is_none() {
        return Err(deny(StatusCode::NOT_FOUND, "template not found"));
    }
    st.store
        .delete_config_blob(&key)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ApplyTemplateBody {
    guild: String,
}

async fn apply_template(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<ApplyTemplateBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let guild = b.guild.trim();
    if guild.is_empty() {
        return Err(deny(StatusCode::BAD_REQUEST, "guild required"));
    }
    let sess = authorize(&st, &headers, guild, Access::Write)?;
    let raw = st
        .store
        .get_config_blob(&template_key(&s.account_id, &id))
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "template not found"))?;
    let tpl: ConfigTemplate = serde_json::from_str(&raw)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
    let result = apply_guild_config_map(&st.store, guild, &tpl.config)?;
    record_config_audit(
        &st.store,
        guild,
        &sess.account_id,
        &sess.display_name,
        "template",
        &tpl.name,
        "apply",
    );
    Ok(result)
}

async fn list_strikes(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!(st.store.list_link_strikes_for_guild(
        &guild,
        q.limit.unwrap_or(100).min(1000)
    ))))
}

async fn list_jails(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!(st.store.list_jails_for_guild(
        &guild,
        q.limit.unwrap_or(100).min(1000)
    ))))
}

/// `DELETE /api/guilds/:id/strikes/:user_id` — forgive link-filter strikes (slash `/strikes reset`).
async fn reset_guild_strike(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, user_id)): Path<(String, String)>,
) -> ApiResult {
    let sess = authorize(&st, &headers, &guild, Access::Moderate)?;
    let uid = user_id.trim();
    if uid.is_empty() || uid.chars().count() > 64 {
        return Err(deny(StatusCode::BAD_REQUEST, "invalid user id"));
    }
    st.store
        .reset_link_strikes_in(&guild, uid)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    println!(
        "🖥️  dashboard: reset strikes guild={guild} user={uid} by {}",
        sess.account_id
    );
    Ok(Json(json!({ "ok": true, "user_id": uid })))
}

/// `POST /api/guilds/:id/jails/:user_id/unjail` — same host path as API `/actions/unjail`.
async fn unjail_guild_member(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, user_id)): Path<(String, String)>,
) -> ApiResult {
    let sess = authorize(&st, &headers, &guild, Access::Moderate)?;
    let uid = user_id.trim();
    if uid.is_empty() || uid.chars().count() > 64 {
        return Err(deny(StatusCode::BAD_REQUEST, "invalid user id"));
    }
    let body = crate::api_actions::ActionBody {
        user_id: uid.to_string(),
        reason: format!("dashboard unjail by {}", sess.display_name),
        minutes: None,
        delete_message_days: None,
    };
    let actor = format!("dash:{}", sess.account_id);
    let res = crate::api_actions::execute(
        &st.store,
        &st.bot_token,
        &st.tg_token,
        st.slack.as_ref(),
        &guild,
        "unjail",
        &actor,
        &body,
    )
    .await
    .map_err(|e| deny(StatusCode::BAD_REQUEST, &e))?;
    println!(
        "🖥️  dashboard: unjail guild={guild} user={uid} by {} → case #{}",
        sess.account_id, res.case_id
    );
    Ok(Json(json!({
        "ok": true,
        "case_id": res.case_id,
        "detail": res.detail,
        "applied": res.applied,
    })))
}

#[derive(Deserialize)]
struct InsightsQuery {
    days: Option<u32>,
}

async fn guild_insights(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<InsightsQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    let now = billing::now_unix();
    let premium = st.store.guild_has_premium(&guild, now);
    let max_days = if premium {
        billing::PREMIUM_INSIGHTS_MAX_DAYS
    } else {
        billing::FREE_INSIGHTS_MAX_DAYS
    };
    let days = q.days.unwrap_or(7).clamp(1, max_days);
    // Cap case scan for large guilds.
    let cases = st.store.list_cases_for_guild(&guild, 2000);
    let strikes = st.store.list_link_strikes_for_guild(&guild, 5000);
    let jails = st.store.list_jails_for_guild(&guild, 5000);
    let summary = airforce_modbot_core::insights::summarize_guild_activity(
        &cases,
        now,
        days,
        strikes.len() as u64,
        jails
            .iter()
            .filter(|j| match j.expires_at_unix {
                None => true, // indefinite
                Some(exp) => exp > now,
            })
            .count() as u64,
    );
    Ok(Json(json!({
        "insights": summary,
        "premium": premium,
        "insights_max_days": max_days,
        "ai_daily_cap": billing::effective_ai_daily_cap(0, premium),
    })))
}

/// Plan 23: community activity summary (messages / voice / growth).
async fn guild_community_insights(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<InsightsQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    let now = billing::now_unix();
    let premium = st.store.guild_has_premium(&guild, now);
    let max_days = if premium {
        billing::PREMIUM_INSIGHTS_MAX_DAYS
    } else {
        billing::FREE_INSIGHTS_MAX_DAYS
    };
    let days = q.days.unwrap_or(7).clamp(1, max_days);
    let top_limit = if premium { 25 } else { 10 };
    let cfg = CommunityInsightsConfig::load_for_guild(st.store.as_ref(), &guild);
    let activity = st
        .store
        .summarize_community_activity(&guild, now, days, top_limit);
    Ok(Json(json!({
        "enabled": cfg.enabled,
        "activity": activity,
        "premium": premium,
        "insights_max_days": max_days,
    })))
}

async fn v1_community_insights(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<InsightsQuery>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    let now = billing::now_unix();
    let premium = st.store.guild_has_premium(&guild, now);
    let max_days = if premium {
        billing::PREMIUM_INSIGHTS_MAX_DAYS
    } else {
        billing::FREE_INSIGHTS_MAX_DAYS
    };
    let days = q.days.unwrap_or(7).clamp(1, max_days);
    let top_limit = if premium { 25 } else { 10 };
    let cfg = CommunityInsightsConfig::load_for_guild(st.store.as_ref(), &guild);
    let activity = st
        .store
        .summarize_community_activity(&guild, now, days, top_limit);
    Ok(Json(json!({
        "enabled": cfg.enabled,
        "activity": activity,
        "premium": premium,
        "insights_max_days": max_days,
    })))
}

/// Combined guild analytics for the user widget dashboard (mod + community).
async fn guild_metrics(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<InsightsQuery>,
) -> ApiResult {
    authorize(&st, &headers, &guild, Access::Read)?;
    let now = billing::now_unix();
    let premium = st.store.guild_has_premium(&guild, now);
    let max_days = if premium {
        billing::PREMIUM_INSIGHTS_MAX_DAYS
    } else {
        billing::FREE_INSIGHTS_MAX_DAYS
    };
    let days = q.days.unwrap_or(7).clamp(1, max_days) as i64;
    let day_secs: i64 = 86_400;
    let today_start = now - now.rem_euclid(day_secs);
    let window_start = today_start - (days - 1) * day_secs;

    let day_labels: Vec<String> = (0..days)
        .map(|i| {
            let t = window_start + i * day_secs;
            chrono::DateTime::from_timestamp(t, 0)
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| format!("d{i}"))
        })
        .collect();
    let label_idx: HashMap<&str, usize> = day_labels
        .iter()
        .enumerate()
        .map(|(i, l)| (l.as_str(), i))
        .collect();

    let cases = st.store.list_cases_for_guild(&guild, 2000);
    let strikes = st.store.list_link_strikes_for_guild(&guild, 5000);
    let jails = st.store.list_jails_for_guild(&guild, 5000);
    let active_jails = jails
        .iter()
        .filter(|j| match j.expires_at_unix {
            None => true,
            Some(exp) => exp > now,
        })
        .count() as u64;
    let mod_summary = airforce_modbot_core::insights::summarize_guild_activity(
        &cases,
        now,
        days as u32,
        strikes.len() as u64,
        active_jails,
    );

    // Cases per day in window.
    let mut cases_daily = vec![0u64; days as usize];
    for c in &cases {
        if c.created_unix < window_start {
            continue;
        }
        let i = ((c.created_unix - window_start) / day_secs) as isize;
        if i >= 0 && (i as usize) < cases_daily.len() {
            cases_daily[i as usize] += 1;
        }
    }

    let top_limit = if premium { 25 } else { 10 };
    let cfg = CommunityInsightsConfig::load_for_guild(st.store.as_ref(), &guild);
    let activity = st
        .store
        .summarize_community_activity(&guild, now, days as u32, top_limit);

    let mut msg_daily = vec![0u64; days as usize];
    let mut join_daily = vec![0u64; days as usize];
    let mut leave_daily = vec![0u64; days as usize];
    for d in &activity.messages_by_day {
        if let Some(&i) = label_idx.get(d.day.as_str()) {
            msg_daily[i] = d.count;
        }
    }
    for d in &activity.joins_by_day {
        if let Some(&i) = label_idx.get(d.day.as_str()) {
            join_daily[i] = d.joins;
            leave_daily[i] = d.leaves;
        }
    }
    let net_daily: Vec<i64> = join_daily
        .iter()
        .zip(leave_daily.iter())
        .map(|(j, l)| *j as i64 - *l as i64)
        .collect();

    Ok(Json(json!({
        "days": days,
        "labels": day_labels,
        "premium": premium,
        "insights_max_days": max_days,
        "guild": guild,
        "moderation": {
            "cases_total": mod_summary.cases_total,
            "cases_in_window": mod_summary.cases_in_window,
            "human_cases": mod_summary.human_cases,
            "automated_cases": mod_summary.automated_cases,
            "active_strikes": mod_summary.active_strikes,
            "active_jails": mod_summary.active_jails,
            "by_action": mod_summary.by_action,
            "top_moderators": mod_summary.top_moderators,
            "cases_daily": cases_daily,
        },
        "activity": {
            "enabled": cfg.enabled,
            "messages_total": activity.messages_total,
            "voice_seconds_total": activity.voice_seconds_total,
            "joins": activity.joins,
            "leaves": activity.leaves,
            "net": activity.joins as i64 - activity.leaves as i64,
            "messages_daily": msg_daily,
            "joins_daily": join_daily,
            "leaves_daily": leave_daily,
            "net_daily": net_daily,
            "top_messagers": activity.top_messagers,
            "top_voice": activity.top_voice,
            "top_helpers": activity.top_helpers,
            "top_channels": activity.top_channels,
        },
        "kpis": {
            "cases": mod_summary.cases_in_window,
            "strikes": mod_summary.active_strikes,
            "jails": mod_summary.active_jails,
            "messages": activity.messages_total,
            "joins": activity.joins,
            "leaves": activity.leaves,
            "net": activity.joins as i64 - activity.leaves as i64,
            "voice_hours": (activity.voice_seconds_total as f64 / 3600.0 * 10.0).round() / 10.0,
        },
    })))
}

fn guild_layout_key(account_id: &str, guild: &str) -> String {
    format!("guild_dash_layout:{account_id}:{guild}")
}

async fn guild_get_widget_layout(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    let s = authorize(&st, &headers, &guild, Access::Read)?;
    let raw = st
        .store
        .get_config_blob(&guild_layout_key(&s.account_id, &guild));
    let from_server = raw.is_some();
    let layout = raw
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({ "widgets": [], "days": 7 }));
    Ok(Json(json!({
        "layout": layout,
        "source": if from_server { "server" } else { "default" },
    })))
}

async fn guild_put_widget_layout(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let s = authorize(&st, &headers, &guild, Access::Read)?;
    deny_if_impersonating(&s)?;
    let obj = body
        .as_object()
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "layout must be a JSON object"))?;
    let widgets = obj
        .get("widgets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "layout.widgets array required"))?;
    if widgets.len() > 40 {
        return Err(deny(StatusCode::BAD_REQUEST, "too many widgets (max 40)"));
    }
    let mut clean_widgets = Vec::with_capacity(widgets.len());
    for w in widgets {
        let id = w
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(64)
            .collect::<String>();
        let wtype = w
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(48)
            .collect::<String>();
        let size = w
            .get("size")
            .and_then(|v| v.as_str())
            .unwrap_or("md")
            .chars()
            .take(8)
            .collect::<String>();
        if id.is_empty() || wtype.is_empty() {
            continue;
        }
        let size = match size.as_str() {
            "sm" | "md" | "lg" | "full" => size,
            _ => "md".into(),
        };
        clean_widgets.push(json!({ "id": id, "type": wtype, "size": size }));
    }
    let days = obj
        .get("days")
        .and_then(|v| v.as_i64())
        .unwrap_or(7)
        .clamp(1, 180);
    let layout = json!({ "widgets": clean_widgets, "days": days });
    let raw = serde_json::to_string(&layout)
        .map_err(|e| deny(StatusCode::BAD_REQUEST, &format!("invalid layout: {e}")))?;
    if raw.len() > 32 * 1024 {
        return Err(deny(StatusCode::BAD_REQUEST, "layout payload too large"));
    }
    st.store
        .set_config_blob(&guild_layout_key(&s.account_id, &guild), &raw)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({ "ok": true, "layout": layout })))
}

// ── API-key management (dashboard, session-authed) ───────────────────────────
// A team owner/admin mints keys for the public `/api/v1` surface. The plaintext
// key is shown exactly once (from POST); listing shows only the public prefix.

/// Public shape of a key row — never includes the secret or its hash.
fn api_key_public_json(k: &ApiKey) -> Value {
    json!({
        "id": k.id,
        "prefix": format!("mb_{}", k.id),
        "label": k.label,
        "scopes": k.scopes,
        "created_unix": k.created_unix,
        "last_used_unix": k.last_used_unix,
    })
}

async fn list_team_keys(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
) -> ApiResult {
    // Any team member may see the key list (no secrets are revealed).
    require_team_role(&st, &headers, &tid)?;
    let out: Vec<Value> = st
        .store
        .list_api_keys(&tid)
        .iter()
        .map(api_key_public_json)
        .collect();
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct CreateKeyBody {
    label: Option<String>,
    /// Grant write scope too (config edits). Defaults to read-only.
    #[serde(default)]
    write: bool,
}

async fn create_team_key(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
    Json(b): Json<CreateKeyBody>,
) -> ApiResult {
    let (s, role) = require_team_role(&st, &headers, &tid)?;
    if !role.can_edit_guild() {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only a team owner or admin can create API keys",
        ));
    }
    let label = b.label.unwrap_or_default();
    if label.chars().count() > 80 {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "label must be 80 characters or fewer",
        ));
    }
    let team = st.store.get_team(&tid);
    let premium = team
        .as_ref()
        .map(|t| {
            st.store
                .account_is_premium(&t.owner_account_id, billing::now_unix())
        })
        .unwrap_or(false);
    let max_keys = if premium {
        billing::PREMIUM_API_KEYS_PER_TEAM
    } else {
        billing::FREE_API_KEYS_PER_TEAM
    };
    if st.store.list_api_keys(&tid).len() >= max_keys {
        return Err(deny(
            StatusCode::PAYMENT_REQUIRED,
            &format!(
                "Free plan: max {max_keys} API keys per team (Premium: {}). Revoke a key or upgrade.",
                billing::PREMIUM_API_KEYS_PER_TEAM
            ),
        ));
    }
    let (key, plaintext) = st
        .store
        .create_api_key(
            &tid,
            label.trim(),
            b.write,
            &s.account_id,
            chrono::Utc::now().timestamp(),
        )
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    // The one and only time the plaintext leaves the server.
    let mut out = api_key_public_json(&key);
    out["key"] = json!(plaintext);
    Ok(Json(out))
}

async fn revoke_team_key(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((tid, kid)): Path<(String, String)>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if !role.can_edit_guild() {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only a team owner or admin can revoke API keys",
        ));
    }
    st.store
        .revoke_api_key(&tid, &kid)
        .map_err(|_| deny(StatusCode::NOT_FOUND, "key not found"))?;
    Ok(Json(json!({"ok": true})))
}

// ── public API v1 (Bearer-key authed) ────────────────────────────────────────
// Authenticated by `Authorization: Bearer mb_<id>_<secret>`. A key is
// team-scoped: it may act only on servers ITS team has claimed. There is no
// platform-admin snapshot for a key, so unclaimed servers are simply invisible.

/// Resolve + scope-check the bearer key on a `/api/v1` request.
fn require_api_key(
    st: &AppState,
    headers: &HeaderMap,
    need: Access,
) -> Result<ApiKey, (StatusCode, Json<Value>)> {
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "missing bearer API key"))?;
    let key = st
        .store
        .verify_api_key(presented)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "invalid API key"))?;
    let scope = match need {
        Access::Read => "read",
        // Config write and mod actions both require a write-scoped API key.
        Access::Write | Access::Moderate => "write",
    };
    if !key.has_scope(scope) {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "this API key lacks the required scope",
        ));
    }
    // Soft rate limit per key (Premium elevated).
    let premium = st
        .store
        .get_team(&key.team_id)
        .map(|t| {
            st.store
                .account_is_premium(&t.owner_account_id, billing::now_unix())
        })
        .unwrap_or(false);
    api_rate_limit_check(&key.id, premium)?;
    st.store
        .touch_api_key(&key.id, chrono::Utc::now().timestamp());
    Ok(key)
}

/// In-process per-key RPM limit (resets each UTC minute).
fn api_rate_limit_check(key_id: &str, premium: bool) -> Result<(), (StatusCode, Json<Value>)> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static BUCKET: OnceLock<Mutex<HashMap<String, (u32, i64)>>> = OnceLock::new();
    let limit = if premium {
        billing::PREMIUM_API_RPM
    } else {
        billing::FREE_API_RPM
    };
    let minute = billing::now_unix() / 60;
    let mut map = BUCKET
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let entry = map.entry(key_id.to_string()).or_insert((0, minute));
    if entry.1 != minute {
        *entry = (0, minute);
    }
    entry.0 = entry.0.saturating_add(1);
    if entry.0 > limit {
        return Err(deny(
            StatusCode::TOO_MANY_REQUESTS,
            &format!(
                "API rate limit exceeded ({limit}/min on {}). Upgrade for higher limits.",
                if premium { "Premium" } else { "Free" }
            ),
        ));
    }
    // Bound map size
    if map.len() > 10_000 {
        map.retain(|_, (_, m)| *m + 2 >= minute);
    }
    Ok(())
}

/// Auth + confirm the key's team has claimed `guild`. A server the key's team
/// hasn't claimed returns 404 (not 403) — the key cannot even learn it exists.
fn require_api_key_guild(
    st: &AppState,
    headers: &HeaderMap,
    guild: &str,
    need: Access,
) -> Result<ApiKey, (StatusCode, Json<Value>)> {
    let key = require_api_key(st, headers, need)?;
    match st.store.team_for_guild(guild) {
        Some(claim) if claim.team_id == key.team_id => Ok(key),
        _ => Err(deny(
            StatusCode::NOT_FOUND,
            "no such server available to this key",
        )),
    }
}

async fn v1_me(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let key = require_api_key(&st, &headers, Access::Read)?;
    let team_name = st
        .store
        .get_team(&key.team_id)
        .map(|t| t.name)
        .unwrap_or_default();
    Ok(Json(json!({
        "key_id": key.id,
        "prefix": format!("mb_{}", key.id),
        "scopes": key.scopes,
        "team": {"id": key.team_id, "name": team_name},
        "server_count": st.store.guilds_for_team(&key.team_id).len(),
    })))
}

async fn v1_servers(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let key = require_api_key(&st, &headers, Access::Read)?;
    let out: Vec<Value> = st
        .store
        .guilds_for_team(&key.team_id)
        .into_iter()
        .map(|c| json!({"id": c.guild, "name": c.name, "platform": c.platform}))
        .collect();
    Ok(Json(json!(out)))
}

async fn v1_get_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    Ok(Json(guild_config_json(&st.store, &guild)))
}

async fn v1_put_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, section)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult {
    let key = require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    enforce_premium_section_limits(&st, &guild, &section, &body)?;
    save_guild_section(&st.store, &guild, &section, body)?;
    record_config_audit(
        &st.store,
        &guild,
        &format!("key:{}", key.id),
        &format!("mb_{}", key.id),
        "api",
        &section,
        "put",
    );
    println!("🔑 api: {section} config for guild {guild} updated via key");
    Ok(Json(json!({"ok": true})))
}

async fn v1_export_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!({
        "version": 1,
        "guild_id": guild,
        "exported_unix": billing::now_unix(),
        "config": guild_config_json(&st.store, &guild),
    })))
}

async fn v1_import_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let key = require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    let config = body
        .get("config")
        .cloned()
        .or_else(|| {
            if body.get("link").is_some() || body.get("mod").is_some() {
                Some(body.clone())
            } else {
                None
            }
        })
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "missing config object"))?;
    let result = apply_guild_config_map(&st.store, &guild, &config)?;
    let sections = config
        .as_object()
        .map(|o| o.keys().cloned().collect::<Vec<_>>().join(","))
        .unwrap_or_else(|| "*".into());
    record_config_audit(
        &st.store,
        &guild,
        &format!("key:{}", key.id),
        &format!("mb_{}", key.id),
        "api",
        &sections,
        "import",
    );
    Ok(result)
}

async fn v1_clone_config(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let from = body
        .get("from")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "body.from is required"))?;
    if from == guild {
        return Err(deny(StatusCode::BAD_REQUEST, "cannot clone onto self"));
    }
    require_api_key_guild(&st, &headers, from, Access::Read)?;
    let key = require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    let full = guild_config_json(&st.store, from);
    let result = apply_guild_config_map(&st.store, &guild, &full)?;
    record_config_audit(
        &st.store,
        &guild,
        &format!("key:{}", key.id),
        &format!("mb_{}", key.id),
        "api",
        &format!("{from}→*"),
        "clone",
    );
    Ok(result)
}

async fn v1_config_audit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!({
        "entries": st.store.list_config_audit(&guild, q.limit.unwrap_or(50).min(200)),
    })))
}

async fn v1_get_structure_snapshot(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    if guild.starts_with("tg:") {
        return Err(deny(StatusCode::BAD_REQUEST, "Discord only"));
    }
    match st.store.get_structure_snapshot(&guild) {
        Some(snap) => Ok(Json(json!({
            "exists": true,
            "taken_unix": snap.taken_unix,
            "roles": snap.role_count(),
            "channels": snap.channel_count(),
        }))),
        None => Ok(Json(json!({"exists": false, "roles": 0, "channels": 0}))),
    }
}

async fn v1_take_structure_snapshot(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    if guild.starts_with("tg:") {
        return Err(deny(StatusCode::BAD_REQUEST, "Discord only"));
    }
    let gid: u64 = guild
        .parse()
        .map_err(|_| deny(StatusCode::BAD_REQUEST, "invalid guild id"))?;
    let http = serenity::all::Http::new(&st.bot_token);
    let snap = crate::structure::capture_snapshot(&http, serenity::all::GuildId::new(gid))
        .await
        .map_err(|e| deny(StatusCode::BAD_GATEWAY, &format!("capture failed: {e}")))?;
    st.store
        .put_structure_snapshot(&snap)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({
        "ok": true,
        "taken_unix": snap.taken_unix,
        "roles": snap.role_count(),
        "channels": snap.channel_count(),
    })))
}

async fn v1_restore_structure_snapshot(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    if guild.starts_with("tg:") {
        return Err(deny(StatusCode::BAD_REQUEST, "Discord only"));
    }
    let snap = st
        .store
        .get_structure_snapshot(&guild)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "no structure snapshot"))?;
    let gid: u64 = guild
        .parse()
        .map_err(|_| deny(StatusCode::BAD_REQUEST, "invalid guild id"))?;
    let http = serenity::all::Http::new(&st.bot_token);
    let result = crate::structure::restore_snapshot(&http, serenity::all::GuildId::new(gid), &snap)
        .await
        .map_err(|e| deny(StatusCode::BAD_GATEWAY, &format!("restore failed: {e}")))?;
    Ok(Json(json!({"ok": true, "result": result})))
}

async fn v1_onboarding(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    Ok(Json(onboarding_for_guild(&st.store, &guild)))
}

async fn v1_insights(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<InsightsQuery>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    let now = billing::now_unix();
    let premium = st.store.guild_has_premium(&guild, now);
    let max_days = if premium {
        billing::PREMIUM_INSIGHTS_MAX_DAYS
    } else {
        billing::FREE_INSIGHTS_MAX_DAYS
    };
    let days = q.days.unwrap_or(7).clamp(1, max_days);
    let cases = st.store.list_cases_for_guild(&guild, 2000);
    let strikes = st.store.list_link_strikes_for_guild(&guild, 5000);
    let jails = st.store.list_jails_for_guild(&guild, 5000);
    let summary = airforce_modbot_core::insights::summarize_guild_activity(
        &cases,
        now,
        days,
        strikes.len() as u64,
        jails
            .iter()
            .filter(|j| match j.expires_at_unix {
                None => true,
                Some(exp) => exp > now,
            })
            .count() as u64,
    );
    Ok(Json(json!({
        "insights": summary,
        "premium": premium,
        "insights_max_days": max_days,
    })))
}

#[derive(Deserialize)]
struct CasesQuery {
    limit: Option<u32>,
    user_id: Option<String>,
}

async fn v1_cases(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<CasesQuery>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    let limit = q.limit.unwrap_or(100).min(1000);
    if let Some(uid) = q.user_id.filter(|s| !s.trim().is_empty()) {
        return Ok(Json(json!(st.store.list_cases_for_user(
            &guild,
            uid.trim(),
            limit
        ))));
    }
    Ok(Json(json!(st.store.list_cases_for_guild(&guild, limit))))
}

async fn v1_case_one(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, case_id)): Path<(String, u64)>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    let c = st
        .store
        .get_case(&guild, case_id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "case not found"))?;
    Ok(Json(json!(c)))
}

async fn v1_webhook_test(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    crate::webhooks_out::emit(
        &st.store,
        &guild,
        airforce_modbot_core::EVENT_CASE,
        json!({
            "test": true,
            "case_id": 0,
            "action": "Note",
            "user_id": "0",
            "mod_id": "api-test",
            "reason": "ModShield webhook test event",
        }),
    );
    Ok(Json(
        json!({"ok": true, "detail": "test case event enqueued if webhooks enabled"}),
    ))
}

async fn v1_strikes(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!(st.store.list_link_strikes_for_guild(
        &guild,
        q.limit.unwrap_or(100).min(1000)
    ))))
}

async fn v1_reset_strike(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, user_id)): Path<(String, String)>,
) -> ApiResult {
    let key = require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    let uid = user_id.trim();
    if uid.is_empty() || uid.chars().count() > 64 {
        return Err(deny(StatusCode::BAD_REQUEST, "invalid user id"));
    }
    st.store
        .reset_link_strikes_in(&guild, uid)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    println!(
        "🔑 api: reset strikes guild={guild} user={uid} by key:{}",
        key.id
    );
    Ok(Json(json!({ "ok": true, "user_id": uid })))
}

async fn v1_jails(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(guild): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult {
    require_api_key_guild(&st, &headers, &guild, Access::Read)?;
    Ok(Json(json!(st.store.list_jails_for_guild(
        &guild,
        q.limit.unwrap_or(100).min(1000)
    ))))
}

/// `POST /api/v1/servers/:guild/actions/{note|warn|timeout|kick|ban}`
/// Body: `{ "user_id": "...", "reason": "...", "minutes": 10, "delete_message_days": 0 }`
async fn v1_mod_action(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((guild, action)): Path<(String, String)>,
    Json(body): Json<crate::api_actions::ActionBody>,
) -> ApiResult {
    let key = require_api_key_guild(&st, &headers, &guild, Access::Write)?;
    let Some(action) = crate::api_actions::parse_action(&action) else {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "unknown action (note|warn|timeout|kick|ban|unban|unjail)",
        ));
    };
    let actor = format!("key:{}", key.id);
    let res = crate::api_actions::execute(
        &st.store,
        &st.bot_token,
        &st.tg_token,
        st.slack.as_ref(),
        &guild,
        action,
        &actor,
        &body,
    )
    .await
    .map_err(|e| deny(StatusCode::BAD_REQUEST, &e))?;
    println!(
        "🔑 api action: {action} on {guild} user={} by {} → case #{} ({})",
        body.user_id, actor, res.case_id, res.detail
    );
    Ok(Json(json!({
        "ok": true,
        "case_id": res.case_id,
        "action": res.action,
        "platform": res.platform,
        "applied": res.applied,
        "detail": res.detail,
    })))
}

// ── email verification + password reset (env-gated; no-ops when off) ─────────

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

/// Consume an email-verification token and mark the account verified. Always
/// redirects to the SPA with a `?verify=` status. When email is off no tokens
/// exist, so every link lands on `invalid` — harmless.
async fn verify_email(State(st): State<AppState>, Query(q): Query<TokenQuery>) -> Response {
    let Some(token) = q.token.filter(|t| !t.is_empty()) else {
        return Redirect::to("/?verify=invalid").into_response();
    };
    let key = format!("verify:{token}");
    let Some(raw) = st.store.get_config_blob(&key) else {
        return Redirect::to("/?verify=invalid").into_response();
    };
    let _ = st.store.delete_config_blob(&key); // single-use
    let Some((acct_id, exp)) = raw.split_once('\n') else {
        return Redirect::to("/?verify=invalid").into_response();
    };
    if exp.parse::<i64>().unwrap_or(0) < chrono::Utc::now().timestamp() {
        return Redirect::to("/?verify=expired").into_response();
    }
    if let Some(mut a) = st.store.get_account(acct_id) {
        a.email_verified = true;
        let _ = st.store.save_account(&a);
    }
    Redirect::to("/?verify=ok").into_response()
}

#[derive(Deserialize)]
struct ForgotBody {
    email: String,
}

/// Start a password reset. ALWAYS returns 200 — never reveal whether an email is
/// registered (same philosophy as the generic login error). No-op when email off.
async fn forgot_password(State(st): State<AppState>, Json(b): Json<ForgotBody>) -> Response {
    if st.email_enabled {
        let email = b.email.trim().to_lowercase();
        if let Some(acct) = st.store.find_account_by_email(&email) {
            if acct.password_hash.is_some() {
                let token = random_token();
                let exp = chrono::Utc::now().timestamp() + 60 * 60;
                if st
                    .store
                    .set_config_blob(&format!("reset:{token}"), &format!("{}\n{}", acct.id, exp))
                    .is_ok()
                {
                    let url = format!(
                        "{}/?reset={}",
                        st.config.dashboard.base_url.trim_end_matches('/'),
                        token
                    );
                    send_mail_bg(
                        &st,
                        email,
                        "Reset your modbot dashboard password".to_string(),
                        format!("Open this link to set a new password (valid 1 hour):\n\n{url}\n\nIf you didn't request this, you can ignore this email."),
                    );
                }
            }
        }
    }
    Json(json!({"ok": true})).into_response()
}

#[derive(Deserialize)]
struct ResetBody {
    token: String,
    password: String,
}

/// Finish a password reset: set a new hash, consume the token, and drop that
/// account's live sessions so the old password can't keep a session alive.
async fn reset_password(State(st): State<AppState>, Json(b): Json<ResetBody>) -> Response {
    if b.password.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "password must be at least 8 characters"})),
        )
            .into_response();
    }
    let key = format!("reset:{}", b.token);
    let bad = || {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "this reset link is invalid or has expired"})),
        )
            .into_response()
    };
    let Some(raw) = st.store.get_config_blob(&key) else {
        return bad();
    };
    let Some((acct_id, exp)) = raw.split_once('\n') else {
        return bad();
    };
    if exp.parse::<i64>().unwrap_or(0) < chrono::Utc::now().timestamp() {
        let _ = st.store.delete_config_blob(&key);
        return bad();
    }
    let Some(mut acct) = st.store.get_account(acct_id) else {
        return bad();
    };
    let Some(hash) = hash_password(&b.password) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "could not hash password"})),
        )
            .into_response();
    };
    acct.password_hash = Some(hash);
    if let Err(e) = st.store.save_account(&acct) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response();
    }
    let _ = st.store.delete_config_blob(&key);
    {
        let mut sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|_, s| s.account_id != acct.id);
    }
    Json(json!({"ok": true})).into_response()
}

// ── teams (Plan 10): create, membership, roles, guild claims, invites ────────

#[derive(Deserialize)]
struct NameBody {
    name: String,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct PatchTeamBody {
    /// When set, renames the team (1–80 chars).
    #[serde(default)]
    name: Option<String>,
    /// When present (including empty string), replaces the description (max 280).
    #[serde(default)]
    description: Option<String>,
}

fn valid_team_name(name: &str) -> Option<&str> {
    let n = name.trim();
    (!n.is_empty() && n.chars().count() <= 80).then_some(n)
}

fn valid_team_description(raw: &str) -> Result<String, (StatusCode, Json<Value>)> {
    let d = raw.trim();
    if d.chars().count() > 280 {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "team description must be at most 280 characters",
        ));
    }
    Ok(d.to_string())
}

async fn create_team(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<NameBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let name = valid_team_name(&b.name)
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "team name must be 1–80 characters"))?;
    let description = match b.description.as_deref() {
        Some(d) => valid_team_description(d)?,
        None => String::new(),
    };
    let team = st
        .store
        .create_team_with_description(
            &random_token(),
            name,
            &description,
            &s.account_id,
            chrono::Utc::now().timestamp(),
        )
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({
        "id": team.id,
        "name": team.name,
        "description": team.description,
        "role": "owner",
    })))
}

async fn list_teams(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let teams: Vec<Value> = st
        .store
        .teams_for_account(&s.account_id)
        .into_iter()
        .map(|(t, r)| {
            json!({
                "id": t.id,
                "name": t.name,
                "description": t.description,
                "role": r.as_str(),
                "server_count": st.store.guilds_for_team(&t.id).len(),
                "member_count": st.store.members_of_team(&t.id).len(),
            })
        })
        .collect();
    Ok(Json(json!(teams)))
}

/// Build the members list for a team, resolving each account's display name.
fn team_members_json(st: &AppState, tid: &str, viewer: &str) -> Vec<Value> {
    st.store
        .members_of_team(tid)
        .into_iter()
        .map(|m| {
            let name = st.store.get_account(&m.account_id).map(|a| a.display_name).unwrap_or_default();
            json!({"account_id": m.account_id, "display_name": name, "role": m.role.as_str(), "added_unix": m.added_unix, "is_you": m.account_id == viewer})
        })
        .collect()
}

async fn team_detail(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
) -> ApiResult {
    let (s, role) = require_team_role(&st, &headers, &tid)?;
    let team = st
        .store
        .get_team(&tid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "team not found"))?;
    let guilds: Vec<Value> = st
        .store
        .guilds_for_team(&tid)
        .into_iter()
        .map(|c| json!({"id": c.guild, "name": c.name, "icon": c.icon, "platform": c.platform}))
        .collect();
    Ok(Json(json!({
        "id": team.id,
        "name": team.name,
        "description": team.description,
        "role": role.as_str(),
        "owner_account_id": team.owner_account_id,
        "members": team_members_json(&st, &tid, &s.account_id),
        "guilds": guilds,
    })))
}

async fn rename_team(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
    Json(b): Json<PatchTeamBody>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can edit the team",
        ));
    }
    if b.name.is_none() && b.description.is_none() {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "provide name and/or description",
        ));
    }
    let name = match b.name.as_deref() {
        Some(n) => Some(
            valid_team_name(n)
                .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "team name must be 1–80 characters"))?
                .to_string(),
        ),
        None => None,
    };
    let description = match b.description.as_deref() {
        Some(d) => Some(valid_team_description(d)?),
        None => None,
    };
    st.store
        .update_team(&tid, name.as_deref(), description.as_deref())
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let team = st
        .store
        .get_team(&tid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "team not found"))?;
    Ok(Json(json!({
        "ok": true,
        "id": team.id,
        "name": team.name,
        "description": team.description,
    })))
}

async fn delete_team(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can delete the team",
        ));
    }
    st.store
        .delete_team(&tid)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct ClaimBody {
    guild: String,
}

async fn claim_guild(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
    Json(b): Json<ClaimBody>,
) -> ApiResult {
    use crate::store::ClaimError;
    let (s, role) = require_team_role(&st, &headers, &tid)?;
    if !role.can_edit_guild() {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only owners and admins can claim servers",
        ));
    }
    // Discord/Telegram: must be in the login-derived admin snapshot.
    // Slack: not in OAuth snapshot — known workspace + manage rights (see can_manage_slack_workspace).
    let gi: GuildInfo = if let Some(g) = s.guilds.iter().find(|g| g.id == b.guild) {
        g.clone()
    } else if b.guild.starts_with("slack:") && can_manage_slack_workspace(&st, &s, &b.guild) {
        let name = st
            .store
            .slack_team_by_guild(&b.guild)
            .map(|t| {
                if t.name.is_empty() {
                    format!("Slack {}", t.team_id)
                } else {
                    t.name
                }
            })
            .unwrap_or_else(|| b.guild.clone());
        GuildInfo {
            id: b.guild.clone(),
            name,
            icon: None,
        }
    } else {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "you can only claim a server you administer (or a Slack workspace the bot is in)",
        ));
    };
    let platform = if b.guild.starts_with("tg:") {
        "telegram"
    } else if b.guild.starts_with("slack:") {
        "slack"
    } else {
        "discord"
    };
    // The snapshot is as old as the login. A new Discord claim needs the right
    // a linked identity has on that server now, whatever the team role is.
    let (s, gi, uid) = if platform == "discord" {
        // That identity belongs to the account, and the claim outlasts the
        // session. Nobody else may use it for that. The commit checks again.
        deny_if_impersonating(&s)?;
        // The check skips a server where a team role already allows enough.
        // Only a claimed one has such a role, and it can't be claimed again.
        if st.store.team_for_guild(&b.guild).is_some() {
            return Err(deny(
                StatusCode::CONFLICT,
                "that server is already claimed by a team",
            ));
        }
        let scope = format!("guild:{}", b.guild);
        let (_, _, verified) =
            verify_and_refresh(&st, &headers, &s, Some(&scope), AlertQuery::Scoped, None).await?;
        // Discord locks the bot out of this server. Trying again won't help.
        if verified.bot_missing_access.contains(&b.guild) {
            return Err(deny(
                StatusCode::FORBIDDEN,
                "The bot needs access to this Discord server before you can claim it.",
            ));
        }
        // Session, role, server list, account and identity can all have
        // changed while Discord answered. No await from here to the write.
        let (current, role) = require_team_role(&st, &headers, &tid)?;
        if current.account_id != s.account_id {
            return Err(deny(StatusCode::FORBIDDEN, "session changed"));
        }
        let listed = current.guilds.iter().find(|g| g.id == b.guild).cloned();
        let Some(gi) = listed.filter(|_| role.can_edit_guild()) else {
            return Err(deny(
                StatusCode::FORBIDDEN,
                "you can no longer claim this server for the team",
            ));
        };
        if !verified_manager(&st, &current, &b.guild, &verified) {
            if st.bot_token.is_empty() || !verified.pending.is_empty() {
                return Err(deny(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Discord access could not be verified. Please try again.",
                ));
            }
            return Err(deny(
                StatusCode::FORBIDDEN,
                "you need the Manage Server permission on Discord to claim this server",
            ));
        }
        let uid = verified.granted.get(&b.guild).cloned();
        (current, gi, uid)
    } else {
        (s, gi, None)
    };
    let claim = GuildClaim {
        guild: b.guild.clone(),
        team_id: tid.clone(),
        name: gi.name.clone(),
        icon: gi.icon.clone(),
        platform: platform.to_string(),
        claimed_by: s.account_id.clone(),
        claimed_unix: chrono::Utc::now().timestamp(),
    };
    // Another request can still change the role, account, identity or session up
    // to the write. The transaction that stores the claim has the last word.
    let token = cookie_value(&headers, "session").unwrap_or_default();
    st.store
        .commit_guild_claim(
            &claim,
            &session_store_key(&token),
            uid.as_deref(),
            |account| account_is_operator(&st, account),
        )
        .map_err(|e| match e {
            ClaimError::SessionGone => deny(StatusCode::UNAUTHORIZED, "not logged in"),
            ClaimError::Forbidden => deny(
                StatusCode::FORBIDDEN,
                "you can no longer claim this server for the team",
            ),
            ClaimError::Taken => deny(
                StatusCode::CONFLICT,
                "that server is already claimed by a team",
            ),
            ClaimError::Store(e) => deny(StatusCode::INTERNAL_SERVER_ERROR, &e),
        })?;
    Ok(Json(json!({"ok": true})))
}

async fn unclaim_guild(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((tid, guild)): Path<(String, String)>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if !role.can_edit_guild() {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only owners and admins can release servers",
        ));
    }
    match st.store.team_for_guild(&guild) {
        Some(c) if c.team_id == tid => {
            st.store
                .unclaim_guild(&tid, &guild)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        }
        _ => {
            return Err(deny(
                StatusCode::NOT_FOUND,
                "that server isn't claimed by this team",
            ))
        }
    }
    Ok(Json(json!({"ok": true})))
}

async fn list_members(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
) -> ApiResult {
    let (s, _role) = require_team_role(&st, &headers, &tid)?;
    Ok(Json(json!(team_members_json(&st, &tid, &s.account_id))))
}

#[derive(Deserialize)]
struct RoleBody {
    role: String,
}

/// Parse an assignable role from a request. Owner is never assignable this way
/// (ownership changes only via transfer).
fn assignable_role(s: &str) -> Option<TeamRole> {
    match s {
        "admin" => Some(TeamRole::Admin),
        "moderator" => Some(TeamRole::Moderator),
        "viewer" => Some(TeamRole::Viewer),
        _ => None,
    }
}

async fn change_member_role(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((tid, aid)): Path<(String, String)>,
    Json(b): Json<RoleBody>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can change roles",
        ));
    }
    let team = st
        .store
        .get_team(&tid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "team not found"))?;
    if aid == team.owner_account_id {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "the owner's role can't be changed — transfer ownership instead",
        ));
    }
    let new_role = assignable_role(&b.role).ok_or_else(|| {
        deny(
            StatusCode::BAD_REQUEST,
            "role must be admin, moderator, or viewer",
        )
    })?;
    if st.store.member_role(&tid, &aid).is_none() {
        return Err(deny(
            StatusCode::NOT_FOUND,
            "that account isn't a member of this team",
        ));
    }
    st.store
        .set_member_role(&tid, &aid, new_role)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true})))
}

async fn remove_member(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((tid, aid)): Path<(String, String)>,
) -> ApiResult {
    let (s, role) = require_team_role(&st, &headers, &tid)?;
    let team = st
        .store
        .get_team(&tid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "team not found"))?;
    if aid == team.owner_account_id {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "the owner can't be removed — transfer ownership first",
        ));
    }
    // Owner removes anyone; a non-owner may remove only themselves (self-leave).
    if role != TeamRole::Owner && aid != s.account_id {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can remove other members",
        ));
    }
    st.store
        .remove_member(&tid, &aid)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct TransferBody {
    account_id: String,
}

async fn transfer_ownership(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
    Json(b): Json<TransferBody>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can transfer ownership",
        ));
    }
    if st.store.member_role(&tid, &b.account_id).is_none() {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "the new owner must already be a team member",
        ));
    }
    st.store
        .transfer_ownership(&tid, &b.account_id)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct InviteBody {
    role: String,
    #[serde(default)]
    email: Option<String>,
}

async fn create_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
    Json(b): Json<InviteBody>,
) -> ApiResult {
    let (s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can invite members",
        ));
    }
    let invite_role = assignable_role(&b.role).ok_or_else(|| {
        deny(
            StatusCode::BAD_REQUEST,
            "role must be admin, moderator, or viewer",
        )
    })?;
    let token = random_token();
    let now = chrono::Utc::now().timestamp();
    let email = b
        .email
        .as_ref()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty());
    let inv = TeamInvite {
        token: token.clone(),
        team_id: tid.clone(),
        role: invite_role,
        email: email.clone(),
        created_by: s.account_id.clone(),
        created_unix: now,
        expires_unix: now + 7 * 24 * 60 * 60,
    };
    st.store
        .save_invite(&inv)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let url = format!(
        "{}/?invite={}",
        st.config.dashboard.base_url.trim_end_matches('/'),
        token
    );
    // Mail the invite if it was pinned to an address and email is on.
    if let Some(to) = email {
        let team_name = st.store.get_team(&tid).map(|t| t.name).unwrap_or_default();
        send_mail_bg(
            &st,
            to,
            format!("You're invited to the “{team_name}” modbot team"),
            format!(
                "You've been invited to join “{team_name}” as {}.\n\nAccept here:\n\n{url}",
                invite_role.as_str()
            ),
        );
    }
    Ok(Json(json!({"token": token, "url": url})))
}

async fn list_invites(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can view invites",
        ));
    }
    let invites: Vec<Value> = st
        .store
        .invites_for_team(&tid)
        .into_iter()
        .map(|i| json!({"token": i.token, "role": i.role.as_str(), "email": i.email, "created_unix": i.created_unix, "expires_unix": i.expires_unix}))
        .collect();
    Ok(Json(json!(invites)))
}

async fn revoke_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((tid, token)): Path<(String, String)>,
) -> ApiResult {
    let (_s, role) = require_team_role(&st, &headers, &tid)?;
    if role != TeamRole::Owner {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "only the owner can revoke invites",
        ));
    }
    match st.store.get_invite(&token) {
        Some(i) if i.team_id == tid => {
            st.store
                .delete_invite(&token)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        }
        _ => return Err(deny(StatusCode::NOT_FOUND, "invite not found")),
    }
    Ok(Json(json!({"ok": true})))
}

/// Public invite preview (the token is the capability). Reveals only the team
/// name + offered role — never the member list.
async fn preview_invite(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult {
    let inv = st.store.get_invite(&token).ok_or_else(|| {
        deny(
            StatusCode::NOT_FOUND,
            "this invite is invalid or has already been used",
        )
    })?;
    if inv.expires_unix < chrono::Utc::now().timestamp() {
        return Err(deny(StatusCode::GONE, "this invite has expired"));
    }
    let team = st
        .store
        .get_team(&inv.team_id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "that team no longer exists"))?;
    Ok(Json(
        json!({"team_name": team.name, "role": inv.role.as_str(), "email_pinned": inv.email.is_some()}),
    ))
}

async fn accept_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let inv = st.store.get_invite(&token).ok_or_else(|| {
        deny(
            StatusCode::NOT_FOUND,
            "this invite is invalid or has already been used",
        )
    })?;
    if inv.expires_unix < chrono::Utc::now().timestamp() {
        return Err(deny(StatusCode::GONE, "this invite has expired"));
    }
    // Email pin: the accepting account's email must match, if one was set — and
    // when email is enabled it must also be VERIFIED, so a pinned-but-unregistered
    // address can't be claimed by simply registering it unverified.
    if let Some(pin) = &inv.email {
        let acct = st.store.get_account(&s.account_id);
        let email_ok = acct
            .as_ref()
            .and_then(|a| a.email.as_ref())
            .is_some_and(|e| e.eq_ignore_ascii_case(pin));
        let verified_ok = !st.email_enabled || acct.as_ref().is_some_and(|a| a.email_verified);
        if !email_ok || !verified_ok {
            return Err(deny(
                StatusCode::FORBIDDEN,
                "this invite is tied to a different (or unverified) email address",
            ));
        }
    }
    if st.store.member_role(&inv.team_id, &s.account_id).is_some() {
        let _ = st.store.delete_invite(&token); // consume the now-redundant invite
        return Ok(Json(
            json!({"team_id": inv.team_id, "already_member": true}),
        ));
    }
    st.store
        .accept_invite(&token, &s.account_id, chrono::Utc::now().timestamp())
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"team_id": inv.team_id})))
}

// ── account self-service: name, password, email ──────────────────────────────
// Without these an identity-only account (registered via Telegram/OAuth) could
// never gain a password — which the unlink guard tells the user to do — and no
// account could ever rotate its password or address. All three act on the
// CURRENT session's account only.

#[derive(Deserialize)]
struct DisplayNameBody {
    display_name: String,
}

async fn set_display_name(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<DisplayNameBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let name = b.display_name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "display name must be 1–60 characters",
        ));
    }
    let mut acct = st
        .store
        .get_account(&s.account_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "account not found"))?;
    acct.display_name = name.to_string();
    st.store
        .save_account(&acct)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    // The session caches the display name — refresh it so the header updates.
    {
        let mut sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner());
        for sess in sessions.values_mut() {
            if sess.account_id == acct.id {
                sess.display_name = acct.display_name.clone();
            }
        }
    }
    Ok(Json(json!({"ok": true})))
}

async fn get_digest_prefs(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let prefs = crate::reports::load_prefs(&st.store, &s.account_id);
    Ok(Json(json!({
        "enabled": prefs.enabled,
        "weekday_utc": prefs.weekday_utc,
        "hour_utc": prefs.hour_utc,
        "last_sent_unix": prefs.last_sent_unix,
        "discord_webhook_url": prefs.discord_webhook_url,
        "email_enabled": st.email_enabled,
        "has_email": st.store.get_account(&s.account_id).and_then(|a| a.email).is_some(),
    })))
}

#[derive(Deserialize)]
struct DigestPrefsBody {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    weekday_utc: Option<u8>,
    #[serde(default)]
    hour_utc: Option<u8>,
    #[serde(default)]
    discord_webhook_url: Option<String>,
}

async fn put_digest_prefs(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<DigestPrefsBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let mut prefs = crate::reports::load_prefs(&st.store, &s.account_id);
    if let Some(v) = b.enabled {
        prefs.enabled = v;
    }
    if let Some(v) = b.weekday_utc {
        prefs.weekday_utc = v;
    }
    if let Some(v) = b.hour_utc {
        prefs.hour_utc = v;
    }
    if let Some(v) = b.discord_webhook_url {
        prefs.discord_webhook_url = v;
    }
    crate::reports::save_prefs(&st.store, &s.account_id, &prefs)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    // Don't echo full webhook secret-ish URL more than needed — still return saved form.
    Ok(Json(json!({
        "ok": true,
        "prefs": {
            "enabled": prefs.enabled,
            "weekday_utc": prefs.weekday_utc,
            "hour_utc": prefs.hour_utc,
            "last_sent_unix": prefs.last_sent_unix,
            "discord_webhook_url": prefs.discord_webhook_url,
        }
    })))
}

async fn preview_digest(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    let payload = crate::reports::build_digest(&st.store, &s.account_id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "account not found"))?;
    let text = crate::reports::format_digest_text(&payload, &st.config.dashboard.base_url);
    Ok(Json(json!({
        "payload": payload,
        "text": text,
    })))
}

async fn send_digest_now(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let payload = crate::reports::deliver_now(
        &st.store,
        &s.account_id,
        Some(st.mailer.clone()),
        st.email_enabled,
        &st.config.dashboard.base_url,
        true,
    )
    .await
    .map_err(|e| deny(StatusCode::BAD_REQUEST, &e))?;
    Ok(Json(json!({
        "ok": true,
        "payload": payload,
        "emailed": st.email_enabled,
        "alerted": true,
    })))
}

/// Persist UI theme preference (preset or custom colors). Max ~8 KiB JSON.
async fn set_ui_theme(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    // Basic shape check: object with mode string.
    let obj = body
        .as_object()
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "theme must be a JSON object"))?;
    if !obj.contains_key("mode") {
        return Err(deny(StatusCode::BAD_REQUEST, "theme.mode required"));
    }
    let raw = serde_json::to_string(&body)
        .map_err(|e| deny(StatusCode::BAD_REQUEST, &format!("invalid theme: {e}")))?;
    if raw.len() > 8 * 1024 {
        return Err(deny(StatusCode::BAD_REQUEST, "theme payload too large"));
    }
    let mut acct = st
        .store
        .get_account(&s.account_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "account not found"))?;
    acct.ui_theme = Some(body);
    st.store
        .save_account(&acct)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct SetPasswordBody {
    #[serde(default)]
    current_password: Option<String>,
    new_password: String,
}

/// Set or change this account's password. An account that already HAS one must
/// prove it (`current_password`); an identity-only account (logged in via a
/// provider) may set its first password straight from its authenticated session.
async fn set_password(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<SetPasswordBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    if b.new_password.len() < 8 {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "password must be at least 8 characters",
        ));
    }
    let mut acct = st
        .store
        .get_account(&s.account_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "account not found"))?;
    if let Some(existing) = acct.password_hash.as_deref() {
        let current = b.current_password.as_deref().unwrap_or("");
        if !verify_password(current, existing) {
            return Err(deny(
                StatusCode::FORBIDDEN,
                "your current password is wrong",
            ));
        }
    }
    let hash = hash_password(&b.new_password)
        .ok_or_else(|| deny(StatusCode::INTERNAL_SERVER_ERROR, "could not hash password"))?;
    acct.password_hash = Some(hash);
    st.store
        .save_account(&acct)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct SetEmailBody {
    email: String,
}

/// Set or change this account's email. Refuses an address another account owns.
/// When email is ON the new address starts unverified and gets a fresh link.
async fn set_email(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<SetEmailBody>,
) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let email = b.email.trim().to_lowercase();
    if !email.contains('@') || email.len() < 3 {
        return Err(deny(StatusCode::BAD_REQUEST, "enter a valid email"));
    }
    // Taken by someone else? (Re-validating lookup, so a stale index can't lie.)
    if let Some(other) = st.store.find_account_by_email(&email) {
        if other.id != s.account_id {
            return Err(deny(
                StatusCode::CONFLICT,
                "an account with that email already exists",
            ));
        }
    }
    let mut acct = st
        .store
        .get_account(&s.account_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "account not found"))?;
    let previous = acct.email.clone();
    if previous
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case(&email))
    {
        return Ok(Json(json!({"ok": true, "unchanged": true})));
    }
    acct.email = Some(email.clone());
    acct.email_verified = !st.email_enabled; // must re-verify when email is on
    st.store
        .save_account(&acct)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    // Free the old address for re-registration (reads re-validate anyway).
    if let Some(old) = previous {
        if !old.eq_ignore_ascii_case(&email) {
            let _ = st.store.clear_email_index(&old);
        }
    }
    if st.email_enabled {
        send_verification_email(&st, &acct.id, &email);
    }
    Ok(Json(
        json!({"ok": true, "verification_sent": st.email_enabled}),
    ))
}

/// Re-send the verification link for the current account's address.
async fn resend_verification(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_session(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let acct = st
        .store
        .get_account(&s.account_id)
        .ok_or_else(|| deny(StatusCode::UNAUTHORIZED, "account not found"))?;
    if !st.email_enabled {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "email is not enabled on this instance",
        ));
    }
    let Some(email) = acct.email.clone() else {
        return Err(deny(StatusCode::BAD_REQUEST, "set an email address first"));
    };
    if acct.email_verified {
        return Ok(Json(json!({"ok": true, "already_verified": true})));
    }
    send_verification_email(&st, &acct.id, &email);
    Ok(Json(json!({"ok": true})))
}

// ── operator panel (bot owner): whole-instance view + abuse controls ─────────
// Gated to `owner_ids` (via a linked identity). Read views + three actions:
// kill an account's sessions, hard-disable/enable an account, force-delete a team.

async fn admin_overview(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    let accounts = st.store.list_accounts();
    let operators = accounts
        .iter()
        .filter(|a| account_is_operator(&st, a))
        .count();
    let disabled = accounts.iter().filter(|a| a.disabled).count();
    let active_sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner()).len();
    let leads = st.store.list_leads(None, None, 5_000);
    Ok(Json(json!({
        "accounts": accounts.len(),
        "operators": operators,
        "disabled_accounts": disabled,
        "teams": st.store.list_teams().len(),
        "servers": st.store.all_claims().len(),
        "active_sessions": active_sessions,
        "leads": leads.len(),
        "email_enabled": st.email_enabled,
    })))
}

/// Operator analytics: daily series + breakdowns for the widget dashboard.
/// `?days=7|14|30|90` (default 30, max 180). Derived from existing rows
/// (account/team/claim/lead timestamps) — no separate metrics store.
async fn admin_metrics(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let days = q
        .get("days")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(30)
        .clamp(7, 180);

    let now = chrono::Utc::now().timestamp();
    let day_secs: i64 = 86_400;
    // Align window to UTC midnight of "today", then go back `days-1` full days.
    let today_start = now - (now.rem_euclid(day_secs));
    let window_start = today_start - (days - 1) * day_secs;

    let day_labels: Vec<String> = (0..days)
        .map(|i| {
            let t = window_start + i * day_secs;
            chrono::DateTime::from_timestamp(t, 0)
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| format!("d{i}"))
        })
        .collect();

    fn day_index(ts: i64, window_start: i64, days: i64) -> Option<usize> {
        if ts <= 0 {
            return None;
        }
        let i = (ts - window_start) / 86_400;
        if i < 0 || i >= days {
            return None;
        }
        Some(i as usize)
    }

    fn cumulative_from_daily(daily: &[u64], prior: u64) -> Vec<u64> {
        let mut out = Vec::with_capacity(daily.len());
        let mut run = prior;
        for &n in daily {
            run += n;
            out.push(run);
        }
        out
    }

    let accounts = st.store.list_accounts();
    let teams = st.store.list_teams();
    let claims = st.store.all_claims();
    let leads = st.store.list_leads(None, None, 10_000);

    let mut acc_daily = vec![0u64; days as usize];
    let mut team_daily = vec![0u64; days as usize];
    let mut server_daily = vec![0u64; days as usize];
    let mut lead_daily = vec![0u64; days as usize];

    let mut acc_prior = 0u64;
    let mut team_prior = 0u64;
    let mut server_prior = 0u64;
    let mut lead_prior = 0u64;

    let mut by_provider: HashMap<String, u64> = HashMap::new();
    let mut by_platform: HashMap<String, u64> = HashMap::new();
    let mut by_lead_status: HashMap<String, u64> = HashMap::new();

    for a in &accounts {
        if a.created_unix > 0 && a.created_unix < window_start {
            acc_prior += 1;
        } else if let Some(i) = day_index(a.created_unix, window_start, days) {
            acc_daily[i] += 1;
        } else if a.created_unix <= 0 {
            // Legacy rows without timestamp: count as prior baseline.
            acc_prior += 1;
        }
        if a.identities.is_empty() {
            *by_provider.entry("email_or_none".into()).or_default() += 1;
        } else {
            for id in &a.identities {
                *by_provider.entry(id.provider.clone()).or_default() += 1;
            }
        }
    }
    for t in &teams {
        if t.created_unix > 0 && t.created_unix < window_start {
            team_prior += 1;
        } else if let Some(i) = day_index(t.created_unix, window_start, days) {
            team_daily[i] += 1;
        } else if t.created_unix <= 0 {
            team_prior += 1;
        }
    }
    for c in &claims {
        if c.claimed_unix > 0 && c.claimed_unix < window_start {
            server_prior += 1;
        } else if let Some(i) = day_index(c.claimed_unix, window_start, days) {
            server_daily[i] += 1;
        } else if c.claimed_unix <= 0 {
            server_prior += 1;
        }
        let plat = if c.platform.is_empty() {
            "unknown"
        } else {
            c.platform.as_str()
        };
        *by_platform.entry(plat.to_string()).or_default() += 1;
    }
    for l in &leads {
        if l.created_unix > 0 && l.created_unix < window_start {
            lead_prior += 1;
        } else if let Some(i) = day_index(l.created_unix, window_start, days) {
            lead_daily[i] += 1;
        } else if l.created_unix <= 0 {
            lead_prior += 1;
        }
        *by_lead_status
            .entry(l.status.as_str().to_string())
            .or_default() += 1;
    }

    let acc_cum = cumulative_from_daily(&acc_daily, acc_prior);
    let team_cum = cumulative_from_daily(&team_daily, team_prior);
    let server_cum = cumulative_from_daily(&server_daily, server_prior);
    let lead_cum = cumulative_from_daily(&lead_daily, lead_prior);

    let last7 = days.min(7) as usize;
    let last30 = days.min(30) as usize;
    let sum_tail = |v: &[u64], n: usize| -> u64 { v.iter().rev().take(n).sum() };

    let operators = accounts
        .iter()
        .filter(|a| account_is_operator(&st, a))
        .count();
    let disabled = accounts.iter().filter(|a| a.disabled).count();
    let active_sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner()).len();

    let mut recent_accounts: Vec<Value> = accounts
        .iter()
        .take(12)
        .map(|a| {
            json!({
                "id": a.id,
                "display_name": a.display_name,
                "email": a.email,
                "created_unix": a.created_unix,
                "disabled": a.disabled,
                "providers": a.identities.iter().map(|i| &i.provider).collect::<Vec<_>>(),
            })
        })
        .collect();
    // already newest-first from list_accounts
    let _ = &mut recent_accounts;

    let mut recent_leads: Vec<Value> = leads
        .iter()
        .take(10)
        .map(|l| {
            json!({
                "id": l.id,
                "company": l.company,
                "contact_name": l.contact_name,
                "status": l.status.as_str(),
                "created_unix": l.created_unix,
            })
        })
        .collect();
    recent_leads.sort_by(|a, b| {
        let ba = a.get("created_unix").and_then(|v| v.as_i64()).unwrap_or(0);
        let bb = b.get("created_unix").and_then(|v| v.as_i64()).unwrap_or(0);
        bb.cmp(&ba)
    });
    recent_leads.truncate(8);

    // ── community activity (messages / joins) across all claimed guilds ─────
    let label_idx: HashMap<&str, usize> = day_labels
        .iter()
        .enumerate()
        .map(|(i, l)| (l.as_str(), i))
        .collect();
    let mut msg_daily = vec![0u64; days as usize];
    let mut join_daily = vec![0u64; days as usize];
    let mut leave_daily = vec![0u64; days as usize];
    let mut voice_secs_total = 0u64;
    let mut messages_total = 0u64;
    let mut joins_total = 0u64;
    let mut leaves_total = 0u64;
    let mut top_servers: Vec<Value> = Vec::new();

    // Cap guild scan so huge instances stay responsive.
    const MAX_ACTIVITY_GUILDS: usize = 40;
    for claim in claims.iter().take(MAX_ACTIVITY_GUILDS) {
        let summary = st
            .store
            .summarize_community_activity(&claim.guild, now, days as u32, 3);
        messages_total = messages_total.saturating_add(summary.messages_total);
        joins_total = joins_total.saturating_add(summary.joins);
        leaves_total = leaves_total.saturating_add(summary.leaves);
        voice_secs_total = voice_secs_total.saturating_add(summary.voice_seconds_total);
        for d in &summary.messages_by_day {
            if let Some(&i) = label_idx.get(d.day.as_str()) {
                msg_daily[i] = msg_daily[i].saturating_add(d.count);
            }
        }
        for d in &summary.joins_by_day {
            if let Some(&i) = label_idx.get(d.day.as_str()) {
                join_daily[i] = join_daily[i].saturating_add(d.joins);
                leave_daily[i] = leave_daily[i].saturating_add(d.leaves);
            }
        }
        top_servers.push(json!({
            "guild": claim.guild,
            "name": if claim.name.is_empty() { claim.guild.clone() } else { claim.name.clone() },
            "platform": claim.platform,
            "messages": summary.messages_total,
            "joins": summary.joins,
            "leaves": summary.leaves,
        }));
    }
    top_servers.sort_by(|a, b| {
        let ba = a.get("messages").and_then(|v| v.as_u64()).unwrap_or(0);
        let bb = b.get("messages").and_then(|v| v.as_u64()).unwrap_or(0);
        bb.cmp(&ba)
    });
    top_servers.truncate(8);

    // Net member change series (joins − leaves).
    let net_daily: Vec<i64> = join_daily
        .iter()
        .zip(leave_daily.iter())
        .map(|(j, l)| *j as i64 - *l as i64)
        .collect();

    // Growth rates: last 7d vs previous 7d (when window allows).
    fn growth_rate(daily: &[u64], window: usize) -> Option<f64> {
        if daily.len() < window * 2 {
            return None;
        }
        let recent: u64 = daily.iter().rev().take(window).sum();
        let prev: u64 = daily.iter().rev().skip(window).take(window).sum();
        if prev == 0 {
            return if recent == 0 { Some(0.0) } else { Some(100.0) };
        }
        Some(((recent as f64 - prev as f64) / prev as f64) * 100.0)
    }
    let acc_growth_7d = growth_rate(&acc_daily, 7);
    let lead_growth_7d = growth_rate(&lead_daily, 7);
    let server_growth_7d = growth_rate(&server_daily, 7);

    // Premium / billing snapshot (list_billing_account_ids walks stored subs).
    let price_m = std::env::var("PREMIUM_MONTHLY_CENTS")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(999);
    let price_y = std::env::var("PREMIUM_YEARLY_CENTS")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(9990);
    let mut premium_active = 0u64;
    let mut premium_canceled = 0u64;
    let mut premium_past_due = 0u64;
    let mut mrr_cents = 0i64;
    for aid in st.store.list_billing_account_ids() {
        let sub = st.store.get_subscription(&aid);
        match sub.status {
            crate::billing::SubStatus::Canceled => premium_canceled += 1,
            crate::billing::SubStatus::PastDue => premium_past_due += 1,
            _ => {}
        }
        if crate::billing::is_premium(&sub, now) {
            premium_active += 1;
            mrr_cents += match sub.plan {
                crate::billing::BillingPlan::PremiumMonthly => price_m,
                crate::billing::BillingPlan::PremiumYearly => price_y / 12,
                crate::billing::BillingPlan::Free => 0,
            };
        }
    }
    let billing_enabled = st.delopay.enabled();

    let open_leads = leads
        .iter()
        .filter(|l| {
            matches!(
                l.status,
                crate::leads::LeadStatus::New
                    | crate::leads::LeadStatus::Contacted
                    | crate::leads::LeadStatus::Qualified
            )
        })
        .count();

    Ok(Json(json!({
        "days": days,
        "labels": day_labels,
        "accounts": {
            "total": accounts.len(),
            "daily_new": acc_daily,
            "cumulative": acc_cum,
            "new_7d": sum_tail(&acc_daily, last7),
            "new_30d": sum_tail(&acc_daily, last30),
            "growth_7d_pct": acc_growth_7d,
        },
        "teams": {
            "total": teams.len(),
            "daily_new": team_daily,
            "cumulative": team_cum,
            "new_7d": sum_tail(&team_daily, last7),
            "new_30d": sum_tail(&team_daily, last30),
        },
        "servers": {
            "total": claims.len(),
            "daily_new": server_daily,
            "cumulative": server_cum,
            "new_7d": sum_tail(&server_daily, last7),
            "new_30d": sum_tail(&server_daily, last30),
            "growth_7d_pct": server_growth_7d,
        },
        "leads": {
            "total": leads.len(),
            "daily_new": lead_daily,
            "cumulative": lead_cum,
            "new_7d": sum_tail(&lead_daily, last7),
            "new_30d": sum_tail(&lead_daily, last30),
            "growth_7d_pct": lead_growth_7d,
            "open": open_leads,
        },
        "activity": {
            "messages_total": messages_total,
            "joins_total": joins_total,
            "leaves_total": leaves_total,
            "net_total": joins_total as i64 - leaves_total as i64,
            "voice_seconds_total": voice_secs_total,
            "messages_daily": msg_daily,
            "joins_daily": join_daily,
            "leaves_daily": leave_daily,
            "net_daily": net_daily,
            "guilds_scanned": claims.len().min(MAX_ACTIVITY_GUILDS),
            "guilds_total": claims.len(),
        },
        "premium": {
            "active": premium_active,
            "canceled": premium_canceled,
            "past_due": premium_past_due,
            "mrr_cents": mrr_cents,
            "billing_enabled": billing_enabled,
        },
        "top_servers": top_servers,
        "kpis": {
            "accounts": accounts.len(),
            "operators": operators,
            "disabled_accounts": disabled,
            "teams": teams.len(),
            "servers": claims.len(),
            "active_sessions": active_sessions,
            "leads": leads.len(),
            "premium_active": premium_active,
            "open_leads": open_leads,
            "messages_total": messages_total,
        },
        "by_provider": by_provider,
        "by_platform": by_platform,
        "by_lead_status": by_lead_status,
        "recent_accounts": recent_accounts,
        "recent_leads": recent_leads,
        "email_enabled": st.email_enabled,
        "health": {
            "email_enabled": st.email_enabled,
            "billing_enabled": billing_enabled,
            "active_sessions": active_sessions,
            "disabled_accounts": disabled,
            "open_leads": open_leads,
            "operators": operators,
        },
    })))
}

/// Config-blob key for per-operator dashboard widget layout.
fn operator_layout_key(account_id: &str) -> String {
    format!("op_dash_layout:{account_id}")
}

/// Load the signed-in operator's saved widget board (or empty → client defaults).
async fn admin_get_dashboard_layout(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    let s = require_operator(&st, &headers)?;
    let raw = st
        .store
        .get_config_blob(&operator_layout_key(&s.account_id));
    let from_server = raw.is_some();
    let layout = raw
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({ "widgets": [], "days": 30 }));
    Ok(Json(json!({
        "layout": layout,
        "source": if from_server { "server" } else { "default" },
    })))
}

/// Persist widget layout for this operator account (max 32 KiB JSON).
async fn admin_put_dashboard_layout(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let s = require_operator(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let obj = body
        .as_object()
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "layout must be a JSON object"))?;
    let widgets = obj
        .get("widgets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "layout.widgets array required"))?;
    if widgets.len() > 40 {
        return Err(deny(StatusCode::BAD_REQUEST, "too many widgets (max 40)"));
    }
    // Sanitize: only allow known fields on each widget entry.
    let mut clean_widgets = Vec::with_capacity(widgets.len());
    for w in widgets {
        let id = w
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(64)
            .collect::<String>();
        let wtype = w
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(48)
            .collect::<String>();
        let size = w
            .get("size")
            .and_then(|v| v.as_str())
            .unwrap_or("md")
            .chars()
            .take(8)
            .collect::<String>();
        if id.is_empty() || wtype.is_empty() {
            continue;
        }
        let size = match size.as_str() {
            "sm" | "md" | "lg" | "full" => size,
            _ => "md".into(),
        };
        clean_widgets.push(json!({ "id": id, "type": wtype, "size": size }));
    }
    let days = obj
        .get("days")
        .and_then(|v| v.as_i64())
        .unwrap_or(30)
        .clamp(7, 180);
    let layout = json!({ "widgets": clean_widgets, "days": days });
    let raw = serde_json::to_string(&layout)
        .map_err(|e| deny(StatusCode::BAD_REQUEST, &format!("invalid layout: {e}")))?;
    if raw.len() > 32 * 1024 {
        return Err(deny(StatusCode::BAD_REQUEST, "layout payload too large"));
    }
    st.store
        .set_config_blob(&operator_layout_key(&s.account_id), &raw)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({ "ok": true, "layout": layout })))
}

// ── Enterprise leads (Plan 22) ───────────────────────────────────────────────

fn leads_cors_headers() -> HeaderMap {
    let mut h = HeaderMap::new();
    let origins = std::env::var("LEADS_PUBLIC_CORS")
        .unwrap_or_else(|_| {
            "https://modshield.xyz,https://www.modshield.xyz,http://127.0.0.1:4321,http://localhost:4321"
                .into()
        });
    // Reflect first origin for simple multi-allow (browsers send one Origin).
    // Handlers that need request-specific Origin overwrite this.
    let first = origins.split(',').next().unwrap_or("*").trim();
    if let Ok(v) = first.parse() {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        "GET, POST, OPTIONS".parse().unwrap(),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        "content-type".parse().unwrap(),
    );
    h.insert(header::ACCESS_CONTROL_MAX_AGE, "86400".parse().unwrap());
    h
}

fn cors_for_request(headers: &HeaderMap) -> HeaderMap {
    let mut h = leads_cors_headers();
    let allowed = std::env::var("LEADS_PUBLIC_CORS").unwrap_or_else(|_| {
        "https://modshield.xyz,https://www.modshield.xyz,http://127.0.0.1:4321,http://localhost:4321"
            .into()
    });
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if allowed.split(',').any(|o| o.trim() == origin) {
            if let Ok(v) = origin.parse() {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
            }
        }
    }
    h
}

fn lead_rate_ok(ip_hash: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static BUCKET: OnceLock<Mutex<HashMap<String, Vec<i64>>>> = OnceLock::new();
    let now = billing::now_unix();
    let window = 3600;
    let max = 5;
    let mut map = BUCKET
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let entry = map.entry(ip_hash.to_string()).or_default();
    entry.retain(|t| now - *t < window);
    if entry.len() >= max {
        return false;
    }
    entry.push(now);
    if map.len() > 50_000 {
        map.retain(|_, v| v.iter().any(|t| now - *t < window));
    }
    true
}

fn hash_ip(ip: &str) -> String {
    use sha2::{Digest, Sha256};
    let salt = std::env::var("LEADS_IP_SALT").unwrap_or_else(|_| "modshield-leads".into());
    let dig = Sha256::digest(format!("{salt}:{ip}").as_bytes());
    dig.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
        })
        .unwrap_or("0.0.0.0")
        .to_string()
}

async fn public_leads_options(headers: HeaderMap) -> Response {
    let mut h = cors_for_request(&headers);
    h.insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
    (StatusCode::NO_CONTENT, h).into_response()
}

async fn public_leads_meta(headers: HeaderMap) -> Response {
    let body = json!({
        "use_cases": crate::leads::USE_CASES,
        "sla": "We typically respond within 2 business days.",
    });
    let mut h = cors_for_request(&headers);
    h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    (StatusCode::OK, h, body.to_string()).into_response()
}

async fn public_create_lead(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<crate::leads::LeadSubmit>,
) -> Response {
    let cors = cors_for_request(&headers);
    let ip = client_ip(&headers);
    let ip_hash = hash_ip(&ip);
    if !lead_rate_ok(&ip_hash) {
        let mut h = cors;
        h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        return (
            StatusCode::TOO_MANY_REQUESTS,
            h,
            json!({"error": "rate_limited"}).to_string(),
        )
            .into_response();
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    // Optional session → attach account
    let mut body = body;
    if let Some(s) = session_of(&st, &headers) {
        if body.account_id.trim().is_empty() {
            body.account_id = s.account_id;
        }
    }
    match st
        .store
        .create_lead(&body, billing::now_unix(), &ip_hash, &ua)
    {
        Ok(lead) => {
            println!("📩 lead {} from {} ({})", lead.id, lead.email, lead.company);
            // Operator inbox alert
            {
                let now = billing::now_unix();
                let alert = Alert {
                    id: RedbStore::new_alert_id(),
                    created_unix: now,
                    scope: "operator".into(),
                    severity: "info".into(),
                    kind: "lead_new".into(),
                    title: format!("New lead: {}", lead.company),
                    body: format!("{} <{}> · {}", lead.contact_name, lead.email, lead.use_case),
                    href: "/admin".into(),
                    read: false,
                    meta: json!({ "lead_id": lead.id }),
                };
                let _ = st.store.push_alert(&alert);
            }
            // Notify operators if SMTP on
            if st.email_enabled {
                let notify = std::env::var("LEADS_NOTIFY_TO")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| std::env::var("SMTP_FROM").ok());
                if let Some(to) = notify {
                    let subject = format!("[ModShield Lead] {} — {}", lead.company, lead.use_case);
                    let body = format!(
                        "New business inquiry\n\nCompany: {}\nContact: {} <{}>\nUse case: {}\nVolume: {}\nWebsite: {}\n\n{}\n\nOpen: operator dashboard → Leads → {}",
                        lead.company,
                        lead.contact_name,
                        lead.email,
                        lead.use_case,
                        lead.expected_volume,
                        lead.website,
                        lead.message,
                        lead.id
                    );
                    send_mail_bg(&st, to, subject, body);
                }
            }
            let mut h = cors;
            h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
            (
                StatusCode::OK,
                h,
                json!({"ok": true, "id": lead.id}).to_string(),
            )
                .into_response()
        }
        Err(e) => {
            let mut h = cors;
            h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
            let code = if e == "rejected" {
                StatusCode::OK // honeypot: fake success
            } else {
                StatusCode::BAD_REQUEST
            };
            let payload = if e == "rejected" {
                json!({"ok": true, "id": "ok"})
            } else {
                json!({"error": e})
            };
            (code, h, payload.to_string()).into_response()
        }
    }
}

#[derive(Deserialize)]
struct LeadListQuery {
    status: Option<String>,
    q: Option<String>,
    limit: Option<u32>,
}

async fn admin_list_leads(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LeadListQuery>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let limit = q.limit.unwrap_or(100).min(500);
    let leads = st
        .store
        .list_leads(q.status.as_deref(), q.q.as_deref(), limit);
    let counts = st.store.lead_status_counts();
    Ok(Json(json!({
        "leads": leads,
        "counts": counts,
        "email_enabled": st.email_enabled,
        "sms_enabled": st.sms.enabled(),
        "sms_provider": st.sms.provider_id(),
    })))
}

async fn admin_get_lead(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let mut lead = st
        .store
        .get_lead(&id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "lead not found"))?;
    // Match dashboard account by email when not already linked.
    if lead.account_id.trim().is_empty() {
        if let Some(acc) = st.store.find_account_by_email(&lead.email) {
            lead.account_id = acc.id.clone();
            let _ = st.store.save_lead(&lead);
        }
    }
    let matched_account = if lead.account_id.trim().is_empty() {
        None
    } else {
        st.store.get_account(&lead.account_id).map(|a| {
            json!({
                "id": a.id,
                "display_name": a.display_name,
                "email": a.email,
                "disabled": a.disabled,
            })
        })
    };
    let messages = st.store.list_lead_messages(&id);
    let templates = st.store.get_lead_templates();
    Ok(Json(json!({
        "lead": lead,
        "messages": messages,
        "matched_account": matched_account,
        "templates": templates,
        "email_enabled": st.email_enabled,
        "sms_enabled": st.sms.enabled(),
        "sms_provider": st.sms.provider_id(),
    })))
}

async fn admin_list_lead_templates(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    Ok(Json(json!({ "templates": st.store.get_lead_templates() })))
}

async fn admin_put_lead_templates(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let templates: Vec<crate::leads::LeadTemplate> = body
        .get("templates")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "body.templates array required"))?;
    // Ensure ids
    let templates: Vec<_> = templates
        .into_iter()
        .map(|mut t| {
            if t.id.trim().is_empty() {
                t.id = crate::store::RedbStore::random_hex16();
            }
            t
        })
        .collect();
    st.store
        .set_lead_templates(&templates)
        .map_err(|e| deny(StatusCode::BAD_REQUEST, &e))?;
    Ok(Json(json!({"ok": true, "templates": templates})))
}

async fn admin_patch_lead(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<crate::leads::LeadPatch>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let mut lead = st
        .store
        .get_lead(&id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "lead not found"))?;
    if let Some(st_s) = body.status {
        let stv = crate::leads::LeadStatus::parse(&st_s)
            .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "invalid status"))?;
        lead.status = stv;
    }
    if let Some(notes) = body.admin_notes {
        if notes.chars().count() > 10_000 {
            return Err(deny(StatusCode::BAD_REQUEST, "admin_notes too long"));
        }
        lead.admin_notes = notes;
    }
    lead.updated_unix = billing::now_unix();
    st.store
        .save_lead(&lead)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true, "lead": lead})))
}

async fn admin_delete_lead(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    st.store
        .delete_lead(&id)
        .map_err(|e| deny(StatusCode::NOT_FOUND, &e))?;
    Ok(Json(json!({"ok": true})))
}

/// Operator shortcut: pin a team invite to the lead's email and (optionally) mail it.
/// Unlike team-owner `POST /api/teams/:tid/invites`, any operator may invite into any team.
#[derive(Deserialize)]
struct LeadInviteBody {
    team_id: String,
    #[serde(default = "default_viewer_role")]
    role: String,
}

fn default_viewer_role() -> String {
    "viewer".into()
}

async fn admin_lead_team_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<LeadInviteBody>,
) -> ApiResult {
    let s = require_operator(&st, &headers)?;
    let lead = st
        .store
        .get_lead(&id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "lead not found"))?;
    let email = lead.email.trim().to_lowercase();
    if email.is_empty() || !email.contains('@') {
        return Err(deny(StatusCode::BAD_REQUEST, "lead has no valid email"));
    }
    let tid = body.team_id.trim();
    if tid.is_empty() {
        return Err(deny(StatusCode::BAD_REQUEST, "team_id required"));
    }
    let team = st
        .store
        .get_team(tid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "team not found"))?;
    let invite_role = assignable_role(&body.role).ok_or_else(|| {
        deny(
            StatusCode::BAD_REQUEST,
            "role must be admin, moderator, or viewer",
        )
    })?;
    let token = random_token();
    let now = chrono::Utc::now().timestamp();
    let inv = TeamInvite {
        token: token.clone(),
        team_id: team.id.clone(),
        role: invite_role,
        email: Some(email.clone()),
        created_by: s.account_id.clone(),
        created_unix: now,
        expires_unix: now + 7 * 24 * 60 * 60,
    };
    st.store
        .save_invite(&inv)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let url = format!(
        "{}/?invite={}",
        st.config.dashboard.base_url.trim_end_matches('/'),
        token
    );
    if st.email_enabled {
        send_mail_bg(
            &st,
            email.clone(),
            format!("You're invited to the “{}” ModShield team", team.name),
            format!(
                "Hi {},\n\nYou've been invited to join “{}” as {} on ModShield.\n\nAccept here:\n\n{}\n\nThis link expires in 7 days.",
                lead.contact_name,
                team.name,
                invite_role.as_str(),
                url
            ),
        );
    }
    // Audit trail on the lead thread
    let note = crate::leads::LeadMessage {
        id: crate::store::RedbStore::random_hex16(),
        lead_id: id.clone(),
        created_unix: now,
        direction: crate::leads::LeadMsgDirection::System,
        channel: crate::leads::LeadMsgChannel::Note,
        from: s.account_id.clone(),
        to: email.clone(),
        subject: String::new(),
        body: format!(
            "Team invite created for {} → team “{}” as {} ({})",
            email,
            team.name,
            invite_role.as_str(),
            if st.email_enabled {
                "email sent"
            } else {
                "link only — SMTP off"
            }
        ),
        provider_id: token.clone(),
        actor_account_id: s.account_id.clone(),
    };
    let _ = st.store.append_lead_message(&note);
    Ok(Json(json!({
        "ok": true,
        "token": token,
        "url": url,
        "email": email,
        "team_id": team.id,
        "team_name": team.name,
        "role": invite_role.as_str(),
        "email_sent": st.email_enabled,
    })))
}

async fn admin_lead_message(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<crate::leads::LeadReplyBody>,
) -> ApiResult {
    let s = require_operator(&st, &headers)?;
    let mut lead = st
        .store
        .get_lead(&id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "lead not found"))?;
    let channel = body.channel.trim().to_ascii_lowercase();
    let text = body.body.trim();
    if text.is_empty() || text.chars().count() > 20_000 {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "body required (max 20000 chars)",
        ));
    }
    let now = billing::now_unix();
    let msg_id = crate::store::RedbStore::random_hex16();
    match channel.as_str() {
        "note" => {
            let msg = crate::leads::LeadMessage {
                id: msg_id,
                lead_id: id.clone(),
                created_unix: now,
                direction: crate::leads::LeadMsgDirection::System,
                channel: crate::leads::LeadMsgChannel::Note,
                from: s.account_id.clone(),
                to: String::new(),
                subject: String::new(),
                body: text.to_string(),
                provider_id: String::new(),
                actor_account_id: s.account_id.clone(),
            };
            st.store
                .append_lead_message(&msg)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
            lead.updated_unix = now;
            let _ = st.store.save_lead(&lead);
            Ok(Json(json!({"ok": true, "message": msg})))
        }
        "email" => {
            if !st.email_enabled {
                return Err(deny(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "email not configured (set DASHBOARD_EMAIL + SMTP_*)",
                ));
            }
            let subject = if body.subject.trim().is_empty() {
                format!(
                    "Re: your ModShield inquiry ({}) [MS-{}]",
                    lead.company, lead.id
                )
            } else if body.subject.contains("[MS-") {
                body.subject.trim().to_string()
            } else {
                format!("{} [MS-{}]", body.subject.trim(), lead.id)
            };
            let from_label = std::env::var("LEADS_FROM")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| "ModShield".into());
            let reply_to = std::env::var("LEADS_REPLY_TO")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .or_else(|| {
                    // Prefer plus-address for inbound routing when configured.
                    std::env::var("LEADS_INBOUND_DOMAIN")
                        .ok()
                        .map(|d| format!("leads+{}@{}", lead.id, d.trim().trim_start_matches('@')))
                });
            let html = text_to_simple_html(text);
            let mailer = st.mailer.clone();
            let to = lead.email.clone();
            let subj = subject.clone();
            let body_owned = text.to_string();
            let rt = reply_to.clone();
            let send_result = tokio::task::spawn_blocking(move || {
                mailer.send_rich(&to, &subj, &body_owned, Some(&html), rt.as_deref())
            })
            .await
            .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
            let receipt =
                send_result.map_err(|e| deny(StatusCode::BAD_GATEWAY, &format!("smtp: {e}")))?;
            let msg = crate::leads::LeadMessage {
                id: msg_id,
                lead_id: id.clone(),
                created_unix: now,
                direction: crate::leads::LeadMsgDirection::Outbound,
                channel: crate::leads::LeadMsgChannel::Email,
                from: from_label,
                to: lead.email.clone(),
                subject: subject.clone(),
                body: text.to_string(),
                provider_id: receipt.message_id,
                actor_account_id: s.account_id.clone(),
            };
            st.store
                .append_lead_message(&msg)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
            if matches!(lead.status, crate::leads::LeadStatus::New) {
                lead.status = crate::leads::LeadStatus::Contacted;
            }
            lead.last_outbound_unix = now;
            lead.updated_unix = now;
            lead.unread_inbound = false;
            st.store
                .save_lead(&lead)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
            Ok(Json(json!({"ok": true, "message": msg, "lead": lead})))
        }
        "sms" => {
            if !st.sms.enabled() {
                return Err(deny(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "SMS not configured (set SMS_PROVIDER=twilio|vonage|http + credentials)",
                ));
            }
            let phone = lead.phone.trim();
            if phone.is_empty() {
                return Err(deny(
                    StatusCode::BAD_REQUEST,
                    "lead has no phone number — add one before SMS",
                ));
            }
            if text.chars().count() > 1600 {
                return Err(deny(
                    StatusCode::BAD_REQUEST,
                    "SMS body max 1600 characters",
                ));
            }
            let receipt = st
                .sms
                .send_sms(&crate::messaging::SmsRequest {
                    to: phone.to_string(),
                    body: text.to_string(),
                    from: None,
                })
                .await
                .map_err(|e| deny(StatusCode::BAD_GATEWAY, &e))?;
            let msg = crate::leads::LeadMessage {
                id: msg_id,
                lead_id: id.clone(),
                created_unix: now,
                direction: crate::leads::LeadMsgDirection::Outbound,
                channel: crate::leads::LeadMsgChannel::Sms,
                from: receipt.provider.clone(),
                to: phone.to_string(),
                subject: String::new(),
                body: text.to_string(),
                provider_id: format!("{}:{}", receipt.provider, receipt.provider_message_id),
                actor_account_id: s.account_id.clone(),
            };
            st.store
                .append_lead_message(&msg)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
            if matches!(lead.status, crate::leads::LeadStatus::New) {
                lead.status = crate::leads::LeadStatus::Contacted;
            }
            lead.last_outbound_unix = now;
            lead.updated_unix = now;
            lead.unread_inbound = false;
            st.store
                .save_lead(&lead)
                .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
            Ok(Json(json!({
                "ok": true,
                "message": msg,
                "lead": lead,
                "sms_provider": receipt.provider,
            })))
        }
        _ => Err(deny(
            StatusCode::BAD_REQUEST,
            "channel must be note, email, or sms",
        )),
    }
}

/// Provider inbound email (Postmark/Mailgun/SendGrid-style JSON).
/// Match lead via subject `[MS-{lead_id}]` or `to` address local-part `leads+{id}`.
/// Auth: header `X-ModShield-Inbound-Secret` == env `INBOUND_EMAIL_WEBHOOK_SECRET`.
async fn inbound_email_webhook(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let secret = std::env::var("INBOUND_EMAIL_WEBHOOK_SECRET")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let Some(want) = secret else {
        return Err(deny(
            StatusCode::SERVICE_UNAVAILABLE,
            "inbound email webhook not configured",
        ));
    };
    let got = headers
        .get("x-modshield-inbound-secret")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if got != want {
        return Err(deny(StatusCode::UNAUTHORIZED, "bad inbound secret"));
    }
    let subject = body
        .get("Subject")
        .or_else(|| body.get("subject"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let to = body
        .get("To")
        .or_else(|| body.get("to"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let from = body
        .get("From")
        .or_else(|| body.get("from"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let text = body
        .get("TextBody")
        .or_else(|| body.get("text"))
        .or_else(|| body.get("stripped-text"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if text.is_empty() {
        return Err(deny(StatusCode::BAD_REQUEST, "empty body"));
    }
    let lead_id = extract_lead_id_from_inbound(subject, to)
        .ok_or_else(|| deny(StatusCode::BAD_REQUEST, "could not match lead id"))?;
    let mut lead = st
        .store
        .get_lead(&lead_id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "lead not found"))?;
    let now = billing::now_unix();
    let msg = crate::leads::LeadMessage {
        id: crate::store::RedbStore::random_hex16(),
        lead_id: lead_id.clone(),
        created_unix: now,
        direction: crate::leads::LeadMsgDirection::Inbound,
        channel: crate::leads::LeadMsgChannel::Email,
        from: from.to_string(),
        to: to.to_string(),
        subject: subject.to_string(),
        body: text.to_string(),
        provider_id: body
            .get("MessageID")
            .or_else(|| body.get("message_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        actor_account_id: String::new(),
    };
    st.store
        .append_lead_message(&msg)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    lead.unread_inbound = true;
    lead.updated_unix = now;
    st.store
        .save_lead(&lead)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    println!("📩 inbound email on lead {lead_id}");
    Ok(Json(
        json!({"ok": true, "lead_id": lead_id, "message_id": msg.id}),
    ))
}

fn extract_lead_id_from_inbound(subject: &str, to: &str) -> Option<String> {
    // [MS-deadbeef…]
    if let Some(i) = subject.find("[MS-") {
        let rest = &subject[i + 4..];
        let id: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if id.len() >= 8 {
            return Some(id);
        }
    }
    // leads+{id}@domain
    if let Some(local) = to.split('@').next() {
        if let Some(id) = local.strip_prefix("leads+") {
            let id = id.split('+').next().unwrap_or(id).trim();
            if id.len() >= 8 {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Normalize inbound SMS from Twilio / Vonage / generic JSON → lead thread.
/// Auth: `X-ModShield-Inbound-Secret` or Twilio-style always allowed when secret matches.
/// Match lead by `lead_id` field, `To`/`from` phone match on lead.phone, or body tag `[MS-id]`.
async fn inbound_sms_webhook(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult {
    let secret = std::env::var("INBOUND_SMS_WEBHOOK_SECRET")
        .or_else(|_| std::env::var("INBOUND_EMAIL_WEBHOOK_SECRET"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    let Some(want) = secret else {
        return Err(deny(
            StatusCode::SERVICE_UNAVAILABLE,
            "inbound SMS webhook not configured (INBOUND_SMS_WEBHOOK_SECRET)",
        ));
    };
    let got = headers
        .get("x-modshield-inbound-secret")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if got != want {
        return Err(deny(StatusCode::UNAUTHORIZED, "bad inbound secret"));
    }

    // Accept JSON or form-urlencoded (Twilio default).
    let (from, to, text, provider_msg_id, lead_hint) = parse_inbound_sms_payload(&headers, &body)?;

    let lead_id = lead_hint
        .or_else(|| extract_lead_id_from_inbound(&text, ""))
        .or_else(|| find_lead_id_by_phone(&st.store, &from))
        .ok_or_else(|| {
            deny(
                StatusCode::BAD_REQUEST,
                "could not match lead (phone or [MS-id])",
            )
        })?;

    let mut lead = st
        .store
        .get_lead(&lead_id)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "lead not found"))?;
    let now = billing::now_unix();
    let msg = crate::leads::LeadMessage {
        id: crate::store::RedbStore::random_hex16(),
        lead_id: lead_id.clone(),
        created_unix: now,
        direction: crate::leads::LeadMsgDirection::Inbound,
        channel: crate::leads::LeadMsgChannel::Sms,
        from: from.clone(),
        to: to.clone(),
        subject: String::new(),
        body: text,
        provider_id: provider_msg_id,
        actor_account_id: String::new(),
    };
    st.store
        .append_lead_message(&msg)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    lead.unread_inbound = true;
    lead.updated_unix = now;
    if lead.phone.trim().is_empty() && !from.is_empty() {
        lead.phone = from;
    }
    st.store
        .save_lead(&lead)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    println!("📩 inbound SMS on lead {lead_id}");
    Ok(Json(
        json!({"ok": true, "lead_id": lead_id, "message_id": msg.id}),
    ))
}

/// Parsed inbound SMS webhook: `(from, to, text, provider message id, lead hint)`.
type InboundSms = (String, String, String, String, Option<String>);

fn parse_inbound_sms_payload(
    headers: &HeaderMap,
    body: &[u8],
) -> Result<InboundSms, (StatusCode, Json<Value>)> {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct.contains("application/json") {
        let v: Value =
            serde_json::from_slice(body).map_err(|_| deny(StatusCode::BAD_REQUEST, "bad json"))?;
        let from = v
            .get("From")
            .or_else(|| v.get("from"))
            .or_else(|| v.get("msisdn"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let to = v
            .get("To")
            .or_else(|| v.get("to"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let text = v
            .get("Body")
            .or_else(|| v.get("body"))
            .or_else(|| v.get("text"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let pid = v
            .get("MessageSid")
            .or_else(|| v.get("messageId"))
            .or_else(|| v.get("message_id"))
            .or_else(|| v.get("id"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let lead_hint = v
            .get("lead_id")
            .and_then(|x| x.as_str())
            .map(str::to_string);
        if text.is_empty() {
            return Err(deny(StatusCode::BAD_REQUEST, "empty SMS body"));
        }
        return Ok((from, to, text, pid, lead_hint));
    }
    // form-urlencoded (Twilio)
    let form: HashMap<String, String> = serde_urlencoded::from_bytes(body).unwrap_or_default();
    let from = form.get("From").cloned().unwrap_or_default();
    let to = form.get("To").cloned().unwrap_or_default();
    let text = form
        .get("Body")
        .cloned()
        .unwrap_or_default()
        .trim()
        .to_string();
    let pid = form.get("MessageSid").cloned().unwrap_or_default();
    if text.is_empty() {
        return Err(deny(StatusCode::BAD_REQUEST, "empty SMS body"));
    }
    Ok((from, to, text, pid, None))
}

fn find_lead_id_by_phone(store: &crate::store::RedbStore, phone: &str) -> Option<String> {
    let want = crate::messaging::normalize_e164(phone).ok()?;
    let want_digits: String = want.chars().filter(|c| c.is_ascii_digit()).collect();
    store.list_leads(None, None, 500).into_iter().find_map(|l| {
        let p = l.phone.trim();
        if p.is_empty() {
            return None;
        }
        let got = crate::messaging::normalize_e164(p).ok()?;
        let got_digits: String = got.chars().filter(|c| c.is_ascii_digit()).collect();
        (got_digits == want_digits).then_some(l.id)
    })
}

async fn admin_accounts(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    let out: Vec<Value> = st
        .store
        .list_accounts()
        .into_iter()
        .map(|a| {
            let teams: Vec<Value> = st
                .store
                .teams_for_account(&a.id)
                .into_iter()
                .map(|(t, r)| json!({"id": t.id, "name": t.name, "role": r.as_str()}))
                .collect();
            let sub = st.store.get_subscription(&a.id);
            let now = billing::now_unix();
            let sessions = list_account_session_tokens(&st, &a.id).len();
            json!({
                "id": a.id,
                "display_name": a.display_name,
                "email": a.email,
                "email_verified": a.email_verified,
                "providers": a.identities.iter().map(|i| i.provider.clone()).collect::<Vec<_>>(),
                "has_password": a.password_hash.is_some(),
                "disabled": a.disabled,
                "is_operator": account_is_operator(&st, &a),
                "created_unix": a.created_unix,
                "premium": st.store.account_is_premium(&a.id, now),
                "plan": format!("{:?}", sub.plan).to_lowercase(),
                "sub_status": format!("{:?}", sub.status).to_lowercase(),
                "teams": teams,
                "active_sessions": sessions,
                "effective_session_ttl_secs": effective_session_ttl(&st, &a.id),
                "operator": {
                    "session_ttl_secs": a.operator.session_ttl_secs,
                    "max_sessions": a.operator.max_sessions,
                    "block_impersonation": a.operator.block_impersonation,
                    "admin_notes": a.operator.admin_notes,
                    "tags": a.operator.tags,
                    "admin_label": a.operator.admin_label,
                    "require_relogin": a.operator.require_relogin,
                },
            })
        })
        .collect();
    Ok(Json(json!(out)))
}

async fn admin_get_settings(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    let s = load_operator_settings(&st);
    Ok(Json(json!({
        "session_ttl_secs": s.session_ttl_secs,
        "session_ttl_days": (s.session_ttl_secs as f64 / 86400.0 * 100.0).round() / 100.0,
        "session_slide_remaining_secs": s.session_slide_remaining_secs,
        "session_guild_refresh_secs": s.session_guild_refresh_secs,
        "max_sessions_per_account": s.max_sessions_per_account,
        "enforce_max_sessions": s.enforce_max_sessions,
        "notes": s.notes,
        "limits": {
            "session_ttl_min_secs": SESSION_TTL_MIN_SECS,
            "session_ttl_max_secs": SESSION_TTL_MAX_SECS,
        },
        "defaults": {
            "session_ttl_secs": DEFAULT_SESSION_TTL_SECS,
            "session_slide_remaining_secs": DEFAULT_SESSION_SLIDE_REMAINING_SECS,
            "session_guild_refresh_secs": DEFAULT_SESSION_GUILD_REFRESH_SECS,
            "max_sessions_per_account": DEFAULT_MAX_SESSIONS_PER_ACCOUNT,
        },
    })))
}

async fn admin_put_settings(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let s = require_operator(&st, &headers)?;
    deny_if_impersonating(&s)?;
    let mut cur = load_operator_settings(&st);
    if let Some(v) = body.get("session_ttl_secs").and_then(|v| v.as_i64()) {
        cur.session_ttl_secs = v;
    } else if let Some(days) = body.get("session_ttl_days").and_then(|v| v.as_f64()) {
        cur.session_ttl_secs = (days * 86400.0).round() as i64;
    }
    if let Some(v) = body
        .get("session_slide_remaining_secs")
        .and_then(|v| v.as_i64())
    {
        cur.session_slide_remaining_secs = v;
    }
    if let Some(v) = body
        .get("session_guild_refresh_secs")
        .and_then(|v| v.as_i64())
    {
        cur.session_guild_refresh_secs = v;
    }
    if let Some(v) = body
        .get("max_sessions_per_account")
        .and_then(|v| v.as_u64())
    {
        cur.max_sessions_per_account = v as u32;
    }
    if let Some(v) = body.get("enforce_max_sessions").and_then(|v| v.as_bool()) {
        cur.enforce_max_sessions = v;
    }
    if let Some(v) = body.get("notes").and_then(|v| v.as_str()) {
        cur.notes = v.chars().take(4000).collect();
    }
    let cur = cur.clamp();
    save_operator_settings(&st, &cur).map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({
        "ok": true,
        "settings": {
            "session_ttl_secs": cur.session_ttl_secs,
            "session_slide_remaining_secs": cur.session_slide_remaining_secs,
            "session_guild_refresh_secs": cur.session_guild_refresh_secs,
            "max_sessions_per_account": cur.max_sessions_per_account,
            "enforce_max_sessions": cur.enforce_max_sessions,
            "notes": cur.notes,
        },
    })))
}

async fn admin_get_account(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(aid): Path<String>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let a = st
        .store
        .get_account(&aid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "account not found"))?;
    let teams: Vec<Value> = st
        .store
        .teams_for_account(&a.id)
        .into_iter()
        .map(|(t, r)| json!({"id": t.id, "name": t.name, "role": r.as_str()}))
        .collect();
    let sessions = list_account_session_tokens(&st, &a.id);
    Ok(Json(json!({
        "id": a.id,
        "display_name": a.display_name,
        "email": a.email,
        "email_verified": a.email_verified,
        "providers": a.identities.iter().map(|i| json!({
            "provider": i.provider,
            "user_id": i.provider_user_id,
            "username": i.username,
        })).collect::<Vec<_>>(),
        "disabled": a.disabled,
        "is_operator": account_is_operator(&st, &a),
        "created_unix": a.created_unix,
        "teams": teams,
        "active_sessions": sessions.len(),
        "session_expires": sessions.iter().map(|(_, e)| e).copied().collect::<Vec<_>>(),
        "effective_session_ttl_secs": effective_session_ttl(&st, &a.id),
        "effective_max_sessions": effective_max_sessions(&st, &a.id),
        "operator": a.operator,
    })))
}

/// PATCH body for per-account operator prefs.
/// Numeric overrides: omit = no change; `0` or negative = clear override (use global).
#[derive(Deserialize, Default)]
struct AccountPatchBody {
    #[serde(default)]
    session_ttl_secs: Option<i64>,
    #[serde(default)]
    max_sessions: Option<i64>,
    #[serde(default)]
    block_impersonation: Option<bool>,
    #[serde(default)]
    admin_notes: Option<String>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    admin_label: Option<String>,
    #[serde(default)]
    require_relogin: Option<bool>,
    #[serde(default)]
    display_name: Option<String>,
    /// When true, kill all sessions after applying prefs.
    #[serde(default)]
    kill_sessions: Option<bool>,
}

async fn admin_patch_account(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(aid): Path<String>,
    Json(b): Json<AccountPatchBody>,
) -> ApiResult {
    let actor = require_operator(&st, &headers)?;
    deny_if_impersonating(&actor)?;
    let mut acct = st
        .store
        .get_account(&aid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "account not found"))?;

    if let Some(ttl) = b.session_ttl_secs {
        acct.operator.session_ttl_secs = if ttl <= 0 {
            None
        } else {
            Some(ttl.clamp(SESSION_TTL_MIN_SECS, SESSION_TTL_MAX_SECS))
        };
    }
    if let Some(max) = b.max_sessions {
        acct.operator.max_sessions = if max < 0 {
            None
        } else {
            Some((max as u32).min(200))
        };
    }
    if let Some(v) = b.block_impersonation {
        acct.operator.block_impersonation = v;
    }
    if let Some(notes) = b.admin_notes {
        acct.operator.admin_notes = notes.chars().take(4000).collect();
    }
    if let Some(tags) = b.tags {
        acct.operator.tags = tags
            .into_iter()
            .map(|t| t.trim().chars().take(32).collect::<String>())
            .filter(|t| !t.is_empty())
            .take(20)
            .collect();
    }
    if let Some(label) = b.admin_label {
        let s = label.trim().chars().take(40).collect::<String>();
        acct.operator.admin_label = if s.is_empty() { None } else { Some(s) };
    }
    if let Some(v) = b.require_relogin {
        acct.operator.require_relogin = v;
    }
    if let Some(name) = b.display_name {
        let name = name.trim().chars().take(64).collect::<String>();
        if !name.is_empty() {
            acct.display_name = name;
        }
    }

    st.store
        .save_account(&acct)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;

    let mut killed = 0usize;
    if b.kill_sessions.unwrap_or(false) || b.require_relogin == Some(true) {
        killed = kill_account_sessions(&st, &aid);
    }

    // Enforce new max_sessions cap immediately.
    let max = effective_max_sessions(&st, &aid);
    if max > 0 {
        enforce_session_cap(&st, &aid, max as usize);
    }

    Ok(Json(json!({
        "ok": true,
        "killed": killed,
        "operator": acct.operator,
        "display_name": acct.display_name,
        "effective_session_ttl_secs": effective_session_ttl(&st, &aid),
        "effective_max_sessions": effective_max_sessions(&st, &aid),
        "active_sessions": list_account_session_tokens(&st, &aid).len(),
    })))
}

async fn admin_teams(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    let out: Vec<Value> = st
        .store
        .list_teams()
        .into_iter()
        .map(|t| {
            let owner_name = st
                .store
                .get_account(&t.owner_account_id)
                .map(|a| a.display_name)
                .unwrap_or_default();
            json!({
                "id": t.id,
                "name": t.name,
                "description": t.description,
                "owner_account_id": t.owner_account_id,
                "owner_name": owner_name,
                "members": st.store.members_of_team(&t.id).len(),
                "servers": st.store.guilds_for_team(&t.id).len(),
                "created_unix": t.created_unix,
            })
        })
        .collect();
    Ok(Json(json!(out)))
}

async fn admin_servers(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    let out: Vec<Value> = st
        .store
        .all_claims()
        .into_iter()
        .map(|c| {
            let team_name = st.store.get_team(&c.team_id).map(|t| t.name).unwrap_or_default();
            json!({"guild": c.guild, "name": c.name, "platform": c.platform, "team_id": c.team_id, "team_name": team_name, "claimed_unix": c.claimed_unix})
        })
        .collect();
    Ok(Json(json!(out)))
}

async fn admin_kill_sessions(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(aid): Path<String>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let killed = kill_account_sessions(&st, &aid);
    Ok(Json(json!({"killed": killed})))
}

#[derive(Deserialize)]
struct DisabledBody {
    disabled: bool,
}

async fn admin_set_disabled(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(aid): Path<String>,
    Json(b): Json<DisabledBody>,
) -> ApiResult {
    let s = require_operator(&st, &headers)?;
    if aid == s.account_id {
        return Err(deny(
            StatusCode::BAD_REQUEST,
            "you can't disable your own operator account",
        ));
    }
    let mut acct = st
        .store
        .get_account(&aid)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "account not found"))?;
    // Never let one operator lock out another through the panel.
    if b.disabled && account_is_operator(&st, &acct) {
        return Err(deny(
            StatusCode::FORBIDDEN,
            "can't disable another operator",
        ));
    }
    acct.disabled = b.disabled;
    st.store
        .save_account(&acct)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let killed = if b.disabled {
        kill_account_sessions(&st, &aid)
    } else {
        0
    };
    Ok(Json(
        json!({"ok": true, "disabled": b.disabled, "sessions_killed": killed}),
    ))
}

async fn admin_delete_team(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(tid): Path<String>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    st.store
        .delete_team(&tid)
        .map_err(|e| deny(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(json!({"ok": true})))
}

/// Metadata driving the extra `#admin` sub-tabs. `url` is included ONLY for
/// iframe panels (the browser loads them); for api panels the url stays
/// server-side and `auth_env` is NEVER exposed.
async fn admin_panels(State(st): State<AppState>, headers: HeaderMap) -> ApiResult {
    require_operator(&st, &headers)?;
    let out: Vec<Value> = st
        .panels
        .iter()
        .map(|p| {
            let mut o = json!({"id": p.id, "title": p.title, "kind": match p.kind { PanelKind::Api => "api", PanelKind::Iframe => "iframe" }});
            match p.kind {
                PanelKind::Iframe => {
                    o["url"] = json!(p.url);
                    o["sandbox"] = json!(p.sandbox.clone().unwrap_or_else(|| "allow-scripts allow-same-origin allow-forms allow-popups".to_string()));
                }
                PanelKind::Api => {
                    if !p.columns.is_empty() {
                        o["columns"] = json!(p.columns);
                    }
                }
            }
            o
        })
        .collect();
    Ok(Json(json!(out)))
}

/// Proxy an api panel server-side (secret injected, SSRF-safe, size/time capped)
/// and return the shaped `{columns,rows}` (or `{raw}`). The url + secret never
/// appear in the response.
async fn admin_panel_data(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    require_operator(&st, &headers)?;
    let panel = st
        .panels
        .iter()
        .find(|p| p.id == id && p.kind == PanelKind::Api)
        .ok_or_else(|| deny(StatusCode::NOT_FOUND, "no such API panel"))?;
    let query: Vec<(String, String)> = q.into_iter().collect();
    match crate::panels::fetch_panel(&st.panel_http, panel, &query).await {
        Ok(val) => Ok(Json(crate::panels::shape_panel(
            val,
            &panel.row_path,
            &panel.columns,
        ))),
        Err(e) => {
            eprintln!("⚠️ dashboard: panel '{}' proxy failed: {e}", panel.id);
            Err(deny(StatusCode::BAD_GATEWAY, &e))
        }
    }
}

// ── account: link / unlink providers to the CURRENT account ──────────────────

/// Bind an in-flight OAuth `state` nonce to the account that started a LINK, so
/// the shared callback attaches the identity instead of logging in. ~10 min TTL.
fn stash_link_state(st: &AppState, state: &str, account_id: &str) {
    let exp = chrono::Utc::now().timestamp() + 600;
    let _ = st
        .store
        .set_config_blob(&format!("link:{state}"), &format!("{account_id}\n{exp}"));
}

/// Consume a LINK binding (single-use): the bound account id if the state maps to
/// a fresh, non-expired link. Deletes the row either way.
fn take_link_state(st: &AppState, state: &str) -> Option<String> {
    let key = format!("link:{state}");
    let raw = st.store.get_config_blob(&key)?;
    let _ = st.store.delete_config_blob(&key);
    let (acct, exp) = raw.split_once('\n')?;
    (exp.parse::<i64>().ok()? >= chrono::Utc::now().timestamp()).then(|| acct.to_string())
}

/// Attach a resolved `(provider, uid)` identity to `account_id`, or refuse if it
/// is already linked to a DIFFERENT account (anti-theft: one platform id → one
/// account). On success re-mints the session so the newly linked provider's
/// servers show immediately. Returns a redirect to the account screen.
async fn link_identity_response(
    st: &AppState,
    account_id: &str,
    provider: &str,
    uid: &str,
    username: Option<&str>,
) -> Response {
    if let Some(existing) = st.store.find_account_by_identity(provider, uid) {
        if existing.id != account_id {
            return Redirect::to("/?link_error=elsewhere#account").into_response();
        }
        return Redirect::to("/?linked=1#account").into_response(); // idempotent
    }
    let Some(mut acct) = st.store.get_account(account_id) else {
        return Redirect::to("/?link_error=session#account").into_response();
    };
    acct.identities.push(LinkedIdentity {
        provider: provider.to_string(),
        provider_user_id: uid.to_string(),
        username: username.map(String::from),
    });
    if st.store.save_account(&acct).is_err() {
        return Redirect::to("/?link_error=save#account").into_response();
    }
    let cookie = mint_account_session(st, &acct).await;
    let clear_state = "oauth_state=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax".to_string();
    (
        AppendHeaders([
            (header::SET_COOKIE, cookie),
            (header::SET_COOKIE, clear_state),
        ]),
        Redirect::to("/?linked=1#account"),
    )
        .into_response()
}

/// Begin a LINK OAuth round-trip for the logged-in account (Discord uses the
/// guilds-scope authorize + `/api/callback`; Google/GitHub the generic path).
async fn link_start(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> Response {
    let Some(s) = session_of(&st, &headers) else {
        return (StatusCode::UNAUTHORIZED, "log in first").into_response();
    };
    let state = random_token();
    stash_link_state(&st, &state, &s.account_id);
    let cookie = format!("oauth_state={state}; Max-Age=600; Path=/; HttpOnly; SameSite=Lax");
    if provider == "discord" {
        let Some((client_id, _)) = provider_creds(&st, "discord") else {
            return (StatusCode::NOT_FOUND, "Discord login is not configured").into_response();
        };
        let redirect = format!(
            "{}/api/callback",
            st.config.dashboard.base_url.trim_end_matches('/')
        );
        let url = format!(
            "{DISCORD_API}/oauth2/authorize?client_id={}&response_type=code&scope=identify%20guilds&redirect_uri={}&state={}&prompt=none",
            urlencode(&client_id),
            urlencode(&redirect),
            state,
        );
        return ([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response();
    }
    let Some(def) = provider_def(&provider) else {
        return (StatusCode::NOT_FOUND, "unknown provider").into_response();
    };
    if !oauth_provider_active(&st, &provider) {
        return (StatusCode::NOT_FOUND, "provider not enabled").into_response();
    }
    let Some((client_id, _)) = provider_creds(&st, &provider) else {
        return (StatusCode::NOT_FOUND, "provider not configured").into_response();
    };
    let url = build_oauth_authorize_url(&st, def, &client_id, &state);
    ([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response()
}

/// Telegram Login-Widget target in LINK mode: verify the HMAC, then attach the
/// Telegram identity to the current account (same anti-steal guard).
async fn tg_link(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(s) = session_of(&st, &headers) else {
        return Redirect::to("/?link_error=session#account").into_response();
    };
    let now = chrono::Utc::now().timestamp();
    let Some(tg_uid) = verify_tg_login(&params, &st.tg_token, now) else {
        return Redirect::to("/?link_error=verify#account").into_response();
    };
    let username = params
        .get("username")
        .or_else(|| params.get("first_name"))
        .map(String::as_str);
    link_identity_response(
        &st,
        &s.account_id,
        "telegram",
        &tg_uid.to_string(),
        username,
    )
    .await
}

/// Unlink a provider identity from the current account. Refuses to remove the
/// last login method (no other identity AND no password), so a user can't lock
/// themselves out.
async fn unlink_identity(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((provider, uid)): Path<(String, String)>,
) -> Response {
    let Some(s) = session_of(&st, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not logged in"})),
        )
            .into_response();
    };
    if let Err((_, Json(err))) = deny_if_impersonating(&s) {
        return (StatusCode::FORBIDDEN, Json(err)).into_response();
    }
    let Some(mut acct) = st.store.get_account(&s.account_id) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "account not found"})),
        )
            .into_response();
    };
    if !acct.has_identity(&provider, &uid) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "that provider isn't linked"})),
        )
            .into_response();
    }
    let others = acct
        .identities
        .iter()
        .filter(|i| !(i.provider == provider && i.provider_user_id == uid))
        .count();
    if others == 0 && acct.password_hash.is_none() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "can't unlink your only login method — set a password or link another provider first"}))).into_response();
    }
    acct.identities
        .retain(|i| !(i.provider == provider && i.provider_user_id == uid));
    if let Err(e) = st.store.save_account(&acct) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response();
    }
    let _ = st.store.clear_identity_index(&provider, &uid);
    let cookie = mint_account_session(&st, &acct).await;
    ([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response()
}

// ── helpers ──────────────────────────────────────────────────────────────────

// ── accounts: passwords, identity resolution, session minting ────────────────

/// argon2id hash of a password (with a random salt). `None` only on a hasher
/// error (never in practice).
fn hash_password(pw: &str) -> Option<String> {
    use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
    use argon2::Argon2;
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .ok()
        .map(|h| h.to_string())
}

/// A fixed, valid argon2id hash used only to spend argon2 time on a login miss,
/// so a "no such email" response costs the same as a "wrong password" one (no
/// timing oracle for which emails exist). Computed once on first use.
fn dummy_password_hash() -> &'static str {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| hash_password("timing-equalizer-not-a-real-password").unwrap_or_default())
}

/// Constant-time-ish verify of a password against a stored argon2 hash.
fn verify_password(pw: &str, hash: &str) -> bool {
    use argon2::password_hash::{PasswordHash, PasswordVerifier};
    use argon2::Argon2;
    PasswordHash::new(hash)
        .map(|p| Argon2::default().verify_password(pw.as_bytes(), &p).is_ok())
        .unwrap_or(false)
}

/// The account owning a provider identity, or a fresh identity-only account
/// created (and persisted) for it. This is how a first-time OAuth/Telegram login
/// becomes an account.
fn account_for_identity(
    st: &AppState,
    provider: &str,
    uid: &str,
    username: Option<&str>,
) -> Account {
    if let Some(a) = st.store.find_account_by_identity(provider, uid) {
        return a;
    }
    let acct = Account {
        id: random_token(),
        email: None,
        email_verified: false,
        password_hash: None,
        display_name: username
            .filter(|u| !u.is_empty())
            .unwrap_or(uid)
            .to_string(),
        identities: vec![LinkedIdentity {
            provider: provider.to_string(),
            provider_user_id: uid.to_string(),
            username: username.map(String::from),
        }],
        created_unix: chrono::Utc::now().timestamp(),
        disabled: false,
        ui_theme: None,
        operator: Default::default(),
    };
    if let Err(e) = st.store.save_account(&acct) {
        eprintln!("⚠️ dashboard: could not persist new account: {e}");
    }
    acct
}

/// Cache the Discord guilds a user manages, so a later session (e.g. an email
/// login) can list them without a fresh Discord token. Refreshed on each Discord
/// login. Telegram groups are always computed live (bot token), so aren't cached.
fn cache_discord_guilds(st: &AppState, discord_uid: &str, guilds: &[GuildInfo]) {
    if let Ok(j) = serde_json::to_string(guilds) {
        let _ = st
            .store
            .set_config_blob(&format!("disc_guilds:{discord_uid}"), &j);
    }
}
fn cached_discord_guilds(st: &AppState, discord_uid: &str) -> Vec<GuildInfo> {
    st.store
        .get_config_blob(&format!("disc_guilds:{discord_uid}"))
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Manageable servers for an account = union over its linked identities.
async fn build_guilds_for_account(st: &AppState, acct: &Account) -> Vec<GuildInfo> {
    let mut out: Vec<GuildInfo> = Vec::new();
    for idty in &acct.identities {
        match idty.provider.as_str() {
            "telegram" => {
                if let Ok(uid) = idty.provider_user_id.parse::<i64>() {
                    out.extend(tg_admin_guilds(st, uid).await);
                }
            }
            "discord" => out.extend(cached_discord_guilds(st, &idty.provider_user_id)),
            _ => {}
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// Mint a session for `acct` and return the `Set-Cookie` value. Computes the
/// server list from the account's identities. Persists to redb so restarts keep
/// the user logged in.
async fn mint_account_session(st: &AppState, acct: &Account) -> String {
    // Clear one-shot force-relogin flag on successful new login.
    if acct.operator.require_relogin {
        let mut a = acct.clone();
        a.operator.require_relogin = false;
        let _ = st.store.save_account(&a);
    }
    let settings = load_operator_settings(st);
    let max = effective_max_sessions(st, &acct.id);
    if settings.enforce_max_sessions && max > 0 {
        enforce_session_cap(st, &acct.id, max.saturating_sub(1) as usize);
    }
    let guilds = build_guilds_for_account(st, acct).await;
    let token = random_token();
    let now = chrono::Utc::now().timestamp();
    let ttl = effective_session_ttl(st, &acct.id);
    let session = Session {
        account_id: acct.id.clone(),
        display_name: acct.display_name.clone(),
        guilds,
        expires_unix: now + ttl,
        impersonator_id: None,
        impersonator_name: None,
        impersonation_via: None,
        guilds_refreshed_unix: now,
    };
    {
        let mut sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner());
        prune_expired(&mut sessions);
    }
    put_session(st, &token, session);
    session_set_cookie(st, &token, ttl)
}

// ── OAuth providers (env-driven, extensible) ─────────────────────────────────
// Toggle any provider with `{PROVIDER}_OAUTH_ENABLED=0|1`.
// Apple defaults OFF when the flag is unset; Google/GitHub/Discord default ON
// when credentials exist.
// Creds: `{PROVIDER}_OAUTH_CLIENT_ID` + `_CLIENT_SECRET` (Discord also uses
// `[dashboard] oauth_client_*`). Apple: CLIENT_ID + TEAM_ID + KEY_ID + PRIVATE_KEY.

/// A code-flow OAuth provider (Discord has its own handler for guilds scope).
struct OAuthProvider {
    name: &'static str,
    authorize_url: &'static str,
    token_url: &'static str,
    /// When set, fetch profile via Bearer access_token. Apple uses id_token instead.
    userinfo_url: Option<&'static str>,
    scope: &'static str,
    id_ptr: &'static str,
    name_ptr: &'static str,
    /// Apple web Sign In requires `response_mode=form_post`.
    response_mode: Option<&'static str>,
    extra_auth_params: &'static str,
}

const PROVIDERS: &[OAuthProvider] = &[
    OAuthProvider {
        name: "google",
        authorize_url: "https://accounts.google.com/o/oauth2/v2/auth",
        token_url: "https://oauth2.googleapis.com/token",
        userinfo_url: Some("https://openidconnect.googleapis.com/v1/userinfo"),
        scope: "openid email profile",
        id_ptr: "/sub",
        name_ptr: "/name",
        response_mode: None,
        extra_auth_params: "&access_type=online&prompt=select_account",
    },
    OAuthProvider {
        name: "github",
        authorize_url: "https://github.com/login/oauth/authorize",
        token_url: "https://github.com/login/oauth/access_token",
        userinfo_url: Some("https://api.github.com/user"),
        scope: "read:user",
        id_ptr: "/id",
        name_ptr: "/login",
        response_mode: None,
        extra_auth_params: "",
    },
    OAuthProvider {
        name: "apple",
        authorize_url: "https://appleid.apple.com/auth/authorize",
        token_url: "https://appleid.apple.com/auth/token",
        userinfo_url: None,
        scope: "name email",
        id_ptr: "/sub",
        name_ptr: "/email",
        response_mode: Some("form_post"),
        extra_auth_params: "",
    },
];

fn provider_def(name: &str) -> Option<&'static OAuthProvider> {
    PROVIDERS.iter().find(|p| p.name == name)
}

fn oauth_enabled_env(provider: &str) -> Option<bool> {
    let key = format!("{}_OAUTH_ENABLED", provider.to_uppercase());
    let Ok(raw) = std::env::var(&key) else {
        return None;
    };
    let v = raw.trim().to_ascii_lowercase();
    if v.is_empty() {
        return None;
    }
    match v.as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Whether this provider appears in pubconfig / accepts logins.
fn oauth_provider_active(st: &AppState, provider: &str) -> bool {
    if !provider_configured(st, provider) {
        return false;
    }
    match oauth_enabled_env(provider) {
        Some(v) => v,
        // Apple stays off until APPLE_OAUTH_ENABLED=1 even if secrets exist.
        None => provider != "apple",
    }
}

fn provider_configured(st: &AppState, provider: &str) -> bool {
    if provider == "apple" {
        return apple_configured();
    }
    provider_creds(st, provider).is_some()
}

fn apple_configured() -> bool {
    let id = std::env::var("APPLE_OAUTH_CLIENT_ID").unwrap_or_default();
    let team = std::env::var("APPLE_OAUTH_TEAM_ID").unwrap_or_default();
    let kid = std::env::var("APPLE_OAUTH_KEY_ID").unwrap_or_default();
    if id.trim().is_empty() || team.trim().is_empty() || kid.trim().is_empty() {
        return false;
    }
    apple_private_key_pem().is_some()
}

fn apple_private_key_pem() -> Option<String> {
    if let Ok(raw) = std::env::var("APPLE_OAUTH_PRIVATE_KEY") {
        let pem = raw.replace("\\n", "\n");
        if pem.contains("BEGIN PRIVATE KEY") {
            return Some(pem);
        }
    }
    if let Ok(path) = std::env::var("APPLE_OAUTH_PRIVATE_KEY_PATH") {
        if let Ok(pem) = std::fs::read_to_string(path.trim()) {
            if pem.contains("BEGIN PRIVATE KEY") {
                return Some(pem);
            }
        }
    }
    None
}

fn apple_client_secret() -> Result<String, String> {
    use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
    use serde::Serialize;

    #[derive(Serialize)]
    struct Claims {
        iss: String,
        iat: i64,
        exp: i64,
        aud: String,
        sub: String,
    }

    let client_id = std::env::var("APPLE_OAUTH_CLIENT_ID")
        .map_err(|_| "APPLE_OAUTH_CLIENT_ID missing".to_string())?;
    let team_id = std::env::var("APPLE_OAUTH_TEAM_ID")
        .map_err(|_| "APPLE_OAUTH_TEAM_ID missing".to_string())?;
    let key_id = std::env::var("APPLE_OAUTH_KEY_ID")
        .map_err(|_| "APPLE_OAUTH_KEY_ID missing".to_string())?;
    let pem =
        apple_private_key_pem().ok_or_else(|| "Apple private key not configured".to_string())?;

    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some(key_id);
    let now = chrono::Utc::now().timestamp();
    let claims = Claims {
        iss: team_id,
        iat: now,
        exp: now + 3600,
        aud: "https://appleid.apple.com".into(),
        sub: client_id,
    };
    let key = EncodingKey::from_ec_pem(pem.as_bytes()).map_err(|e| format!("Apple PEM: {e}"))?;
    encode(&header, &claims, &key).map_err(|e| format!("Apple client_secret JWT: {e}"))
}

fn provider_creds(st: &AppState, provider: &str) -> Option<(String, String)> {
    if provider == "apple" {
        if !apple_configured() {
            return None;
        }
        let id = std::env::var("APPLE_OAUTH_CLIENT_ID").ok()?;
        let secret = apple_client_secret().ok()?;
        return Some((id, secret));
    }
    let up = provider.to_uppercase();
    let id = std::env::var(format!("{up}_OAUTH_CLIENT_ID"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    let secret = std::env::var(format!("{up}_OAUTH_CLIENT_SECRET"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    if let (Some(id), Some(secret)) = (id, secret) {
        return Some((id, secret));
    }
    if provider == "discord" && st.config.dashboard.discord_ready() {
        return Some((
            st.config.dashboard.oauth_client_id.clone(),
            st.config.dashboard.oauth_client_secret.clone(),
        ));
    }
    None
}

fn oauth_redirect_uri(st: &AppState, provider: &str) -> String {
    format!(
        "{}/api/oauth/{provider}/callback",
        st.config.dashboard.base_url.trim_end_matches('/')
    )
}

fn build_oauth_authorize_url(
    st: &AppState,
    def: &OAuthProvider,
    client_id: &str,
    state: &str,
) -> String {
    let mut url = format!(
        "{}?client_id={}&response_type=code&scope={}&redirect_uri={}&state={}",
        def.authorize_url,
        urlencode(client_id),
        urlencode(def.scope),
        urlencode(&oauth_redirect_uri(st, def.name)),
        state,
    );
    if let Some(mode) = def.response_mode {
        url.push_str(&format!("&response_mode={}", urlencode(mode)));
    }
    url.push_str(def.extra_auth_params);
    url
}

async fn oauth_login(State(st): State<AppState>, Path(provider): Path<String>) -> Response {
    let Some(def) = provider_def(&provider) else {
        return (StatusCode::NOT_FOUND, "unknown provider").into_response();
    };
    if !oauth_provider_active(&st, &provider) {
        return (StatusCode::NOT_FOUND, "provider not enabled").into_response();
    }
    let Some((client_id, _)) = provider_creds(&st, &provider) else {
        return (StatusCode::NOT_FOUND, "provider not configured").into_response();
    };
    let state = random_token();
    let url = build_oauth_authorize_url(&st, def, &client_id, &state);
    let cookie = format!("oauth_state={state}; Max-Age=600; Path=/; HttpOnly; SameSite=Lax");
    ([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response()
}

async fn oauth_callback(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Query(q): Query<CallbackQuery>,
) -> Response {
    if provider == "apple" {
        return (
            StatusCode::BAD_REQUEST,
            "Apple Sign In uses form_post — expect POST to this callback",
        )
            .into_response();
    }
    finish_oauth_code_flow(
        &st,
        &headers,
        &provider,
        q.code.as_deref(),
        q.state.as_deref(),
    )
    .await
}

async fn oauth_callback_form(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    if let Some(err) = form.get("error").filter(|e| !e.is_empty()) {
        eprintln!("⚠️ oauth {provider}: provider error {err}");
        return Redirect::to("/?login_error=oauth").into_response();
    }
    let code = form.get("code").map(String::as_str);
    let state = form.get("state").map(String::as_str);
    // Apple also form-posts an `id_token` (and `user`) here. Both are ignored:
    // identity comes from the token endpoint, not from the client.
    finish_oauth_code_flow(&st, &headers, &provider, code, state).await
}

async fn finish_oauth_code_flow(
    st: &AppState,
    headers: &HeaderMap,
    provider: &str,
    code: Option<&str>,
    state: Option<&str>,
) -> Response {
    let Some(def) = provider_def(provider) else {
        return (StatusCode::NOT_FOUND, "unknown provider").into_response();
    };
    if !oauth_provider_active(st, provider) {
        return (StatusCode::NOT_FOUND, "provider not enabled").into_response();
    }
    let (Some(code), Some(state)) = (code, state) else {
        return (StatusCode::BAD_REQUEST, "missing code/state").into_response();
    };
    if cookie_value(headers, "oauth_state").as_deref() != Some(state) {
        return (
            StatusCode::BAD_REQUEST,
            "state mismatch — please retry login",
        )
            .into_response();
    }
    let Some((client_id, client_secret)) = provider_creds(st, provider) else {
        return (StatusCode::NOT_FOUND, "provider not configured").into_response();
    };

    let token_resp = st
        .http
        .post(def.token_url)
        .header(header::ACCEPT, "application/json")
        .header(header::USER_AGENT, "modshield-dashboard")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", oauth_redirect_uri(st, provider).as_str()),
        ])
        .send()
        .await;
    let token_json = match token_resp {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
        Ok(r) => {
            eprintln!("⚠️ oauth {provider}: token exchange status {}", r.status());
            None
        }
        Err(e) => {
            eprintln!("⚠️ oauth {provider}: token exchange failed: {e}");
            None
        }
    };
    let Some(token_json) = token_json else {
        return (
            StatusCode::BAD_GATEWAY,
            "login failed — could not get a token",
        )
            .into_response();
    };

    let (uid, uname) = if def.userinfo_url.is_none() || provider == "apple" {
        // Only ever the id_token the provider handed us over TLS on the token
        // endpoint, in exchange for a code we verified against the oauth_state
        // cookie. The signature is deliberately not re-checked — the transport
        // and the code exchange are what vouch for it. That argument collapses
        // the moment the token comes from anywhere else, so it must not: a
        // client-posted id_token would let the caller pick their own `sub`.
        let Some(id_token) = token_json["id_token"].as_str() else {
            return (
                StatusCode::BAD_GATEWAY,
                "provider returned no id_token — refusing to sign in",
            )
                .into_response();
        };
        let Some(claims) = decode_jwt_payload(id_token) else {
            return (StatusCode::BAD_GATEWAY, "could not read Apple id_token").into_response();
        };
        let Some(uid) = claims.get("sub").and_then(|v| v.as_str()).map(String::from) else {
            return (StatusCode::BAD_GATEWAY, "Apple id_token missing sub").into_response();
        };
        let uname = claims
            .get("email")
            .and_then(|v| v.as_str())
            .map(String::from);
        (uid, uname)
    } else {
        let access_token = token_json["access_token"].as_str().unwrap_or("");
        if access_token.is_empty() {
            return (StatusCode::BAD_GATEWAY, "login failed — no access_token").into_response();
        }
        // Unreachable: this branch runs only when the `is_none()` check above
        // was false. Written as let-else so an impossible state returns instead
        // of panicking, and so the unwrap-after-is_none lint has nothing to flag.
        let Some(ui_url) = def.userinfo_url else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "login failed — no userinfo endpoint",
            )
                .into_response();
        };
        let ui = st
            .http
            .get(ui_url)
            .header(header::AUTHORIZATION, format!("Bearer {access_token}"))
            .header(header::USER_AGENT, "modshield-dashboard")
            .send()
            .await
            .ok()
            .filter(|r| r.status().is_success());
        let Some(ui) = ui else {
            return (StatusCode::BAD_GATEWAY, "could not read your profile").into_response();
        };
        let Ok(profile) = ui.json::<Value>().await else {
            return (StatusCode::BAD_GATEWAY, "bad profile response").into_response();
        };
        let uid = profile.pointer(def.id_ptr).and_then(|v| {
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        });
        let Some(uid) = uid else {
            return (StatusCode::BAD_GATEWAY, "profile had no id").into_response();
        };
        let uname = profile
            .pointer(def.name_ptr)
            .and_then(|v| v.as_str())
            .map(String::from);
        (uid, uname)
    };

    let uname_ref = uname.as_deref();

    if let Some(acct_id) = take_link_state(st, state) {
        return link_identity_response(st, &acct_id, def.name, &uid, uname_ref).await;
    }
    let acct = account_for_identity(st, def.name, &uid, uname_ref);
    if acct.disabled {
        return Redirect::to("/?login_error=disabled").into_response();
    }
    let session_cookie = mint_account_session(st, &acct).await;
    let clear_state = "oauth_state=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax".to_string();
    (
        AppendHeaders([
            (header::SET_COOKIE, session_cookie),
            (header::SET_COOKIE, clear_state),
        ]),
        Redirect::to("/"),
    )
        .into_response()
}

/// Decode JWT payload without verifying signature (token obtained from provider
/// over TLS after a code exchange we initiated).
fn decode_jwt_payload(jwt: &str) -> Option<Value> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let mut parts = jwt.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&bytes).ok()
}

const SESSION_KEY_PREFIX: &str = "dash_session:";

fn session_store_key(token: &str) -> String {
    format!("{SESSION_KEY_PREFIX}{token}")
}

fn session_set_cookie(st: &AppState, token: &str, ttl_secs: i64) -> String {
    let secure = if st.config.dashboard.base_url.starts_with("https") {
        "; Secure"
    } else {
        ""
    };
    let max_age = ttl_secs.clamp(SESSION_TTL_MIN_SECS, SESSION_TTL_MAX_SECS);
    format!("session={token}; Max-Age={max_age}; Path=/; HttpOnly; SameSite=Lax{secure}")
}

/// Count durable sessions for an account (newest-first by expires_unix).
fn list_account_session_tokens(st: &AppState, account_id: &str) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = Vec::new();
    for (key, raw) in st.store.config_pairs_with_prefix(SESSION_KEY_PREFIX) {
        let Ok(s) = serde_json::from_str::<Session>(&raw) else {
            continue;
        };
        if s.account_id != account_id {
            continue;
        }
        let Some(token) = key.strip_prefix(SESSION_KEY_PREFIX) else {
            continue;
        };
        out.push((token.to_string(), s.expires_unix));
    }
    out.sort_by_key(|x| Reverse(x.1));
    out
}

/// Drop oldest sessions until at most `keep` remain for this account.
fn enforce_session_cap(st: &AppState, account_id: &str, keep: usize) {
    let tokens = list_account_session_tokens(st, account_id);
    if tokens.len() <= keep {
        return;
    }
    for (token, _) in tokens.into_iter().skip(keep) {
        drop_session(st, &token);
    }
}

/// Write session to hot cache + durable redb blob.
fn put_session(st: &AppState, token: &str, session: Session) {
    if let Ok(json) = serde_json::to_string(&session) {
        let _ = st.store.set_config_blob(&session_store_key(token), &json);
    }
    let mut sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner());
    sessions.insert(token.to_string(), session);
}

fn drop_session(st: &AppState, token: &str) {
    let _ = st.store.delete_config_blob(&session_store_key(token));
    st.sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(token);
}

fn load_session_durable(st: &AppState, token: &str) -> Option<Session> {
    let raw = st.store.get_config_blob(&session_store_key(token))?;
    serde_json::from_str(&raw).ok()
}

/// Resolve the session from the cookie. Loads from redb when the in-memory
/// cache is empty (after restart). Sliding-extends near expiry so active users
/// stay signed in across many days without a hard re-login.
fn session_of(st: &AppState, headers: &HeaderMap) -> Option<Session> {
    let token = cookie_value(headers, "session")?;
    let now = chrono::Utc::now().timestamp();

    let mut sess = {
        let mut sessions = st.sessions.lock().unwrap_or_else(|e| e.into_inner());
        match sessions.get(&token) {
            Some(s) if s.expires_unix > now => Some(s.clone()),
            Some(_) => {
                sessions.remove(&token);
                None
            }
            None => None,
        }
    };

    if sess.is_none() {
        // Cold cache after process restart — hydrate from durable store.
        if let Some(s) = load_session_durable(st, &token) {
            if s.expires_unix > now {
                // Account hard-disabled → kill the session.
                if st
                    .store
                    .get_account(&s.account_id)
                    .is_some_and(|a| a.disabled)
                {
                    drop_session(st, &token);
                    return None;
                }
                st.sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(token.clone(), s.clone());
                sess = Some(s);
            } else {
                let _ = st.store.delete_config_blob(&session_store_key(&token));
            }
        }
    }

    let mut s = sess?;

    // One-shot force re-login from operator panel.
    if let Some(acct) = st.store.get_account(&s.account_id) {
        if acct.operator.require_relogin && !s.is_impersonating() {
            kill_account_sessions(st, &s.account_id);
            let mut cleared = acct;
            cleared.operator.require_relogin = false;
            let _ = st.store.save_account(&cleared);
            return None;
        }
    }

    // Sliding TTL while the user is active (uses effective per-account TTL).
    let slide = effective_slide_remaining(st, &s.account_id);
    let ttl = effective_session_ttl(st, &s.account_id);
    if s.expires_unix.saturating_sub(now) < slide {
        s.expires_unix = now + ttl;
        put_session(st, &token, s.clone());
    }

    Some(s)
}

fn prune_expired(sessions: &mut HashMap<String, Session>) {
    let now = chrono::Utc::now().timestamp();
    sessions.retain(|_, s| s.expires_unix > now);
}

/// Every guild for `auth` (a `Bearer <user>` or `Bot <token>`), following
/// Discord's `?after=<last_id>` pagination (200/page) so a user or bot in more
/// than one page is not truncated. Hard-capped at 50 pages (10k guilds) so a
/// buggy/hostile response can't loop forever. Returns what it gathered on error.
async fn discord_all_guilds(http: &reqwest::Client, auth: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut after = String::new();
    for _ in 0..50 {
        let path = if after.is_empty() {
            "/users/@me/guilds?limit=200".to_string()
        } else {
            format!("/users/@me/guilds?limit=200&after={after}")
        };
        let page = match discord_get(http, &path, auth)
            .await
            .and_then(|v| v.as_array().cloned())
        {
            Some(p) if !p.is_empty() => p,
            _ => break,
        };
        after = page
            .last()
            .and_then(|g| g["id"].as_str())
            .unwrap_or_default()
            .to_string();
        let full = page.len() >= 200;
        out.extend(page);
        if !full || after.is_empty() {
            break;
        }
    }
    out
}

async fn discord_get(http: &reqwest::Client, path: &str, auth: &str) -> Option<Value> {
    discord_get_url(http, &format!("{DISCORD_API}{path}"), auth)
        .await
        .ok()
}

/// Discord's JSON error code "Missing Access".
const DISCORD_MISSING_ACCESS: u64 = 50001;

enum DiscordReadError {
    Missing,
    /// 403 with [`DISCORD_MISSING_ACCESS`]: the bot has no access to the server.
    BotMissingAccess,
    /// Anything else, including every other 403. Worth a retry.
    Unavailable,
}

async fn discord_get_url(
    http: &reqwest::Client,
    url: &str,
    auth: &str,
) -> Result<Value, DiscordReadError> {
    let res = http
        .get(url)
        .header(header::AUTHORIZATION, auth)
        // Discord (via Cloudflare) rejects empty/missing User-Agent with 403.
        .header(
            header::USER_AGENT,
            "DiscordBot (https://modshield.xyz, 1.0)",
        )
        .send()
        .await
        .map_err(|_| DiscordReadError::Unavailable)?;
    if res.status() == StatusCode::NOT_FOUND {
        return Err(DiscordReadError::Missing);
    }
    if res.status() == StatusCode::FORBIDDEN {
        // Cloudflare and other missing permissions answer 403 as well. Only the
        // code in a complete JSON body says that the bot has no access. Callers
        // without their own deadline must not wait for a body that stalls.
        let limit = std::time::Duration::from_secs(1);
        let body = tokio::time::timeout(limit, res.json::<Value>()).await;
        return Err(match body {
            Ok(Ok(error)) if error["code"] == DISCORD_MISSING_ACCESS => {
                DiscordReadError::BotMissingAccess
            }
            _ => DiscordReadError::Unavailable,
        });
    }
    if !res.status().is_success() {
        return Err(DiscordReadError::Unavailable);
    }
    res.json::<Value>()
        .await
        .map_err(|_| DiscordReadError::Unavailable)
}

/// Read one cookie value out of the `Cookie` request header.
fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k.trim() == name).then(|| v.trim().to_string())
    })
}

/// A 32-hex-char opaque token (sessions + OAuth CSRF state).
fn random_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Minimal percent-encoding for the few values we put in the OAuth URL.
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dashboard_state() -> (AppState, PathBuf) {
        let db_path = std::env::temp_dir().join(format!(
            "modshield-router-{}-{}.redb",
            std::process::id(),
            rand::random::<u64>()
        ));
        let client = reqwest::Client::new();
        let state = AppState {
            #[cfg(test)]
            alert_origin: None,
            alert_budget: Arc::new(AlertBudget::default()),
            scoped_budget: Arc::new(AlertBudget::default()),
            store: Arc::new(RedbStore::open(db_path.to_str().unwrap()).unwrap()),
            config: Arc::new(BotConfig::default()),
            bot_token: String::new(),
            tg_token: String::new(),
            bot_username: String::new(),
            email_enabled: false,
            mailer: Arc::new(NullMailer),
            sms: Arc::new(crate::messaging::NullSms),
            panels: Arc::new(Vec::new()),
            panel_http: client.clone(),
            http: client.clone(),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            delopay: DeloPayClient::new(client, DeloPayConfig::default()),
            slack: None,
        };
        (state, db_path)
    }

    // Run after `npm run build` in dashboard-web. No Discord token or network required.
    #[tokio::test]
    #[ignore = "requires the generated dashboard-web/dist (npm run test:axum)"]
    async fn dashboard_astro_build() {
        use axum::http::{header, Request};
        use tower::ServiceExt;

        let dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dashboard-web/dist");
        let index =
            std::fs::read_to_string(dist.join("index.html")).expect("build dashboard-web first");
        let (state, db_path) = test_dashboard_state();
        let app = dashboard_router(state, Some(dist.clone()));
        let get_file = |path: &str, mime: &'static str| {
            let router = app.clone();
            let req = Request::get(path).body(axum::body::Body::empty()).unwrap();
            async move {
                let res = router.oneshot(req).await.unwrap();
                assert_eq!(res.status(), StatusCode::OK);
                assert!(res.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .contains(mime));
                axum::body::to_bytes(res.into_body(), 8 * 1024 * 1024)
                    .await
                    .unwrap()
            }
        };
        for path in ["/teams/7", "/servers/42/tickets"] {
            assert_eq!(
                &get_file(path, "text/html").await[..],
                index.as_bytes(),
                "{path}"
            );
        }
        // The name carries the hash of public/theme.js: one URL, always the same bytes.
        let theme = std::fs::read(dist.join("../public/theme.js")).unwrap();
        let hash: String = Sha256::digest(&theme)[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let theme_path = format!("/assets/theme-{hash}.js");
        // Without async, defer or type it has run before bootstrap() is called.
        let script = index.find(&format!("<script src=\"{theme_path}\">"));
        let bootstrap = index.find("ModshieldTheme?.bootstrap()");
        assert!(script.is_some() && script < bootstrap, "{theme_path}");
        assert!(!index.contains("\"/theme.js"), "old theme URL");
        assert_eq!(
            &get_file(&theme_path, "javascript").await[..],
            &theme[..],
            "{theme_path}"
        );
        let mut styles = 0;
        let mut modules = 0;
        // Include Astro's component-url and renderer-url as well as href and src.
        for path in index
            .split('"')
            .filter(|v| v.starts_with('/') && !v.starts_with("//"))
        {
            let mime = if path.ends_with(".js") {
                if path.starts_with("/assets/") && path != theme_path {
                    modules += 1;
                }
                "javascript"
            } else if path.ends_with(".css") {
                styles += 1;
                "text/css"
            } else if path.ends_with(".svg") {
                "image/svg+xml"
            } else {
                continue;
            };
            let expected = std::fs::read(dist.join(&path[1..])).unwrap();
            assert!(!expected.is_empty(), "{path}");
            assert_eq!(&get_file(path, mime).await[..], &expected[..], "{path}");
        }
        assert!(
            styles > 0 && modules >= 2,
            "missing stylesheet or Astro modules"
        );
        drop(app);
        std::fs::remove_file(db_path).unwrap();
    }

    #[tokio::test]
    async fn dashboard_policy_covers_ui_api_and_missing_routes() {
        use axum::http::{header, Request, StatusCode};
        use tower::ServiceExt;

        let (state, db_path) = test_dashboard_state();
        let token = random_token();
        put_session(
            &state,
            &token,
            Session {
                account_id: "router-test".into(),
                display_name: "Test member".into(),
                guilds: vec![],
                expires_unix: chrono::Utc::now().timestamp() + 3600,
                impersonator_id: None,
                impersonator_name: None,
                impersonation_via: None,
                guilds_refreshed_unix: chrono::Utc::now().timestamp(),
            },
        );
        // Exercise both the classic 404 and the dashboard's SPA fallback.
        let dist = db_path.with_extension("dist");
        std::fs::create_dir(&dist).unwrap();
        std::fs::create_dir(dist.join("assets")).unwrap();
        let html = r#"<script src="/assets/dashboard.js"></script>"#;
        let js = "window.dashboardReady = true;";
        std::fs::write(dist.join("index.html"), html).unwrap();
        std::fs::write(dist.join("assets/dashboard.js"), js).unwrap();
        for ui_dir in [None, Some(dist.clone())] {
            let next = ui_dir.is_some();
            let app = dashboard_router(state.clone(), ui_dir);
            if next {
                for (path, expected, mime) in [
                    ("/teams/7", html, "text/html"),
                    ("/servers/42/tickets", html, "text/html"),
                    ("/assets/dashboard.js", js, "javascript"),
                ] {
                    let req = Request::get(path).body(axum::body::Body::empty()).unwrap();
                    let res = app.clone().oneshot(req).await.unwrap();
                    assert_eq!(res.status(), StatusCode::OK, "{path}");
                    assert!(res.headers()[header::CONTENT_TYPE]
                        .to_str()
                        .unwrap()
                        .contains(mime));
                    let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
                    assert_eq!(&body[..], expected.as_bytes(), "{path}");
                }
            }
            for (path, status) in [
                ("/legacy", StatusCode::OK),
                ("/api/me", StatusCode::UNAUTHORIZED),
                ("/api/missing", StatusCode::NOT_FOUND),
            ] {
                let req = Request::get(path).body(axum::body::Body::empty()).unwrap();
                let res = app.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status(), status);
                let h = res.headers();
                assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
                assert_eq!(
                    h[header::REFERRER_POLICY],
                    crate::security_headers::REFERRER_POLICY
                );
                if path.starts_with("/api/") {
                    assert_eq!(h[header::CACHE_CONTROL], "no-store");
                } else {
                    assert_eq!(h[header::X_FRAME_OPTIONS], "SAMEORIGIN");
                }
            }
            let req = Request::get("/api/me")
                .header(header::COOKIE, format!("session={token}"))
                .body(axum::body::Body::empty())
                .unwrap();
            let res = app.oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
            assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(
                res.headers()[header::REFERRER_POLICY],
                crate::security_headers::REFERRER_POLICY
            );
            let body = axum::body::to_bytes(res.into_body(), 65536).await.unwrap();
            let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(data["user"]["id"], "router-test");
        }
        drop(state);
        std::fs::remove_dir_all(dist).unwrap();
        std::fs::remove_file(db_path).unwrap();
    }

    #[test]
    fn cookie_parsing() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "session=abc123; oauth_state=xy".parse().unwrap(),
        );
        assert_eq!(cookie_value(&h, "session").as_deref(), Some("abc123"));
        assert_eq!(cookie_value(&h, "oauth_state").as_deref(), Some("xy"));
        assert_eq!(cookie_value(&h, "missing"), None);
    }

    #[test]
    fn urlencode_redirect() {
        assert_eq!(
            urlencode("https://x.io/api/callback"),
            "https%3A%2F%2Fx.io%2Fapi%2Fcallback"
        );
    }

    #[test]
    fn random_token_is_32_hex() {
        let t = random_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t, random_token());
    }

    #[test]
    fn ticket_ack_respects_discord_timeouts() {
        let server = json!({"id":"1","owner_id":"42","roles":[
            {"id":"7","permissions":"32"},{"id":"8","permissions":"8"}]});
        for (user, role, time, allowed) in [
            ("73", "7", "2999-01-01T10:00:00Z", false),
            ("73", "7", "2001-01-01T10:00:00Z", true),
            ("73", "7", "malformed", false),
            ("73", "8", "2999-01-01T10:00:00Z", true),
            ("42", "7", "2999-01-01T10:00:00Z", true),
        ] {
            let member =
                json!({"user":{"id":user},"roles":[role],"communication_disabled_until":time});
            assert_eq!(discord_can_manage("1", user, &server, &member), allowed);
        }
    }

    #[test]
    fn ticket_ack_checks_current_discord_identity_and_roles() {
        let server = json!({"id":"1","owner_id":"42","roles":[
            {"id":"1","permissions":"0"}, {"id":"7","permissions":"32"},
            {"id":"8","permissions":"8"}, {"id":"9","permissions":"invalid"}
        ]});
        let member = json!({"user":{"id":"73"},"roles":["7"]});
        assert!(discord_can_manage("1", "73", &server, &member));
        assert!(!discord_can_manage("1", "74", &server, &member));
        assert!(!discord_can_manage("2", "73", &server, &member));
        assert!(!discord_can_manage("1", "73", &server, &Value::Null));
        assert!(discord_can_manage(
            "1",
            "42",
            &server,
            &json!({"user":{"id":"42"},"roles":[]})
        ));
        for (roles, allowed) in [
            (json!([]), false),
            (json!(["8"]), true),
            (json!(["9"]), false),
        ] {
            assert_eq!(
                discord_can_manage(
                    "1",
                    "73",
                    &server,
                    &json!({"user":{"id":"73"},"roles":roles})
                ),
                allowed
            );
        }
    }

    #[tokio::test]
    async fn alert_checks_cover_five_servers_and_isolate_scoped_reads() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let (mut st, path) = test_dashboard_state();
        let guild_hits = Arc::new(AtomicUsize::new(0));
        let member_hits = Arc::new(AtomicUsize::new(0));
        let allowed = Arc::new(AtomicBool::new(true));
        let guilds = guild_hits.clone();
        let members = member_hits.clone();
        let grant = allowed.clone();
        let router = axum::Router::new()
            .route("/guilds/:guild", get(move |Path(guild): Path<String>| {
                guilds.fetch_add(1, Ordering::SeqCst);
                async move { Json(json!({"id":guild,"owner_id":"42","roles":[{"id":"7","permissions":"32"}]})) }
            }))
            .route("/guilds/:guild/members/80", get(|| async { Json(json!({"user":{"id":"80"},"roles":["7"]})) }))
            .route("/guilds/:guild/members/74", get(|| async { Json(json!({"user":{"id":"74"},"roles":["7"]})) }))
            .route("/guilds/:guild/members/73", get(move || {
                members.fetch_add(1, Ordering::SeqCst);
                let roles = if grant.load(Ordering::SeqCst) { vec!["7"] } else { vec![] };
                async move { Json(json!({"user":{"id":"73"}, "roles":roles})) }
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        st.alert_origin = Some(format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        st.bot_token = "test-only".into();
        let account: Account = serde_json::from_value(json!({
            "id":"a","identities":[{"provider":"discord","provider_user_id":"73"}]
        }))
        .unwrap();
        st.store.save_account(&account).unwrap();
        let session = Session {
            account_id: "a".into(),
            display_name: "Test".into(),
            guilds: (100..106)
                .map(|id| GuildInfo {
                    id: id.to_string(),
                    name: "test".into(),
                    icon: None,
                })
                .collect(),
            expires_unix: i64::MAX,
            impersonator_id: None,
            impersonator_name: None,
            impersonation_via: None,
            guilds_refreshed_unix: 0,
        };
        put_session(&st, "alerts-default", session.clone());
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, "session=alerts-default".parse().unwrap());
        let scoped = |id: &str| tickets_query(&[("guild", id)]);
        for id in 100..105 {
            st.store
                .push_alert(&Alert {
                    id: format!("warning-{id}"),
                    created_unix: id,
                    scope: format!("guild:{id}"),
                    severity: "warn".into(),
                    kind: "ticket_category_unconfirmed".into(),
                    title: "Placement".into(),
                    body: String::new(),
                    href: String::new(),
                    read: false,
                    meta: json!({}),
                })
                .unwrap();
        }
        // One slot left for the guild but no member lookup. No partial grant.
        for _ in 0..3 {
            assert!(st.scoped_budget.reserve("a").is_some());
        }
        let retry = list_alerts(State(st.clone()), headers.clone(), scoped("104"));
        tokio::pin!(retry);
        // No member read or grant is possible before the next window.
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(350), &mut retry)
                .await
                .is_err()
        );
        assert_eq!(guild_hits.load(Ordering::SeqCst), 1);
        assert_eq!(member_hits.load(Ordering::SeqCst), 0);
        // A delegated request verifies the effective account's member but is
        // charged only to the actor even while the target's quota is spent.
        let mut delegated = session.clone();
        delegated.impersonator_id = Some("actor".into());
        let verified = verify_alert_servers(
            &st,
            &delegated,
            vec!["guild:104".into()],
            AlertQuery::Scoped,
            None,
        )
        .await;
        assert_eq!(verified.granted.get("104").map(String::as_str), Some("73"));
        assert_eq!(
            st.scoped_budget
                .recent
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, actor)| actor == "actor")
                .count(),
            2
        );

        let retried = retry.await.unwrap().0;
        assert_eq!(retried["verification_pending"], false);
        assert_eq!(retried["alerts"][0]["id"], "warning-104");
        assert_eq!(member_hits.load(Ordering::SeqCst), 2);

        let all = list_alerts(State(st.clone()), headers.clone(), tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(all["verification_pending"], false);
        assert_eq!(all["alerts"].as_array().unwrap().len(), 5);
        assert!(all["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "warning-104"));
        let count = alerts_unread_count(State(st.clone()), headers.clone(), tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(count["unread"], 5);
        assert_eq!(count["verification_pending"], false);

        // Hidden bulk rows cannot consume the scoped quota of the empty server.
        allowed.store(false, Ordering::SeqCst);
        let all = list_alerts(State(st.clone()), headers.clone(), tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(all["alerts"], json!([]));
        for _ in 0..4 {
            drop(st.alert_budget.reserve("a"));
        }
        assert!(st.alert_budget.reserve("a").is_none());
        // Hold every aggregate slot throughout the scoped request. A check
        // using the wrong budget cannot succeed by waiting out its window.
        let exhausted = st.alert_budget.active.try_acquire_many(4).unwrap();
        let before_guild = guild_hits.load(Ordering::SeqCst);
        let before_member = member_hits.load(Ordering::SeqCst);
        let empty = list_alerts(State(st.clone()), headers.clone(), scoped("105"))
            .await
            .unwrap()
            .0;
        drop(exhausted);
        assert_eq!(guild_hits.load(Ordering::SeqCst), before_guild + 1);
        assert_eq!(member_hits.load(Ordering::SeqCst), before_member + 1);
        assert_eq!(empty["verification_pending"], false);
        assert_eq!(empty["alerts"], json!([]));
        allowed.store(true, Ordering::SeqCst);
        let ack = alerts_read_all(State(st.clone()), headers, tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(ack["marked"], 5);
        assert_eq!(ack["incomplete"], false);
        assert_eq!(ack["ok"], true);
        // A fresh two-server inbox consumes the full aggregate actor budget.
        // Marking one row immediately performs a fresh lookup in the scoped one.
        let mut two = session.clone();
        two.guilds.truncate(2);
        put_session(&st, "two-servers", two);
        let mut two_headers = HeaderMap::new();
        two_headers.insert(header::COOKIE, "session=two-servers".parse().unwrap());
        for id in ["warning-100", "warning-101"] {
            st.store.mark_alert_read(id, false).unwrap();
        }
        let mut two_st = st.clone();
        two_st.alert_budget = Arc::new(AlertBudget::default());
        let inbox = list_alerts(
            State(two_st.clone()),
            two_headers.clone(),
            tickets_query(&[]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(inbox["alerts"].as_array().unwrap().len(), 2);
        assert_eq!(inbox["alerts"][0]["can_acknowledge"], true);
        assert!(two_st.alert_budget.reserve("a").is_none());
        assert_eq!(inbox["verification_start"], 0);
        let before_member = member_hits.load(Ordering::SeqCst);
        let ok = alert_mark_read(
            State(two_st.clone()),
            two_headers.clone(),
            Path("warning-101".into()),
            tickets_query(&[("scope", "guild:101")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(ok["ok"], true);
        assert_eq!(member_hits.load(Ordering::SeqCst), before_member + 1);
        // Without the Discord right and without a team role it is invisible.
        allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            alert_mark_read(
                State(two_st.clone()),
                two_headers.clone(),
                Path("warning-100".into()),
                tickets_query(&[("scope", "guild:100")])
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::NOT_FOUND
        );
        assert!(!st.store.get_alert("warning-100").unwrap().read);
        allowed.store(true, Ordering::SeqCst);
        drop(two_st);

        // Only the fourth linked member has permission. Earlier identities
        // get 404s from the mock. The fifth HTTP call needs another window.
        let account: Account = serde_json::from_value(json!({
            "id":"four","identities":[
                {"provider":"discord","provider_user_id":"70"},
                {"provider":"discord","provider_user_id":"71"},
                {"provider":"discord","provider_user_id":"72"},
                {"provider":"discord","provider_user_id":"74"}
            ]
        }))
        .unwrap();
        st.store.save_account(&account).unwrap();
        let mut four = session.clone();
        four.account_id = "four".into();
        put_session(&st, "four-linked", four);
        two_headers.insert(header::COOKIE, "session=four-linked".parse().unwrap());
        st.scoped_budget = Arc::new(AlertBudget::default());
        let selected = list_alerts(State(st.clone()), two_headers, scoped("100"))
            .await
            .unwrap()
            .0;
        assert_eq!(selected["verification_pending"], false);
        assert_eq!(selected["alerts"][0]["id"], "warning-100");
        assert_eq!(selected["alerts"][0]["can_acknowledge"], true);
        // A successful first identity must still be tried first after listing.
        // Rotating it to the end would require 14 calls in three seconds.
        let ids: Vec<_> = (80..93)
            .map(|id| json!({"provider":"discord","provider_user_id":id.to_string()}))
            .collect();
        let account: Account =
            serde_json::from_value(json!({"id":"many","identities":ids})).unwrap();
        st.store.save_account(&account).unwrap();
        let mut many = session.clone();
        many.account_id = "many".into();
        many.guilds.truncate(1);
        put_session(&st, "many-linked", many);
        let mut many_headers = HeaderMap::new();
        many_headers.insert(header::COOKIE, "session=many-linked".parse().unwrap());
        st.alert_budget = Arc::new(AlertBudget::default());
        let inbox = list_alerts(State(st.clone()), many_headers.clone(), tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(inbox["alerts"][0]["id"], "warning-100");
        assert_eq!(inbox["alerts"][0]["can_acknowledge"], true);
        let marked = alert_mark_read(
            State(st.clone()),
            many_headers.clone(),
            Path("warning-100".into()),
            tickets_query(&[("scope", "guild:100")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(marked["ok"], true);
        // One server and one member read each: the inbox from the aggregate
        // budget, the single acknowledgement from the scoped one.
        let used = |budget: &AlertBudget| {
            let recent = budget.recent.lock().unwrap();
            recent.iter().filter(|(_, actor)| actor == "many").count()
        };
        assert_eq!(used(&st.alert_budget), 2);
        assert_eq!(used(&st.scoped_budget), 2);

        // Start a real count at the already-successful index zero. While it
        // is blocked on the aggregate lane, the selected server confirms the
        // same index again. The late timeout must not rotate it to the end.
        st.store.mark_alert_read("warning-100", false).unwrap();
        let held = st.alert_budget.active.try_acquire_many(4).unwrap();
        let stale_count =
            alerts_unread_count(State(st.clone()), many_headers.clone(), tickets_query(&[]));
        tokio::pin!(stale_count);
        assert!(futures_util::FutureExt::now_or_never(stale_count.as_mut()).is_none());
        let selected = list_alerts(State(st.clone()), many_headers.clone(), scoped("100"))
            .await
            .unwrap()
            .0;
        assert_eq!(selected["alerts"][0]["can_acknowledge"], true);
        let timed_out = stale_count.await.unwrap().0;
        assert_eq!(timed_out["unread"], 0);
        assert_eq!(timed_out["verification_pending"], true);
        drop(held);
        let marked = alert_mark_read(
            State(st.clone()),
            many_headers,
            Path("warning-100".into()),
            tickets_query(&[("scope", "guild:100")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(marked["ok"], true);
        // The ordering hint never replaces a fresh server and member check.
        assert_eq!(used(&st.scoped_budget), 2);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// Sent by clients that handle page markers and `page_reset`. Alone it
    /// gives no access to ticket warnings.
    const V2: (&str, &str) = ("cursor_version", "2");

    fn alert_query(pairs: &[(&str, &str)]) -> Query<HashMap<String, String>> {
        let owned = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        Query(owned.collect())
    }

    /// What a client that may get ticket warnings sends, followed by `extra`.
    fn ticket_client<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        [&[V2, ("ticket_alerts", "1")][..], extra].concat()
    }

    /// What the dashboard sends to acknowledge one alert, followed by `extra`.
    /// A tab opened before `ack_scope` existed sends [`ticket_client`] alone.
    fn ack_client<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        ticket_client(&[&[("ack_scope", "1")][..], extra].concat())
    }

    fn tickets_query(extra: &[(&str, &str)]) -> Query<HashMap<String, String>> {
        alert_query(&ticket_client(extra))
    }

    /// Answer `st`'s Discord checks locally and sign account "a" (Discord user
    /// 73) in as session "own" for `guilds`. Every user may manage every server,
    /// except user 73 server 101 while `lost` is set. `on_read` sees each path
    /// before the answer and picks its status.
    async fn start_alert_discord(
        st: &mut AppState,
        guilds: &[&str],
        lost: &Arc<std::sync::atomic::AtomicBool>,
        on_read: impl Fn(&str) -> StatusCode + Clone + Send + Sync + 'static,
    ) -> tokio::task::JoinHandle<()> {
        let lost = lost.clone();
        let router = axum::Router::new().fallback(move |uri: Uri| {
            let path = uri.path();
            let status = on_read(path);
            let guild = path.split('/').nth(2).unwrap_or_default();
            let answer = if let Some(user) = path.split('/').nth(4) {
                let lost = lost.load(std::sync::atomic::Ordering::SeqCst);
                let denied = lost && guild == "101" && user == "73";
                let roles = if denied { vec![] } else { vec!["7"] };
                json!({"user":{"id":user},"roles":roles})
            } else {
                json!({"id":guild,"owner_id":"42","roles":[{"id":"7","permissions":"32"}]})
            };
            async move { (status, Json(answer)) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        st.alert_origin = Some(format!("http://{}", listener.local_addr().unwrap()));
        st.bot_token = "test-only".into();
        // Several requests in a row, without waiting out the per-second limits.
        st.alert_budget = Arc::new(AlertBudget::new(192, 96));
        st.scoped_budget = Arc::new(AlertBudget::new(192, 96));
        let account: Account = serde_json::from_value(json!({
            "id":"a","identities":[{"provider":"discord","provider_user_id":"73"}]
        }))
        .unwrap();
        st.store.save_account(&account).unwrap();
        let session = Session {
            account_id: "a".into(),
            display_name: "Test".into(),
            guilds: guilds
                .iter()
                .map(|id| GuildInfo {
                    id: id.to_string(),
                    name: "test".into(),
                    icon: None,
                })
                .collect(),
            expires_unix: i64::MAX,
            impersonator_id: None,
            impersonator_name: None,
            impersonation_via: None,
            guilds_refreshed_unix: 0,
        };
        put_session(st, "own", session);
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() })
    }

    fn push_unread(st: &AppState, kind: &str, id: &str, guild: &str, created_unix: i64) {
        st.store
            .push_alert(&Alert {
                id: id.into(),
                created_unix,
                scope: format!("guild:{guild}"),
                severity: "warn".into(),
                kind: kind.into(),
                title: "Placement".into(),
                body: String::new(),
                href: String::new(),
                read: false,
                meta: json!({}),
            })
            .unwrap();
    }

    /// Store an unread ticket warning for `guild`.
    fn push_warning(st: &AppState, id: &str, guild: &str, created_unix: i64) {
        push_unread(st, "ticket_category_unconfirmed", id, guild, created_unix);
    }

    /// Store an unread ordinary message for `guild`.
    fn push_notice(st: &AppState, id: &str, guild: &str, created_unix: i64) {
        push_unread(st, "notice", id, guild, created_unix);
    }

    /// Team "ops" with the server `guild`. Account "a" isn't a member yet.
    fn seed_ops_team(st: &AppState, guild: &str) {
        st.store
            .create_team("ops", "Operators", "owner", 1)
            .unwrap();
        st.store
            .claim_guild(&GuildClaim {
                guild: guild.into(),
                team_id: "ops".into(),
                name: "Test".into(),
                icon: None,
                platform: "discord".into(),
                claimed_by: "owner".into(),
                claimed_unix: 1,
            })
            .unwrap();
    }

    /// Give account "a" this role in team "ops".
    fn join_ops(store: &RedbStore, role: TeamRole) {
        store
            .add_member(&crate::store::TeamMember {
                team_id: "ops".into(),
                account_id: "a".into(),
                role,
                added_unix: 2,
                added_by: "owner".into(),
            })
            .unwrap();
    }

    fn own_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, "session=own".parse().unwrap());
        headers
    }

    /// Two rows of the inbox for session "own".
    async fn inbox_page(st: &AppState, query: &[(&str, &str)]) -> Value {
        let mut query = alert_query(query);
        query.0.insert("limit".into(), "2".into());
        let page = list_alerts(State(st.clone()), own_headers(), query).await;
        page.unwrap().0
    }

    async fn unread_count(st: &AppState, query: &[(&str, &str)]) -> Value {
        let query = alert_query(query);
        let count = alerts_unread_count(State(st.clone()), own_headers(), query).await;
        count.unwrap().0
    }

    async fn read_all(st: &AppState, query: &[(&str, &str)]) -> Value {
        let query = alert_query(query);
        let result = alerts_read_all(State(st.clone()), own_headers(), query).await;
        result.unwrap().0
    }

    /// Acknowledge one alert as session "own". Returns the status and the body.
    async fn read_one(st: &AppState, id: &str, query: &[(&str, &str)]) -> (StatusCode, Value) {
        let (id, query) = (Path(id.to_string()), alert_query(query));
        match alert_mark_read(State(st.clone()), own_headers(), id, query).await {
            Ok(Json(body)) => (StatusCode::OK, body),
            Err((status, Json(body))) => (status, body),
        }
    }

    fn is_read(st: &AppState, id: &str) -> bool {
        st.store.get_alert(id).unwrap().read
    }

    fn alert_ids(page: &Value) -> Vec<&str> {
        let rows = page["alerts"].as_array().unwrap();
        rows.iter().map(|a| a["id"].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn inbox_pages_keep_their_check_order_across_a_newer_inbox() {
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = reads.clone();
        let record = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            StatusCode::OK
        };
        let guilds = ["100", "101", "102"];
        let server = start_alert_discord(&mut st, &guilds, &lost, record).await;
        for (id, guild, time) in [("w3", "102", 3), ("w2", "101", 2), ("w1", "100", 1)] {
            push_warning(&st, id, guild, time);
        }
        // With a single free HTTP slot the first server is always asked first.
        // The order is the sorted list rotated to that server.
        let slots = st.alert_budget.active.try_acquire_many(3).unwrap();
        // Every page asks Discord again about each server and the member there.
        let assert_checked_from = |first: &str| {
            let mut paths = std::mem::take(&mut *reads.lock().unwrap());
            assert_eq!(paths[0], format!("/guilds/{first}"));
            paths.sort_unstable();
            let mut expected = Vec::new();
            for id in guilds {
                expected.push(format!("/guilds/{id}"));
                expected.push(format!("/guilds/{id}/members/73"));
            }
            assert_eq!(paths, expected);
        };

        let first = inbox_page(&st, &ticket_client(&[])).await;
        assert_checked_from("100");
        assert_eq!(first["verification_start"], 0);
        assert_eq!(alert_ids(&first), ["w3", "w2"]);
        let after = ("after", first["next_cursor"].as_str().unwrap());

        // Opening the inbox again meanwhile starts with the next server.
        let newer = inbox_page(&st, &ticket_client(&[])).await;
        assert_checked_from("101");
        assert_eq!(newer["verification_start"], 1);

        // Page two keeps the order of page one, not that of the newer inbox.
        let second = inbox_page(&st, &ticket_client(&[after])).await;
        assert_checked_from("100");
        assert_eq!(second["verification_start"], 0);
        assert_eq!(second["page_reset"], false);
        assert_eq!(alert_ids(&second), ["w1"]);
        assert_eq!(second["alerts"][0]["can_acknowledge"], true);
        assert_eq!(second["has_more"], false);

        // The cursor repeats the order only. Access lost since then counts.
        lost.store(true, std::sync::atomic::Ordering::SeqCst);
        let denied = inbox_page(&st, &ticket_client(&[after])).await;
        assert_checked_from("100");
        assert_eq!(denied["verification_start"], 0);
        assert_eq!(denied["page_reset"], true);
        assert_eq!(alert_ids(&denied), ["w3", "w1"]);
        drop(slots);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn old_client_pages_by_timestamp_and_id_without_a_reset() {
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, ok).await;
        for (id, guild, time) in [
            ("n8", "100", 8),
            ("n6", "101", 6),
            ("n5", "100", 5),
            ("n3", "101", 3),
            ("n2", "100", 2),
        ] {
            push_notice(&st, id, guild, time);
        }
        for (id, guild, time) in [("w7", "101", 7), ("w4", "100", 4), ("w1", "100", 1)] {
            push_warning(&st, id, guild, time);
        }

        // Discord access to 101 is lost for page two and back for page three.
        // An old client appends each page, so none may start over from the
        // top. Neither a row nor `has_more` gives a ticket warning away.
        for (after, denied, rows, next) in [
            ("", false, vec!["n8", "n6"], json!("6:n6")),
            ("6:n6", true, vec!["n5", "n3"], json!("3:n3")),
            ("3:n3", false, vec!["n2"], Value::Null),
        ] {
            lost.store(denied, std::sync::atomic::Ordering::SeqCst);
            let page = inbox_page(&st, &[("after", after)]).await;
            assert_eq!(alert_ids(&page), rows, "{after:?}");
            assert_eq!(page["next_cursor"], next, "{after:?}");
            assert_eq!(page["has_more"], !next.is_null(), "{after:?}");
            assert_ne!(page["page_reset"], true, "{after:?}");
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn team_role_added_during_the_discord_check_counts_for_rows_and_marker() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        // The role is stored after the request started, before Discord answers.
        let store = st.store.clone();
        let join = move |_: &str| {
            join_ops(&store, TeamRole::Viewer);
            StatusCode::OK
        };
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100"], &lost, join).await;
        for (id, guild, time) in [("w3", "200", 3), ("w2", "100", 2), ("w1", "200", 1)] {
            push_warning(&st, id, guild, time);
        }

        let first = inbox_page(&st, &ticket_client(&[])).await;
        let scopes = first["scopes"].as_array().unwrap();
        assert!(scopes.contains(&json!("guild:200")));
        assert_eq!(alert_ids(&first), ["w3", "w2"]);
        // A viewer reads the team's warning. Only the Discord right allows more.
        assert_eq!(first["alerts"][0]["can_acknowledge"], false);
        assert_eq!(first["alerts"][1]["can_acknowledge"], true);
        // Server 200 isn't in the Discord list, so no check of it is open.
        assert_eq!(first["verification_pending"], false);

        // The marker already covered the new role, so page two continues.
        let after = ("after", first["next_cursor"].as_str().unwrap());
        let second = inbox_page(&st, &ticket_client(&[after])).await;
        assert_eq!(second["page_reset"], false);
        assert_eq!(alert_ids(&second), ["w1"]);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn ticket_warnings_need_version_and_capability_together() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(AtomicUsize::new(0));
        let hits = reads.clone();
        let record = move |_: &str| {
            hits.fetch_add(1, Ordering::SeqCst);
            StatusCode::OK
        };
        let server = start_alert_discord(&mut st, &["100"], &lost, record).await;
        push_warning(&st, "w3", "100", 3);
        push_notice(&st, "n2", "100", 2);
        push_notice(&st, "n1", "100", 1);

        // Discord would grant the right, but these clients don't send both.
        let old: [&[(&str, &str)]; 5] = [
            &[],
            &[V2],
            &[V2, ("ticket_alerts", "0")],
            &[("ticket_alerts", "1")],
            &[("cursor_version", "1"), ("ticket_alerts", "1")],
        ];
        for client in old {
            let selected = [client, &[("guild", "100")]].concat();
            for query in [client, &selected] {
                let page = inbox_page(&st, query).await;
                assert_eq!(alert_ids(&page), ["n2", "n1"], "{query:?}");
                assert_eq!(page["has_more"], false, "{query:?}");
                // Absent, not null. Nothing was checked for this client.
                assert!(page.get("verification_version").is_none(), "{query:?}");
            }
            let count = unread_count(&st, client).await;
            assert_eq!(count["unread"], 2, "{client:?}");
            assert!(count.get("verification_version").is_none(), "{client:?}");

            // Even with the right scope the warning answers like an ID that
            // doesn't exist, and Discord isn't asked.
            let before = reads.load(Ordering::SeqCst);
            let scoped = [client, &[("scope", "guild:100")]].concat();
            for query in [client, &scoped] {
                let missing = read_one(&st, "missing", query).await;
                assert_eq!(missing.0, StatusCode::NOT_FOUND, "{query:?}");
                assert_eq!(read_one(&st, "w3", query).await, missing, "{query:?}");
                let (status, _) = read_one(&st, "n2", query).await;
                assert_eq!(status, StatusCode::OK, "{query:?}");
                assert!(is_read(&st, "n2") && !is_read(&st, "n1"));
                st.store.mark_alert_read("n2", false).unwrap();
            }
            assert_eq!(reads.load(Ordering::SeqCst), before, "{client:?}");

            let bulk = read_all(&st, client).await;
            assert_eq!(bulk["marked"], 2, "{client:?}");
            assert!(!is_read(&st, "w3"), "{client:?}");
            for id in ["n1", "n2"] {
                st.store.mark_alert_read(id, false).unwrap();
            }
        }

        // The same session with both, single and bulk.
        let inbox = inbox_page(&st, &ticket_client(&[])).await;
        assert_eq!(alert_ids(&inbox), ["w3", "n2"]);
        assert_eq!(inbox["verification_version"], 1);
        assert_eq!(inbox["verification_pending"], false);
        let count = unread_count(&st, &ticket_client(&[])).await;
        assert_eq!(count["unread"], 3);
        assert_eq!(count["verification_version"], 1);
        let scoped = ticket_client(&[("scope", "guild:100")]);
        assert_eq!(read_one(&st, "w3", &scoped).await.0, StatusCode::OK);
        assert!(is_read(&st, "w3"));
        st.store.mark_alert_read("w3", false).unwrap();
        let bulk = read_all(&st, &ticket_client(&[])).await;
        assert_eq!(bulk["marked"], 3);
        assert!(is_read(&st, "w3"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// Send one request as session "own" through the real routes.
    async fn send_own(app: &Router, method: &str, uri: &str) -> (StatusCode, Value) {
        use tower::ServiceExt;
        let request = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, "session=own")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 65536).await;
        (status, serde_json::from_slice(&body.unwrap()).unwrap())
    }

    /// The dashboard of ac2d80c9 stays open in browsers across the update. Its
    /// GETs send only cursor_version=2, its POSTs nothing or only `start`.
    #[tokio::test]
    async fn open_ac2d80c9_dashboard_keeps_its_pages_and_ordinary_messages() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, ok).await;
        let notices = [("n6", "100", 6), ("n5", "101", 5), ("n3", "100", 3)];
        for (id, guild, time) in notices {
            push_notice(&st, id, guild, time);
        }
        push_warning(&st, "w7", "101", 7);
        push_warning(&st, "w4", "100", 4);
        let app = dashboard_router(st.clone(), None);

        let list = "/api/alerts?cursor_version=2&limit=2";
        let (status, first) = send_own(&app, "GET", list).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(alert_ids(&first), ["n6", "n5"]);
        assert_eq!(first["has_more"], true);
        assert!(first.get("verification_version").is_none());
        let cursor = first["next_cursor"].as_str().unwrap();
        assert!(cursor.starts_with("v2:"), "{cursor}");

        // It sees no warning either way, so a lost Discord right is no reason
        // to send it back to page one. Another server in the list still is.
        lost.store(true, Ordering::SeqCst);
        let next = format!("{list}&after={}", urlencode(cursor));
        let (_, second) = send_own(&app, "GET", &next).await;
        assert_eq!(second["page_reset"], false);
        assert_eq!(alert_ids(&second), ["n3"]);
        assert_eq!(second["has_more"], false);
        lost.store(false, Ordering::SeqCst);
        seed_ops_team(&st, "200");
        join_ops(&st.store, TeamRole::Viewer);
        let (_, moved) = send_own(&app, "GET", &next).await;
        assert_eq!(moved["page_reset"], true);
        assert_eq!(alert_ids(&moved), ["n6", "n5"]);

        for query in ["", "?cursor_version=2"] {
            let uri = format!("/api/alerts/unread-count{query}");
            let (status, count) = send_own(&app, "GET", &uri).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(count["unread"], 3, "{uri}");
            assert!(count.get("verification_version").is_none(), "{uri}");
        }

        let missing = send_own(&app, "POST", "/api/alerts/missing/read").await;
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
        let hidden = send_own(&app, "POST", "/api/alerts/w7/read").await;
        assert_eq!(hidden, missing);
        let (status, _) = send_own(&app, "POST", "/api/alerts/n6/read").await;
        assert_eq!(status, StatusCode::OK);
        assert!(is_read(&st, "n6"));

        let start = format!("?start={}", first["verification_start"]);
        for query in ["", start.as_str()] {
            for (id, _, _) in notices {
                st.store.mark_alert_read(id, false).unwrap();
            }
            let uri = format!("/api/alerts/read-all{query}");
            let (status, bulk) = send_own(&app, "POST", &uri).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(bulk["ok"], true, "{uri}");
            assert_eq!(bulk["marked"], 3, "{uri}");
            assert!(!is_read(&st, "w7") && !is_read(&st, "w4"), "{uri}");
        }

        // The current dashboard encodes the scope in the same route.
        let scope = urlencode("guild:101");
        let uri = format!(
            "/api/alerts/w7/read?cursor_version=2&ticket_alerts=1&ack_scope=1&scope={scope}"
        );
        assert_eq!(send_own(&app, "POST", &uri).await.0, StatusCode::OK);
        assert!(is_read(&st, "w7"));
        server.abort();
        drop((app, st));
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn unfinished_checks_are_reported_alike_for_empty_and_hidden_inboxes() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        let status = Arc::new(AtomicU16::new(200));
        let current = status.clone();
        let respond = move |_: &str| StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap();
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100"], &lost, respond).await;
        // Inbox, selected server, count and bulk while Discord answers `code`.
        let answers = |code: u16| {
            status.store(code, Ordering::SeqCst);
            let st = st.clone();
            async move {
                [
                    inbox_page(&st, &ticket_client(&[])).await,
                    inbox_page(&st, &ticket_client(&[("guild", "100")])).await,
                    unread_count(&st, &ticket_client(&[])).await,
                    read_all(&st, &ticket_client(&[])).await,
                ]
            }
        };

        // 503 leaves the check open, 404 finishes it without the right.
        let open = answers(503).await;
        let finished = answers(404).await;
        for (result, pending) in [(&open, true), (&finished, false)] {
            let [inbox, selected, count, bulk] = result;
            // List and count name their version, whether or not checks are open.
            // ac2d80c9 sends `verification_pending: false` for open ones too.
            for answer in [inbox, selected, count] {
                assert_eq!(answer["verification_pending"], pending, "{answer}");
                assert_eq!(answer["verification_version"], 1, "{answer}");
            }
            assert!(bulk.get("verification_version").is_none(), "{bulk}");
            assert_eq!(inbox["alerts"], json!([]));
            assert_eq!(selected["alerts"], json!([]));
            assert_eq!(count["unread"], 0);
            assert_eq!(bulk["incomplete"], pending);
            assert_eq!(bulk["marked"], 0);
        }

        // A hidden warning, unread or read, changes none of these answers.
        push_warning(&st, "w1", "100", 1);
        for read in [false, true] {
            st.store.mark_alert_read("w1", read).unwrap();
            assert_eq!(answers(503).await, open, "read: {read}");
            assert_eq!(answers(404).await, finished, "read: {read}");
            assert_eq!(is_read(&st, "w1"), read);
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn three_bulk_checks_of_an_actor_leave_the_single_one_free() {
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = reads.clone();
        let record = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            StatusCode::OK
        };
        let server = start_alert_discord(&mut st, &["100"], &lost, record).await;
        push_warning(&st, "w1", "100", 1);
        let batch = || st.alert_budget.admit("a").unwrap();
        let held = [batch(), batch(), batch()];

        // No further bulk check starts, and every bulk answer says so.
        let inbox = inbox_page(&st, &ticket_client(&[])).await;
        assert_eq!(inbox["alerts"], json!([]));
        assert_eq!(inbox["verification_pending"], true);
        let count = unread_count(&st, &ticket_client(&[])).await;
        assert_eq!(count["unread"], 0);
        assert_eq!(count["verification_pending"], true);
        let bulk = read_all(&st, &ticket_client(&[])).await;
        assert_eq!(bulk["marked"], 0);
        assert_eq!(bulk["incomplete"], true);
        assert!(reads.lock().unwrap().is_empty());

        // The selected server and its acknowledgement each ask Discord anew.
        let selected = inbox_page(&st, &ticket_client(&[("guild", "100")])).await;
        assert_eq!(selected["verification_pending"], false);
        assert_eq!(alert_ids(&selected), ["w1"]);
        assert_eq!(selected["alerts"][0]["can_acknowledge"], true);
        let check = ["/guilds/100", "/guilds/100/members/73"];
        assert_eq!(std::mem::take(&mut *reads.lock().unwrap()), check);
        let scoped = ticket_client(&[("scope", "guild:100")]);
        assert_eq!(read_one(&st, "w1", &scoped).await.0, StatusCode::OK);
        assert_eq!(std::mem::take(&mut *reads.lock().unwrap()), check);
        assert!(is_read(&st, "w1"));

        // With the bulk checks finished the bulk action works again.
        drop(held);
        st.store.mark_alert_read("w1", false).unwrap();
        let bulk = read_all(&st, &ticket_client(&[])).await;
        assert_eq!(bulk["marked"], 1);
        assert_eq!(bulk["incomplete"], false);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn single_acknowledgement_tells_hidden_open_and_denied_apart() {
        use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "101");
        let status = Arc::new(AtomicU16::new(200));
        let leave = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(AtomicUsize::new(0));
        let (current, leaving, hits) = (status.clone(), leave.clone(), reads.clone());
        let store = st.store.clone();
        let respond = move |_: &str| {
            hits.fetch_add(1, Ordering::SeqCst);
            if leaving.load(Ordering::SeqCst) {
                store.remove_member("ops", "a").unwrap();
            }
            StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap()
        };
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["101"], &lost, respond).await;
        push_warning(&st, "w1", "101", 1);
        push_notice(&st, "n1", "101", 1);
        push_warning(&st, "foreign-warning", "300", 1);
        push_notice(&st, "foreign-notice", "300", 1);
        // Discord's status and whether user 73 lost the right there.
        let discord = |code: u16, denied: bool| {
            status.store(code, Ordering::SeqCst);
            lost.store(denied, Ordering::SeqCst);
        };
        let (open, denied) = ((503, false), (200, true));

        // Without a team role only Discord could make the warning visible.
        // Until it does, the answer is the one for an unknown ID.
        let scoped = ticket_client(&[("scope", "guild:101")]);
        let missing = read_one(&st, "missing", &scoped).await;
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
        for (code, lost_right) in [open, denied, (404, false)] {
            discord(code, lost_right);
            for id in ["missing", "w1", "foreign-warning", "foreign-notice"] {
                let answer = read_one(&st, id, &scoped).await;
                assert_eq!(answer, missing, "{id} {code}");
            }
            // An open check doesn't stop an ordinary message, a refusal hides
            // it as well.
            st.store.mark_alert_read("n1", false).unwrap();
            let ordinary = read_one(&st, "n1", &scoped).await;
            let refused = (code, lost_right) != open;
            assert_eq!(ordinary == missing, refused, "{code}");
            assert_eq!(is_read(&st, "n1"), !refused, "{code}");
        }
        // Only the warning is left for the count below.
        st.store.mark_alert_read("n1", true).unwrap();

        // A viewer may read it: an open check is worth a retry, a finished one
        // without the right is a refusal. Unknown IDs stay unknown.
        join_ops(&st.store, TeamRole::Viewer);
        for (case, expected) in [
            (open, StatusCode::SERVICE_UNAVAILABLE),
            (denied, StatusCode::FORBIDDEN),
        ] {
            discord(case.0, case.1);
            assert_eq!(read_one(&st, "w1", &scoped).await.0, expected);
            assert_eq!(read_one(&st, "missing", &scoped).await, missing);
            // The role is withdrawn while Discord is being asked.
            leave.store(true, Ordering::SeqCst);
            assert_eq!(read_one(&st, "w1", &scoped).await, missing, "{expected}");
            leave.store(false, Ordering::SeqCst);
            join_ops(&st.store, TeamRole::Viewer);
        }
        assert!(!is_read(&st, "w1"));

        // The retry asks Discord again, and so does the next acknowledgement.
        discord(200, false);
        for _ in 0..2 {
            let before = reads.load(Ordering::SeqCst);
            assert_eq!(read_one(&st, "w1", &scoped).await.0, StatusCode::OK);
            assert_eq!(reads.load(Ordering::SeqCst), before + 2);
            assert!(is_read(&st, "w1"));
            st.store.mark_alert_read("w1", false).unwrap();
        }
        discord(200, true);
        let refused = read_one(&st, "w1", &scoped).await;
        assert_eq!(refused.0, StatusCode::FORBIDDEN);

        // A moderator needs no Discord check, so none is open either.
        st.store
            .set_member_role("ops", "a", TeamRole::Moderator)
            .unwrap();
        discord(503, false);
        let before = reads.load(Ordering::SeqCst);
        let count = unread_count(&st, &ticket_client(&[])).await;
        assert_eq!(count["unread"], 1);
        assert_eq!(count["verification_pending"], false);
        assert_eq!(read_one(&st, "missing", &scoped).await, missing);
        assert_eq!(read_one(&st, "w1", &scoped).await.0, StatusCode::OK);
        assert_eq!(reads.load(Ordering::SeqCst), before);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// [`read_one`] plus the paths Discord was asked for since the last call.
    async fn read_one_logged(
        st: &AppState,
        log: &Mutex<Vec<String>>,
        id: &str,
        query: &[(&str, &str)],
    ) -> ((StatusCode, Value), Vec<String>) {
        let answer = read_one(st, id, query).await;
        (answer, std::mem::take(&mut *log.lock().unwrap()))
    }

    #[tokio::test]
    async fn single_check_follows_the_sent_scope_and_never_the_alert() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        join_ops(&st.store, TeamRole::Viewer);
        let status = Arc::new(AtomicU16::new(200));
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let (current, seen) = (status.clone(), reads.clone());
        let respond = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap()
        };
        let lost = Arc::new(AtomicBool::new(true));
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, respond).await;
        for guild in ["100", "101", "200", "300"] {
            push_warning(&st, &format!("w{guild}"), guild, 1);
            push_notice(&st, &format!("n{guild}"), guild, 1);
        }

        // Server 101 is sent. However its check ends, an unknown ID, a hidden
        // warning, one of another server and foreign messages get the same
        // answer after the same requests. An ordinary message costs them too.
        let asked = ["/guilds/101", "/guilds/101/members/73"];
        let scoped = ticket_client(&[("scope", "guild:101")]);
        for (code, requests) in [(200, 2), (404, 1), (503, 1)] {
            status.store(code, Ordering::SeqCst);
            let missing = read_one_logged(&st, &reads, "missing", &scoped).await;
            let (answer, log) = &missing;
            assert_eq!(answer.0, StatusCode::NOT_FOUND, "{code}");
            assert_eq!(log, &asked[..requests], "{code}");
            for id in ["w101", "w100", "w300", "n300"] {
                let hidden = read_one_logged(&st, &reads, id, &scoped).await;
                assert_eq!(hidden, missing, "{id} {code}");
            }
            // Only an open check still lets it through, a refusal hides it.
            let (ordinary, log) = read_one_logged(&st, &reads, "n101", &scoped).await;
            let expected = if code == 503 {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            assert_eq!(ordinary.0, expected, "{code}");
            assert_eq!(log, &asked[..requests], "{code}");
            assert_eq!(is_read(&st, "n101"), code == 503, "{code}");
        }

        // From here on Discord would grant 101 and 100. Without an authorised
        // server scope it isn't asked, and not even a moderator gets through.
        status.store(200, Ordering::SeqCst);
        lost.store(false, Ordering::SeqCst);
        let role = TeamRole::Moderator;
        st.store.set_member_role("ops", "a", role).unwrap();
        let unfit: [&[(&str, &str)]; 6] = [
            &[],
            &[("scope", "")],
            &[("scope", "101")],
            &[("scope", "account:a")],
            &[("scope", "guild:300")],
            &[("guild", "101")],
        ];
        for extra in unfit {
            // An open old tab gets no further than the current dashboard.
            for query in [ticket_client(extra), ack_client(extra)] {
                let missing = read_one_logged(&st, &reads, "missing", &query).await;
                let (answer, log) = &missing;
                assert_eq!(answer.0, StatusCode::NOT_FOUND, "{query:?}");
                assert!(log.is_empty(), "{query:?} {log:?}");
                for id in ["w101", "w300"] {
                    let hidden = read_one_logged(&st, &reads, id, &query).await;
                    assert_eq!(hidden, missing, "{id} {query:?}");
                }
                let (refused, log) = read_one_logged(&st, &reads, "w200", &query).await;
                assert_ne!(refused.0, StatusCode::OK, "{query:?}");
                assert!(log.is_empty(), "{query:?} {log:?}");
            }
        }

        // An authorised scope of another server checks only that server.
        let other = ticket_client(&[("scope", "guild:100")]);
        let missing = read_one_logged(&st, &reads, "missing", &other).await;
        assert_eq!(missing.1, ["/guilds/100", "/guilds/100/members/73"]);
        for id in ["w101", "w300"] {
            let hidden = read_one_logged(&st, &reads, id, &other).await;
            assert_eq!(hidden, missing, "{id}");
        }
        for id in ["w100", "w101", "w200", "w300"] {
            assert!(!is_read(&st, id), "{id}");
        }

        // The exact scope releases the warning.
        let (released, log) = read_one_logged(&st, &reads, "w101", &scoped).await;
        assert_eq!(released.0, StatusCode::OK);
        assert_eq!(log, asked);
        assert!(is_read(&st, "w101"));

        // Server 200 comes from the team alone, so Discord is never asked
        // about it. The team role decides what the exact scope allows.
        let team = ticket_client(&[("scope", "guild:200")]);
        for (role, expected) in [
            (TeamRole::Viewer, StatusCode::FORBIDDEN),
            (TeamRole::Moderator, StatusCode::OK),
        ] {
            st.store.set_member_role("ops", "a", role).unwrap();
            let (answer, log) = read_one_logged(&st, &reads, "w200", &team).await;
            assert_eq!(answer.0, expected);
            assert!(log.is_empty(), "{expected} {log:?}");
        }

        // The dashboard sends the scope of every alert, also of personal ones.
        let mut personal = st.store.get_alert("n101").unwrap();
        personal.id = "personal".into();
        personal.scope = "account:a".into();
        personal.read = false;
        st.store.push_alert(&personal).unwrap();
        let account = ticket_client(&[("scope", "account:a")]);
        let (answer, log) = read_one_logged(&st, &reads, "personal", &account).await;
        assert_eq!(answer.0, StatusCode::OK);
        assert!(log.is_empty(), "{log:?}");
        assert!(is_read(&st, "personal"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn ordinary_server_alert_needs_its_exact_scope_from_a_ticket_client() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        join_ops(&st.store, TeamRole::Viewer);
        let status = Arc::new(AtomicU16::new(200));
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let (current, seen) = (status.clone(), reads.clone());
        let respond = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap()
        };
        let lost = Arc::new(AtomicBool::new(false));
        let guilds = ["100", "101", "tg:-5"];
        let server = start_alert_discord(&mut st, &guilds, &lost, respond).await;
        for guild in ["101", "200", "300", "tg:-5"] {
            push_unread(&st, "health_low", &format!("h{guild}"), guild, 1);
        }

        // Discord grants 101, the team shows 200 and a Telegram chat needs no
        // check. Only 300 is foreign.
        let count = unread_count(&st, &ticket_client(&[])).await;
        assert_eq!(count["unread"], 3);
        reads.lock().unwrap().clear();
        for guild in ["101", "200"] {
            push_warning(&st, &format!("w{guild}"), guild, 1);
        }

        let unfit: [&[(&str, &str)]; 7] = [
            &[],
            &[("scope", "")],
            &[("scope", "101")],
            &[("scope", "account:a")],
            &[("scope", "guild:300")],
            &[("guild", "101")],
            // The account has access there, but no alert is from that server.
            &[("scope", "guild:100")],
        ];
        // `ack_scope` promises the scope on its own. Without both ticket markers
        // it gives no access to warnings, and Discord isn't asked.
        let marked: [&[(&str, &str)]; 3] = [
            &[("ack_scope", "1")],
            &[V2, ("ack_scope", "1")],
            &[("ticket_alerts", "1"), ("ack_scope", "1")],
        ];
        // The check of 101 and 100 is granted first, then left open.
        for (code, requests) in [(200, 2), (503, 1)] {
            status.store(code, Ordering::SeqCst);
            // Access alone isn't enough. The answer and the requests are those
            // of an unknown ID, whichever alert it is.
            for extra in unfit {
                let mut queries = vec![ack_client(extra)];
                queries.extend(marked.map(|client| [client, extra].concat()));
                // A tab opened before `ack_scope` existed may leave the scope
                // out, but one that it sends has to match.
                if extra.iter().any(|(key, _)| *key == "scope") {
                    queries.push(ticket_client(extra));
                }
                for query in queries {
                    let missing = read_one_logged(&st, &reads, "missing", &query).await;
                    let (answer, _) = &missing;
                    assert_eq!(answer.0, StatusCode::NOT_FOUND, "{query:?} {code}");
                    for id in ["h101", "h200", "h300", "htg:-5", "w101", "w200"] {
                        let hidden = read_one_logged(&st, &reads, id, &query).await;
                        assert_eq!(hidden, missing, "{id} {query:?} {code}");
                        assert!(!is_read(&st, id), "{id} {query:?} {code}");
                    }
                }
            }

            // With the exact scope an open check stops none of them, and a
            // viewer needs no right to moderate. An old tab may send it too.
            for (guild, requests) in [("101", requests), ("200", 0), ("tg:-5", 0)] {
                let (id, scope) = (format!("h{guild}"), format!("guild:{guild}"));
                let exact = [("scope", scope.as_str())];
                let mut queries = vec![
                    (ack_client(&exact), requests),
                    (ticket_client(&exact), requests),
                ];
                queries.extend(marked.map(|client| ([client, &exact].concat(), 0)));
                for (query, requests) in queries {
                    let (answer, log) = read_one_logged(&st, &reads, &id, &query).await;
                    assert_eq!(answer.0, StatusCode::OK, "{query:?} {code}");
                    assert_eq!(log.len(), requests, "{query:?} {code} {log:?}");
                    assert!(is_read(&st, &id), "{query:?} {code}");
                    st.store.mark_alert_read(&id, false).unwrap();
                }
            }
        }

        // Discord would grant 101, and the account now moderates 200. Without
        // both ticket markers the warnings stay unknown even with their exact
        // scope. With them the same scope releases them.
        status.store(200, Ordering::SeqCst);
        let role = TeamRole::Moderator;
        st.store.set_member_role("ops", "a", role).unwrap();
        for guild in ["101", "200"] {
            let (id, scope) = (format!("w{guild}"), format!("guild:{guild}"));
            let exact = [("scope", scope.as_str())];
            for client in marked {
                let query = [client, &exact].concat();
                let missing = read_one_logged(&st, &reads, "missing", &query).await;
                let (answer, log) = &missing;
                assert_eq!(answer.0, StatusCode::NOT_FOUND, "{query:?}");
                assert!(log.is_empty(), "{query:?} {log:?}");
                let hidden = read_one_logged(&st, &reads, &id, &query).await;
                assert_eq!(hidden, missing, "{query:?}");
                assert!(!is_read(&st, &id), "{query:?}");
            }
            let full = ack_client(&exact);
            let (released, _) = read_one_logged(&st, &reads, &id, &full).await;
            assert_eq!(released.0, StatusCode::OK, "{id}");
            assert!(is_read(&st, &id), "{id}");
            st.store.mark_alert_read(&id, false).unwrap();
        }

        // Without `ack_scope` a client may leave the scope out, like a tab opened
        // before that marker existed. It acknowledges ordinary alerts, and
        // Discord isn't asked. Foreign alerts and ticket warnings stay unknown
        // to it, even if Discord would grant the server.
        let old: [&[(&str, &str)]; 5] = [
            &[],
            &[V2],
            &[("ticket_alerts", "1")],
            &[V2, ("ticket_alerts", "1")],
            // A client that takes no ticket warnings may even send a wrong scope.
            &[V2, ("scope", "guild:100")],
        ];
        for client in old {
            let missing = read_one_logged(&st, &reads, "missing", client).await;
            let (answer, _) = &missing;
            assert_eq!(answer.0, StatusCode::NOT_FOUND, "{client:?}");
            for id in ["w101", "w200", "h300"] {
                let hidden = read_one_logged(&st, &reads, id, client).await;
                assert_eq!(hidden, missing, "{id} {client:?}");
                assert!(!is_read(&st, id), "{id} {client:?}");
            }
            for id in ["h101", "h200"] {
                let (answer, log) = read_one_logged(&st, &reads, id, client).await;
                assert_eq!(answer.0, StatusCode::OK, "{id} {client:?}");
                assert!(log.is_empty(), "{id} {client:?} {log:?}");
                assert!(is_read(&st, id), "{id} {client:?}");
                st.store.mark_alert_read(id, false).unwrap();
            }
        }

        // Personal and operator alerts belong to no server, so no client needs a
        // scope for them.
        st.config = Arc::new(BotConfig {
            owner_ids: vec!["73".into()],
            ..Default::default()
        });
        for (id, scope) in [("personal", "account:a"), ("operator", "operator")] {
            let mut alert = st.store.get_alert("h101").unwrap();
            alert.id = id.into();
            alert.scope = scope.into();
            st.store.push_alert(&alert).unwrap();
            for extra in unfit {
                let queries = [
                    extra.to_vec(),
                    [marked[0], extra].concat(),
                    ticket_client(extra),
                    ack_client(extra),
                ];
                for query in queries {
                    let (answer, _) = read_one(&st, id, &query).await;
                    assert_eq!(answer, StatusCode::OK, "{id} {query:?}");
                    assert!(is_read(&st, id), "{id} {query:?}");
                    st.store.mark_alert_read(id, false).unwrap();
                }
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn moderator_role_lost_during_another_check_leaves_that_server_open() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        // A moderator of 100 needs no check there, so only 101 is asked about.
        // If `ends` is set, the role on 100 ends during that check. With
        // `viewer` account "a" stays in the team as a viewer.
        let ends = Arc::new(AtomicBool::new(false));
        let viewer = Arc::new(AtomicBool::new(false));
        let (ending, demoted) = (ends.clone(), viewer.clone());
        let store = st.store.clone();
        let change = move |path: &str| {
            if path == "/guilds/101" && ending.swap(false, Ordering::SeqCst) {
                if demoted.load(Ordering::SeqCst) {
                    let role = TeamRole::Viewer;
                    store.set_member_role("ops", "a", role).unwrap();
                } else {
                    store.remove_member("ops", "a").unwrap();
                }
            }
            StatusCode::OK
        };
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, change).await;
        push_warning(&st, "w100", "100", 2);
        push_warning(&st, "w101", "101", 1);
        let start_as_moderator = |role_ends: bool| {
            let _ = st.store.remove_member("ops", "a");
            join_ops(&st.store, TeamRole::Moderator);
            ends.store(role_ends, Ordering::SeqCst);
        };
        let client = ticket_client(&[]);

        for denied in [false, true] {
            // The check of 101 is finished, whether Discord grants or denies.
            lost.store(denied, Ordering::SeqCst);
            start_as_moderator(false);
            let inbox = inbox_page(&st, &client).await;
            assert_eq!(inbox["verification_pending"], false, "{denied}");
            assert_eq!(inbox["alerts"][0]["id"], "w100");
            assert_eq!(inbox["alerts"][0]["can_acknowledge"], true);
            let count = unread_count(&st, &client).await;
            assert_eq!(count["verification_pending"], false, "{denied}");

            for stays in [false, true] {
                viewer.store(stays, Ordering::SeqCst);
                let mut rows = vec![];
                if stays {
                    rows.push("w100");
                }
                if !denied {
                    rows.push("w101");
                }

                // Now 100 needs a check as well, and it hasn't had one.
                start_as_moderator(true);
                let inbox = inbox_page(&st, &client).await;
                assert_eq!(inbox["verification_pending"], true, "{rows:?}");
                assert_eq!(alert_ids(&inbox), rows);
                if stays {
                    assert_eq!(inbox["alerts"][0]["can_acknowledge"], false);
                    assert_eq!(inbox["alerts"][0]["can_retry_check"], true);
                }

                // A viewer still sees 100, which is all a count needs.
                start_as_moderator(true);
                let count = unread_count(&st, &client).await;
                assert_eq!(count["verification_pending"], !stays, "{rows:?}");
                assert_eq!(count["unread"], rows.len(), "{rows:?}");

                start_as_moderator(true);
                let bulk = read_all(&st, &client).await;
                assert_eq!(bulk["incomplete"], true, "{rows:?}");
                assert_eq!(bulk["marked"], u8::from(!denied), "{rows:?}");
                assert!(!is_read(&st, "w100"), "{rows:?}");
                st.store.mark_alert_read("w101", false).unwrap();

                // The open check of 100 is none of the selected server 101.
                start_as_moderator(true);
                let only_101 = ticket_client(&[("guild", "101")]);
                let selected = inbox_page(&st, &only_101).await;
                assert_eq!(selected["verification_pending"], false, "{rows:?}");

                // The next inbox checks both servers and finishes.
                let next = inbox_page(&st, &client).await;
                assert_eq!(next["verification_pending"], false, "{rows:?}");
                assert_eq!(next["alerts"][0]["id"], "w100");
                assert_eq!(next["alerts"][0]["can_acknowledge"], true);
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn viewer_count_is_complete_in_an_outage_while_acknowledging_stays_open() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        join_ops(&st.store, TeamRole::Viewer);
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = reads.clone();
        let outage = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            StatusCode::SERVICE_UNAVAILABLE
        };
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100"], &lost, outage).await;
        push_warning(&st, "w100", "100", 1);
        let client = ticket_client(&[]);
        let selected = ticket_client(&[("guild", "100")]);
        let scoped = ticket_client(&[("scope", "guild:100")]);

        // The team role alone shows the warning. Only the right to acknowledge
        // it is unclear, and a count doesn't need that.
        let count = unread_count(&st, &client).await;
        assert_eq!(count["unread"], 1);
        assert_eq!(count["verification_pending"], false);
        assert!(reads.lock().unwrap().is_empty());

        // Whatever offers or does an acknowledgement still asks Discord.
        let assert_asked = || {
            let paths = std::mem::take(&mut *reads.lock().unwrap());
            assert_eq!(paths, ["/guilds/100"]);
        };
        for query in [&client, &selected] {
            let inbox = inbox_page(&st, query).await;
            assert_asked();
            assert_eq!(inbox["verification_pending"], true, "{query:?}");
            assert_eq!(alert_ids(&inbox), ["w100"], "{query:?}");
            assert_eq!(inbox["alerts"][0]["can_acknowledge"], false);
            assert_eq!(inbox["alerts"][0]["can_retry_check"], true);
        }
        let bulk = read_all(&st, &client).await;
        assert_asked();
        assert_eq!(bulk["incomplete"], true);
        assert_eq!(bulk["marked"], 0);
        let (status, _) = read_one(&st, "w100", &scoped).await;
        assert_asked();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!is_read(&st, "w100"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn count_follows_a_viewer_role_changed_during_another_check() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        join_ops(&st.store, TeamRole::Viewer);
        let joins = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let (joining, seen, store) = (joins.clone(), reads.clone(), st.store.clone());
        // The viewer role on 100 ends, or begins if `joins` is set, while
        // Discord is asked about 101. A check of 100 itself never finishes.
        let change = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            if path == "/guilds/100" {
                return StatusCode::SERVICE_UNAVAILABLE;
            }
            if path == "/guilds/101" {
                if joining.load(Ordering::SeqCst) {
                    join_ops(&store, TeamRole::Viewer);
                } else {
                    store.remove_member("ops", "a").unwrap();
                }
            }
            StatusCode::OK
        };
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, change).await;
        push_warning(&st, "w100", "100", 2);
        push_warning(&st, "w101", "101", 1);
        let client = ticket_client(&[]);

        // The viewer's count skipped 100. Without the role it is unchecked.
        let count = unread_count(&st, &client).await;
        assert_eq!(count["verification_pending"], true);
        assert_eq!(count["unread"], 1);
        let asked = std::mem::take(&mut *reads.lock().unwrap());
        assert_eq!(asked, ["/guilds/101", "/guilds/101/members/73"]);

        // The new role shows 100 although Discord gave no answer about it.
        joins.store(true, Ordering::SeqCst);
        let count = unread_count(&st, &client).await;
        assert_eq!(count["verification_pending"], false);
        assert_eq!(count["unread"], 2);
        let asked = std::mem::take(&mut *reads.lock().unwrap());
        assert!(asked.contains(&"/guilds/100".to_string()), "{asked:?}");

        // It doesn't allow acknowledging, so that check of 100 stays open.
        let bulk = read_all(&st, &client).await;
        assert_eq!(bulk["incomplete"], true);
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "w101") && !is_read(&st, "w100"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn count_stays_open_if_access_changes_after_the_refresh() {
        async fn refresh(st: &AppState) -> (Session, Vec<String>, AlertAuthority) {
            let headers = own_headers();
            let session = require_session(st, &headers).unwrap();
            verify_and_refresh(st, &headers, &session, None, AlertQuery::Count, None)
                .await
                .unwrap()
        }
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        push_warning(&st, "w100", "100", 2);
        push_warning(&st, "w200", "200", 1);
        // The rest of the handler, once the test has changed something.
        let count = |(session, scopes, verified): (Session, Vec<String>, AlertAuthority)| {
            let unread = st.store.scoped_unread(&scopes);
            count_unread(&st, &own_headers(), &session, &scopes, unread, verified).unwrap()
        };

        // The viewer role that made a check of 100 unnecessary ends.
        join_ops(&st.store, TeamRole::Viewer);
        let refreshed = refresh(&st).await;
        st.store.remove_member("ops", "a").unwrap();
        assert_eq!(count(refreshed), (0, true));

        // The granted user is unlinked, and the other one was never asked.
        add_alert_user(&st, "74");
        let refreshed = refresh(&st).await;
        drop_alert_user(&st, &refreshed.2.granted["100"]);
        assert_eq!(count(refreshed), (0, true));

        // A new role in "ops" also adds server 200, whose rows aren't loaded.
        let mut claim = st.store.team_for_guild("100").unwrap();
        claim.guild = "200".into();
        st.store.claim_guild(&claim).unwrap();
        let refreshed = refresh(&st).await;
        join_ops(&st.store, TeamRole::Viewer);
        assert_eq!(count(refreshed), (1, true));

        // Nothing changes during the next count, so it is complete.
        let next = unread_count(&st, &ticket_client(&[])).await;
        assert_eq!(next["unread"], 2);
        assert_eq!(next["verification_pending"], false);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn count_leaves_out_a_team_server_lost_after_the_refresh() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        join_ops(&st.store, TeamRole::Viewer);
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        // Server 200 comes from the team alone, 100 from the Discord list.
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        push_warning(&st, "w100", "100", 1);
        push_notice(&st, "n100", "100", 2);
        let headers = own_headers();
        let session = require_session(&st, &headers).unwrap();
        let refreshed =
            verify_and_refresh(&st, &headers, &session, None, AlertQuery::Count, None).await;
        let (session, scopes, verified) = refreshed.unwrap();

        // The role ends, then new messages for 200 arrive. The rows are still
        // loaded with the scopes of the refresh.
        st.store.remove_member("ops", "a").unwrap();
        push_notice(&st, "n200", "200", 3);
        push_warning(&st, "w200", "200", 4);
        let unread = st.store.scoped_unread(&scopes);
        assert_eq!(unread.len(), 4);

        // Only 100 counts. Its check is finished, so nothing is open. A client
        // that doesn't take ticket warnings gets its ordinary message alone.
        let old = AlertAuthority::default();
        let count = count_unread(&st, &headers, &session, &scopes, unread.clone(), old);
        assert_eq!(count.unwrap(), (1, false));
        let count = count_unread(&st, &headers, &session, &scopes, unread, verified);
        assert_eq!(count.unwrap(), (2, false));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// Session "own" and its checks as a bulk acknowledgement has them after its
    /// last wait for Discord.
    async fn refresh_for_bulk(st: &AppState) -> (Session, AlertAuthority) {
        let headers = own_headers();
        let session = require_session(st, &headers).unwrap();
        let query = AlertQuery::Acknowledge;
        let refreshed = verify_and_refresh(st, &headers, &session, None, query, None).await;
        let (session, _, verified) = refreshed.unwrap();
        (session, verified)
    }

    #[tokio::test]
    async fn team_role_lost_before_the_write_leaves_even_later_messages_unread() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        // Server 200 comes from the team alone, 100 from the Discord list.
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        let headers = own_headers();
        for ticket_alerts in [true, false] {
            join_ops(&st.store, TeamRole::Moderator);
            push_notice(&st, "n100", "100", 1);
            push_notice(&st, "n200", "200", 2);
            let (session, mut verified) = refresh_for_bulk(&st).await;
            if !ticket_alerts {
                // Nothing is checked for an old client.
                verified = AlertAuthority::default();
            }
            // The role ends, then another message for 200 arrives.
            st.store.remove_member("ops", "a").unwrap();
            push_notice(&st, "late", "200", 3);

            for id in ["n200", "late"] {
                let scope = Some("guild:200");
                let single = ack_one_alert(&st, &headers, &session, id, scope, true, &verified);
                assert_eq!(single.unwrap_err().0, StatusCode::NOT_FOUND, "{id}");
            }
            let bulk = ack_all_alerts(&st, &headers, &session, &verified);
            let bulk = bulk.unwrap().0;
            assert_eq!(bulk["marked"], 1, "{ticket_alerts}");
            assert_eq!(bulk["incomplete"], false, "{ticket_alerts}");
            assert!(is_read(&st, "n100"), "{ticket_alerts}");
            for id in ["n200", "late"] {
                assert!(!is_read(&st, id), "{id} {ticket_alerts}");
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn moderator_made_viewer_before_the_write_leaves_the_check_open() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        join_ops(&st.store, TeamRole::Moderator);
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        push_warning(&st, "w100", "100", 1);
        push_notice(&st, "n100", "100", 2);
        let headers = own_headers();

        // A moderator needs no check of 100. A viewer still sees the warning,
        // but only the check that is missing now could allow more.
        let (session, verified) = refresh_for_bulk(&st).await;
        assert!(verified.pending.is_empty() && verified.granted.is_empty());
        let role = TeamRole::Viewer;
        st.store.set_member_role("ops", "a", role).unwrap();
        let bulk = ack_all_alerts(&st, &headers, &session, &verified);
        let bulk = bulk.unwrap().0;
        assert_eq!(bulk["ok"], false);
        assert_eq!(bulk["incomplete"], true);
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "n100"));
        let scope = Some("guild:100");
        let single = ack_one_alert(&st, &headers, &session, "w100", scope, true, &verified);
        assert_eq!(single.unwrap_err().0, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!is_read(&st, "w100"));

        // The next request makes that check, and Discord grants the right.
        let bulk = read_all(&st, &ticket_client(&[])).await;
        assert_eq!(bulk["incomplete"], false);
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "w100"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// What a bulk acknowledgement of session "own" selects now.
    fn select_for_bulk(st: &AppState, verified: &AlertAuthority) -> crate::store::AckSelection {
        let key = session_store_key("own");
        let tickets = verified.tickets;
        let selected = st.store.select_unread(&key, "a", tickets, |access| {
            let rights = ack_rights(st, access, verified)?;
            Ok(rights.scopes)
        });
        selected.map_err(ack_refused).unwrap()
    }

    #[tokio::test]
    async fn role_lost_after_the_selection_leaves_the_check_open_even_without_alerts() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        join_ops(&st.store, TeamRole::Moderator);
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        let key = session_store_key("own");
        // First nothing is unread, then a warning and an ordinary message.
        for marked in [0, 1] {
            if marked == 1 {
                let role = TeamRole::Moderator;
                st.store.set_member_role("ops", "a", role).unwrap();
                push_warning(&st, "w100", "100", 1);
                push_notice(&st, "n100", "100", 2);
            }
            let (session, verified) = refresh_for_bulk(&st).await;
            let selection = select_for_bulk(&st, &verified);
            let role = TeamRole::Viewer;
            st.store.set_member_role("ops", "a", role).unwrap();
            let bulk = ack_selected_alerts(&st, &key, &session, &selection, &verified);
            let bulk = bulk.unwrap().0;
            assert_eq!(bulk["ok"], false, "{marked}");
            assert_eq!(bulk["incomplete"], true, "{marked}");
            assert_eq!(bulk["marked"], marked);
        }
        assert!(is_read(&st, "n100") && !is_read(&st, "w100"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn role_gained_after_the_selection_is_used_or_leaves_the_answer_open() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        // Server 200 comes from the team alone, 100 from the Discord list.
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        push_notice(&st, "n200", "200", 1);
        push_warning(&st, "w200", "200", 2);
        let key = session_store_key("own");

        // Server 200 is new since the selection, so nothing there was selected.
        let (session, verified) = refresh_for_bulk(&st).await;
        let selection = select_for_bulk(&st, &verified);
        join_ops(&st.store, TeamRole::Viewer);
        let bulk = ack_selected_alerts(&st, &key, &session, &selection, &verified);
        let bulk = bulk.unwrap().0;
        assert_eq!(bulk["ok"], false);
        assert_eq!(bulk["incomplete"], true);
        assert_eq!(bulk["marked"], 0);
        assert!(!is_read(&st, "n200") && !is_read(&st, "w200"));

        // The next request completes it. A viewer may not acknowledge the warning.
        let bulk = read_all(&st, &ticket_client(&[])).await;
        assert_eq!(bulk["incomplete"], false);
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "n200") && !is_read(&st, "w200"));

        // The warning was selected for the viewer. The moderator role allows it.
        let (session, verified) = refresh_for_bulk(&st).await;
        let selection = select_for_bulk(&st, &verified);
        let role = TeamRole::Moderator;
        st.store.set_member_role("ops", "a", role).unwrap();
        let bulk = ack_selected_alerts(&st, &key, &session, &selection, &verified);
        let bulk = bulk.unwrap().0;
        assert_eq!(bulk["incomplete"], false);
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "w200"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn bulk_writes_only_selected_rows_and_only_as_they_are_now() {
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, ok).await;
        for (id, time) in [("kept", 1), ("moved", 2), ("done", 3)] {
            push_notice(&st, id, "100", time);
        }
        let key = session_store_key("own");
        let (session, verified) = refresh_for_bulk(&st).await;
        let selection = select_for_bulk(&st, &verified);

        // All three rows change before the write, and another one arrives.
        let mut kept = st.store.get_alert("kept").unwrap();
        kept.body = "newer".into();
        st.store.push_alert(&kept).unwrap();
        push_notice(&st, "moved", "101", 2);
        st.store.mark_alert_read("done", true).unwrap();
        push_notice(&st, "late", "100", 4);
        let bulk = ack_selected_alerts(&st, &key, &session, &selection, &verified);
        let bulk = bulk.unwrap().0;
        assert_eq!(bulk["marked"], 1);
        assert_eq!(bulk["incomplete"], false);
        let kept = st.store.get_alert("kept").unwrap();
        assert!(kept.read);
        assert_eq!(kept.body, "newer");
        let moved = st.store.get_alert("moved").unwrap();
        assert!(!moved.read);
        assert_eq!(moved.scope, "guild:101");
        assert!(!is_read(&st, "late"));

        // A session that ends after the selection writes nothing.
        let selection = select_for_bulk(&st, &verified);
        let mut ended = session.clone();
        ended.expires_unix = 0;
        put_session(&st, "own", ended);
        let bulk = ack_selected_alerts(&st, &key, &session, &selection, &verified);
        assert_eq!(bulk.unwrap_err().0, StatusCode::UNAUTHORIZED);
        assert!(!is_read(&st, "moved") && !is_read(&st, "late"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn bulk_selects_ticket_warnings_only_for_a_client_that_takes_them() {
        let (mut st, path) = test_dashboard_state();
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        push_notice(&st, "changed", "100", 1);
        push_notice(&st, "n100", "100", 2);
        push_warning(&st, "w100", "100", 3);
        let key = session_store_key("own");
        let (session, verified) = refresh_for_bulk(&st).await;
        let old = AlertAuthority::default();
        let ids = |selection: &crate::store::AckSelection| -> Vec<String> {
            selection.alerts.iter().map(|a| a.id.clone()).collect()
        };
        let ordinary = select_for_bulk(&st, &old);
        assert_eq!(ids(&ordinary), ["changed", "n100"]);
        let all = select_for_bulk(&st, &verified);
        assert_eq!(ids(&all), ["changed", "n100", "w100"]);

        // One message turns into a warning before the write. It was selected as
        // an ordinary one, so it stays unread. An old client may not acknowledge
        // w100, not even from a selection that has it.
        push_warning(&st, "changed", "100", 1);
        for (selection, client, marked, warning_read) in [
            (&ordinary, &old, 1, false),
            (&all, &old, 0, false),
            (&all, &verified, 1, true),
        ] {
            let bulk = ack_selected_alerts(&st, &key, &session, selection, client);
            let bulk = bulk.unwrap().0;
            assert_eq!(bulk["marked"], marked);
            assert_eq!(bulk["incomplete"], false);
            assert!(is_read(&st, "n100") && !is_read(&st, "changed"));
            assert_eq!(is_read(&st, "w100"), warning_read);
        }

        // The same through the handler, with another ordinary message.
        push_notice(&st, "late", "100", 4);
        let bulk = read_all(&st, &[]).await;
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "late") && !is_read(&st, "changed"));
        let bulk = read_all(&st, &ticket_client(&[])).await;
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "changed"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn list_and_count_give_nothing_once_the_session_or_its_delegation_ended() {
        // List and count, for an old client and for one that takes warnings.
        async fn statuses(st: &AppState) -> Vec<StatusCode> {
            let mut statuses = Vec::new();
            for query in [vec![], ticket_client(&[])] {
                let query = || alert_query(&query);
                let list = list_alerts(State(st.clone()), own_headers(), query()).await;
                let count = alerts_unread_count(State(st.clone()), own_headers(), query()).await;
                for answer in [list, count] {
                    statuses.push(answer.map_or_else(|(code, _)| code, |_| StatusCode::OK));
                }
            }
            statuses
        }
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        join_ops(&st.store, TeamRole::Viewer);
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100"], &lost, ok).await;
        let owner: Account = serde_json::from_value(json!({ "id": "owner" })).unwrap();
        st.store.save_account(&owner).unwrap();
        push_notice(&st, "n200", "200", 2);
        push_warning(&st, "w100", "100", 1);

        // The owner of the team uses the dashboard as its member "a".
        let headers = own_headers();
        let own = require_session(&st, &headers).unwrap();
        let mut delegated = own.clone();
        delegated.impersonator_id = Some("owner".into());
        delegated.impersonation_via = Some("team".into());
        put_session(&st, "own", delegated);
        assert_eq!(statuses(&st).await, [StatusCode::OK; 4]);
        let inbox = inbox_page(&st, &ticket_client(&[])).await;
        assert_eq!(alert_ids(&inbox), ["n200", "w100"]);

        // The ownership goes to "a" once the rows are loaded. The session row
        // stays, and "a" may still see both alerts.
        let session = require_session(&st, &headers).unwrap();
        let refreshed =
            verify_and_refresh(&st, &headers, &session, None, AlertQuery::Count, None).await;
        let (session, scopes, mut verified) = refreshed.unwrap();
        let unread = st.store.scoped_unread(&scopes);
        assert_eq!(unread.len(), 2);
        st.store.transfer_ownership("ops", "a").unwrap();
        let listed = readable_alert_scopes(&st, &headers, &session, &scopes, None, &mut verified);
        assert_eq!(listed.unwrap_err().0, StatusCode::UNAUTHORIZED);
        let counted = count_unread(&st, &headers, &session, &scopes, unread, verified);
        assert_eq!(counted.unwrap_err().0, StatusCode::UNAUTHORIZED);
        assert_eq!(statuses(&st).await, [StatusCode::UNAUTHORIZED; 4]);

        // A session of "a" itself ends with its stored row, even while the
        // cached copy still passes the first check.
        put_session(&st, "own", own);
        assert_eq!(statuses(&st).await, [StatusCode::OK; 4]);
        let key = session_store_key("own");
        st.store.delete_config_blob(&key).unwrap();
        assert!(require_session(&st, &headers).is_ok());
        assert_eq!(statuses(&st).await, [StatusCode::UNAUTHORIZED; 4]);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn list_and_count_follow_the_servers_stored_after_the_rows_were_loaded() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        // What a request of session "own" has before it loads its rows.
        async fn refresh(
            st: &AppState,
            tickets: bool,
            query: AlertQuery,
        ) -> (Session, Vec<String>, AlertAuthority) {
            let headers = own_headers();
            let session = require_session(st, &headers).unwrap();
            if !tickets {
                let scopes = alert_scopes_for_session(st, &session);
                return (session, scopes, AlertAuthority::default());
            }
            let refreshed = verify_and_refresh(st, &headers, &session, None, query, None).await;
            refreshed.unwrap()
        }
        let (mut st, path) = test_dashboard_state();
        let status = Arc::new(AtomicU16::new(200));
        let current = status.clone();
        let respond = move |path: &str| {
            if path.starts_with("/guilds/101") {
                StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap()
            } else {
                StatusCode::OK
            }
        };
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, respond).await;
        for guild in ["100", "101"] {
            push_notice(&st, &format!("n{guild}"), guild, 2);
            push_warning(&st, &format!("w{guild}"), guild, 1);
        }
        // No team has server 101. Only the list `/api/me` stores shows it.
        let headers = own_headers();
        let both = require_session(&st, &headers).unwrap();
        let mut one = both.clone();
        one.guilds.retain(|g| g.id != "101");

        for (tickets, code, before, after, unread, open) in [
            (false, 200, &both, &one, 1, false),
            // Neither Discord's grant nor an open check keeps 101 in the answer.
            (true, 200, &both, &one, 2, false),
            (true, 503, &both, &one, 2, false),
            // The rows of an added server aren't loaded, so the answer is open.
            (true, 200, &one, &both, 2, true),
        ] {
            let case = format!("{tickets} {code} {open}");
            status.store(code, Ordering::SeqCst);
            put_session(&st, "own", before.clone());
            let (session, scopes, mut checks) = refresh(&st, tickets, AlertQuery::Inbox).await;
            assert_eq!(checks.pending.contains("101"), code == 503, "{case}");
            let (counting, counted, count_checks) = refresh(&st, tickets, AlertQuery::Count).await;
            let rows = st.store.scoped_unread(&counted);
            assert_eq!(rows.len(), 2 * before.guilds.len(), "{case}");

            // Both decide after the same session got its new list.
            put_session(&st, "own", after.clone());
            let list = readable_alert_scopes(&st, &headers, &session, &scopes, None, &mut checks);
            let (listed, missing) = list.unwrap();
            assert_eq!(listed, ["account:a", "guild:100"], "{case}");
            assert_eq!(missing || !checks.pending.is_empty(), open, "{case}");
            let count = count_unread(&st, &headers, &counting, &counted, rows, count_checks);
            assert_eq!(count.unwrap(), (unread, open), "{case}");
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn refused_server_counts_ordinary_alerts_only_through_a_team() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "101");
        let status = Arc::new(AtomicU16::new(200));
        let current = status.clone();
        let respond = move |_: &str| StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap();
        // With 200 Discord grants 100 and refuses 101, with 404 it refuses
        // both. With 503 neither check finishes.
        let lost = Arc::new(AtomicBool::new(true));
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, respond).await;
        for guild in ["100", "101"] {
            push_unread(&st, "health_low", &format!("h{guild}"), guild, 2);
            push_warning(&st, &format!("w{guild}"), guild, 1);
        }

        // A viewer of 101 sees both of its alerts, whatever Discord answers.
        for (viewer, code, unread, pending) in [
            (false, 200, 2, false),
            (false, 404, 0, false),
            (false, 503, 2, true),
            (true, 200, 4, false),
            (true, 404, 2, false),
            (true, 503, 3, true),
        ] {
            if viewer {
                join_ops(&st.store, TeamRole::Viewer);
            }
            status.store(code, Ordering::SeqCst);
            let count = unread_count(&st, &ticket_client(&[])).await;
            assert_eq!(count["unread"], unread, "{viewer} {code}");
            assert_eq!(count["verification_pending"], pending, "{viewer} {code}");

            // Nothing is checked for an old client, so nothing is refused.
            let old = unread_count(&st, &[]).await;
            assert_eq!(old["unread"], 2, "{viewer} {code}");
            assert_eq!(old["verification_pending"], false, "{viewer} {code}");
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn refused_server_lists_ordinary_alerts_only_through_a_team() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "101");
        let status = Arc::new(AtomicU16::new(200));
        let current = status.clone();
        // Discord always grants 100. Its answer about 101 changes.
        let respond = move |path: &str| {
            if path.starts_with("/guilds/101") {
                StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap()
            } else {
                StatusCode::OK
            }
        };
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, respond).await;
        push_unread(&st, "health_low", "h101", "101", 2);
        push_unread(&st, "health_low", "h100", "100", 1);
        let both = ["h101", "h100"];
        let client = ticket_client(&[]);
        let selected = ticket_client(&[("guild", "101")]);
        let scoped = ticket_client(&[("scope", "guild:101")]);
        let old_clients: [&[(&str, &str)]; 2] = [&[], &[V2]];
        let unread_again = || {
            for id in both {
                st.store.mark_alert_read(id, false).unwrap();
            }
        };

        for (viewer, code, denied, rows, pending) in [
            // An open check of 101 hides nothing. A lost right and a 404 do.
            (false, 503, false, &both[..], true),
            (false, 200, true, &both[1..], false),
            (false, 404, false, &both[1..], false),
            // The refusal isn't remembered once Discord grants the right.
            (false, 200, false, &both[..], false),
            // A viewer of 101 sees its alert, whatever Discord answers.
            (true, 503, false, &both[..], true),
            (true, 200, true, &both[..], false),
            (true, 404, false, &both[..], false),
        ] {
            if viewer {
                join_ops(&st.store, TeamRole::Viewer);
            }
            status.store(code, Ordering::SeqCst);
            lost.store(denied, Ordering::SeqCst);
            let case = format!("{viewer} {code} {denied}");

            let inbox = inbox_page(&st, &client).await;
            assert_eq!(alert_ids(&inbox), rows, "{case}");
            assert_eq!(inbox["has_more"], false, "{case}");
            assert_eq!(inbox["verification_pending"], pending, "{case}");
            let only_101 = inbox_page(&st, &selected).await;
            let shown = rows.contains(&"h101");
            assert_eq!(alert_ids(&only_101), &both[..usize::from(shown)], "{case}");
            assert_eq!(only_101["verification_pending"], pending, "{case}");

            // The count agrees. A viewer's count needs no check of 101.
            let count = unread_count(&st, &client).await;
            assert_eq!(count["unread"], rows.len(), "{case}");
            assert_eq!(count["verification_pending"], pending && !viewer, "{case}");

            // Only what is shown can be acknowledged, alone or with the rest.
            // A hidden alert answers like an unknown ID and stays unread.
            let missing = read_one(&st, "missing", &scoped).await;
            let single = read_one(&st, "h101", &scoped).await;
            assert_eq!(single == missing, !shown, "{case}");
            assert_eq!(is_read(&st, "h101"), shown, "{case}");
            unread_again();
            let bulk = read_all(&st, &client).await;
            assert_eq!(bulk["marked"], rows.len(), "{case}");
            assert_eq!(bulk["incomplete"], pending, "{case}");
            assert_eq!(is_read(&st, "h101"), shown, "{case}");
            assert!(is_read(&st, "h100"), "{case}");
            unread_again();

            // Nothing is checked for an old client, so nothing is refused.
            for old in old_clients {
                let page = inbox_page(&st, old).await;
                assert_eq!(alert_ids(&page), both, "{case} {old:?}");
                let count = unread_count(&st, old).await;
                assert_eq!(count["unread"], 2, "{case} {old:?}");
                let (single, _) = read_one(&st, "h101", old).await;
                assert_eq!(single, StatusCode::OK, "{case} {old:?}");
                assert!(is_read(&st, "h101"), "{case} {old:?}");
                unread_again();
                let bulk = read_all(&st, old).await;
                assert_eq!(bulk["marked"], 2, "{case} {old:?}");
                unread_again();
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn refusal_is_weighed_against_the_access_after_the_rows() {
        type Change = fn(&AppState);
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "101");
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let ok = |_: &str| StatusCode::OK;
        // Discord refuses user 73 on 101 and would grant user 74.
        let server = start_alert_discord(&mut st, &["101"], &lost, ok).await;
        push_unread(&st, "health_low", "h101", "101", 2);
        push_warning(&st, "w101", "101", 1);
        // A personal alert doesn't depend on any server.
        let mut personal = st.store.get_alert("h101").unwrap();
        personal.id = "personal".into();
        personal.scope = "account:a".into();
        st.store.push_alert(&personal).unwrap();

        // What changes once the rows are loaded, and the count after it.
        let steps: [(Change, (usize, bool)); 4] = [
            // The refusal is final.
            (|_| {}, (1, false)),
            // A new team role shows 101 in spite of it.
            (|st| join_ops(&st.store, TeamRole::Viewer), (3, false)),
            // The viewer's count skipped 101. Without the role it is
            // unchecked, which is no refusal.
            (
                |st| {
                    st.store.remove_member("ops", "a").unwrap();
                },
                (2, true),
            ),
            // The refusal of user 73 doesn't cover user 74.
            (|st| add_alert_user(st, "74"), (2, true)),
        ];
        let headers = own_headers();
        for (step, (change, expected)) in steps.into_iter().enumerate() {
            let session = require_session(&st, &headers).unwrap();
            let refreshed =
                verify_and_refresh(&st, &headers, &session, None, AlertQuery::Count, None).await;
            let (session, scopes, verified) = refreshed.unwrap();
            let unread = st.store.scoped_unread(&scopes);
            assert_eq!(unread.len(), 3, "step {step}");
            change(&st);
            let count = count_unread(&st, &headers, &session, &scopes, unread, verified);
            assert_eq!(count.unwrap(), expected, "step {step}");
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn session_replaced_during_the_check_decides_with_its_new_servers() {
        let (mut st, path) = test_dashboard_state();
        let next = Arc::new(Mutex::new(None::<Session>));
        let (live, pending) = (st.clone(), next.clone());
        let replace = move |_: &str| {
            let session = pending.lock().unwrap().take();
            if let Some(session) = session {
                put_session(&live, "own", session);
            }
            StatusCode::OK
        };
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100"], &lost, replace).await;
        push_warning(&st, "w100", "100", 2);
        push_warning(&st, "w102", "102", 1);
        let before = require_session(&st, &own_headers()).unwrap();
        let (mut grown, mut left) = (before.clone(), before.clone());
        grown.guilds.push(GuildInfo {
            id: "102".into(),
            name: "test".into(),
            icon: None,
        });
        left.guilds.clear();
        // Every request starts with server 100 only.
        let replace_with = |session: &Session| {
            put_session(&st, "own", before.clone());
            *next.lock().unwrap() = Some(session.clone());
        };
        let client = ticket_client(&[]);

        // Server 102 is new and unchecked: open, but without any right.
        replace_with(&grown);
        let inbox = inbox_page(&st, &client).await;
        let scopes = inbox["scopes"].as_array().unwrap();
        assert!(scopes.contains(&json!("guild:102")));
        assert_eq!(inbox["verification_pending"], true);
        assert_eq!(alert_ids(&inbox), ["w100"]);
        replace_with(&grown);
        let count = unread_count(&st, &client).await;
        assert_eq!(count["verification_pending"], true);
        assert_eq!(count["unread"], 1);
        replace_with(&grown);
        let bulk = read_all(&st, &client).await;
        assert_eq!(bulk["incomplete"], true);
        assert_eq!(bulk["marked"], 1);
        assert!(is_read(&st, "w100") && !is_read(&st, "w102"));
        st.store.mark_alert_read("w100", false).unwrap();
        replace_with(&grown);
        let selected = inbox_page(&st, &ticket_client(&[("guild", "100")])).await;
        assert_eq!(selected["verification_pending"], false);
        assert_eq!(alert_ids(&selected), ["w100"]);
        // The next inbox checks 102 too.
        let next_inbox = inbox_page(&st, &client).await;
        assert_eq!(next_inbox["verification_pending"], false);
        assert_eq!(alert_ids(&next_inbox), ["w100", "w102"]);

        // Server 100 is gone. Discord's answer alone doesn't bring it back.
        let scoped = ticket_client(&[("scope", "guild:100")]);
        let missing = read_one(&st, "missing", &scoped).await;
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
        replace_with(&left);
        assert_eq!(read_one(&st, "w100", &scoped).await, missing);
        assert!(!is_read(&st, "w100"));
        replace_with(&left);
        let inbox = inbox_page(&st, &client).await;
        assert_eq!(inbox["alerts"], json!([]));
        assert_eq!(inbox["verification_pending"], false);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// Link Discord user `uid` to account "a". Does nothing if it is linked
    /// already.
    fn add_alert_user(st: &AppState, uid: &str) {
        let mut acct = st.store.get_account("a").unwrap();
        if acct.has_identity("discord", uid) {
            return;
        }
        acct.identities.push(LinkedIdentity {
            provider: "discord".into(),
            provider_user_id: uid.into(),
            username: None,
        });
        st.store.save_account(&acct).unwrap();
    }

    /// Unlink it and free its index. Session "own" stays signed in.
    fn drop_alert_user(st: &AppState, uid: &str) {
        let mut acct = st.store.get_account("a").unwrap();
        acct.identities
            .retain(|i| !(i.provider == "discord" && i.provider_user_id == uid));
        st.store.save_account(&acct).unwrap();
        st.store.clear_identity_index("discord", uid).unwrap();
    }

    #[tokio::test]
    async fn discord_user_linked_during_a_refusal_leaves_the_check_open() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut st, path) = test_dashboard_state();
        let linking = Arc::new(AtomicBool::new(false));
        let absent = Arc::new(AtomicBool::new(false));
        let (live, link_now, no_member) = (st.clone(), linking.clone(), absent.clone());
        let respond = move |path: &str| {
            if path == "/guilds/101/members/73" && link_now.swap(false, Ordering::SeqCst) {
                add_alert_user(&live, "74");
            }
            if path == "/guilds/101/members/74" && no_member.load(Ordering::SeqCst) {
                return StatusCode::NOT_FOUND;
            }
            StatusCode::OK
        };
        // Discord refuses user 73 and would grant user 74.
        let lost = Arc::new(AtomicBool::new(true));
        let server = start_alert_discord(&mut st, &["101"], &lost, respond).await;
        push_warning(&st, "w101", "101", 1);
        let client = ticket_client(&[]);
        let selected = ticket_client(&[("guild", "101")]);
        let scoped = ticket_client(&[("scope", "guild:101")]);

        // Refusing the only linked user is a complete answer.
        let inbox = inbox_page(&st, &client).await;
        assert_eq!(inbox["verification_pending"], false);
        assert_eq!(inbox["alerts"], json!([]));

        // Each request starts with user 73 alone. User 74 is linked while
        // Discord is asked about 73, so the refusal doesn't cover 74.
        let start_with_73 = || {
            add_alert_user(&st, "74");
            drop_alert_user(&st, "74");
            linking.store(true, Ordering::SeqCst);
        };
        for query in [&client, &selected] {
            start_with_73();
            let inbox = inbox_page(&st, query).await;
            assert_eq!(inbox["verification_pending"], true, "{query:?}");
            assert_eq!(inbox["alerts"], json!([]), "{query:?}");
        }
        start_with_73();
        let count = unread_count(&st, &client).await;
        assert_eq!(count["verification_pending"], true);
        assert_eq!(count["unread"], 0);
        start_with_73();
        let bulk = read_all(&st, &client).await;
        assert_eq!(bulk["ok"], false);
        assert_eq!(bulk["incomplete"], true);
        assert_eq!(bulk["marked"], 0);

        // The warning stays hidden, and a team viewer is told to try again.
        start_with_73();
        let missing = read_one(&st, "missing", &scoped).await;
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
        start_with_73();
        assert_eq!(read_one(&st, "w101", &scoped).await, missing);
        seed_ops_team(&st, "101");
        join_ops(&st.store, TeamRole::Viewer);
        start_with_73();
        let (status, _) = read_one(&st, "w101", &scoped).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!is_read(&st, "w101"));

        // Both are linked now, so the next check covers both, granted or not.
        for refused in [false, true] {
            absent.store(refused, Ordering::SeqCst);
            let inbox = inbox_page(&st, &client).await;
            assert_eq!(inbox["verification_pending"], false, "{refused}");
            assert_eq!(inbox["alerts"][0]["can_acknowledge"], !refused);
            let (status, _) = read_one(&st, "w101", &scoped).await;
            let expected = if refused {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::OK
            };
            assert_eq!(status, expected);
            st.store.mark_alert_read("w101", false).unwrap();
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn grant_outlives_a_new_link_but_not_the_unlink_of_its_user() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut st, path) = test_dashboard_state();
        let change = Arc::new(AtomicBool::new(false));
        let unlink = Arc::new(AtomicBool::new(false));
        let (live, change_now, unlinks) = (st.clone(), change.clone(), unlink.clone());
        // While Discord is asked about the first user, link user 74 or unlink
        // the very user it is about to grant.
        let respond = move |path: &str| {
            let Some(uid) = path.strip_prefix("/guilds/101/members/") else {
                return StatusCode::OK;
            };
            if change_now.swap(false, Ordering::SeqCst) {
                if unlinks.load(Ordering::SeqCst) {
                    drop_alert_user(&live, uid);
                } else {
                    add_alert_user(&live, "74");
                }
            }
            StatusCode::OK
        };
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["101"], &lost, respond).await;
        push_warning(&st, "w101", "101", 1);
        let client = ticket_client(&[]);
        let scoped = ticket_client(&[("scope", "guild:101")]);
        // Starts with both users linked if one gets unlinked, else with 73.
        let start = |unlinked: bool| {
            add_alert_user(&st, "73");
            add_alert_user(&st, "74");
            if !unlinked {
                drop_alert_user(&st, "74");
            }
            unlink.store(unlinked, Ordering::SeqCst);
            change.store(true, Ordering::SeqCst);
        };

        // The grant of a user still linked is complete. Without that user it
        // releases nothing, and the other user hasn't been checked.
        for unlinked in [false, true] {
            let rows: &[&str] = if unlinked { &[] } else { &["w101"] };
            start(unlinked);
            let inbox = inbox_page(&st, &client).await;
            assert_eq!(inbox["verification_pending"], unlinked);
            assert_eq!(alert_ids(&inbox), rows);

            start(unlinked);
            let count = unread_count(&st, &client).await;
            assert_eq!(count["verification_pending"], unlinked);
            assert_eq!(count["unread"], rows.len());

            start(unlinked);
            let bulk = read_all(&st, &client).await;
            assert_eq!(bulk["incomplete"], unlinked);
            assert_eq!(bulk["marked"], rows.len());
            assert_eq!(is_read(&st, "w101"), !unlinked);
            st.store.mark_alert_read("w101", false).unwrap();

            start(unlinked);
            let (status, _) = read_one(&st, "w101", &scoped).await;
            let expected = if unlinked {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::OK
            };
            assert_eq!(status, expected);
            assert_eq!(is_read(&st, "w101"), !unlinked);
            st.store.mark_alert_read("w101", false).unwrap();
        }
        seed_ops_team(&st, "101");
        join_ops(&st.store, TeamRole::Viewer);
        start(true);
        let (status, _) = read_one(&st, "w101", &scoped).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!is_read(&st, "w101"));

        // The next request checks the remaining user and gets its grant.
        let inbox = inbox_page(&st, &client).await;
        assert_eq!(inbox["verification_pending"], false);
        assert_eq!(inbox["alerts"][0]["can_acknowledge"], true);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn one_actor_cannot_occupy_all_alert_batches() {
        let bulk = AlertBudget::default();
        let selected = AlertBudget::default();
        let mut held: Vec<_> = (0..3).map(|_| bulk.admit("actor").unwrap()).collect();
        assert!(bulk.admit("actor").is_none());
        assert_eq!(bulk.batches.available_permits(), 5);
        let other = bulk.admit("other").unwrap();
        let scoped = selected.admit("actor").unwrap();
        drop(held.pop());
        assert!(bulk.admit("actor").is_some());
        drop((held, other, scoped));
        assert!(bulk.actors.lock().unwrap().is_empty());
        assert_eq!(bulk.batches.available_permits(), 8);
    }

    #[test]
    fn alert_http_budget_is_shared_bounded_and_expires() {
        let budget = Arc::new(AlertBudget::default());
        let other = Arc::clone(&budget);
        let all: Vec<_> = (0..4).map(|_| budget.reserve("a").unwrap()).collect();
        assert!(other.reserve("b").is_none(), "shared in-flight cap");
        drop(all);
        assert!(other.reserve("a").is_none(), "per-account cap");
        for _ in 0..4 {
            assert!(other.reserve("b").is_some());
        }
        assert!(budget.reserve("c").is_none(), "global rolling cap");
        for (start, _) in budget.recent.lock().unwrap().iter_mut() {
            *start -= std::time::Duration::from_secs(2);
        }
        assert!(other.reserve("a").is_some());
        assert_eq!(budget.recent.lock().unwrap().len(), 1);
    }

    /// Replace only the stored row of session "own". The next request still
    /// refreshes with the cached copy and finds `session` in its last snapshot.
    /// `session` must come from `require_session`: with a display name other than
    /// the account's, that request would try to save it and lose the session.
    fn store_final_session(st: &AppState, session: &Session) {
        let key = session_store_key("own");
        let row = serde_json::to_string(session).unwrap();
        st.store.set_config_blob(&key, &row).unwrap();
    }

    /// The scopes of a page, sorted. Duplicates are kept.
    fn sorted_scopes(page: &Value) -> Vec<&str> {
        let scopes = page["scopes"].as_array().unwrap();
        let mut scopes: Vec<_> = scopes.iter().map(|s| s.as_str().unwrap()).collect();
        scopes.sort_unstable();
        scopes
    }

    #[tokio::test]
    async fn server_filter_keeps_every_scope_of_the_final_session() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "200");
        join_ops(&st.store, TeamRole::Viewer);
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        // Server 200 is in the session's own list and in that of the team.
        let server = start_alert_discord(&mut st, &["100", "101", "200"], &lost, ok).await;
        for (id, guild, time) in [
            ("n101", "101", 6),
            ("n200", "200", 5),
            ("a100", "100", 4),
            ("b100", "100", 3),
            ("c100", "100", 2),
            ("n102", "102", 1),
        ] {
            push_notice(&st, id, guild, time);
        }
        // Every request refreshes with server 101. In its last snapshot that one
        // is gone and server 102 is new.
        let mut last = require_session(&st, &own_headers()).unwrap();
        for guild in &mut last.guilds {
            if guild.id == "101" {
                guild.id = "102".into();
            }
        }
        store_final_session(&st, &last);

        let tickets = ticket_client(&[]);
        let clients: [&[(&str, &str)]; 3] = [&[], &[V2], &tickets];
        // The rows of each page. Those of server 102 weren't loaded.
        let cases: [(Option<&str>, &[&[&str]]); 4] = [
            (None, &[&["n200", "a100"], &["b100", "c100"]]),
            (Some("100"), &[&["a100", "b100"], &["c100"]]),
            (Some("200"), &[&["n200"]]),
            (Some("101"), &[&[]]),
        ];
        for client in clients {
            for (guild, pages) in cases {
                // Only the whole inbox of a client with checks misses a server.
                let open = guild.is_none() && client.contains(&("ticket_alerts", "1"));
                let mut cursor = String::new();
                for (index, rows) in pages.iter().enumerate() {
                    let case = format!("{client:?} {guild:?} {index}");
                    let mut query = client.to_vec();
                    query.push(("after", cursor.as_str()));
                    query.extend(guild.map(|id| ("guild", id)));
                    let page = inbox_page(&st, &query).await;
                    assert_eq!(
                        sorted_scopes(&page),
                        ["account:a", "guild:100", "guild:102", "guild:200"],
                        "{case}"
                    );
                    assert_eq!(alert_ids(&page), *rows, "{case}");
                    let more = index + 1 < pages.len();
                    assert_eq!(page["has_more"], more, "{case}");
                    assert_eq!(page["page_reset"], false, "{case}");
                    assert_eq!(page["verification_pending"], open, "{case}");
                    let next = page["next_cursor"].as_str();
                    assert_eq!(next.is_some(), more, "{case}");
                    cursor = next.unwrap_or_default().to_string();
                }
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn refused_server_leaves_the_scopes_unless_a_team_shows_it() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "101");
        // Discord grants 100 and refuses 101.
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let ok = |_: &str| StatusCode::OK;
        let server = start_alert_discord(&mut st, &["100", "101"], &lost, ok).await;
        push_notice(&st, "n101", "101", 2);
        push_notice(&st, "n100", "100", 1);
        let scopes = ["account:a", "guild:100", "guild:101"];
        let cases: [(Option<&str>, &[&str], bool); 3] = [
            (None, &["n101", "n100"], true),
            (Some("101"), &["n101"], true),
            // Discord is only asked about 100, so 101 stays selectable.
            (Some("100"), &["n100"], false),
        ];

        for viewer in [false, true] {
            if viewer {
                join_ops(&st.store, TeamRole::Viewer);
            }
            for (guild, rows, refused) in cases {
                let filter: Vec<_> = guild.map(|id| ("guild", id)).into_iter().collect();
                // Nothing is checked for an old client, so nothing is refused.
                for (query, checked) in [(ticket_client(&filter), true), (filter, false)] {
                    let case = format!("{viewer} {query:?}");
                    let hidden = usize::from(checked && refused && !viewer);
                    let page = inbox_page(&st, &query).await;
                    let shown = &scopes[..scopes.len() - hidden];
                    assert_eq!(sorted_scopes(&page), shown, "{case}");
                    assert_eq!(alert_ids(&page), &rows[hidden..], "{case}");
                    assert_eq!(page["verification_pending"], false, "{case}");
                }
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn warning_flags_follow_the_servers_of_the_final_session() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        let status = Arc::new(AtomicU16::new(200));
        let current = status.clone();
        let respond = move |_: &str| StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap();
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100"], &lost, respond).await;
        push_warning(&st, "w100", "100", 1);
        let managed = require_session(&st, &own_headers()).unwrap();
        let mut unmanaged = managed.clone();
        unmanaged.guilds.clear();
        let client = ticket_client(&[]);
        let selected = ticket_client(&[("guild", "100")]);

        // The team shows the warning in every case. Only a viewer who manages the
        // server in the final session still has a check to wait for.
        for role in [TeamRole::Viewer, TeamRole::Moderator] {
            join_ops(&st.store, role);
            let moderator = role == TeamRole::Moderator;
            for (code, refreshed, last, unchecked) in [
                (503, &managed, &managed, true),
                // The refresh saw nothing to check.
                (200, &unmanaged, &managed, true),
                (503, &managed, &unmanaged, false),
                (503, &unmanaged, &unmanaged, false),
            ] {
                let retry = unchecked && !moderator;
                status.store(code, Ordering::SeqCst);
                put_session(&st, "own", refreshed.clone());
                store_final_session(&st, last);
                for (query, all) in [(&client, true), (&selected, false)] {
                    let case = format!("{role:?} {code} {unchecked} {all}");
                    let page = inbox_page(&st, query).await;
                    assert_eq!(sorted_scopes(&page), ["account:a", "guild:100"], "{case}");
                    assert_eq!(alert_ids(&page), ["w100"], "{case}");
                    let row = &page["alerts"][0];
                    assert_eq!(row["can_acknowledge"], moderator, "{case}");
                    assert_eq!(row["can_retry_check"], retry, "{case}");
                    assert_eq!(page["verification_pending"], retry, "{case}");
                    assert_eq!(page["can_mark_all"], moderator && all, "{case}");
                }
                // Reading is settled by the role, so the count is complete.
                let count = unread_count(&st, &client).await;
                assert_eq!(count["unread"], 1, "{role:?} {code} {unchecked}");
                assert_eq!(count["verification_pending"], false, "{role:?} {code}");
            }
        }

        // Without a role the server goes with the final session, granted or not.
        st.store.remove_member("ops", "a").unwrap();
        for code in [200, 503] {
            status.store(code, Ordering::SeqCst);
            put_session(&st, "own", managed.clone());
            store_final_session(&st, &unmanaged);
            for query in [&client, &selected] {
                let page = inbox_page(&st, query).await;
                assert_eq!(sorted_scopes(&page), ["account:a"], "{code} {query:?}");
                assert_eq!(page["alerts"], json!([]), "{code} {query:?}");
                assert_eq!(page["can_mark_all"], false, "{code} {query:?}");
                assert_eq!(page["verification_pending"], false, "{code} {query:?}");
            }
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn list_and_count_follow_the_role_stored_after_the_rows_were_loaded() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        type Change = fn(&AppState);
        // What a request of session "own" has before it loads its rows.
        async fn refresh(
            st: &AppState,
            query: AlertQuery,
        ) -> (Session, Vec<String>, AlertAuthority) {
            let headers = own_headers();
            let session = require_session(st, &headers).unwrap();
            let refreshed = verify_and_refresh(st, &headers, &session, None, query, None).await;
            refreshed.unwrap()
        }
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "100");
        let status = Arc::new(AtomicU16::new(200));
        let current = status.clone();
        let respond = move |_: &str| StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap();
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["100"], &lost, respond).await;
        push_warning(&st, "w100", "100", 1);

        let no_role: Change = |st| st.store.remove_member("ops", "a").unwrap();
        let viewer: Change = |st| join_ops(&st.store, TeamRole::Viewer);
        let moderator: Change = |st| join_ops(&st.store, TeamRole::Moderator);
        let other_user: Change = |st| {
            add_alert_user(st, "74");
            drop_alert_user(st, "73");
        };
        // The access at the refresh, Discord's status, what changes once the rows
        // are loaded, whether the list is then open, and the count.
        let steps = [
            // No check was planned for a moderator. A viewer needs one to
            // acknowledge, and someone without a role to see the warning.
            (moderator, 200, viewer, true, (1, false)),
            (moderator, 200, no_role, true, (0, true)),
            // A moderator role settles what Discord left open, a viewer role
            // only who may read.
            (viewer, 503, moderator, false, (1, false)),
            (no_role, 503, moderator, false, (1, false)),
            (no_role, 503, viewer, true, (1, false)),
            // The list has Discord's grant. A viewer's count never asked for it.
            (viewer, 200, no_role, false, (0, true)),
            // The grant of user 73 doesn't cover user 74. Must be the last step.
            (viewer, 200, other_user, true, (1, false)),
        ];
        let headers = own_headers();
        for (step, (before, code, change, open, expected)) in steps.into_iter().enumerate() {
            before(&st);
            status.store(code, Ordering::SeqCst);
            let (session, scopes, mut checks) = refresh(&st, AlertQuery::Inbox).await;
            let (counting, counted, count_checks) = refresh(&st, AlertQuery::Count).await;
            let rows = st.store.scoped_unread(&counted);
            assert_eq!(rows.len(), 1, "step {step}");

            change(&st);
            let list = readable_alert_scopes(&st, &headers, &session, &scopes, None, &mut checks);
            let (listed, missing) = list.unwrap();
            assert_eq!(listed, ["account:a", "guild:100"], "step {step}");
            assert_eq!(missing || !checks.pending.is_empty(), open, "step {step}");
            let count = count_unread(&st, &headers, &counting, &counted, rows, count_checks);
            assert_eq!(count.unwrap(), expected, "step {step}");
        }
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn only_moderators_can_acknowledge_shared_ticket_alerts() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut st, path) = test_dashboard_state();
        let authority = Arc::new(AtomicBool::new(true));
        let roles = authority.clone();
        let http_status = Arc::new(std::sync::atomic::AtomicU16::new(200));
        let member_status = http_status.clone();
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let member_attempts = attempts.clone();
        let router = axum::Router::new()
            .route(
                "/guilds/999123",
                get(|| async {
                    Json(json!({"id":"999123","owner_id":"42","roles":[{"id":"7","permissions":"32"}]}))
                }),
            )
            .route(
                "/guilds/999123/members/73",
                get(move || {
                    member_attempts.fetch_add(1, Ordering::SeqCst);
                    let assigned = roles.load(Ordering::SeqCst);
                    let status = StatusCode::from_u16(member_status.load(Ordering::SeqCst)).unwrap();
                    async move {
                        let roles = if assigned { vec!["7"] } else { vec![] };
                        let body = json!({ "user": { "id": "73" }, "roles": roles });
                        (status, Json(body))
                    }
                }),
            )
            .route(
                "/guilds/:slow",
                get(|| async { std::future::pending::<String>().await }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        st.alert_origin = Some(format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        st.bot_token = "test-only".into();
        let account: Account = serde_json::from_value(json!({
            "id":"a","identities":[{"provider":"discord","provider_user_id":"73"}]
        }))
        .unwrap();
        st.store.save_account(&account).unwrap();
        let s = Session {
            account_id: "a".into(),
            display_name: "u".into(),
            guilds: vec![GuildInfo {
                id: "999123".into(),
                name: "G1".into(),
                icon: None,
            }],
            expires_unix: i64::MAX,
            impersonator_id: None,
            impersonator_name: None,
            impersonation_via: None,
            guilds_refreshed_unix: 0,
        };
        // A selected server with no alerts must still be checked. A temporary
        // failure gives the same retry UI with or without a hidden ticket.
        put_session(&st, "empty-alerts", s.clone());
        let mut empty_headers = HeaderMap::new();
        empty_headers.insert(header::COOKIE, "session=empty-alerts".parse().unwrap());
        http_status.store(503, Ordering::SeqCst);
        let selected = || tickets_query(&[("guild", "999123")]);
        let empty = list_alerts(State(st.clone()), empty_headers.clone(), selected())
            .await
            .unwrap()
            .0;
        assert_eq!(empty["verification_pending"], true);
        assert_eq!(empty["alerts"], json!([]));
        let ineligible = list_alerts(
            State(st.clone()),
            empty_headers.clone(),
            tickets_query(&[("guild", "123456")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(ineligible["verification_pending"], false);
        http_status.store(200, Ordering::SeqCst);
        // This fixture replays many polling intervals without wall-clock delay.
        // Production caps are exercised separately and on live handlers below.
        st.alert_budget = Arc::new(AlertBudget::new(192, 96));
        st.scoped_budget = Arc::new(AlertBudget::new(192, 96));
        // Snapshot two runs on the same guild with a stale session. Even
        // the empty case must pay the identical Discord verification cost
        // and report the same unfinished check. Both run while Discord fails.
        let check_plan = |state: AppState, headers: HeaderMap| {
            let attempts = attempts.clone();
            async move {
                let start = attempts.load(Ordering::SeqCst);
                let mut hits = vec![];
                let result = list_alerts(State(state.clone()), headers.clone(), tickets_query(&[]))
                    .await
                    .unwrap()
                    .0;
                assert!(!result["alerts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["kind"] == "ticket_category_unconfirmed"));
                assert_eq!(result["verification_pending"], true);
                hits.push(attempts.load(Ordering::SeqCst) - start);
                let count =
                    alerts_unread_count(State(state.clone()), headers.clone(), tickets_query(&[]))
                        .await
                        .unwrap()
                        .0;
                assert_eq!(count["unread"], 0);
                assert_eq!(count["verification_pending"], true);
                hits.push(attempts.load(Ordering::SeqCst) - start);
                let bulk = alerts_read_all(State(state), headers, tickets_query(&[]))
                    .await
                    .unwrap()
                    .0;
                assert_eq!(bulk["marked"], 0);
                assert_eq!(bulk["incomplete"], true);
                hits.push(attempts.load(Ordering::SeqCst) - start);
                hits
            }
        };
        http_status.store(503, Ordering::SeqCst);
        let empty_plan = check_plan(st.clone(), empty_headers).await;
        assert_eq!(empty_plan, [1, 2, 3]);
        http_status.store(200, Ordering::SeqCst);
        st.store
            .create_team("ops", "Operators", "owner", 1)
            .unwrap();
        st.store
            .add_member(&crate::store::TeamMember {
                team_id: "ops".into(),
                account_id: s.account_id.clone(),
                role: TeamRole::Viewer,
                added_unix: 2,
                added_by: "owner".into(),
            })
            .unwrap();
        st.store
            .claim_guild(&GuildClaim {
                guild: "999123".into(),
                team_id: "ops".into(),
                name: "Test".into(),
                icon: None,
                platform: "discord".into(),
                claimed_by: "owner".into(),
                claimed_unix: 3,
            })
            .unwrap();
        let alert = Alert {
            id: "shared".into(),
            created_unix: 3,
            scope: "guild:999123".into(),
            severity: "warn".into(),
            kind: "ticket_category_unconfirmed".into(),
            title: "Check placement".into(),
            body: String::new(),
            href: String::new(),
            read: false,
            meta: serde_json::json!({}),
        };
        st.store.push_alert(&alert).unwrap();
        let scopes = alert_scopes_for_session(&st, &s);
        assert!(scopes.contains(&alert.scope));
        // A non-responsive guild must not consume the healthy guild's deadline.
        let mut many = s.clone();
        let mut targets = vec![alert.scope.clone()];
        for id in std::iter::once(123).chain(999200..999239) {
            many.guilds.push(GuildInfo {
                id: id.to_string(),
                name: "slow".into(),
                icon: None,
            });
            targets.push(format!("guild:{id}"));
        }
        let live = tokio::time::timeout(
            std::time::Duration::from_secs(7),
            verify_alert_servers(&st, &many, targets, AlertQuery::Acknowledge, None),
        )
        .await
        .expect("a Discord outage must not serialize all 40 timeouts");
        assert_eq!(live.granted.get("999123").map(String::as_str), Some("73"));
        assert_eq!(live.granted.len(), 1);
        assert_eq!(live.pending.len(), 40);

        // A healthy guild behind two entire stalled batches still gets
        // its own fresh permission check when staff select the warning.
        let mut delayed = s.clone();
        for id in 100..108 {
            delayed.guilds.push(GuildInfo {
                id: id.to_string(),
                name: "unavailable".into(),
                icon: None,
            });
            let mut blocked = alert.clone();
            blocked.scope = format!("guild:{id}");
            blocked.id = format!("slow-{id}");
            blocked.created_unix = 1;
            st.store.push_alert(&blocked).unwrap();
        }
        put_session(&st, "delayed", delayed);
        let mut slow_headers = HeaderMap::new();
        slow_headers.insert(header::COOKIE, "session=delayed".parse().unwrap());
        let inbox = list_alerts(State(st.clone()), slow_headers.clone(), tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(inbox["verification_pending"], true);
        assert_eq!(inbox["alerts"][0]["id"], "shared");
        assert_eq!(inbox["alerts"][0]["can_acknowledge"], false);
        assert_eq!(inbox["alerts"][0]["can_retry_check"], true);
        assert_eq!(inbox["can_mark_all"], false);
        // The global list has more than a page of newer messages. A scoped
        // lookup must still reach a healthy server, even without a team role.
        for i in 0..101 {
            let mut item = alert.clone();
            item.id = format!("new-{i}");
            item.created_unix = 10 + i;
            item.read = true;
            item.kind = "notice".into();
            st.store.push_alert(&item).unwrap();
        }
        st.store.remove_member("ops", "a").unwrap();
        let page = |cursor: &str| {
            list_alerts(
                State(st.clone()),
                slow_headers.clone(),
                tickets_query(&[("guild", "999123"), ("after", cursor), ("limit", "100")]),
            )
        };
        let latest = page("").await.unwrap().0;
        assert_eq!(latest["has_more"], true);
        assert_eq!(latest["alerts"].as_array().unwrap().len(), 100);
        let older = page(latest["next_cursor"].as_str().unwrap())
            .await
            .unwrap()
            .0;
        assert_eq!(older["has_more"], false);
        assert_eq!(older["alerts"][1]["id"], "shared");
        // An open pre-deploy client sends only timestamp:id. It gets the last
        // ordinary message, but not the warning after it.
        let legacy = list_alerts(
            State(st.clone()),
            slow_headers.clone(),
            Query(HashMap::from([
                ("guild".into(), "999123".into()),
                ("after".into(), "11:new-1".into()),
                ("limit".into(), "100".into()),
            ])),
        )
        .await
        .unwrap()
        .0;
        assert_ne!(legacy["page_reset"], true);
        assert_eq!(alert_ids(&legacy), ["new-0"]);
        assert_eq!(older["alerts"][1]["can_acknowledge"], true);
        assert_eq!(older["can_mark_all"], false);
        // The second rotation reaches the healthy server, independently
        // of the read flags on the other servers.
        for id in 100..108 {
            st.store
                .mark_alert_read(&format!("slow-{id}"), true)
                .unwrap();
        }
        let priority = list_alerts(State(st.clone()), slow_headers.clone(), tickets_query(&[]))
            .await
            .unwrap()
            .0;
        assert_eq!(priority["can_mark_all"], true);
        assert_eq!(priority["verification_start"], 1);
        // The stalled servers stay open, whatever their rows look like.
        assert_eq!(priority["verification_pending"], true);
        let start = priority["verification_start"].to_string();
        // An independent acknowledgement rotation starting at zero would
        // miss the last (healthy) server behind two stalled batches.
        let outcome = alerts_read_all(
            State(st.clone()),
            slow_headers.clone(),
            tickets_query(&[("start", start.as_str())]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(outcome["marked"], 1);
        assert_eq!(outcome["incomplete"], true);
        assert!(st.store.get_alert("shared").unwrap().read);
        st.store.mark_alert_read("shared", false).unwrap();
        st.store.mark_alert_read("slow-100", false).unwrap();
        let scoped = alert_mark_read(
            State(st.clone()),
            slow_headers.clone(),
            Path("shared".into()),
            tickets_query(&[("scope", "guild:999123")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(scoped["ok"], true);
        assert!(st.store.get_alert("shared").unwrap().read);
        assert!(!st.store.get_alert("slow-100").unwrap().read);
        st.store.mark_alert_read("shared", false).unwrap();
        put_session(&st, "revoked", s.clone());
        // Use the ordinary session for the rest of the access checks. Move
        // the fixture warning ahead of the read-only pagination fixtures.
        let mut alert = alert;
        alert.created_unix = 300;
        st.store.push_alert(&alert).unwrap();
        let mut headers_for_test = HeaderMap::new();
        headers_for_test.insert(header::COOKIE, "session=revoked".parse().unwrap());
        let mut limited = st.clone();
        limited.alert_budget = Arc::new(AlertBudget::default());
        limited.scoped_budget = Arc::new(AlertBudget::default());
        // Keep all queue slots occupied so no check can be admitted.
        let _full = limited.alert_budget.batches.try_acquire_many(8).unwrap();
        let _scoped_full = limited.scoped_budget.batches.try_acquire_many(8).unwrap();
        let denied = list_alerts(State(limited.clone()), headers_for_test.clone(), selected())
            .await
            .unwrap()
            .0;
        assert_eq!(denied["verification_pending"], true);
        assert!(!denied["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == "shared"));
        let uncounted = alerts_unread_count(
            State(limited.clone()),
            headers_for_test.clone(),
            tickets_query(&[]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(uncounted["unread"], 0);
        assert_eq!(uncounted["verification_pending"], true);
        // Without a team role an open check must not confirm that it exists.
        assert_eq!(
            alert_mark_read(
                State(limited.clone()),
                headers_for_test.clone(),
                Path("shared".into()),
                tickets_query(&[("scope", "guild:999123")])
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::NOT_FOUND
        );
        let incomplete = alerts_read_all(
            State(limited.clone()),
            headers_for_test.clone(),
            tickets_query(&[]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(incomplete["marked"], 0);
        assert_eq!(incomplete["incomplete"], true);
        assert_eq!(incomplete["ok"], false);
        assert!(!st.store.get_alert("shared").unwrap().read);
        http_status.store(503, Ordering::SeqCst);
        assert_eq!(
            check_plan(st.clone(), headers_for_test.clone()).await,
            empty_plan
        );
        // Hidden warning is newer than all 101 notices. The restricted
        // cursor must never skip it when access returns on page two.
        let restricted = page("").await.unwrap().0;
        assert_eq!(restricted["verification_pending"], true);
        let old_page = restricted["next_cursor"].as_str().unwrap();
        assert_eq!(
            page(old_page).await.unwrap().0["alerts"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        http_status.store(200, Ordering::SeqCst);
        let restored = page(old_page).await.unwrap().0;
        assert_eq!(restored["page_reset"], true);
        assert_eq!(restored["alerts"][0]["id"], "shared");
        assert_eq!(restored["verification_pending"], false);
        http_status.store(503, Ordering::SeqCst);
        let hidden = list_alerts(State(st.clone()), headers_for_test.clone(), selected())
            .await
            .unwrap()
            .0;
        assert_eq!(
            hidden["verification_pending"],
            empty["verification_pending"]
        );
        assert!(!hidden["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == "shared"));
        http_status.store(200, Ordering::SeqCst);
        let revoked = || {
            list_alerts(
                State(st.clone()),
                headers_for_test.clone(),
                tickets_query(&[("limit", "200")]),
            )
        };
        // Removing the team role leaves only live Discord rights. A stale
        // session, timeout or lost membership cannot expose even a read alert.
        let count = || {
            alerts_unread_count(
                State(st.clone()),
                headers_for_test.clone(),
                tickets_query(&[]),
            )
        };
        assert_eq!(count().await.unwrap().0["unread"], 1);
        let first = list_alerts(
            State(st.clone()),
            headers_for_test.clone(),
            tickets_query(&[("limit", "1")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(first["alerts"][0]["id"], "shared");
        let cursor = first["next_cursor"].as_str().unwrap();
        for code in [404, 503, 200] {
            http_status.store(code, Ordering::SeqCst);
            authority.store(false, Ordering::SeqCst);
            // Only the outage leaves the check open. The others are answers.
            let pending = code == 503;
            let counted = count().await.unwrap().0;
            assert_eq!(counted["unread"], 0);
            assert_eq!(counted["verification_pending"], pending);
            let second = list_alerts(
                State(st.clone()),
                headers_for_test.clone(),
                tickets_query(&[("after", cursor), ("limit", "1")]),
            )
            .await
            .unwrap()
            .0;
            assert_eq!(second["page_reset"], true);
            // A refusal hides the ordinary notices of this server as well. That
            // leaves no boundary, so the next request starts from the top.
            let rows: &[&str] = if pending { &["new-100"] } else { &[] };
            assert_eq!(alert_ids(&second), rows);
            assert_eq!(second["next_cursor"].is_string(), pending);
            let boundary = second["next_cursor"].as_str().unwrap_or_default();
            authority.store(true, Ordering::SeqCst);
            http_status.store(200, Ordering::SeqCst);
            let restored_all = list_alerts(
                State(st.clone()),
                headers_for_test.clone(),
                tickets_query(&[("after", boundary), ("limit", "1")]),
            )
            .await
            .unwrap()
            .0;
            assert_eq!(restored_all["page_reset"], pending);
            assert_eq!(restored_all["alerts"][0]["id"], "shared");
            http_status.store(code, Ordering::SeqCst);
            authority.store(false, Ordering::SeqCst);
            assert_eq!(second["verification_pending"], pending);
            for read in [false, true] {
                st.store.mark_alert_read("shared", read).unwrap();
                let result = revoked().await.unwrap().0;
                assert_eq!(result["verification_pending"], pending);
                assert!(!result["alerts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["id"] == "shared"));
                assert_eq!(result["can_mark_all"], false);
            }
            st.store.mark_alert_read("shared", false).unwrap();
        }
        st.store
            .add_member(&crate::store::TeamMember {
                team_id: "ops".into(),
                account_id: s.account_id.clone(),
                role: TeamRole::Viewer,
                added_unix: 2,
                added_by: "owner".into(),
            })
            .unwrap();
        assert_eq!(count().await.unwrap().0["unread"], 1);
        assert_eq!(
            revoked().await.unwrap().0["alerts"][0]["can_acknowledge"],
            false
        );
        authority.store(true, Ordering::SeqCst);
        // Keep this session and its team role fixed across Discord revocation.
        assert!(s.manages("999123"));
        put_session(&st, "alert-check", s.clone());
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, "session=alert-check".parse().unwrap());
        let list = || list_alerts(State(st.clone()), headers.clone(), tickets_query(&[]));
        let one = || {
            let id = Path("shared".into());
            let query = tickets_query(&[("scope", "guild:999123")]);
            alert_mark_read(State(st.clone()), headers.clone(), id, query)
        };
        let all = || alerts_read_all(State(st.clone()), headers.clone(), tickets_query(&[]));
        assert_eq!(
            list().await.unwrap().0["alerts"][0]["can_acknowledge"],
            true
        );
        assert_eq!(one().await.unwrap().0["ok"], true);
        st.store.mark_alert_read("shared", false).unwrap();
        assert_eq!(all().await.unwrap().0["marked"], 1);
        st.store.mark_alert_read("shared", false).unwrap();
        for status in [429, 503] {
            http_status.store(status, Ordering::SeqCst);
            let retry = list().await.unwrap().0;
            assert_eq!(retry["alerts"][0]["can_acknowledge"], false);
            assert_eq!(retry["alerts"][0]["can_retry_check"], true);
            assert_eq!(retry["can_mark_all"], false);
            assert_eq!(one().await.unwrap_err().0, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(all().await.unwrap().0["marked"], 0);
            assert!(!st.store.get_alert("shared").unwrap().read);
            http_status.store(200, Ordering::SeqCst);
            assert_eq!(one().await.unwrap().0["ok"], true);
            assert!(st.store.get_alert("shared").unwrap().read);
            st.store.mark_alert_read("shared", false).unwrap();
        }
        http_status.store(404, Ordering::SeqCst);
        assert_eq!(one().await.unwrap_err().0, StatusCode::FORBIDDEN);
        assert_eq!(
            list().await.unwrap().0["alerts"][0]["can_retry_check"],
            false
        );
        http_status.store(200, Ordering::SeqCst);
        authority.store(false, Ordering::SeqCst);
        assert_eq!(
            list().await.unwrap().0["alerts"][0]["can_acknowledge"],
            false
        );
        assert_eq!(
            list().await.unwrap().0["alerts"][0]["can_retry_check"],
            false
        );
        assert_eq!(one().await.unwrap_err().0, StatusCode::FORBIDDEN);
        assert_eq!(all().await.unwrap().0["marked"], 0);
        assert_eq!(list().await.unwrap().0["can_mark_all"], false);
        let mut older = alert.clone();
        older.id = "older".into();
        older.kind = "notice".into();
        older.created_unix = 1;
        st.store.push_alert(&older).unwrap();
        let head = list_alerts(
            State(st.clone()),
            headers.clone(),
            tickets_query(&[("limit", "1")]),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(head["alerts"].as_array().unwrap().len(), 1);
        assert_eq!(head["alerts"][0]["can_acknowledge"], false);
        assert_eq!(head["can_mark_all"], true);
        assert_eq!(all().await.unwrap().0["marked"], 1);
        assert!(st.store.get_alert("older").unwrap().read);
        assert!(!st.store.get_alert("shared").unwrap().read);
        server.abort();
        st.store
            .set_member_role("ops", "a", TeamRole::Moderator)
            .unwrap();
        assert_eq!(
            list().await.unwrap().0["alerts"][0]["can_acknowledge"],
            true
        );
        assert_eq!(one().await.unwrap().0["ok"], true);
        st.store.mark_alert_read("shared", false).unwrap();
        assert_eq!(all().await.unwrap().0["marked"], 1);
        assert!(st.store.get_alert("shared").unwrap().read);
        drop(st);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn session_manage_gate() {
        let s = Session {
            account_id: "a".into(),
            display_name: "u".into(),
            guilds: vec![GuildInfo {
                id: "g1".into(),
                name: "G1".into(),
                icon: None,
            }],
            expires_unix: i64::MAX,
            impersonator_id: None,
            impersonator_name: None,
            impersonation_via: None,
            guilds_refreshed_unix: 0,
        };
        assert!(s.manages("g1"));
        assert!(!s.manages("g2"));
    }

    #[test]
    fn access_union_preserves_platform_admin_and_adds_team_roles() {
        use Access::{Moderate, Read, Write};
        // UNCLAIMED (None): today's path exactly — platform-admin gets both, else nothing.
        assert!(access_decision(true, None, Read) && access_decision(true, None, Write));
        assert!(access_decision(true, None, Moderate));
        assert!(!access_decision(false, None, Read) && !access_decision(false, None, Write));
        // CLAIMED + not a member (Some(None)): a platform-admin is NEVER fenced out…
        assert!(
            access_decision(true, Some(None), Read) && access_decision(true, Some(None), Write)
        );
        // …but a non-member with no platform right gets nothing.
        assert!(
            !access_decision(false, Some(None), Read) && !access_decision(false, Some(None), Write)
        );
        // CLAIMED + Viewer: read-only.
        assert!(access_decision(false, Some(Some(TeamRole::Viewer)), Read));
        assert!(!access_decision(false, Some(Some(TeamRole::Viewer)), Write));
        assert!(!access_decision(
            false,
            Some(Some(TeamRole::Viewer)),
            Moderate
        ));
        // CLAIMED + Moderator: read + moderate, no config write.
        assert!(access_decision(
            false,
            Some(Some(TeamRole::Moderator)),
            Read
        ));
        assert!(access_decision(
            false,
            Some(Some(TeamRole::Moderator)),
            Moderate
        ));
        assert!(!access_decision(
            false,
            Some(Some(TeamRole::Moderator)),
            Write
        ));
        // CLAIMED + Admin / Owner: read + write + moderate.
        for r in [TeamRole::Admin, TeamRole::Owner] {
            assert!(access_decision(false, Some(Some(r)), Read));
            assert!(access_decision(false, Some(Some(r)), Write));
            assert!(access_decision(false, Some(Some(r)), Moderate));
        }
    }

    #[test]
    fn slack_platform_admin_gates() {
        // Unknown workspace → never
        assert!(!slack_platform_admin(false, true, true, true));
        // Known + operator
        assert!(slack_platform_admin(true, true, false, false));
        // Known + team edit
        assert!(slack_platform_admin(true, false, true, false));
        // Known + manages other servers
        assert!(slack_platform_admin(true, false, false, true));
        // Known but no rights
        assert!(!slack_platform_admin(true, false, false, false));
    }

    #[test]
    fn password_hash_verifies_and_rejects() {
        let h = hash_password("correct horse battery staple").expect("hashes");
        assert!(h.starts_with("$argon2"), "argon2 PHC string");
        assert!(verify_password("correct horse battery staple", &h));
        assert!(!verify_password("wrong password", &h));
        assert!(!verify_password(
            "correct horse battery staple",
            "not-a-hash"
        ));
    }

    #[test]
    fn tg_login_accepts_valid_and_rejects_tampered_stale_or_wrong_token() {
        let token = "123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11";
        let now = 1_700_000_000i64;
        let mut p = HashMap::new();
        p.insert("id".to_string(), "42".to_string());
        p.insert("first_name".to_string(), "Ann".to_string());
        p.insert("username".to_string(), "ann".to_string());
        p.insert("auth_date".to_string(), now.to_string());
        // Sign exactly as Telegram does, to prove our verifier is spec-shaped.
        let mut fields: Vec<(&String, &String)> = p.iter().collect();
        fields.sort_by(|a, b| a.0.cmp(b.0));
        let dc = fields
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");
        let secret = Sha256::digest(token.as_bytes());
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&secret).unwrap();
        mac.update(dc.as_bytes());
        let hash: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        p.insert("hash".to_string(), hash);

        assert_eq!(
            verify_tg_login(&p, token, now + 10),
            Some(42),
            "a valid payload authenticates"
        );
        let mut tampered = p.clone();
        tampered.insert("id".to_string(), "999".to_string());
        assert_eq!(
            verify_tg_login(&tampered, token, now + 10),
            None,
            "tampering breaks the hash"
        );
        assert_eq!(
            verify_tg_login(&p, token, now + TG_LOGIN_MAX_AGE_SECS + 1),
            None,
            "stale login is rejected"
        );
        assert_eq!(
            verify_tg_login(&p, "999:WRONG-TOKEN", now + 10),
            None,
            "wrong bot token is rejected"
        );
    }

    #[test]
    fn hex_decode_roundtrips_and_rejects_bad() {
        assert_eq!(hex_decode("00ff10"), Some(vec![0x00, 0xff, 0x10]));
        assert_eq!(hex_decode("ABCD"), Some(vec![0xab, 0xcd]), "uppercase");
        assert_eq!(hex_decode("abc"), None, "odd length");
        assert_eq!(hex_decode("zz"), None, "non-hex");
        // A multi-byte UTF-8 input must NOT panic on a non-char boundary — this
        // reaches hex_decode via the unauthenticated /api/tg-callback `hash`.
        assert_eq!(
            hex_decode("aéx"),
            None,
            "non-ascii → None, never a slice panic"
        );
        assert_eq!(
            hex_decode("é"),
            None,
            "2-byte char, even byte-len, still None"
        );
    }

    #[test]
    fn tampered_non_ascii_hash_is_rejected_not_panicking() {
        // verify_tg_login must return None (not panic) for a non-hex, non-ascii hash.
        let mut p = HashMap::new();
        p.insert("id".to_string(), "42".to_string());
        p.insert("auth_date".to_string(), "1700000000".to_string());
        p.insert("hash".to_string(), "aéx".to_string());
        assert_eq!(verify_tg_login(&p, "sometoken", 1_700_000_050), None);
    }

    /// Claim `guild` for team "ops" as session "own".
    async fn claim_for_ops(st: &AppState, guild: &str) -> StatusCode {
        let guild = guild.to_string();
        let (team, body) = (Path("ops".to_string()), Json(ClaimBody { guild }));
        match claim_guild(State(st.clone()), own_headers(), team, body).await {
            Ok(_) => StatusCode::OK,
            Err((status, _)) => status,
        }
    }

    #[tokio::test]
    async fn discord_claim_needs_a_live_right_besides_the_snapshot() {
        use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "900");
        join_ops(&st.store, TeamRole::Admin);
        let status = Arc::new(AtomicU16::new(503));
        let current = status.clone();
        let respond = move |_: &str| StatusCode::from_u16(current.load(Ordering::SeqCst)).unwrap();
        let lost = Arc::new(AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["101", "tg:-5"], &lost, respond).await;

        // The session lists server 101 every time and the team role is enough.
        // An outage, a server without the bot and a lost right still refuse.
        for (code, denied, expected) in [
            (503, false, StatusCode::SERVICE_UNAVAILABLE),
            (404, false, StatusCode::FORBIDDEN),
            (200, true, StatusCode::FORBIDDEN),
        ] {
            status.store(code, Ordering::SeqCst);
            lost.store(denied, Ordering::SeqCst);
            assert_eq!(claim_for_ops(&st, "101").await, expected, "{code}");
            assert!(st.store.team_for_guild("101").is_none(), "{code}");
        }

        lost.store(false, Ordering::SeqCst);
        assert_eq!(claim_for_ops(&st, "101").await, StatusCode::OK);
        let claim = st.store.team_for_guild("101").unwrap();
        assert_eq!(claim.team_id, "ops");
        assert_eq!(claim.claimed_by, "a");

        // Neither a second claim nor a Telegram group depends on Discord.
        status.store(503, Ordering::SeqCst);
        assert_eq!(claim_for_ops(&st, "101").await, StatusCode::CONFLICT);
        assert_eq!(claim_for_ops(&st, "tg:-5").await, StatusCode::OK);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn discord_claim_fails_if_access_ends_during_the_check() {
        fn set_disabled(st: &AppState, disabled: bool) {
            let mut acct = st.store.get_account("a").unwrap();
            acct.disabled = disabled;
            st.store.save_account(&acct).unwrap();
        }
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "900");
        let step = Arc::new(Mutex::new(""));
        let (live, next) = (st.clone(), step.clone());
        // Discord grants the right each time, but something else ends first.
        let respond = move |_: &str| {
            let change = std::mem::take(&mut *next.lock().unwrap());
            match change {
                "role" => join_ops(&live.store, TeamRole::Moderator),
                "server" => {
                    let mut session = require_session(&live, &own_headers()).unwrap();
                    session.guilds.clear();
                    put_session(&live, "own", session);
                }
                "identity" => drop_alert_user(&live, "73"),
                "account" => set_disabled(&live, true),
                _ => {}
            }
            StatusCode::OK
        };
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["101"], &lost, respond).await;
        let session = require_session(&st, &own_headers()).unwrap();
        add_alert_user(&st, "74");
        for change in ["role", "server", "identity", "account"] {
            join_ops(&st.store, TeamRole::Admin);
            put_session(&st, "own", session.clone());
            *step.lock().unwrap() = change;
            let status = claim_for_ops(&st, "101").await;
            assert_ne!(status, StatusCode::OK, "{change}");
            assert!(step.lock().unwrap().is_empty(), "{change} didn't happen");
            assert!(st.store.team_for_guild("101").is_none(), "{change}");
        }

        // The same claim goes through once nothing changes during the check.
        set_disabled(&st, false);
        put_session(&st, "own", session);
        assert_eq!(claim_for_ops(&st, "101").await, StatusCode::OK);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    /// Add the accounts that can act for account "a": "owner" holds team "ops",
    /// "operator" runs the instance.
    fn seed_claim_actors(st: &mut AppState) {
        st.config = Arc::new(BotConfig {
            owner_ids: vec!["90".into()],
            ..Default::default()
        });
        for (id, uid) in [("owner", "80"), ("operator", "90")] {
            let account: Account = serde_json::from_value(json!({
                "id":id,"identities":[{"provider":"discord","provider_user_id":uid}]
            }))
            .unwrap();
            st.store.save_account(&account).unwrap();
        }
    }

    /// Let `actor` act for account "a" in session "own" from now on.
    fn delegate_claim_session(st: &AppState, actor: &str, via: &str) {
        let mut session = require_session(st, &own_headers()).unwrap();
        session.impersonator_id = Some(actor.to_string());
        session.impersonation_via = Some(via.to_string());
        put_session(st, "own", session);
    }

    #[tokio::test]
    async fn delegated_session_claims_chats_and_workspaces_but_no_discord_server() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "900");
        join_ops(&st.store, TeamRole::Admin);
        seed_claim_actors(&mut st);
        for workspace in ["T1", "T2", "T3"] {
            st.store.record_slack_team(workspace, "Test", 1).unwrap();
        }
        let reads = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = reads.clone();
        let record = move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            StatusCode::OK
        };
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guilds = ["101", "tg:-1", "tg:-2", "tg:-3"];
        let server = start_alert_discord(&mut st, &guilds, &lost, record).await;
        let direct = require_session(&st, &own_headers()).unwrap();

        // Both delegations are valid, account "a" may claim for the team and
        // Discord would confirm its right. It isn't even asked.
        for (actor, via, others) in [
            ("owner", "team", ["tg:-1", "slack:T1"]),
            ("operator", "operator", ["tg:-2", "slack:T2"]),
        ] {
            delegate_claim_session(&st, actor, via);
            let guild = "101".to_string();
            let (tid, claim) = (Path("ops".to_string()), Json(ClaimBody { guild }));
            let result = claim_guild(State(st.clone()), own_headers(), tid, claim).await;
            let (code, Json(answer)) = result.unwrap_err();
            assert_eq!(code, StatusCode::FORBIDDEN, "{via}");
            assert_eq!(answer["error"], CLAIM_IMPERSONATED, "{via}");
            assert!(st.store.team_for_guild("101").is_none(), "{via}");
            for guild in others {
                let status = claim_for_ops(&st, guild).await;
                assert_eq!(status, StatusCode::OK, "{via} {guild}");
            }
            assert!(reads.lock().unwrap().is_empty(), "{via}");
        }

        // Signed in itself, the same account gets all three.
        put_session(&st, "own", direct);
        for guild in ["tg:-3", "slack:T3", "101"] {
            let status = claim_for_ops(&st, guild).await;
            assert_eq!(status, StatusCode::OK, "{guild}");
        }
        let check = ["/guilds/101", "/guilds/101/members/73"];
        assert_eq!(*reads.lock().unwrap(), check);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn discord_claim_fails_if_the_session_is_delegated_during_the_check() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "900");
        join_ops(&st.store, TeamRole::Admin);
        seed_claim_actors(&mut st);
        // Account, role, server list and Discord right all stay the same.
        let live = st.clone();
        let respond = move |_: &str| {
            delegate_claim_session(&live, "owner", "team");
            StatusCode::OK
        };
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = start_alert_discord(&mut st, &["101"], &lost, respond).await;
        let direct = require_session(&st, &own_headers()).unwrap();
        assert!(!direct.is_impersonating());

        // The request passes the check before Discord, the commit refuses it.
        assert_eq!(claim_for_ops(&st, "101").await, StatusCode::FORBIDDEN);
        let current = require_session(&st, &own_headers()).unwrap();
        assert!(current.is_impersonating());
        assert!(st.store.team_for_guild("101").is_none());
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    const CLAIM_IMPERSONATED: &str = "not available while impersonating — stop first";
    const MISSING_ACCESS_BODY: &str = r#"{"message":"Missing Access","code":50001}"#;
    const CLAIM_ADD_BOT: &str =
        "The bot needs access to this Discord server before you can claim it.";
    const CLAIM_RETRY: &str = "Discord access could not be verified. Please try again.";
    const CLAIM_NO_RIGHT: &str =
        "you need the Manage Server permission on Discord to claim this server";

    /// Error answers from Discord as status and raw body, then the status and
    /// message a claim ends with.
    const DISCORD_ERRORS: [(u16, &str, u16, &str); 8] = [
        (403, MISSING_ACCESS_BODY, 403, CLAIM_ADD_BOT),
        // Another permission, no code, Cloudflare's page, a body cut off, none.
        (403, r#"{"code":50013}"#, 503, CLAIM_RETRY),
        (403, r#"{"message":"50001"}"#, 503, CLAIM_RETRY),
        (403, "<html>error code: 50001</html>", 503, CLAIM_RETRY),
        (403, r#"{"code":50001"#, 503, CLAIM_RETRY),
        (403, "", 503, CLAIM_RETRY),
        // The code alone says nothing, it needs the 403.
        (404, MISSING_ACCESS_BODY, 403, CLAIM_NO_RIGHT),
        (503, MISSING_ACCESS_BODY, 503, CLAIM_RETRY),
    ];

    /// The path that fails, with its status and raw body.
    type DiscordFailure = Arc<Mutex<(&'static str, u16, &'static str)>>;

    /// [`start_alert_discord`] for server 101, where user 73 has the right. Only
    /// the path in `failure` answers with the error given there.
    async fn start_failing_discord(
        st: &mut AppState,
        failure: &DiscordFailure,
    ) -> tokio::task::JoinHandle<()> {
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = |_: &str| StatusCode::OK;
        // Keep its account, session and budgets, but not its fixed bodies.
        start_alert_discord(st, &["101"], &lost, ok).await.abort();
        let failure = failure.clone();
        let router = axum::Router::new().fallback(move |uri: Uri| {
            let (path, status, body) = *failure.lock().unwrap();
            let answer = if uri.path() == path {
                (StatusCode::from_u16(status).unwrap(), body).into_response()
            } else if let Some(user) = uri.path().split('/').nth(4) {
                Json(json!({"user":{"id":user},"roles":["7"]})).into_response()
            } else {
                let roles = json!([{"id":"7","permissions":"32"}]);
                Json(json!({"id":"101","owner_id":"42","roles":roles})).into_response()
            };
            async move { answer }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        st.alert_origin = Some(format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() })
    }

    #[tokio::test]
    async fn only_403_with_code_50001_marks_a_server_as_missing_bot_access() {
        let (mut st, path) = test_dashboard_state();
        let failure: DiscordFailure = Arc::new(Mutex::new(("", 0, "")));
        let server = start_failing_discord(&mut st, &failure).await;
        let session = require_session(&st, &own_headers()).unwrap();
        let check = || {
            let scopes = vec!["guild:101".to_string()];
            verify_alert_servers(&st, &session, scopes, AlertQuery::Scoped, None)
        };

        for failing in ["/guilds/101", "/guilds/101/members/73"] {
            for (status, body, _, message) in DISCORD_ERRORS {
                *failure.lock().unwrap() = (failing, status, body);
                let verified = check().await;
                let case = format!("{failing} {status} {body}");
                // The raw ID, without the prefix of the scope.
                let marked = verified.bot_missing_access.contains("101");
                assert_eq!(marked, message == CLAIM_ADD_BOT, "{case}");
                assert!(verified.granted.is_empty(), "{case}");
                // Only 404 is an answer about the user. All others stay open.
                let open = verified.pending.contains("101");
                assert_eq!(open, status != 404, "{case}");
            }
        }

        // Nothing is remembered: the next check grants the right again.
        *failure.lock().unwrap() = ("", 0, "");
        let verified = check().await;
        assert!(verified.bot_missing_access.is_empty());
        assert!(verified.pending.is_empty());
        assert_eq!(verified.granted.get("101").map(String::as_str), Some("73"));
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn claim_names_missing_bot_access_and_keeps_other_errors_apart() {
        let (mut st, path) = test_dashboard_state();
        seed_ops_team(&st, "900");
        join_ops(&st.store, TeamRole::Admin);
        let failure: DiscordFailure = Arc::new(Mutex::new(("", 0, "")));
        let server = start_failing_discord(&mut st, &failure).await;

        for failing in ["/guilds/101", "/guilds/101/members/73"] {
            for (status, body, expected, message) in DISCORD_ERRORS {
                *failure.lock().unwrap() = (failing, status, body);
                let guild = "101".to_string();
                let (team, claim) = (Path("ops".to_string()), Json(ClaimBody { guild }));
                let result = claim_guild(State(st.clone()), own_headers(), team, claim).await;
                let (code, Json(answer)) = result.unwrap_err();
                let case = format!("{failing} {status} {body}");
                assert_eq!(code.as_u16(), expected, "{case}");
                assert_eq!(answer["error"], message, "{case}");
                assert!(st.store.team_for_guild("101").is_none(), "{case}");
            }
        }

        // With the bot back on the server the same claim goes through.
        *failure.lock().unwrap() = ("", 0, "");
        assert_eq!(claim_for_ops(&st, "101").await, StatusCode::OK);
        server.abort();
        drop(st);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn stalled_403_body_ends_as_a_retryable_error() {
        let router = axum::Router::new().fallback(|| async {
            let body = futures_util::stream::pending::<Result<String, std::io::Error>>();
            (StatusCode::FORBIDDEN, axum::body::Body::from_stream(body))
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let read = discord_get_url(&http, &url, "Bot test-only");
        let result = tokio::time::timeout(std::time::Duration::from_secs(5), read)
            .await
            .expect("the read has its own limit");
        assert!(matches!(result, Err(DiscordReadError::Unavailable)));
        server.abort();
    }
}
