//! External **operator-dashboard panels** (Plan 11) — the extension surface that
//! lets a product surface its own data (e.g. support tickets) in the bot's
//! operator dashboard without forking, two ways:
//!
//! * `api` — the bot proxies a pre-configured endpoint SERVER-SIDE (injecting a
//!   secret from an env var) and the SPA tabulates the JSON.
//! * `iframe` — the SPA embeds a pre-configured URL in a sandboxed `<iframe>`.
//!
//! SSRF safety is structural: the browser only ever names a panel **id**; the
//! URL, host, method, auth and caps all come from immutable config indexed by
//! that id — no request field is ever turned into an outbound URL. Boot
//! validation additionally blocks non-https / private / metadata hosts (unless a
//! panel opts into `allow_private`), and the proxy client follows **no redirects**
//! (so an allowlisted upstream can't 302 us onto a private address) and reads the
//! body with a hard byte cap.

use std::collections::HashSet;
use std::net::IpAddr;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::config::{PanelConfig, PanelKind};

const HARD_MAX_TIMEOUT_MS: u64 = 15_000;
const HARD_MAX_BYTES: usize = 2 * 1024 * 1024;
const MIN_BYTES: usize = 1024;

/// The dedicated proxy client: NO redirects (the real SSRF-via-302 vector) and
/// NO cookie store. Built once and shared.
pub fn build_panel_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
}

/// Validate + clamp panels at boot. An invalid panel is DROPPED with a warning
/// (fail-safe, like the mailer/telegram gates) — a bad entry never blocks boot
/// and never registers.
pub fn validate_panels(panels: Vec<PanelConfig>) -> Vec<PanelConfig> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for mut p in panels {
        if let Err(e) = check_panel(&p, &mut seen) {
            eprintln!("⚠️ dashboard: dropping panel '{}' — {e}", p.id);
            continue;
        }
        p.timeout_ms = p.timeout_ms.clamp(1, HARD_MAX_TIMEOUT_MS);
        p.max_bytes = p.max_bytes.clamp(MIN_BYTES, HARD_MAX_BYTES);
        out.push(p);
    }
    out
}

fn check_panel(p: &PanelConfig, seen: &mut HashSet<String>) -> Result<(), String> {
    let id_ok = !p.id.is_empty()
        && p.id.len() <= 40
        && p.id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !id_ok {
        return Err("id must be a slug [a-z0-9_-], 1..=40".into());
    }
    if !seen.insert(p.id.clone()) {
        return Err("duplicate id".into());
    }
    let url = reqwest::Url::parse(&p.url).map_err(|_| "url does not parse".to_string())?;
    let scheme = url.scheme();
    if p.allow_private {
        if scheme != "http" && scheme != "https" {
            return Err("url must be http or https".into());
        }
    } else if scheme != "https" {
        return Err("url must be https (set allow_private = true for http / on-box)".into());
    }
    let host = url.host_str().ok_or("url has no host")?;
    if !p.allow_private && is_private_host(host) {
        return Err(
            "host is a private/loopback/metadata address (set allow_private = true to permit)"
                .into(),
        );
    }
    if p.kind == PanelKind::Api {
        let m = p.method.to_ascii_uppercase();
        if m != "GET" && m != "POST" {
            return Err("method must be GET or POST".into());
        }
    }
    Ok(())
}

/// Coarse literal check blocking the obvious SSRF targets (loopback, RFC-1918,
/// link-local incl. the 169.254.169.254 cloud-metadata host, ULA, and the
/// `localhost`/`.local` hostnames). A hostname that RESOLVES to a private IP
/// still slips this (DNS-pinning is a documented future axis) — acceptable for
/// operator-configured URLs, and `redirect::none()` covers the 302-to-metadata case.
fn is_private_host(host: &str) -> bool {
    if let Ok(ip) = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
    {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        };
    }
    let h = host.to_ascii_lowercase();
    h == "localhost" || h.ends_with(".local") || h.ends_with(".internal")
}

/// Proxy an `api` panel: forward only allow-listed query keys, inject the secret
/// server-side, enforce timeout + JSON content-type + a bounded (streaming) read,
/// and return the parsed JSON. Errors are human strings (mapped to 502 upstream).
pub async fn fetch_panel(
    client: &reqwest::Client,
    p: &PanelConfig,
    query: &[(String, String)],
) -> Result<Value, String> {
    let mut url = reqwest::Url::parse(&p.url).map_err(|_| "bad panel url".to_string())?;
    if !query.is_empty() && !p.query_allow.is_empty() {
        let mut qp = url.query_pairs_mut();
        for (k, v) in query {
            if p.query_allow.iter().any(|a| a == k) {
                let capped: String = v.chars().take(200).collect();
                qp.append_pair(k, &capped);
            }
        }
    }
    let mut req = client.get(url).timeout(Duration::from_millis(p.timeout_ms));
    // Inject the secret server-side (never reaches the browser). "none" or an
    // empty auth_env → no auth (a public endpoint).
    if !p.auth_env.is_empty() && p.auth_scheme != "none" {
        if let Some(secret) = std::env::var(&p.auth_env)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            req = if p.auth_scheme == "header" {
                req.header(p.auth_header.clone(), secret)
            } else {
                req.bearer_auth(secret)
            };
        }
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("upstream request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("upstream returned {status}"));
    }
    let is_json = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("json"))
        .unwrap_or(false);
    if !is_json {
        return Err("upstream response was not JSON".into());
    }
    let bytes = read_capped(resp, p.max_bytes).await?;
    serde_json::from_slice::<Value>(&bytes).map_err(|_| "upstream sent invalid JSON".to_string())
}

/// Bounded streaming read — never trusts Content-Length. Aborts with an error the
/// moment the body would exceed `cap`, so a huge/lying upstream can't OOM the bot.
async fn read_capped(mut resp: reqwest::Response, cap: usize) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("upstream read failed: {e}"))?
    {
        if buf.len() + chunk.len() > cap {
            return Err("upstream response exceeded the size cap".into());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Shape upstream JSON into `{columns, rows, count}` for the generic table, or
/// `{raw}` when no array can be found. The SPA is a dumb renderer.
pub fn shape_panel(val: Value, row_path: &str, columns: &[String]) -> Value {
    let Some(arr) = pick_rows(&val, row_path) else {
        return json!({ "raw": val });
    };
    let cols: Vec<String> = if !columns.is_empty() {
        columns.to_vec()
    } else {
        arr.iter()
            .find_map(|r| r.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()))
            .unwrap_or_default()
    };
    let rows: Vec<Value> = arr
        .iter()
        .map(|r| {
            let mut o = Map::new();
            for c in &cols {
                o.insert(c.clone(), r.get(c).cloned().unwrap_or(Value::Null));
            }
            Value::Object(o)
        })
        .collect();
    json!({ "columns": cols, "count": rows.len(), "rows": rows })
}

/// Locate the row array: explicit `row_path` pointer, else a bare top-level array,
/// else the first of the common envelope keys.
fn pick_rows(val: &Value, row_path: &str) -> Option<Vec<Value>> {
    if !row_path.is_empty() {
        return val.pointer(row_path).and_then(|v| v.as_array().cloned());
    }
    if let Some(a) = val.as_array() {
        return Some(a.clone());
    }
    for k in ["data", "rows", "items", "results"] {
        if let Some(a) = val.get(k).and_then(|v| v.as_array()) {
            return Some(a.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(id: &str, url: &str, kind: PanelKind, allow_private: bool) -> PanelConfig {
        PanelConfig {
            id: id.into(),
            title: "T".into(),
            kind,
            url: url.into(),
            method: "GET".into(),
            auth_env: String::new(),
            auth_scheme: "bearer".into(),
            auth_header: "Authorization".into(),
            row_path: String::new(),
            columns: Vec::new(),
            query_allow: Vec::new(),
            timeout_ms: 999_999,
            max_bytes: 10,
            allow_private,
            sandbox: None,
        }
    }

    #[test]
    fn validation_drops_bad_panels_and_clamps() {
        let panels = vec![
            panel("ok", "https://api.example/tickets", PanelKind::Api, false), // valid
            panel("Bad Id", "https://x.io", PanelKind::Iframe, false),         // bad slug
            panel("ok", "https://dup.io", PanelKind::Iframe, false),           // duplicate id
            panel(
                "meta",
                "https://169.254.169.254/latest",
                PanelKind::Api,
                false,
            ), // metadata SSRF
            panel("insecure", "http://api.example", PanelKind::Api, false), // http w/o allow_private
            panel("onbox", "http://127.0.0.1:9000/x", PanelKind::Api, true), // http+loopback OK w/ allow_private
            panel("ftp", "ftp://api.example", PanelKind::Api, false),        // bad scheme
        ];
        let out = validate_panels(panels);
        let ids: Vec<&str> = out.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["ok", "onbox"],
            "only the valid+unique panels survive"
        );
        // caps clamped
        assert_eq!(out[0].timeout_ms, HARD_MAX_TIMEOUT_MS);
        assert_eq!(out[0].max_bytes, MIN_BYTES);
    }

    #[test]
    fn private_host_detection() {
        for h in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "169.254.169.254",
            "::1",
            "localhost",
            "svc.internal",
        ] {
            assert!(is_private_host(h), "{h} should be private");
        }
        for h in ["api.airforce", "8.8.8.8", "example.com"] {
            assert!(!is_private_host(h), "{h} should be public");
        }
    }

    #[test]
    fn shape_handles_arrays_pointers_and_nontabular() {
        // bare array → columns inferred
        let v = json!([{"id": 1, "s": "a"}, {"id": 2, "s": "b"}]);
        let out = shape_panel(v, "", &[]);
        assert_eq!(out["count"], 2);
        assert_eq!(out["columns"].as_array().unwrap().len(), 2);
        // row_path pointer + explicit columns (projection)
        let v = json!({"data": [{"id": 1, "s": "a", "extra": 9}]});
        let out = shape_panel(v, "/data", &["id".to_string(), "s".to_string()]);
        assert_eq!(out["columns"], json!(["id", "s"]));
        assert!(out["rows"][0].get("extra").is_none(), "projected away");
        // non-tabular → raw
        let v = json!({"hello": "world"});
        let out = shape_panel(v, "", &[]);
        assert!(out.get("raw").is_some());
    }
}
