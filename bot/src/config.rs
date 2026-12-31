//! Bootstrap configuration (`config.toml`) — only what's needed to START the
//! bot. The day-to-day moderation settings live in the store and are edited at
//! runtime via slash commands.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct BotConfig {
    /// Bot token. Prefer the `DISCORD_TOKEN` env var; optional in the file.
    #[serde(default)]
    pub token: Option<String>,
    /// The guild the bot operates in (slash commands register here).
    #[serde(default)]
    pub guild_id: String,
    /// User IDs allowed to run admin commands, in addition to anyone with the
    /// Manage Server permission.
    #[serde(default)]
    pub owner_ids: Vec<String>,
    /// Path to the embedded database file (created on first run).
    #[serde(default = "default_db_path")]
    pub db_path: String,
    /// Optional web dashboard. Off unless `[dashboard]` is present and enabled.
    #[serde(default)]
    pub dashboard: DashboardConfig,
    /// Optional Telegram transport (assistant skills over private chats). Off
    /// unless `[telegram]` is enabled and its token env var is set.
    #[serde(default)]
    pub telegram: TelegramConfig,
    /// Optional Slack transport (Events API + workspace moderation). Off unless
    /// `[slack]` is enabled and bot token + signing secret env vars are set.
    #[serde(default)]
    pub slack: SlackConfig,
    /// Backend/AI integration (`/ask` `/models` `/link` `/balance`). The
    /// historical section name `[airforce]` still parses via the alias.
    #[serde(default, alias = "airforce")]
    pub integration: IntegrationConfig,
    /// External operator-dashboard panels (Plan 11). Empty by default = off.
    #[serde(default)]
    pub panels: Vec<PanelConfig>,
}

/// Telegram bootstrap settings. The token is read from the env var named by
/// `token_env` — never from the file.
#[derive(Debug, Clone, Deserialize)]
pub struct TelegramConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_tg_token_env")]
    pub token_env: String,
}

fn default_tg_token_env() -> String {
    "TELEGRAM_BOT_TOKEN".to_string()
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token_env: default_tg_token_env(),
        }
    }
}

/// Slack transport bootstrap. Tokens come from env vars (names below), never
/// from the file.
#[derive(Debug, Clone, Deserialize)]
pub struct SlackConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Env var name of the Bot User OAuth Token (`xoxb-…`).
    #[serde(default = "default_slack_bot_token_env")]
    pub bot_token_env: String,
    /// Env var name of the Signing Secret (HTTP Events / slash / interactivity).
    #[serde(default = "default_slack_signing_env")]
    pub signing_secret_env: String,
    /// Optional App-Level Token (`xapp-…`) for **Socket Mode** (no public URL).
    /// When set, a WebSocket client is started in addition to HTTP routes.
    #[serde(default = "default_slack_app_token_env")]
    pub app_token_env: String,
    /// HTTP bind for Slack routes when the dashboard is **not** running.
    #[serde(default = "default_slack_bind")]
    pub bind: String,
}

fn default_slack_bot_token_env() -> String {
    "SLACK_BOT_TOKEN".to_string()
}
fn default_slack_signing_env() -> String {
    "SLACK_SIGNING_SECRET".to_string()
}
fn default_slack_app_token_env() -> String {
    "SLACK_APP_TOKEN".to_string()
}
fn default_slack_bind() -> String {
    "127.0.0.1:8091".to_string()
}

impl Default for SlackConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token_env: default_slack_bot_token_env(),
            signing_secret_env: default_slack_signing_env(),
            app_token_env: default_slack_app_token_env(),
            bind: default_slack_bind(),
        }
    }
}

/// Resolved Slack secrets for the runtime.
#[derive(Debug, Clone)]
pub struct SlackSecrets {
    pub bot_token: String,
    pub signing_secret: String,
    /// Present when Socket Mode should run.
    pub app_token: Option<String>,
    /// Extra workspace installs: `team_id` → bot token (`xoxb-…`).
    /// From env `SLACK_EXTRA_BOT_TOKENS` as `T1:xoxb-…,T2:xoxb-…` or `T1=xoxb-…`.
    pub team_tokens: std::collections::HashMap<String, String>,
}

/// Parse multi-workspace bot tokens from env (one Slack app, many installs).
/// Accepts `T01=xoxb-…`, `T01:xoxb-…`, comma/newline/semicolon separated.
pub fn parse_slack_extra_bot_tokens(raw: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for part in raw.split([',', '\n', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (team, token) = if let Some((a, b)) = part.split_once('=') {
            (a.trim().to_string(), b.trim().to_string())
        } else if let Some((t, rest)) = part.split_once(":xoxb-") {
            (t.trim().to_string(), format!("xoxb-{rest}"))
        } else if let Some((a, b)) = part.split_once(':') {
            if a.starts_with('T') {
                (a.trim().to_string(), b.trim().to_string())
            } else {
                continue;
            }
        } else {
            continue;
        };
        if !team.is_empty() && !token.is_empty() {
            map.insert(team, token);
        }
    }
    map
}

impl SlackConfig {
    /// Resolve bot token + signing secret (+ optional app token) from the environment.
    pub fn resolve_secrets(&self) -> Result<SlackSecrets, String> {
        let bot_token = std::env::var(&self.bot_token_env)
            .ok()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| format!("${} is not set", self.bot_token_env))?;
        let signing_secret = std::env::var(&self.signing_secret_env)
            .ok()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| format!("${} is not set", self.signing_secret_env))?;
        let app_token = std::env::var(&self.app_token_env)
            .ok()
            .filter(|t| !t.trim().is_empty());
        let team_tokens = std::env::var("SLACK_EXTRA_BOT_TOKENS")
            .ok()
            .map(|s| parse_slack_extra_bot_tokens(&s))
            .unwrap_or_default();
        Ok(SlackSecrets {
            bot_token,
            signing_secret,
            app_token,
            team_tokens,
        })
    }
}

/// The backend/AI **integration** the assistant skills talk to — product-agnostic:
/// `airforce` is one preset, not a hard dependency. Credentials come from env
/// vars only (config holds env-var NAMES): the var named by `api_key_env` gates
/// `/ask` + `/models` (same key the AI moderation uses); the var named by
/// `bridge_secret_env` gates `/link` + `/balance` (an HMAC account-bridge).
/// Either may be absent — the corresponding skills then simply don't exist, so a
/// generic buyer who configures neither gets a pure moderation bot.
///
/// The TOML section is `[integration]`; the historical name `[airforce]` still
/// parses (a `serde(alias)` on the field), so an existing config is untouched.
#[derive(Debug, Clone, Deserialize)]
pub struct IntegrationConfig {
    /// Preset label — documentation/branding only (`"airforce"` | `"generic"`).
    #[allow(dead_code)] // surfaced in docs/UI in a later step
    #[serde(default = "default_preset")]
    pub preset: String,
    /// OpenAI-compatible base URL without a trailing slash and WITHOUT `/v1`
    /// (paths are appended explicitly: `/v1/chat/completions`, `/api/bot/…`).
    #[serde(default = "default_integration_base_url")]
    pub base_url: String,
    /// Env var NAME holding the LLM key. Defaults to the historical
    /// `AIRFORCE_API_KEY` so existing `.env`s keep working.
    #[serde(default = "default_api_key_env")]
    pub api_key_env: String,
    /// Env var NAME of the account-bridge HMAC secret; empty = account skills off.
    #[serde(default)]
    pub bridge_secret_env: String,
    /// Model `/ask` uses.
    #[serde(default = "default_ask_model")]
    pub default_model: String,
    /// Product-neutral word for the balance concept in `/balance` (e.g. "balance",
    /// "credits"). Surfaced through `AccountBackend::labels()`.
    #[serde(default = "default_balance_word")]
    pub balance_word: String,
    /// Currency symbol/prefix for `/balance` display.
    #[serde(default = "default_currency")]
    pub currency: String,
}

fn default_preset() -> String {
    "airforce".to_string()
}
fn default_integration_base_url() -> String {
    "https://api.airforce".to_string()
}
fn default_api_key_env() -> String {
    "AIRFORCE_API_KEY".to_string()
}
fn default_ask_model() -> String {
    "gpt-4o-mini".to_string()
}
fn default_balance_word() -> String {
    "balance".to_string()
}
fn default_currency() -> String {
    "$".to_string()
}

impl Default for IntegrationConfig {
    fn default() -> Self {
        Self {
            preset: default_preset(),
            base_url: default_integration_base_url(),
            api_key_env: default_api_key_env(),
            bridge_secret_env: String::new(),
            default_model: default_ask_model(),
            balance_word: default_balance_word(),
            currency: default_currency(),
        }
    }
}

/// How an external operator-dashboard [`PanelConfig`] surfaces its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelKind {
    /// The bot proxies the endpoint server-side (secret injected from env) and
    /// the dashboard tabulates the JSON.
    Api,
    /// The dashboard embeds the URL in a sandboxed `<iframe>`.
    Iframe,
}

/// One external panel shown in the operator dashboard (Plan 11). The URL/host is
/// fixed here in config and never comes from the client — so the API-proxy is
/// SSRF-safe by construction (the browser only ever names a panel `id`).
#[derive(Debug, Clone, Deserialize)]
pub struct PanelConfig {
    /// Unique slug (`[a-z0-9_-]`, 1..=40) → the `#admin` sub-tab + `:id` segment.
    pub id: String,
    pub title: String,
    pub kind: PanelKind,
    /// Absolute URL. `api`: proxied server-side. `iframe`: embedded in the browser.
    #[serde(default)]
    pub url: String,
    /// `api` only: `GET` (default) or `POST` (POST is a documented later axis).
    #[serde(default = "default_panel_method")]
    pub method: String,
    /// `api` only: env var NAME of the secret; attached server-side ONLY.
    #[serde(default)]
    pub auth_env: String,
    /// `bearer` (default; `Authorization: Bearer <v>`), `header`, or `none`.
    #[serde(default = "default_auth_scheme")]
    pub auth_scheme: String,
    /// Header name when `auth_scheme = "header"`.
    #[serde(default = "default_auth_header")]
    pub auth_header: String,
    /// JSON pointer to the array to tabulate; else body-if-array / data|rows|items.
    #[serde(default)]
    pub row_path: String,
    /// Optional column order/selection; else inferred from the first row's keys.
    #[serde(default)]
    pub columns: Vec<String>,
    /// Query keys the operator may forward (host + path stay fixed).
    #[serde(default)]
    pub query_allow: Vec<String>,
    /// Per-request timeout (ms), clamped 1..=15000.
    #[serde(default = "default_panel_timeout_ms")]
    pub timeout_ms: u64,
    /// Response body cap (bytes), clamped 1KiB..=2MiB.
    #[serde(default = "default_panel_max_bytes")]
    pub max_bytes: usize,
    /// Permit http/loopback/private hosts (on-box dashboards). Default false.
    #[serde(default)]
    pub allow_private: bool,
    /// `iframe` only: override the default sandbox token set.
    #[serde(default)]
    pub sandbox: Option<String>,
}

fn default_panel_method() -> String {
    "GET".to_string()
}
fn default_auth_scheme() -> String {
    "bearer".to_string()
}
fn default_auth_header() -> String {
    "Authorization".to_string()
}
fn default_panel_timeout_ms() -> u64 {
    5000
}
fn default_panel_max_bytes() -> usize {
    262_144
}

/// Web-dashboard bootstrap settings. The dashboard is a small HTTP service run
/// inside the bot process (sharing the same store); it stays OFF unless this is
/// enabled and the Discord OAuth credentials are filled in.
#[derive(Debug, Clone, Deserialize)]
pub struct DashboardConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Address to bind the HTTP server to.
    #[serde(default = "default_bind")]
    pub bind: String,
    /// Public base URL the dashboard is reached at (used to build the OAuth
    /// redirect, e.g. `https://mod.example.com`). No trailing slash.
    #[serde(default)]
    pub base_url: String,
    /// Discord application OAuth2 client id + secret (Dev Portal → OAuth2). The
    /// `<base_url>/api/callback` redirect must be registered there too.
    #[serde(default)]
    pub oauth_client_id: String,
    #[serde(default)]
    pub oauth_client_secret: String,
}

fn default_db_path() -> String {
    "modbot.redb".to_string()
}

fn default_bind() -> String {
    "127.0.0.1:8080".to_string()
}

impl Default for DashboardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: default_bind(),
            base_url: String::new(),
            oauth_client_id: String::new(),
            oauth_client_secret: String::new(),
        }
    }
}

impl DashboardConfig {
    /// True when the dashboard is enabled and has a base URL (needed for the
    /// Telegram Login Widget redirect + secure cookies). Telegram login works
    /// with just the bot token, so Discord OAuth is **optional** — it lights up
    /// only when its credentials are also present (see [`Self::discord_ready`]
    /// and the dashboard's `/api/pubconfig`).
    pub fn is_ready(&self) -> bool {
        self.enabled && !self.base_url.trim().is_empty()
    }

    /// Whether Discord OAuth login is configured (both client id and secret).
    pub fn discord_ready(&self) -> bool {
        !self.oauth_client_id.trim().is_empty() && !self.oauth_client_secret.trim().is_empty()
    }
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            token: None,
            guild_id: String::new(),
            owner_ids: Vec::new(),
            db_path: default_db_path(),
            dashboard: DashboardConfig::default(),
            telegram: TelegramConfig::default(),
            slack: SlackConfig::default(),
            integration: IntegrationConfig::default(),
            panels: Vec::new(),
        }
    }
}

impl BotConfig {
    /// Load and parse `config.toml` at `path`.
    pub fn load(path: &str) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
        toml::from_str(&raw).map_err(|e| format!("parse {path}: {e}"))
    }

    /// Resolve the token: the `DISCORD_TOKEN` env var wins, else the config
    /// `token`. Errors if neither is set.
    pub fn resolve_token(&self) -> Result<String, String> {
        if let Ok(t) = std::env::var("DISCORD_TOKEN") {
            if !t.trim().is_empty() {
                return Ok(t);
            }
        }
        self.token
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "no bot token: set the DISCORD_TOKEN env var or `token` in config.toml".to_string()
            })
    }

    /// Is `user_id` an explicitly-listed owner? (Manage-Server holders are
    /// authorised separately, at the gateway, where the permission is known.)
    pub fn is_owner(&self, user_id: &str) -> bool {
        self.owner_ids.iter().any(|o| o == user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_extra_slack_tokens() {
        let m = parse_slack_extra_bot_tokens("T1=xoxb-aaa,T2:xoxb-bbb\nT3=xoxb-ccc");
        assert_eq!(m.get("T1").map(|s| s.as_str()), Some("xoxb-aaa"));
        assert_eq!(m.get("T2").map(|s| s.as_str()), Some("xoxb-bbb"));
        assert_eq!(m.get("T3").map(|s| s.as_str()), Some("xoxb-ccc"));
    }

    #[test]
    fn parses_minimal_toml_with_defaults() {
        let c: BotConfig = toml::from_str(r#"guild_id = "123""#).unwrap();
        assert_eq!(c.guild_id, "123");
        assert_eq!(c.db_path, "modbot.redb");
        assert!(c.owner_ids.is_empty());
        assert!(c.token.is_none());
    }

    #[test]
    fn parses_telegram_and_integration_sections() {
        let c: BotConfig = toml::from_str(
            r#"
guild_id = "123"

[telegram]
enabled = true

[integration]
base_url = "https://dev.example"
bridge_secret_env = "MY_SECRET"
default_model = "some-model"
"#,
        )
        .unwrap();
        assert!(c.telegram.enabled);
        assert_eq!(c.telegram.token_env, "TELEGRAM_BOT_TOKEN");
        assert_eq!(c.integration.base_url, "https://dev.example");
        assert_eq!(c.integration.bridge_secret_env, "MY_SECRET");
        assert_eq!(c.integration.default_model, "some-model");
        // api_key_env keeps the historical default so existing .env's keep working
        assert_eq!(c.integration.api_key_env, "AIRFORCE_API_KEY");
        // absent sections stay off / defaulted
        let d: BotConfig = toml::from_str(r#"guild_id = "1""#).unwrap();
        assert!(!d.telegram.enabled);
        assert!(d.integration.bridge_secret_env.is_empty());
        assert_eq!(d.integration.base_url, "https://api.airforce");
        assert!(d.panels.is_empty());
    }

    #[test]
    fn legacy_airforce_section_still_parses_identically_to_integration() {
        // BACK-COMPAT: the running box uses `[airforce]`. The alias must map it to
        // `integration` with identical values, so the live bot is untouched.
        let legacy = r#"
guild_id = "1"
[airforce]
base_url = "https://api.airforce"
bridge_secret_env = "AIRFORCE_BRIDGE_SECRET"
default_model = "gpt-4o-mini"
"#;
        let renamed = legacy.replace("[airforce]", "[integration]");
        let a: BotConfig = toml::from_str(legacy).unwrap();
        let b: BotConfig = toml::from_str(&renamed).unwrap();
        assert_eq!(a.integration.base_url, b.integration.base_url);
        assert_eq!(a.integration.bridge_secret_env, "AIRFORCE_BRIDGE_SECRET");
        assert_eq!(
            a.integration.bridge_secret_env,
            b.integration.bridge_secret_env
        );
        assert_eq!(a.integration.default_model, b.integration.default_model);
        assert_eq!(a.integration.api_key_env, "AIRFORCE_API_KEY");
    }

    #[test]
    fn parses_external_panels() {
        let c: BotConfig = toml::from_str(
            r#"
guild_id = "1"
[[panels]]
id = "tickets"
title = "Support tickets"
kind = "api"
url = "https://support.example.com/api/tickets"
auth_env = "TICKET_TOKEN"

[[panels]]
id = "status"
title = "Status"
kind = "iframe"
url = "https://status.example"
"#,
        )
        .unwrap();
        assert_eq!(c.panels.len(), 2);
        assert_eq!(c.panels[0].kind, PanelKind::Api);
        assert_eq!(c.panels[0].method, "GET"); // defaulted
        assert_eq!(c.panels[0].auth_scheme, "bearer");
        assert_eq!(c.panels[0].timeout_ms, 5000);
        assert_eq!(c.panels[1].kind, PanelKind::Iframe);
    }

    #[test]
    fn owner_check() {
        let c = BotConfig {
            owner_ids: vec!["1".into()],
            ..Default::default()
        };
        assert!(c.is_owner("1"));
        assert!(!c.is_owner("2"));
    }
}
