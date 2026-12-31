//! Fire outbound HTTP webhooks for guild events (non-blocking).

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use airforce_modbot_core::WebhooksConfig;

use crate::store::RedbStore;

type HmacSha256 = Hmac<Sha256>;

/// Spawn a background POST for `event` if the guild has webhooks enabled for it.
pub fn emit(store: &RedbStore, guild_id: &str, event: &str, data: Value) {
    let cfg = WebhooksConfig::load_for_guild(store, guild_id);
    if !cfg.wants(event) {
        return;
    }
    let url = cfg.url.trim().to_string();
    let secret = cfg.secret.clone();
    let event_owned = event.to_string();
    let body = json!({
        "event": &event_owned,
        "guild_id": guild_id,
        "ts": crate::billing::now_unix(),
        "data": data,
    });
    let payload = match serde_json::to_vec(&body) {
        Ok(b) => b,
        Err(_) => return,
    };
    let ev_log = event_owned.clone();
    tokio::spawn(async move {
        if let Err(e) = post_once(&url, &secret, &payload).await {
            eprintln!("⚠️ webhook {ev_log}: {e}");
        }
    });
}

async fn post_once(url: &str, secret: &str, payload: &[u8]) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("ModShield-Webhook/1.0 (+https://modshield.xyz)")
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client
        .post(url)
        .header("Content-Type", "application/json")
        .body(payload.to_vec());
    if !secret.trim().is_empty() {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| e.to_string())?;
        mac.update(payload);
        let bytes = mac.finalize().into_bytes();
        let sig: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        req = req.header("X-ModShield-Signature", format!("sha256={sig}"));
    }
    let res = req.send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status()));
    }
    Ok(())
}
