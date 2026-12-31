//! Outbound messaging ports — **provider-agnostic** SMS (and shared types).
//!
//! # Design
//!
//! Host code (dashboard lead reply, future alerts) depends only on
//! [`SmsGateway`], never on Twilio/Vonage/etc. concrete types.
//!
//! ```text
//!   admin_lead_message  ──►  Arc<dyn SmsGateway>  ──►  Twilio | Vonage | HttpWebhook | Null
//! ```
//!
//! Selection is **env-driven** at boot (`SMS_PROVIDER=…`). Switching providers is
//! a config change + restart, not a code change. Adding a provider = one new
//! struct + one arm in [`build_sms_gateway`].
//!
//! Email stays on the existing `Mailer` trait in `dashboard.rs` (same idea:
//! trait + env factory). A future refactor can move both under this module.
//!
//! # Env
//!
//! | Var | Purpose |
//! |-----|---------|
//! | `SMS_PROVIDER` | `off` (default) · `twilio` · `vonage` · `http` |
//! | `TWILIO_ACCOUNT_SID` / `TWILIO_AUTH_TOKEN` / `TWILIO_FROM` | Twilio |
//! | `VONAGE_API_KEY` / `VONAGE_API_SECRET` / `VONAGE_FROM` | Vonage (Nexmo) |
//! | `SMS_HTTP_URL` | Generic POST JSON webhook |
//! | `SMS_HTTP_BEARER` | Optional `Authorization: Bearer …` for `http` |
//! | `SMS_HTTP_FROM` | Optional from identity in JSON body |
//! | `SMS_DEFAULT_FROM` | Fallback from for providers that need it |

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

/// What the host wants to send — no provider fields.
#[derive(Debug, Clone)]
pub struct SmsRequest {
    /// E.164 preferred (`+4917…`).
    pub to: String,
    pub body: String,
    /// Optional from override; providers fall back to their env default.
    pub from: Option<String>,
}

/// Provider-neutral success receipt (stored on LeadMessage.provider_id).
#[derive(Debug, Clone)]
pub struct SmsReceipt {
    /// Opaque id from the vendor (Twilio SID, Vonage message-id, HTTP response id…).
    pub provider_message_id: String,
    /// Stable name: `twilio`, `vonage`, `http`, `null`.
    pub provider: String,
}

/// Port: send one SMS. Implementations must not panic; return `Err` on failure.
#[async_trait]
pub trait SmsGateway: Send + Sync {
    /// Short stable id for logs/UI (`twilio`, `vonage`, `http`, `null`).
    fn provider_id(&self) -> &'static str;

    /// Whether real sends are configured (UI can hide SMS if false).
    fn enabled(&self) -> bool {
        self.provider_id() != "null"
    }

    async fn send_sms(&self, req: &SmsRequest) -> Result<SmsReceipt, String>;
}

// ── Null (default) ───────────────────────────────────────────────────────────

pub(crate) struct NullSms;

#[async_trait]
impl SmsGateway for NullSms {
    fn provider_id(&self) -> &'static str {
        "null"
    }

    async fn send_sms(&self, _req: &SmsRequest) -> Result<SmsReceipt, String> {
        Err("SMS is not configured (set SMS_PROVIDER=twilio|vonage|http and credentials)".into())
    }
}

// ── Twilio ───────────────────────────────────────────────────────────────────

struct TwilioSms {
    account_sid: String,
    auth_token: String,
    from: String,
    http: reqwest::Client,
}

impl TwilioSms {
    fn from_env() -> Result<Self, String> {
        let get = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("${k} is required for SMS_PROVIDER=twilio"))
        };
        Ok(Self {
            account_sid: get("TWILIO_ACCOUNT_SID")?,
            auth_token: get("TWILIO_AUTH_TOKEN")?,
            from: get("TWILIO_FROM")
                .or_else(|_| get("SMS_DEFAULT_FROM"))
                .map_err(|_| "TWILIO_FROM or SMS_DEFAULT_FROM required".to_string())?,
            http: reqwest::Client::new(),
        })
    }
}

#[async_trait]
impl SmsGateway for TwilioSms {
    fn provider_id(&self) -> &'static str {
        "twilio"
    }

    async fn send_sms(&self, req: &SmsRequest) -> Result<SmsReceipt, String> {
        let to = normalize_e164(&req.to)?;
        let from = req
            .from
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.from);
        let url = format!(
            "https://api.twilio.com/2010-04-01/Accounts/{}/Messages.json",
            self.account_sid
        );
        let res = self
            .http
            .post(&url)
            .basic_auth(&self.account_sid, Some(&self.auth_token))
            .form(&[
                ("To", to.as_str()),
                ("From", from),
                ("Body", req.body.as_str()),
            ])
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| format!("twilio transport: {e}"))?;
        let status = res.status();
        let v: Value = res.json().await.map_err(|e| format!("twilio body: {e}"))?;
        if !status.is_success() {
            let err = v
                .get("message")
                .and_then(|m| m.as_str())
                .or_else(|| v.get("error_message").and_then(|m| m.as_str()))
                .unwrap_or("twilio error");
            return Err(format!("twilio HTTP {status}: {err}"));
        }
        let sid = v
            .get("sid")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        Ok(SmsReceipt {
            provider_message_id: sid,
            provider: "twilio".into(),
        })
    }
}

// ── Vonage (Nexmo) ───────────────────────────────────────────────────────────

struct VonageSms {
    api_key: String,
    api_secret: String,
    from: String,
    http: reqwest::Client,
}

impl VonageSms {
    fn from_env() -> Result<Self, String> {
        let get = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("${k} is required for SMS_PROVIDER=vonage"))
        };
        Ok(Self {
            api_key: get("VONAGE_API_KEY")?,
            api_secret: get("VONAGE_API_SECRET")?,
            from: get("VONAGE_FROM")
                .or_else(|_| get("SMS_DEFAULT_FROM"))
                .map_err(|_| "VONAGE_FROM or SMS_DEFAULT_FROM required".to_string())?,
            http: reqwest::Client::new(),
        })
    }
}

#[async_trait]
impl SmsGateway for VonageSms {
    fn provider_id(&self) -> &'static str {
        "vonage"
    }

    async fn send_sms(&self, req: &SmsRequest) -> Result<SmsReceipt, String> {
        let to = normalize_e164(&req.to)?;
        // Vonage often wants digits without +
        let to_digits: String = to.chars().filter(|c| c.is_ascii_digit()).collect();
        let from = req
            .from
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.from);
        let res = self
            .http
            .post("https://rest.nexmo.com/sms/json")
            .json(&json!({
                "api_key": self.api_key,
                "api_secret": self.api_secret,
                "to": to_digits,
                "from": from,
                "text": req.body,
            }))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| format!("vonage transport: {e}"))?;
        let v: Value = res.json().await.map_err(|e| format!("vonage body: {e}"))?;
        let msg = v.pointer("/messages/0").cloned().unwrap_or(Value::Null);
        let status = msg.get("status").and_then(|s| s.as_str()).unwrap_or("?");
        if status != "0" {
            let err = msg
                .get("error-text")
                .and_then(|e| e.as_str())
                .unwrap_or("vonage error");
            return Err(format!("vonage status {status}: {err}"));
        }
        let id = msg
            .get("message-id")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        Ok(SmsReceipt {
            provider_message_id: id,
            provider: "vonage".into(),
        })
    }
}

// ── Generic HTTP webhook (escape hatch for any vendor / internal relay) ──────
//
// POST JSON: { "to", "body", "from"?, "provider": "http" }
// Success: 2xx; optional JSON { "id": "…" } for provider_message_id.

struct HttpWebhookSms {
    url: String,
    bearer: Option<String>,
    from: Option<String>,
    http: reqwest::Client,
}

impl HttpWebhookSms {
    fn from_env() -> Result<Self, String> {
        let url = std::env::var("SMS_HTTP_URL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "$SMS_HTTP_URL is required for SMS_PROVIDER=http".to_string())?;
        if !(url.starts_with("https://")
            || url.starts_with("http://127.")
            || url.starts_with("http://localhost"))
        {
            return Err("SMS_HTTP_URL must be https:// (or local http for dev)".into());
        }
        let bearer = std::env::var("SMS_HTTP_BEARER")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let from = std::env::var("SMS_HTTP_FROM")
            .or_else(|_| std::env::var("SMS_DEFAULT_FROM"))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        Ok(Self {
            url,
            bearer,
            from,
            http: reqwest::Client::new(),
        })
    }
}

#[async_trait]
impl SmsGateway for HttpWebhookSms {
    fn provider_id(&self) -> &'static str {
        "http"
    }

    async fn send_sms(&self, req: &SmsRequest) -> Result<SmsReceipt, String> {
        let to = normalize_e164(&req.to)?;
        let from = req
            .from
            .clone()
            .or_else(|| self.from.clone())
            .unwrap_or_default();
        let mut builder = self
            .http
            .post(&self.url)
            .header("Content-Type", "application/json")
            .json(&json!({
                "to": to,
                "body": req.body,
                "from": from,
                "channel": "sms",
            }))
            .timeout(Duration::from_secs(20));
        if let Some(b) = &self.bearer {
            builder = builder.bearer_auth(b);
        }
        let res = builder
            .send()
            .await
            .map_err(|e| format!("sms http transport: {e}"))?;
        let status = res.status();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let err = v
                .get("error")
                .and_then(|e| e.as_str())
                .unwrap_or("upstream error");
            return Err(format!("sms http HTTP {status}: {err}"));
        }
        let id = v
            .get("id")
            .or_else(|| v.get("message_id"))
            .or_else(|| v.get("sid"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        Ok(SmsReceipt {
            provider_message_id: id,
            provider: "http".into(),
        })
    }
}

// ── Factory ──────────────────────────────────────────────────────────────────

/// Build the process-wide SMS gateway from `SMS_PROVIDER`.
///
/// Unknown provider names fail **closed** to [`NullSms`] with a log line so a
/// typo never panics boot.
pub fn build_sms_gateway() -> Arc<dyn SmsGateway> {
    let name = std::env::var("SMS_PROVIDER")
        .unwrap_or_else(|_| "off".into())
        .trim()
        .to_ascii_lowercase();
    let built: Result<Arc<dyn SmsGateway>, String> = match name.as_str() {
        "" | "off" | "none" | "null" | "disabled" => Ok(Arc::new(NullSms)),
        "twilio" => TwilioSms::from_env().map(|p| Arc::new(p) as Arc<dyn SmsGateway>),
        "vonage" | "nexmo" => VonageSms::from_env().map(|p| Arc::new(p) as Arc<dyn SmsGateway>),
        "http" | "webhook" | "custom" => {
            HttpWebhookSms::from_env().map(|p| Arc::new(p) as Arc<dyn SmsGateway>)
        }
        other => {
            eprintln!(
                "⚠️ SMS_PROVIDER={other:?} unknown — SMS disabled (use twilio|vonage|http|off)"
            );
            Ok(Arc::new(NullSms))
        }
    };
    match built {
        Ok(g) => {
            if g.enabled() {
                println!("📱 SMS gateway: provider={}", g.provider_id());
            } else {
                println!("📱 SMS gateway: off (set SMS_PROVIDER to enable)");
            }
            g
        }
        Err(e) => {
            eprintln!("⚠️ SMS provider config failed: {e} — SMS disabled");
            Arc::new(NullSms)
        }
    }
}

/// Loose E.164 check: optional `+`, digits only after.
pub fn normalize_e164(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Err("phone number is empty".into());
    }
    let has_plus = t.starts_with('+');
    let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 8 || digits.len() > 15 {
        return Err("phone must be 8–15 digits (E.164)".into());
    }
    Ok(if has_plus || digits.len() > 10 {
        format!("+{digits}")
    } else {
        // national number without country code — still accept, prefix +
        format!("+{digits}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e164_normalizes() {
        assert_eq!(normalize_e164("+49 170 1234567").unwrap(), "+491701234567");
        assert!(normalize_e164("123").is_err());
    }

    #[test]
    fn null_gateway_reports_disabled() {
        let g = NullSms;
        assert_eq!(g.provider_id(), "null");
        assert!(!g.enabled());
    }

    #[tokio::test]
    async fn null_send_errors() {
        let g = NullSms;
        let err = g
            .send_sms(&SmsRequest {
                to: "+491701234567".into(),
                body: "hi".into(),
                from: None,
            })
            .await
            .unwrap_err();
        assert!(err.contains("not configured"));
    }
}
