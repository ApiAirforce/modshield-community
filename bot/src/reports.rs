//! Weekly server digests — email + dashboard alert for team members.
//!
//! Polls hourly from the dashboard process. When email is off, digests still
//! land in the alerts inbox so hosts without SMTP get value.

use std::sync::Arc;
use std::time::Duration;

use airforce_modbot_core::ConfigStore;
use chrono::{Datelike, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::billing;
use crate::store::{Alert, RedbStore};

const POLL: Duration = Duration::from_secs(3600);
const PREFS_PREFIX: &str = "digest_prefs:";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestPrefs {
    /// Master switch (default true for accounts with email once they opt in;
    /// new defaults: enabled false until user turns on).
    #[serde(default)]
    pub enabled: bool,
    /// 1 = Monday … 7 = Sunday (ISO). Default Monday.
    #[serde(default = "default_weekday")]
    pub weekday_utc: u8,
    /// Hour UTC (0–23) to send. Default 9.
    #[serde(default = "default_hour")]
    pub hour_utc: u8,
    /// Last successful send (unix).
    #[serde(default)]
    pub last_sent_unix: i64,
    /// Optional Discord incoming webhook URL for digest posts.
    #[serde(default)]
    pub discord_webhook_url: String,
}

fn default_weekday() -> u8 {
    1
}
fn default_hour() -> u8 {
    9
}

impl Default for DigestPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            weekday_utc: 1,
            hour_utc: 9,
            last_sent_unix: 0,
            discord_webhook_url: String::new(),
        }
    }
}

impl DigestPrefs {
    fn clamp(mut self) -> Self {
        self.weekday_utc = self.weekday_utc.clamp(1, 7);
        self.hour_utc = self.hour_utc.min(23);
        // Only allow Discord webhook hosts (reduce SSRF risk).
        let u = self.discord_webhook_url.trim();
        if u.is_empty() {
            self.discord_webhook_url.clear();
        } else if u.starts_with("https://discord.com/api/webhooks/")
            || u.starts_with("https://discordapp.com/api/webhooks/")
        {
            self.discord_webhook_url = u.chars().take(300).collect();
        } else {
            self.discord_webhook_url.clear();
        }
        self
    }
}

async fn post_discord_webhook(url: &str, content: &str) {
    if url.is_empty() {
        return;
    }
    // Discord content max 2000 chars.
    let mut body = content.to_string();
    if body.len() > 1900 {
        body.truncate(1900);
        body.push_str("\n…");
    }
    let client = reqwest::Client::new();
    let payload = json!({
        "username": "ModShield Digest",
        "content": format!("```\n{body}\n```"),
    });
    if let Err(e) = client.post(url).json(&payload).send().await {
        eprintln!("⚠️ digest: discord webhook failed: {e}");
    }
}

pub fn prefs_key(account_id: &str) -> String {
    format!("{PREFS_PREFIX}{account_id}")
}

pub fn load_prefs(store: &RedbStore, account_id: &str) -> DigestPrefs {
    store
        .get_config_blob(&prefs_key(account_id))
        .and_then(|s| serde_json::from_str::<DigestPrefs>(&s).ok())
        .unwrap_or_default()
        .clamp()
}

pub fn save_prefs(store: &RedbStore, account_id: &str, prefs: &DigestPrefs) -> Result<(), String> {
    let clamped = prefs.clone().clamp();
    let j = serde_json::to_string(&clamped).map_err(|e| e.to_string())?;
    store.set_config_blob(&prefs_key(account_id), &j)
}

/// One server row in a digest.
#[derive(Debug, Clone, Serialize)]
pub struct GuildDigestRow {
    pub guild: String,
    pub name: String,
    pub platform: String,
    pub cases_7d: u64,
    pub joins: u64,
    pub leaves: u64,
    pub net: i64,
    pub messages: u64,
    pub health_score: Option<i32>,
}

/// Full digest payload for preview / email.
#[derive(Debug, Clone, Serialize)]
pub struct DigestPayload {
    pub account_id: String,
    pub display_name: String,
    pub generated_unix: i64,
    pub window_days: u32,
    pub servers: Vec<GuildDigestRow>,
    pub totals: DigestTotals,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DigestTotals {
    pub servers: u64,
    pub cases_7d: u64,
    pub joins: u64,
    pub leaves: u64,
    pub messages: u64,
}

/// Build a 7-day digest for every guild the account can access via teams.
pub fn build_digest(store: &RedbStore, account_id: &str) -> Option<DigestPayload> {
    let acct = store.get_account(account_id)?;
    let now = billing::now_unix();
    let mut servers: Vec<GuildDigestRow> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (team, _) in store.teams_for_account(account_id) {
        for c in store.guilds_for_team(&team.id) {
            if !seen.insert(c.guild.clone()) {
                continue;
            }
            let cases = store.list_cases_for_guild(&c.guild, 500);
            let week = now - 7 * 86_400;
            let cases_7d = cases.iter().filter(|x| x.created_unix >= week).count() as u64;
            let act = store.summarize_community_activity(&c.guild, now, 7, 5);
            let name = if c.name.is_empty() {
                c.guild.clone()
            } else {
                c.name.clone()
            };
            servers.push(GuildDigestRow {
                guild: c.guild,
                name,
                platform: c.platform,
                cases_7d,
                joins: act.joins,
                leaves: act.leaves,
                net: act.joins as i64 - act.leaves as i64,
                messages: act.messages_total,
                health_score: None,
            });
        }
    }

    servers.sort_by_key(|a| a.name.to_lowercase());

    let mut totals = DigestTotals {
        servers: servers.len() as u64,
        ..Default::default()
    };
    for s in &servers {
        totals.cases_7d += s.cases_7d;
        totals.joins += s.joins;
        totals.leaves += s.leaves;
        totals.messages += s.messages;
    }

    Some(DigestPayload {
        account_id: acct.id,
        display_name: acct.display_name,
        generated_unix: now,
        window_days: 7,
        servers,
        totals,
    })
}

pub fn format_digest_text(p: &DigestPayload, base_url: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "ModShield weekly digest for {}\nLast {} days · generated {}\n\n",
        p.display_name,
        p.window_days,
        chrono::DateTime::from_timestamp(p.generated_unix, 0)
            .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or_else(|| p.generated_unix.to_string())
    ));
    out.push_str(&format!(
        "Summary: {} server(s) · {} cases · {} msgs · joins {} / leaves {} (net {:+})\n\n",
        p.totals.servers,
        p.totals.cases_7d,
        p.totals.messages,
        p.totals.joins,
        p.totals.leaves,
        p.totals.joins as i64 - p.totals.leaves as i64
    ));
    if p.servers.is_empty() {
        out.push_str("No claimed servers on your teams yet.\n");
    } else {
        out.push_str("Per server:\n");
        for s in &p.servers {
            out.push_str(&format!(
                "• {} ({})\n  cases {} · msgs {} · members {:+} ({}↑ {}↓)\n",
                s.name, s.platform, s.cases_7d, s.messages, s.net, s.joins, s.leaves
            ));
        }
    }
    if !base_url.is_empty() {
        out.push_str(&format!(
            "\nOpen dashboard: {base_url}/\nAnalytics: {base_url}/ (pick a server → Analytics)\n"
        ));
    }
    out.push_str("\n— ModShield\n");
    out
}

fn due_now(prefs: &DigestPrefs, now: i64) -> bool {
    if !prefs.enabled {
        return false;
    }
    let Some(dt) = chrono::DateTime::from_timestamp(now, 0) else {
        return false;
    };
    let wd = dt.weekday().number_from_monday() as u8; // 1-7
    if wd != prefs.weekday_utc {
        return false;
    }
    if dt.hour() < prefs.hour_utc as u32 {
        return false;
    }
    // Already sent in the last 6 days?
    if prefs.last_sent_unix > 0 && now - prefs.last_sent_unix < 6 * 86_400 {
        return false;
    }
    true
}

/// Hourly poller: find accounts with due digests and deliver.
pub async fn run_digest_poller(
    store: Arc<RedbStore>,
    mailer: Arc<dyn crate::dashboard::Mailer>,
    email_enabled: bool,
    base_url: String,
) {
    // Stagger first run slightly so boot spam settles.
    tokio::time::sleep(Duration::from_secs(90)).await;
    loop {
        let now = billing::now_unix();
        let accounts = store.list_accounts();
        for acct in accounts {
            if acct.disabled {
                continue;
            }
            let mut prefs = load_prefs(&store, &acct.id);
            if !due_now(&prefs, now) {
                continue;
            }
            let Some(payload) = build_digest(&store, &acct.id) else {
                continue;
            };
            // Skip empty digests unless they want them — still send if enabled
            // with 0 servers so they know the feature works.
            let body = format_digest_text(&payload, &base_url);
            let subject = format!(
                "[ModShield] Weekly digest · {} server(s) · {} cases",
                payload.totals.servers, payload.totals.cases_7d
            );

            // Always create an alert so the inbox works without SMTP.
            let alert = Alert {
                id: RedbStore::new_alert_id(),
                created_unix: now,
                scope: format!("account:{}", acct.id),
                severity: "info".into(),
                kind: "weekly_digest".into(),
                title: subject.clone(),
                body: format!(
                    "{} servers · {} cases · {} messages · net members {:+}",
                    payload.totals.servers,
                    payload.totals.cases_7d,
                    payload.totals.messages,
                    payload.totals.joins as i64 - payload.totals.leaves as i64
                ),
                href: "/alerts".into(),
                read: false,
                meta: json!({
                    "totals": payload.totals,
                    "server_count": payload.servers.len(),
                }),
            };
            let _ = store.push_alert(&alert);

            if email_enabled {
                if let Some(email) = acct.email.as_ref().filter(|e| !e.is_empty()) {
                    let to = email.clone();
                    let subj = subject.clone();
                    let bod = body.clone();
                    let m = mailer.clone();
                    tokio::task::spawn_blocking(move || {
                        if let Err(e) = m.send(&to, &subj, &bod) {
                            eprintln!("⚠️ digest: email to {to} failed: {e}");
                        }
                    });
                }
            }
            if !prefs.discord_webhook_url.is_empty() {
                post_discord_webhook(&prefs.discord_webhook_url, &body).await;
            }

            prefs.last_sent_unix = now;
            let _ = save_prefs(&store, &acct.id, &prefs);
            println!(
                "📊 digest: sent for {} ({} servers)",
                acct.display_name,
                payload.servers.len()
            );
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Force-send for one account. Returns payload. Posts alert + optional email/webhook.
pub async fn deliver_now(
    store: &RedbStore,
    account_id: &str,
    mailer: Option<Arc<dyn crate::dashboard::Mailer>>,
    email_enabled: bool,
    base_url: &str,
    send_email: bool,
) -> Result<DigestPayload, String> {
    let payload = build_digest(store, account_id).ok_or_else(|| "account not found".to_string())?;
    let body = format_digest_text(&payload, base_url);
    let subject = format!(
        "[ModShield] Weekly digest · {} server(s)",
        payload.totals.servers
    );
    let now = billing::now_unix();
    let alert = Alert {
        id: RedbStore::new_alert_id(),
        created_unix: now,
        scope: format!("account:{account_id}"),
        severity: "info".into(),
        kind: "weekly_digest".into(),
        title: subject.clone(),
        body: format!(
            "{} servers · {} cases · {} messages",
            payload.totals.servers, payload.totals.cases_7d, payload.totals.messages
        ),
        href: "/alerts".into(),
        read: false,
        meta: json!({ "manual": true }),
    };
    let _ = store.push_alert(&alert);

    if send_email && email_enabled {
        if let Some(m) = mailer {
            if let Some(acct) = store.get_account(account_id) {
                if let Some(email) = acct.email.filter(|e| !e.is_empty()) {
                    let _ = m.send(&email, &subject, &body);
                }
            }
        }
    }

    let mut prefs = load_prefs(store, account_id);
    if !prefs.discord_webhook_url.is_empty() {
        post_discord_webhook(&prefs.discord_webhook_url, &body).await;
    }
    prefs.last_sent_unix = now;
    let _ = save_prefs(store, account_id, &prefs);
    Ok(payload)
}
