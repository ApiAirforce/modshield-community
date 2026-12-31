//! Backend clients for the assistant skills — the product-agnostic
//! **integration** layer. `airforce` is one preset, not a dependency.
//!
//! Two separate credentials, two separate clients:
//!
//! * [`BackendApi`] — the owner's **LLM key** (from the env var named by
//!   `integration.api_key_env`) for OpenAI-compatible calls: `/ask` chat
//!   completions and the `/models` list. Works against any OpenAI-compatible
//!   endpoint, so a buyer points it at their own provider.
//! * [`AirforceBridge`] — the **airforce preset's** [`AccountBackend`] adapter:
//!   an HMAC shared secret against the backend's bot-bridge (`/api/bot/*`) for
//!   `/link` (deep-link verify) and `/balance`. The raw JSON body is signed with
//!   HMAC-SHA256 and sent as `X-Airforce-Signature: sha256=<hex>` — the scheme
//!   that backend verifies.
//!
//! [`AccountBackend`] is the pluggable boundary: a different product implements
//! the same two calls and `/link` + `/balance` work unchanged. With no backend
//! configured they simply don't exist, and the bot is a pure moderation bot.
//!
//! Neither credential ever appears in config.toml — only env var NAMES do.

use std::time::Duration;

use hmac::{Hmac, Mac};
use serenity::async_trait;
use sha2::Sha256;

use crate::config::IntegrationConfig;

/// Hex HMAC-SHA256 of `body` under `secret` (the bridge signature format).
pub fn sign_body(secret: &[u8], body: &[u8]) -> String {
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("hmac accepts any key length");
    mac.update(body);
    let out = mac.finalize().into_bytes();
    out.iter().map(|b| format!("{b:02x}")).collect()
}

// ── OpenAI-compatible API (owner's key) ─────────────────────────────────────

pub struct BackendApi {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    default_model: String,
}

impl BackendApi {
    /// Build from `[integration]` config + the LLM key in the env var named by
    /// `integration.api_key_env` (default `AIRFORCE_API_KEY`). `None` when the key
    /// is absent — then `/ask` + `/models` simply aren't registered.
    pub fn from_env(cfg: &IntegrationConfig) -> Option<Self> {
        let api_key = std::env::var(&cfg.api_key_env)
            .ok()
            .filter(|k| !k.trim().is_empty())?;
        let base_url = cfg.base_url.trim().trim_end_matches('/');
        if base_url.is_empty() {
            return None;
        }
        Some(Self {
            http: reqwest::Client::builder().build().ok()?,
            base_url: base_url.to_string(),
            api_key,
            default_model: cfg.default_model.clone(),
        })
    }

    /// One-shot chat completion with the configured default model.
    pub async fn ask(&self, prompt: &str) -> Result<String, String> {
        let body = serde_json::json!({
            "model": self.default_model,
            "messages": [{"role": "user", "content": prompt}],
        });
        let resp = self
            .http
            .post(format!("{}/v1/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
            .timeout(Duration::from_secs(60))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = resp.status();
        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("bad response: {e}"))?;
        if !status.is_success() {
            let msg = val
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("upstream error");
            return Err(format!("{status}: {msg}"));
        }
        val.pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "empty completion".to_string())
    }

    /// Model ids from `/v1/models`.
    pub async fn models(&self) -> Result<Vec<String>, String> {
        let resp = self
            .http
            .get(format!("{}/v1/models", self.base_url))
            .bearer_auth(&self.api_key)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("upstream returned {}", resp.status()));
        }
        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("bad response: {e}"))?;
        let ids = val
            .pointer("/data")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(ids)
    }

    pub fn default_model(&self) -> &str {
        &self.default_model
    }
}

// ── AccountBackend: the pluggable /link + /balance boundary ─────────────────

/// Successful deep-link verification (the backend echoes the linked account).
pub struct LinkedAccount {
    pub username: String,
}

/// The linked account's snapshot for `/balance`.
pub struct AccountInfo {
    pub username: String,
    pub plan: String,
    /// Minor units (cents); rendered as `/100`.
    pub balance_cents: i64,
}

/// Product-neutral wording for `/balance`, so the skill never hardcodes a brand's
/// vocabulary ("balance" vs "credits", "$" vs "€").
#[derive(Clone)]
pub struct AccountLabels {
    pub balance_word: String,
    pub currency: String,
}

/// What `/link` + `/balance` need from ANY product backend. Implement this (and
/// wire it in `main.rs`) to point the account skills at your own API — the skills
/// themselves stay unchanged. [`AirforceBridge`] is the reference implementation.
#[async_trait]
pub trait AccountBackend: Send + Sync {
    /// Complete a deep-link verification: the user pasted a token, we know their
    /// platform address; the backend flips the identity to verified.
    async fn verify_link(
        &self,
        channel: &str,
        token: &str,
        address: &str,
        display: Option<&str>,
    ) -> Result<LinkedAccount, String>;

    /// The account linked to this (channel, address), if verified.
    async fn account_info(&self, channel: &str, address: &str) -> Result<AccountInfo, String>;

    /// How to word the balance in replies.
    fn labels(&self) -> &AccountLabels;
}

/// The **airforce preset's** account backend: an HMAC-signed bot-bridge client.
pub struct AirforceBridge {
    http: reqwest::Client,
    base_url: String,
    secret: Vec<u8>,
    labels: AccountLabels,
}

impl AirforceBridge {
    /// Build from `[integration]` config; the secret comes from the env var named
    /// by `bridge_secret_env`. `None` disables the account skills entirely — which
    /// is what a generic buyer who configures no backend gets.
    pub fn from_config(cfg: &IntegrationConfig) -> Option<Self> {
        let env_name = cfg.bridge_secret_env.trim();
        if env_name.is_empty() {
            return None;
        }
        let secret = std::env::var(env_name)
            .ok()
            .filter(|s| !s.trim().is_empty())?;
        let base_url = cfg.base_url.trim().trim_end_matches('/');
        if base_url.is_empty() {
            return None;
        }
        Some(Self {
            http: reqwest::Client::builder().build().ok()?,
            base_url: base_url.to_string(),
            secret: secret.into_bytes(),
            labels: AccountLabels {
                balance_word: cfg.balance_word.clone(),
                currency: cfg.currency.clone(),
            },
        })
    }

    /// POST a signed JSON body to a bridge path; returns the parsed JSON on 2xx,
    /// or the backend's `error` string.
    async fn post_signed(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let raw = serde_json::to_string(body).map_err(|e| format!("encode: {e}"))?;
        let sig = sign_body(&self.secret, raw.as_bytes());
        let resp = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header("Content-Type", "application/json")
            .header("X-Airforce-Signature", format!("sha256={sig}"))
            .timeout(Duration::from_secs(15))
            .body(raw)
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = resp.status();
        let val: serde_json::Value = resp
            .json()
            .await
            .unwrap_or_else(|_| serde_json::json!({"error": format!("HTTP {status}")}));
        if status.is_success() {
            Ok(val)
        } else {
            Err(val
                .get("error")
                .and_then(|e| e.as_str())
                .unwrap_or("bridge error")
                .to_string())
        }
    }
}

#[async_trait]
impl AccountBackend for AirforceBridge {
    /// The user pasted/tapped a link token and we know their platform address —
    /// the backend flips the identity to verified and stores the address.
    async fn verify_link(
        &self,
        channel: &str,
        token: &str,
        address: &str,
        display: Option<&str>,
    ) -> Result<LinkedAccount, String> {
        let body = serde_json::json!({
            "channel": channel,
            "token": token,
            "address": address,
            "display": display,
        });
        let val = self
            .post_signed("/api/bot/notify/verify-complete", &body)
            .await?;
        Ok(LinkedAccount {
            username: val
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or("(unknown)")
                .to_string(),
        })
    }

    async fn account_info(&self, channel: &str, address: &str) -> Result<AccountInfo, String> {
        let body = serde_json::json!({"channel": channel, "address": address});
        let val = self.post_signed("/api/bot/user-info", &body).await?;
        Ok(AccountInfo {
            username: val
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or("(unknown)")
                .to_string(),
            plan: val
                .get("plan")
                .and_then(|v| v.as_str())
                .unwrap_or("free")
                .to_string(),
            balance_cents: val
                .get("balance_cents")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
        })
    }

    fn labels(&self) -> &AccountLabels {
        &self.labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4231 test case 2 — locks the exact signature format the backend
    /// verifies (hex HMAC-SHA256 over the raw body).
    #[test]
    fn hmac_sha256_matches_rfc4231_vector() {
        let sig = sign_body(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            sig,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }
}
