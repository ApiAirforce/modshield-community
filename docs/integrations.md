# Integrations & extension (the extender contract)

This bot is a **product-agnostic** moderation platform: Discord + Telegram + a web
dashboard, with `airforce` as *one preset*, not a dependency. This page is the
stable contract for extending it **without forking** — all of it is `config.toml`
edits + a restart (plus, for a new account backend, a small Rust impl).

Surfaces split by audience. The first two are **operator-level** (whoever runs
the instance, in `config.toml`); the third is **customer-level** (any team, via a
key minted in the dashboard — no config, no restart):

1. **`[integration]`** *(operator)* — point the bot at *your* backend/LLM (and
   optionally an account bridge for `/link` + `/balance`).
2. **`[[panels]]`** *(operator)* — surface *your product's own data* in the
   operator dashboard (an API the bot proxies, or an embedded page).
3. **`/api/v1`** *(customer)* — a public, versioned REST API. A team mints a
   scoped key and drives *its own* servers' moderation from its own code. See
   §3 below; the customer-facing copy lives on the marketing site's `/docs`.

---

## 1. `[integration]` — backend / AI

```toml
[integration]
preset       = "airforce"            # label only: "airforce" | "generic"
base_url     = "https://your.api"    # OpenAI-compatible base — NO trailing slash, NO /v1
api_key_env  = "MY_LLM_KEY"          # env var NAME holding the key (never the key itself)
default_model = "gpt-4o-mini"        # model /ask uses
# optional account bridge (below); leave bridge_secret_env empty for none:
bridge_secret_env = ""
```

* The section may also be named `[airforce]` (a serde alias) — existing configs
  keep working untouched.
* `/ask` + `/models` light up when the env var named by `api_key_env` holds a key.
  The AI-moderation classifier uses the same key + `base_url` (endpoint =
  `base_url` + `/v1/chat/completions`).
* A **generic buyer stops here**: set `base_url`/`api_key_env` to any
  OpenAI-compatible provider, leave `bridge_secret_env` empty → a pure moderation
  bot with `/ask` + `/models`, no product-specific account skills.

### Account bridge (`/link` + `/balance`) — optional, pluggable

`/link` completes a deep-link verification and `/balance` reads the linked
account. Both sit behind the **`AccountBackend` trait**
(`bot/src/integration.rs`) — they never know which product is behind them:

```rust
#[async_trait]
pub trait AccountBackend: Send + Sync {
    async fn verify_link(&self, channel: &str, token: &str, address: &str, display: Option<&str>)
        -> Result<LinkedAccount, String>;
    async fn account_info(&self, channel: &str, address: &str) -> Result<AccountInfo, String>;
    fn labels(&self) -> &AccountLabels;   // "balance"/"credits", "$"/"€"
}
```

* The airforce preset ships `AirforceBridge` (HMAC-signed bot-bridge) as the
  reference implementation. It activates only when `bridge_secret_env` names a set
  env var.
* **To back the skills with your own product:** implement the trait against your
  API and register it in `main.rs` — the skills themselves stay untouched.
  `balance_word` / `currency` in `[integration]` keep `/balance` product-neutral.
* **Configure nothing** (empty `bridge_secret_env`) and `/link` + `/balance`
  simply don't exist — a pure moderation bot.

---

## 2. `[[panels]]` — external operator-dashboard panels

Show your product's data in the **Operator** tab (bot owners only, gated by
`owner_ids`). Two kinds.

### API-proxy panel (the common case)

```toml
[[panels]]
id          = "tickets"                       # slug [a-z0-9_-], 1..40 → the tab + URL :id
title       = "Support tickets"
kind        = "api"
url         = "https://your.api/admin/tickets"  # https; host is FIXED here
auth_env    = "SUPPORT_API_TOKEN"             # env var NAME of the secret (server-side only)
auth_scheme = "bearer"                        # "bearer" (Authorization: Bearer <v>) | "header" | "none"
auth_header = "X-Api-Key"                     # header name when auth_scheme = "header"
row_path    = "/data"                         # JSON pointer to the array (optional)
columns     = ["id", "subject", "status"]     # optional selection + order
query_allow = ["status", "limit"]             # query keys the operator may forward
timeout_ms  = 5000                            # ≤ 15000
max_bytes   = 262144                          # ≤ 2 MiB
```

**How it works:** the bot fetches `url` server-side, attaches the secret from
`auth_env`, and returns the JSON shaped into a table. The **browser only ever
names the panel `id`** — never a URL — so this is SSRF-safe by construction.

**Your endpoint contract:**
* Authenticate the incoming secret **yourself** and enforce your own authz — the
  bot only proves "an operator asked", it is not your auth server.
* Respond `Content-Type: application/json` within `timeout_ms` and `≤ max_bytes`.
* Preferred shape: a **top-level JSON array** of row objects, or any JSON with
  `row_path` pointing at the array. Common envelopes (`data` / `rows` / `items` /
  `results`) are auto-detected. Non-tabular JSON is shown raw.
* `columns` selects + orders fields; omit it and columns are inferred from the
  first row. Nested object/array cells are shown as compact JSON.

```bash
# minimal endpoint
curl -H "Authorization: Bearer $SUPPORT_API_TOKEN" https://your.api/admin/tickets
# → {"data":[{"id":1,"subject":"Login issue","status":"open"}]}
```

### iframe panel

```toml
[[panels]]
id      = "status"
title   = "Status"
kind    = "iframe"
url     = "https://status.example.com"
sandbox = "allow-scripts allow-same-origin"   # optional; overrides the default token set
```

The dashboard embeds `url` in a sandboxed `<iframe>`. **No secret is attached**
(the browser loads it) — the target must use its own SSO/session. The target must
also **allow being framed**: send `Content-Security-Policy: frame-ancestors
https://<your-dashboard-origin>` and NOT `X-Frame-Options: DENY`. If the frame
stays blank, the target is blocking framing (not a bot bug).

---

## 3. `/api/v1` — public REST API (customer-facing)

Unlike §1/§2 (operator config), this needs no `config.toml` and no restart. **Any
team** mints a key in the dashboard (*team → API keys*) and drives *its own*
servers' moderation programmatically. It is the same store + the same `validate()`
as the dashboard, so the two never drift.

**Auth.** `Authorization: Bearer mb_<id>_<secret>`. The secret is shown once at
creation and stored only as its SHA-256 (`store::ApiKey`); a constant-time compare
authenticates it. Keys are **team-scoped**: a key acts only on servers *its* team
has claimed — there is no platform-admin snapshot for a key, so an unclaimed guild
is a `404`, not a `403`. Scopes: `read` (all `GET`) always; `write` (the `PUT`)
only if requested.

| method | path | scope |
|--------|------|-------|
| GET | `/api/v1/me` | read |
| GET | `/api/v1/servers` | read |
| GET | `/api/v1/servers/:guild/config` | read |
| PUT | `/api/v1/servers/:guild/config/:section` | write |
| GET | `/api/v1/servers/:guild/cases` \| `/strikes` \| `/jails` | read |

Routes + guards live in `bot/src/dashboard.rs` (`require_api_key` /
`require_api_key_guild`), keys in `store::RedbStore` (`create_api_key` /
`verify_api_key` / `revoke_api_key`, cascade-deleted with their team). Read/write
config goes through the shared `guild_config_json` / `save_guild_section`, the
same functions the session-authed dashboard uses. Customer-facing copy is the
site's `/docs` page.

---

## Security model (what the bot guarantees)

* **No client URL** — the browser names a panel `id`; url/host/method/auth/caps
  come from immutable config. SSRF-by-client-URL is structurally impossible.
* **Secret stays server-side** — config holds only env-var *names*; the value is
  read from env and attached inside the proxy, never sent to the browser, never in
  `GET /api/admin/panels`, never logged.
* **Boot validation** — a panel with a bad slug, non-https url (unless
  `allow_private`), a private/loopback/metadata host, or a bad method is **dropped
  with a warning**, never blocks boot.
* **Request hardening** — a dedicated no-redirect client (an allowlisted upstream
  can't 302 the proxy onto a private address), per-request timeout, a bounded
  streaming read capped at `max_bytes`, and a JSON content-type requirement.
* **Operator-gated** — every panel route requires an operator (an `owner_ids`
  identity). Misconfigure `owner_ids` and you expose product-internal data.
* **XSS-safe render** — every upstream value is escaped in the browser; the
  product endpoint is treated as not-fully-trusted.

`allow_private = true` is the escape hatch for on-box dashboards (http/loopback).
A hostname that *resolves* to a private IP still passes the literal check
(DNS-pinning is a future axis) — only set panel URLs you trust.

## Stability

`GET /api/admin/panels` and `GET /api/admin/panels/:id/data` are the stable
contract; the response envelope is additive-only. Named future axes: `kind =
"action"` (POST buttons), `method = "POST"` filter bodies, per-guild/team-scoped
panels, a trait-based `AccountBackend`, and DNS-pinning for the proxy.
