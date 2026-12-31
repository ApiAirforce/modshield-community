//! Centralized browser security headers for the dashboard HTTP service.
//!
//! Applied as a single axum middleware on the dashboard router. The policy is
//! deliberately conservative and **fill-if-absent**: a header a handler already
//! set is never overwritten, so routes with intentional behavior (OAuth
//! redirects, CSV exports, CORS preflights, long-lived static assets, the dev
//! React bundle) keep working exactly as before.
//!
//! What is added:
//! - `X-Content-Type-Options: nosniff` on every response.
//! - `Referrer-Policy: strict-origin-when-cross-origin` on every response (the
//!   modern browser default, made explicit so it cannot regress).
//! - `Cache-Control: no-store` on sensitive `/api/*` responses that did not set
//!   their own cache policy. Public, non-sensitive API endpoints are exempt.
//!
//! Framing: the middleware does **not** add framing restrictions on its own, so
//! no currently embeddable response becomes unembeddable. The app-shell HTML
//! handlers use [`FRAME_ANCESTORS_SELF`] / [`X_FRAME_OPTIONS_SAMEORIGIN`] so the
//! existing same-origin framing policy lives in one place.

use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

/// CSP value used by app-shell HTML: only same-origin pages may frame us.
/// Does not restrict what the dashboard itself embeds (external panels).
pub const FRAME_ANCESTORS_SELF: &str = "frame-ancestors 'self'";
/// Legacy framing header paired with [`FRAME_ANCESTORS_SELF`].
pub const X_FRAME_OPTIONS_SAMEORIGIN: &str = "SAMEORIGIN";
/// Conservative referrer policy (origin only on cross-origin navigations).
pub const REFERRER_POLICY: &str = "strict-origin-when-cross-origin";
/// Cache policy for sensitive API responses (sessions, config, cases, keys).
pub const API_CACHE_CONTROL: &str = "no-store";

/// API paths that serve public, non-sensitive data and keep their existing
/// (absent) cache policy. Exact matches.
const PUBLIC_API_EXACT: &[&str] = &["/api/pubconfig"];
/// API path prefixes that serve public, non-sensitive data.
const PUBLIC_API_PREFIXES: &[&str] = &["/api/public/"];

/// True when `path` is an API route whose responses must not be cached.
pub fn is_sensitive_api_path(path: &str) -> bool {
    let is_api = path == "/api" || path.starts_with("/api/");
    if !is_api {
        return false;
    }
    if PUBLIC_API_EXACT.contains(&path) {
        return false;
    }
    !PUBLIC_API_PREFIXES.iter().any(|p| path.starts_with(p))
}

/// Apply the header policy for a response to request `path`. Never overwrites
/// a header that is already present.
pub fn apply_security_headers(path: &str, headers: &mut HeaderMap) {
    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static(REFERRER_POLICY));
    if is_sensitive_api_path(path) {
        headers
            .entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static(API_CACHE_CONTROL));
    }
}

/// axum middleware (`axum::middleware::from_fn`) applying
/// [`apply_security_headers`] to every dashboard response, including fallbacks
/// and nested static services.
pub async fn security_headers_layer(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let mut res = next.run(req).await;
    apply_security_headers(&path, res.headers_mut());
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(h: &'a HeaderMap, name: header::HeaderName) -> Option<&'a str> {
        h.get(name).and_then(|v| v.to_str().ok())
    }

    #[test]
    fn sensitive_api_classification() {
        for p in [
            "/api",
            "/api/me",
            "/api/login",
            "/api/callback",
            "/api/oauth/google/callback",
            "/api/guilds/1/config",
            "/api/teams/t/keys",
            "/api/v1/servers",
            "/api/admin/settings",
            "/api/billing/webhook",
            "/api/slack/events",
        ] {
            assert!(is_sensitive_api_path(p), "{p} should be sensitive");
        }
        for p in [
            "/",
            "/legacy",
            "/app.js",
            "/style.css",
            "/assets/index-abc.js",
            "/teams",
            "/apiary",
            "/api/pubconfig",
            "/api/public/leads",
            "/api/public/leads/meta",
        ] {
            assert!(!is_sensitive_api_path(p), "{p} should not be sensitive");
        }
    }

    #[test]
    fn api_response_gets_full_policy() {
        let mut h = HeaderMap::new();
        apply_security_headers("/api/me", &mut h);
        assert_eq!(get(&h, header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
        assert_eq!(get(&h, header::REFERRER_POLICY), Some(REFERRER_POLICY));
        assert_eq!(get(&h, header::CACHE_CONTROL), Some("no-store"));
    }

    #[test]
    fn no_new_framing_restrictions() {
        for p in ["/", "/api/me", "/assets/x.js", "/api/public/leads"] {
            let mut h = HeaderMap::new();
            apply_security_headers(p, &mut h);
            assert!(h.get(header::X_FRAME_OPTIONS).is_none(), "{p}");
            assert!(h.get(header::CONTENT_SECURITY_POLICY).is_none(), "{p}");
        }
    }

    #[test]
    fn existing_headers_are_preserved() {
        let mut h = HeaderMap::new();
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        h.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(FRAME_ANCESTORS_SELF),
        );
        h.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static(X_FRAME_OPTIONS_SAMEORIGIN),
        );
        apply_security_headers("/api/guilds/1/cases/export", &mut h);
        assert_eq!(get(&h, header::CACHE_CONTROL), Some("no-cache"));
        assert_eq!(get(&h, header::REFERRER_POLICY), Some("no-referrer"));
        assert_eq!(
            get(&h, header::CONTENT_SECURITY_POLICY),
            Some("frame-ancestors 'self'")
        );
        assert_eq!(get(&h, header::X_FRAME_OPTIONS), Some("SAMEORIGIN"));
        assert_eq!(h.get_all(header::CACHE_CONTROL).iter().count(), 1);
    }

    #[test]
    fn static_assets_keep_cache_policy() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        apply_security_headers("/app.js", &mut h);
        assert_eq!(
            get(&h, header::CACHE_CONTROL),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(get(&h, header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
    }

    #[test]
    fn non_api_without_cache_header_stays_uncached_by_policy() {
        // Dev assets / SPA routes: no cache policy is invented for them.
        let mut h = HeaderMap::new();
        apply_security_headers("/assets/index-abc.js", &mut h);
        assert!(h.get(header::CACHE_CONTROL).is_none());
    }

    #[test]
    fn public_api_keeps_cache_policy_absent() {
        let mut h = HeaderMap::new();
        apply_security_headers("/api/pubconfig", &mut h);
        assert!(h.get(header::CACHE_CONTROL).is_none());
        assert_eq!(get(&h, header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
    }

    #[test]
    fn redirect_headers_untouched() {
        let mut h = HeaderMap::new();
        h.insert(
            header::LOCATION,
            HeaderValue::from_static("https://discord.com/oauth2/authorize?x=1"),
        );
        apply_security_headers("/api/login", &mut h);
        assert_eq!(
            get(&h, header::LOCATION),
            Some("https://discord.com/oauth2/authorize?x=1")
        );
        assert_eq!(get(&h, header::CACHE_CONTROL), Some("no-store"));
    }

    #[test]
    fn idempotent() {
        let mut h = HeaderMap::new();
        apply_security_headers("/api/me", &mut h);
        apply_security_headers("/api/me", &mut h);
        assert_eq!(h.get_all(header::X_CONTENT_TYPE_OPTIONS).iter().count(), 1);
        assert_eq!(h.get_all(header::REFERRER_POLICY).iter().count(), 1);
        assert_eq!(h.get_all(header::CACHE_CONTROL).iter().count(), 1);
    }
}
