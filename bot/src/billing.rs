//! DeloPay billing for ModShield Premium (Plan 21).
//!
//! Hosted checkout (no card data here) + webhook-driven entitlements on the
//! dashboard account. Path B: payment_link + optional mandate for renewals.

use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha512;

use airforce_modbot_core::ConfigStore;

use crate::store::RedbStore;

type HmacSha512 = Hmac<Sha512>;

/// USD minor units — matches site pricing.
pub const PRICE_MONTHLY_CENTS: u64 = 299;
pub const PRICE_YEARLY_CENTS: u64 = 2999;
pub const CURRENCY: &str = "USD";

/// Grace after period end while status is past_due (3 days).
pub const GRACE_SECS: i64 = 3 * 24 * 3600;

/// Free-tier hard ceiling on AI classifier calls/day (premium uses guild config up to this).
pub const FREE_AI_DAILY_CAP: u32 = 50;
pub const PREMIUM_AI_DAILY_CAP: u32 = 500;

/// Soft Free-tier caps on high-volume community config (enforced on dashboard save).
pub const FREE_SOCIAL_WATCHES: usize = 5;
pub const PREMIUM_SOCIAL_WATCHES: usize = 100;
pub const FREE_SCHEDULED_MESSAGES: usize = 5;
pub const PREMIUM_SCHEDULED_MESSAGES: usize = 50;
pub const FREE_STICKY_ENTRIES: usize = 3;
pub const PREMIUM_STICKY_ENTRIES: usize = 50;
/// Insights lookback (days) for free vs premium.
pub const FREE_INSIGHTS_MAX_DAYS: u32 = 7;
pub const PREMIUM_INSIGHTS_MAX_DAYS: u32 = 90;
/// Free-tier API keys per team (Premium lifts).
pub const FREE_API_KEYS_PER_TEAM: usize = 3;
pub const PREMIUM_API_KEYS_PER_TEAM: usize = 25;
/// Free-tier API requests per key per UTC minute.
pub const FREE_API_RPM: u32 = 30;
pub const PREMIUM_API_RPM: u32 = 300;
/// Free-tier may only use these AI model id substrings (case-insensitive). Empty premium = any.
pub const FREE_AI_MODEL_ALLOWLIST: &[&str] = &["gpt-4o-mini", "gpt-4.1-mini", "mini", "flash"];

/// Whether `model` is allowed for free tier (Premium always true).
pub fn model_allowed_for_tier(model: &str, premium: bool) -> bool {
    if premium {
        return true;
    }
    let m = model.trim().to_ascii_lowercase();
    if m.is_empty() {
        return false;
    }
    FREE_AI_MODEL_ALLOWLIST
        .iter()
        .any(|needle| m.contains(&needle.to_ascii_lowercase()))
}

const SECS_DAY: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingPlan {
    Free,
    PremiumMonthly,
    PremiumYearly,
}

impl BillingPlan {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::PremiumMonthly => "premium_monthly",
            Self::PremiumYearly => "premium_yearly",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "free" => Some(Self::Free),
            "premium_monthly" | "monthly" => Some(Self::PremiumMonthly),
            "premium_yearly" | "yearly" => Some(Self::PremiumYearly),
            _ => None,
        }
    }

    pub fn amount_cents(self) -> Option<u64> {
        match self {
            Self::Free => None,
            Self::PremiumMonthly => Some(PRICE_MONTHLY_CENTS),
            Self::PremiumYearly => Some(PRICE_YEARLY_CENTS),
        }
    }

    pub fn period_secs(self) -> i64 {
        match self {
            Self::Free => 0,
            Self::PremiumMonthly => 30 * SECS_DAY,
            Self::PremiumYearly => 365 * SECS_DAY,
        }
    }

    pub fn is_premium(self) -> bool {
        !matches!(self, Self::Free)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubStatus {
    Active,
    PastDue,
    Canceled,
    Incomplete,
}

impl SubStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::PastDue => "past_due",
            Self::Canceled => "canceled",
            Self::Incomplete => "incomplete",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingCustomer {
    pub account_id: String,
    pub delopay_customer_id: String,
    pub created_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Subscription {
    pub account_id: String,
    pub plan: BillingPlan,
    pub status: SubStatus,
    #[serde(default)]
    pub delopay_subscription_id: Option<String>,
    #[serde(default)]
    pub delopay_mandate_id: Option<String>,
    #[serde(default)]
    pub delopay_payment_id: Option<String>,
    #[serde(default)]
    pub current_period_end_unix: i64,
    #[serde(default)]
    pub cancel_at_period_end: bool,
    #[serde(default)]
    pub updated_unix: i64,
}

impl Default for Subscription {
    fn default() -> Self {
        Self {
            account_id: String::new(),
            plan: BillingPlan::Free,
            status: SubStatus::Active,
            delopay_subscription_id: None,
            delopay_mandate_id: None,
            delopay_payment_id: None,
            current_period_end_unix: 0,
            cancel_at_period_end: false,
            updated_unix: 0,
        }
    }
}

/// Whether this subscription currently grants Premium.
pub fn is_premium(sub: &Subscription, now: i64) -> bool {
    if !sub.plan.is_premium() {
        return false;
    }
    match sub.status {
        SubStatus::Active => now <= sub.current_period_end_unix || sub.current_period_end_unix == 0,
        SubStatus::PastDue => now <= sub.current_period_end_unix + GRACE_SECS,
        SubStatus::Canceled => now <= sub.current_period_end_unix,
        SubStatus::Incomplete => false,
    }
}

/// Effective AI daily call cap for a guild given premium entitlement.
pub fn effective_ai_daily_cap(configured: u32, premium: bool) -> u32 {
    let hard = if premium {
        PREMIUM_AI_DAILY_CAP
    } else {
        FREE_AI_DAILY_CAP
    };
    if configured == 0 {
        return hard;
    }
    configured.min(hard)
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Verify DeloPay webhook: HMAC-SHA512(raw_body) hex == header.
pub fn verify_webhook_signature(secret: &str, raw_body: &[u8], signature_hex: &str) -> bool {
    if secret.is_empty() || signature_hex.is_empty() {
        return false;
    }
    let Ok(mut mac) = HmacSha512::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(raw_body);
    let expected = hex_encode(&mac.finalize().into_bytes());
    ct_eq_hex(&expected, signature_hex.trim())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

fn ct_eq_hex(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        // case-insensitive hex
        let xx = x.to_ascii_lowercase();
        let yy = y.to_ascii_lowercase();
        diff |= xx ^ yy;
    }
    diff == 0
}

/// Runtime DeloPay settings (from ENV).
#[derive(Debug, Clone, Default)]
pub struct DeloPayConfig {
    pub api_key: String,
    pub webhook_secret: String,
    pub base_url: String,
    pub currency: String,
    /// When false, checkout returns 503.
    pub enabled: bool,
}

impl DeloPayConfig {
    pub fn from_env() -> Self {
        let api_key = std::env::var("DELOPAY_API_KEY").unwrap_or_default();
        let webhook_secret = std::env::var("DELOPAY_WEBHOOK_SECRET").unwrap_or_default();
        let base_url = std::env::var("DELOPAY_BASE_URL")
            .unwrap_or_else(|_| "https://sandbox.delopay.net".into())
            .trim_end_matches('/')
            .to_string();
        let currency = std::env::var("DELOPAY_CURRENCY").unwrap_or_else(|_| CURRENCY.into());
        let enabled = !api_key.trim().is_empty();
        Self {
            api_key,
            webhook_secret,
            base_url,
            currency,
            enabled,
        }
    }
}

/// Thin DeloPay HTTP client (server secret key).
#[derive(Clone)]
pub struct DeloPayClient {
    http: reqwest::Client,
    cfg: DeloPayConfig,
}

impl DeloPayClient {
    pub fn new(http: reqwest::Client, cfg: DeloPayConfig) -> Self {
        Self { http, cfg }
    }

    pub fn enabled(&self) -> bool {
        self.cfg.enabled
    }

    pub fn webhook_secret(&self) -> &str {
        &self.cfg.webhook_secret
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        if !self.cfg.enabled {
            return Err("DeloPay is not configured (set DELOPAY_API_KEY)".into());
        }
        let url = format!("{}{}", self.cfg.base_url, path);
        let mut req = self
            .http
            .request(method, &url)
            .header("api-key", &self.cfg.api_key)
            .header("Content-Type", "application/json");
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        let status = res.status();
        let text = res.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("DeloPay {status}: {text}"));
        }
        if text.trim().is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_str(&text).map_err(|e| format!("DeloPay JSON: {e} / {text}"))
    }

    /// Create or reuse is caller's job; this always creates.
    pub async fn create_customer(&self, email: &str, name: &str) -> Result<String, String> {
        let body = json!({
            "email": email,
            "name": name,
        });
        let v = self
            .request(reqwest::Method::POST, "/customers", Some(body))
            .await?;
        v.get("customer_id")
            .or_else(|| v.get("id"))
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("DeloPay customer response missing id: {v}"))
    }

    /// Hosted payment link for Premium (Path B).
    pub async fn create_checkout_link(
        &self,
        customer_id: &str,
        plan: BillingPlan,
        account_id: &str,
        return_url: &str,
    ) -> Result<(String, String), String> {
        let amount = plan.amount_cents().ok_or("plan is free")?;
        let body = json!({
            "amount": amount,
            "currency": self.cfg.currency,
            "customer_id": customer_id,
            "confirm": true,
            "payment_link": true,
            "description": format!("ModShield {} for account {account_id}", plan.as_str()),
            "return_url": return_url,
            "setup_future_usage": "off_session",
            "metadata": {
                "modshield_account_id": account_id,
                "modshield_plan": plan.as_str(),
            }
        });
        let v = self
            .request(reqwest::Method::POST, "/payments", Some(body))
            .await?;
        let payment_id = v
            .get("payment_id")
            .or_else(|| v.get("id"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let link = v
            .pointer("/payment_link/link")
            .and_then(|x| x.as_str())
            .or_else(|| v.pointer("/payment_link/url").and_then(|x| x.as_str()))
            .or_else(|| v.get("payment_link").and_then(|p| p.as_str()))
            .or_else(|| v.get("link").and_then(|x| x.as_str()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("DeloPay payment missing payment_link: {v}"))?
            .to_string();
        Ok((payment_id, link))
    }

    pub async fn revoke_mandate(&self, mandate_id: &str) -> Result<(), String> {
        if mandate_id.is_empty() {
            return Ok(());
        }
        let path = format!("/mandates/revoke/{mandate_id}");
        let _ = self.request(reqwest::Method::POST, &path, None).await?;
        Ok(())
    }

    /// Off-session charge using a stored mandate (Path B renewals).
    pub async fn charge_mandate(
        &self,
        customer_id: &str,
        mandate_id: &str,
        plan: BillingPlan,
        account_id: &str,
    ) -> Result<String, String> {
        let amount = plan.amount_cents().ok_or("plan is free")?;
        if mandate_id.is_empty() || customer_id.is_empty() {
            return Err("missing customer or mandate".into());
        }
        let body = json!({
            "amount": amount,
            "currency": self.cfg.currency,
            "customer_id": customer_id,
            "mandate_id": mandate_id,
            "confirm": true,
            "off_session": true,
            "description": format!("ModShield {} renewal for account {account_id}", plan.as_str()),
            "metadata": {
                "modshield_account_id": account_id,
                "modshield_plan": plan.as_str(),
                "modshield_renewal": "1",
            }
        });
        let v = self
            .request(reqwest::Method::POST, "/payments", Some(body))
            .await?;
        v.get("payment_id")
            .or_else(|| v.get("id"))
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("DeloPay renewal missing payment_id: {v}"))
    }
}

// ── store helpers (CONFIG keys) ──────────────────────────────────────────────

impl RedbStore {
    fn billing_cust_key(account_id: &str) -> String {
        format!("billing_cust:{account_id}")
    }
    fn billing_cust_dp_key(delopay_id: &str) -> String {
        format!("billing_cust_dp:{delopay_id}")
    }
    fn billing_sub_key(account_id: &str) -> String {
        format!("billing_sub:{account_id}")
    }
    fn billing_wh_key(event_id: &str) -> String {
        format!("billing_wh:{event_id}")
    }

    pub fn get_billing_customer(&self, account_id: &str) -> Option<BillingCustomer> {
        self.get_config_blob(&Self::billing_cust_key(account_id))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn put_billing_customer(&self, c: &BillingCustomer) -> Result<(), String> {
        let json = serde_json::to_string(c).map_err(|e| e.to_string())?;
        self.set_config_blob(&Self::billing_cust_key(&c.account_id), &json)?;
        self.set_config_blob(
            &Self::billing_cust_dp_key(&c.delopay_customer_id),
            &c.account_id,
        )
    }

    pub fn account_id_for_delopay_customer(&self, delopay_customer_id: &str) -> Option<String> {
        self.get_config_blob(&Self::billing_cust_dp_key(delopay_customer_id))
    }

    pub fn get_subscription(&self, account_id: &str) -> Subscription {
        self.get_config_blob(&Self::billing_sub_key(account_id))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| Subscription {
                account_id: account_id.to_string(),
                ..Default::default()
            })
    }

    pub fn put_subscription(&self, sub: &Subscription) -> Result<(), String> {
        let json = serde_json::to_string(sub).map_err(|e| e.to_string())?;
        self.set_config_blob(&Self::billing_sub_key(&sub.account_id), &json)
    }

    /// Returns true if this webhook event id was already handled.
    pub fn webhook_already_handled(&self, event_id: &str) -> bool {
        self.get_config_blob(&Self::billing_wh_key(event_id))
            .is_some()
    }

    pub fn mark_webhook_handled(&self, event_id: &str) -> Result<(), String> {
        self.set_config_blob(&Self::billing_wh_key(event_id), &now_unix().to_string())
    }

    pub fn account_is_premium(&self, account_id: &str, now: i64) -> bool {
        is_premium(&self.get_subscription(account_id), now)
    }

    /// Premium if any Owner/Admin on the claiming team has an active Premium sub.
    /// (Viewers cannot unlock Premium for the guild.)
    pub fn guild_has_premium(&self, guild_id: &str, now: i64) -> bool {
        let Some(claim) = self.team_for_guild(guild_id) else {
            return false;
        };
        for m in self.members_of_team(&claim.team_id) {
            if m.role.can_edit_guild() && self.account_is_premium(&m.account_id, now) {
                return true;
            }
        }
        // Fallback: denormalized owner pointer
        if let Some(team) = self.get_team(&claim.team_id) {
            return self.account_is_premium(&team.owner_account_id, now);
        }
        false
    }

    /// Account ids with a stored subscription row (for renewal sweeps).
    pub fn list_billing_account_ids(&self) -> Vec<String> {
        self.config_pairs_with_prefix("billing_sub:")
            .into_iter()
            .filter_map(|(k, _)| k.strip_prefix("billing_sub:").map(|s| s.to_string()))
            .collect()
    }

    /// Activate or extend Premium after a successful payment.
    pub fn activate_premium(
        &self,
        account_id: &str,
        plan: BillingPlan,
        payment_id: Option<&str>,
        mandate_id: Option<&str>,
        now: i64,
    ) -> Result<Subscription, String> {
        let mut sub = self.get_subscription(account_id);
        sub.account_id = account_id.to_string();
        sub.plan = plan;
        sub.status = SubStatus::Active;
        sub.cancel_at_period_end = false;
        if let Some(p) = payment_id {
            sub.delopay_payment_id = Some(p.to_string());
        }
        if let Some(m) = mandate_id {
            if !m.is_empty() {
                sub.delopay_mandate_id = Some(m.to_string());
            }
        }
        let period = plan.period_secs();
        let base = if sub.current_period_end_unix > now {
            sub.current_period_end_unix
        } else {
            now
        };
        sub.current_period_end_unix = base + period;
        sub.updated_unix = now;
        self.put_subscription(&sub)?;
        Ok(sub)
    }
}

/// Apply a verified DeloPay webhook JSON payload.
pub fn apply_webhook(store: &RedbStore, event: &Value) -> Result<String, String> {
    let event_type = event
        .get("event_type")
        .or_else(|| event.get("type"))
        .or_else(|| event.get("event"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let event_id = event
        .get("event_id")
        .or_else(|| event.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            use sha2::{Digest, Sha256};
            let mut h = Sha256::new();
            h.update(event.to_string().as_bytes());
            hex_encode(&h.finalize())
        });

    if store.webhook_already_handled(&event_id) {
        return Ok("duplicate".into());
    }

    let content = event
        .get("content")
        .or_else(|| event.get("data"))
        .or_else(|| event.get("object"))
        .cloned()
        .unwrap_or_else(|| event.clone());

    let now = now_unix();
    let msg = match event_type {
        "payment_succeeded" | "payment_success" | "payment.succeeded" => {
            handle_payment_succeeded(store, &content, now)?
        }
        "payment_failed" | "payment.failed" => handle_payment_failed(store, &content, now)?,
        "mandate_active" | "mandate.activated" => handle_mandate(store, &content, true, now)?,
        "mandate_revoked" | "mandate.revoked" => handle_mandate(store, &content, false, now)?,
        _ => format!("ignored:{event_type}"),
    };

    store.mark_webhook_handled(&event_id)?;
    Ok(msg)
}

fn meta_str(v: &Value, key: &str) -> Option<String> {
    v.get("metadata")
        .and_then(|m| m.get(key))
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
}

fn handle_payment_succeeded(
    store: &RedbStore,
    content: &Value,
    now: i64,
) -> Result<String, String> {
    let payment_id = content
        .get("payment_id")
        .or_else(|| content.get("id"))
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());

    let mut account_id = meta_str(content, "modshield_account_id");
    let mut plan = meta_str(content, "modshield_plan").and_then(|s| BillingPlan::parse(&s));

    if account_id.is_none() {
        if let Some(desc) = content.get("description").and_then(|d| d.as_str()) {
            // "ModShield premium_monthly for account {id}"
            if let Some(rest) = desc.strip_prefix("ModShield ") {
                let parts: Vec<&str> = rest.split(" for account ").collect();
                if parts.len() == 2 {
                    plan = plan.or_else(|| BillingPlan::parse(parts[0]));
                    account_id = Some(parts[1].trim().to_string());
                }
            }
        }
    }

    if account_id.is_none() {
        if let Some(cid) = content.get("customer_id").and_then(|c| c.as_str()) {
            account_id = store.account_id_for_delopay_customer(cid);
        }
    }

    let account_id =
        account_id.ok_or_else(|| "payment_succeeded: no modshield account".to_string())?;
    let plan = plan.unwrap_or(BillingPlan::PremiumMonthly);
    if !plan.is_premium() {
        return Ok("not a premium plan".into());
    }

    let mandate = content
        .get("mandate_id")
        .and_then(|m| m.as_str())
        .map(|s| s.to_string());

    store.activate_premium(
        &account_id,
        plan,
        payment_id.as_deref(),
        mandate.as_deref(),
        now,
    )?;
    Ok(format!("premium_activated:{account_id}:{}", plan.as_str()))
}

fn handle_payment_failed(store: &RedbStore, content: &Value, now: i64) -> Result<String, String> {
    let account_id = meta_str(content, "modshield_account_id")
        .or_else(|| {
            content
                .get("customer_id")
                .and_then(|c| c.as_str())
                .and_then(|cid| store.account_id_for_delopay_customer(cid))
        })
        .ok_or_else(|| "payment_failed: no account".to_string())?;

    let mut sub = store.get_subscription(&account_id);
    if sub.plan.is_premium() && sub.status == SubStatus::Active {
        sub.status = SubStatus::PastDue;
        sub.updated_unix = now;
        store.put_subscription(&sub)?;
        return Ok(format!("past_due:{account_id}"));
    }
    Ok("no_change".into())
}

/// Sweep subscriptions that should renew via mandate (Path B).
/// Call periodically from a background task when DeloPay is enabled.
pub async fn run_renewal_sweep(store: &RedbStore, client: &DeloPayClient) -> usize {
    if !client.enabled() {
        return 0;
    }
    let now = now_unix();
    // Renew within 36h of period end (or already past_due with mandate).
    let lead = 36 * 3600;
    let mut charged = 0usize;
    for account_id in store.list_billing_account_ids() {
        let sub = store.get_subscription(&account_id);
        if sub.cancel_at_period_end {
            continue;
        }
        if !sub.plan.is_premium() {
            continue;
        }
        let Some(mandate_id) = sub.delopay_mandate_id.clone().filter(|m| !m.is_empty()) else {
            continue;
        };
        let due = sub.current_period_end_unix > 0
            && now >= sub.current_period_end_unix.saturating_sub(lead);
        let past = matches!(sub.status, SubStatus::PastDue);
        if !due && !past {
            continue;
        }
        let Some(cust) = store.get_billing_customer(&account_id) else {
            continue;
        };
        match client
            .charge_mandate(
                &cust.delopay_customer_id,
                &mandate_id,
                sub.plan,
                &account_id,
            )
            .await
        {
            Ok(payment_id) => {
                // Webhook should also activate; extend optimistically if charge succeeded.
                if let Err(e) = store.activate_premium(
                    &account_id,
                    sub.plan,
                    Some(&payment_id),
                    Some(&mandate_id),
                    now,
                ) {
                    eprintln!("billing renewal store error for {account_id}: {e}");
                } else {
                    charged += 1;
                    println!("💳 billing: renewed {account_id} payment={payment_id}");
                }
            }
            Err(e) => {
                let mut s = store.get_subscription(&account_id);
                s.status = SubStatus::PastDue;
                s.updated_unix = now;
                let _ = store.put_subscription(&s);
                eprintln!("billing renewal failed for {account_id}: {e}");
            }
        }
    }
    charged
}

fn handle_mandate(
    store: &RedbStore,
    content: &Value,
    active: bool,
    now: i64,
) -> Result<String, String> {
    let mandate_id = content
        .get("mandate_id")
        .or_else(|| content.get("id"))
        .and_then(|m| m.as_str())
        .unwrap_or("");
    let account_id = meta_str(content, "modshield_account_id").or_else(|| {
        content
            .get("customer_id")
            .and_then(|c| c.as_str())
            .and_then(|cid| store.account_id_for_delopay_customer(cid))
    });

    let Some(account_id) = account_id else {
        return Ok("mandate: no account".into());
    };

    let mut sub = store.get_subscription(&account_id);
    if active {
        if !mandate_id.is_empty() {
            sub.delopay_mandate_id = Some(mandate_id.to_string());
        }
        sub.updated_unix = now;
        store.put_subscription(&sub)?;
        Ok(format!("mandate_stored:{account_id}"))
    } else {
        sub.delopay_mandate_id = None;
        sub.cancel_at_period_end = true;
        sub.updated_unix = now;
        store.put_subscription(&sub)?;
        Ok(format!("mandate_revoked:{account_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premium_active_within_period() {
        let sub = Subscription {
            plan: BillingPlan::PremiumMonthly,
            status: SubStatus::Active,
            current_period_end_unix: 1_000,
            ..Default::default()
        };
        assert!(is_premium(&sub, 900));
        assert!(!is_premium(&sub, 1_001));
    }

    #[test]
    fn past_due_has_grace() {
        let sub = Subscription {
            plan: BillingPlan::PremiumYearly,
            status: SubStatus::PastDue,
            current_period_end_unix: 1_000,
            ..Default::default()
        };
        assert!(is_premium(&sub, 1_000 + GRACE_SECS - 1));
        assert!(!is_premium(&sub, 1_000 + GRACE_SECS + 1));
    }

    #[test]
    fn free_never_premium() {
        let sub = Subscription::default();
        assert!(!is_premium(&sub, now_unix()));
    }

    #[test]
    fn webhook_hmac_roundtrip() {
        let body = br#"{"event_type":"payment_succeeded"}"#;
        let secret = "whsec_test";
        let mut mac = HmacSha512::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body);
        let sig = hex_encode(&mac.finalize().into_bytes());
        assert!(verify_webhook_signature(secret, body, &sig));
        assert!(!verify_webhook_signature(secret, body, "deadbeef"));
        assert!(!verify_webhook_signature("", body, &sig));
    }

    #[test]
    fn ai_cap_clamps() {
        assert_eq!(effective_ai_daily_cap(9999, false), FREE_AI_DAILY_CAP);
        assert_eq!(effective_ai_daily_cap(9999, true), PREMIUM_AI_DAILY_CAP);
        assert_eq!(effective_ai_daily_cap(10, true), 10);
        assert_eq!(effective_ai_daily_cap(10, false), 10);
    }

    #[test]
    fn plan_parse_and_amounts() {
        assert_eq!(
            BillingPlan::parse("premium_monthly")
                .unwrap()
                .amount_cents(),
            Some(299)
        );
        assert_eq!(
            BillingPlan::parse("yearly").unwrap().amount_cents(),
            Some(2999)
        );
        assert!(BillingPlan::Free.amount_cents().is_none());
    }
}
