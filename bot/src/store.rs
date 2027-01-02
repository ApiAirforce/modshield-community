//! `redb`-backed adapter implementing the core's storage/config ports.
//!
//! Everything is stored as JSON strings keyed by a string, in three tables:
//! `config` (blob key → JSON config), `strikes` (user id → [`LinkStrike`] JSON),
//! and `jails` (user id → [`JailRecord`] JSON). `redb` is a pure-Rust, ACID,
//! single-file embedded store — no C toolchain; simple ops on our host.
//!
//! `record_link_strike` runs its decay-aware read-modify-write inside a single
//! write transaction, so two rapid repeat violations from the same user can
//! never lose an increment (the atomicity guarantee the port requires).
//!
//! ## Multi-guild keying
//!
//! One instance can moderate many servers. Per-user rows (`strikes`, `jails`)
//! and per-feature config blobs are keyed by **`"{guild_id}:{id}"`** so the same
//! user/feature is isolated per guild. This lives entirely in THIS adapter: the
//! core [`StrikeStore`]/[`JailStore`]/[`ConfigStore`] **port signatures are
//! unchanged**, so the api.airforce backend (single-guild, its own adapter) is
//! unaffected. The single-key trait methods are kept (single-guild / backend
//! parity); the bot uses the guild-scoped `*_in` / `*_for_guild` inherent
//! methods + the `*_for_guild` config helpers. [`RedbStore::migrate_legacy_to_guild_keys`]
//! upgrades an existing single-guild DB to the guild-scoped scheme once.

use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

use airforce_modbot_core::cases::next_case_number;
use airforce_modbot_core::link_filter::next_strike_count;
use airforce_modbot_core::ticket_queue::TicketQueueState;
use airforce_modbot_core::tickets::{SupportTicket, TicketStatus};
use airforce_modbot_core::{
    guild_blob_key, level_for_xp, Case, CaseAction, ConfigStore, JailRecord, JailStore, LinkStrike,
    StrikeStore,
};

const CONFIG: TableDefinition<&str, &str> = TableDefinition::new("config");
const STRIKES: TableDefinition<&str, &str> = TableDefinition::new("strikes");
const JAILS: TableDefinition<&str, &str> = TableDefinition::new("jails");
/// Leveling XP, keyed `"{guild}:{user}"` → [`LevelRecord`] JSON. Empty on a fresh
/// DB (leveling off by default), so the whole plugin is a no-op until enabled.
const LEVELS: TableDefinition<&str, &str> = TableDefinition::new("levels");
/// Moderation cases (mod-log), keyed `"{guild}:{case_id}"`; the per-guild case
/// counter lives in `CONFIG` under `"case_seq:{guild}"`.
const CASES: TableDefinition<&str, &str> = TableDefinition::new("cases");
/// Support tickets (dashboard inbox), keyed `"{guild}:{ticket_id}"`; sequence
/// in CONFIG as `ticket_seq:{guild}`. Channel↔opener maps stay in CONFIG.
const SUPPORT_TICKETS: TableDefinition<&str, &str> = TableDefinition::new("support_tickets");
/// Dashboard accounts (Plan 09), keyed by account id → [`Account`] JSON. Email
/// and identity lookup indexes live in `CONFIG` (`acct_email:` / `acct_idty:`).
const ACCOUNTS: TableDefinition<&str, &str> = TableDefinition::new("accounts");
/// Dashboard **teams** (Plan 10), keyed by team id → [`Team`] JSON. A team owns
/// a set of guilds and has members with a per-team [`TeamRole`]. The reverse
/// indexes (`guild_team:` / `team_guild:` / `acct_team:`) live in `CONFIG`,
/// exactly like the account indexes — so a fresh DB has empty team tables and
/// the whole layer is a no-op (no migration, no `schema_version` bump).
const TEAMS: TableDefinition<&str, &str> = TableDefinition::new("teams");
/// Team membership, keyed `"{team_id}:{account_id}"` → [`TeamMember`] JSON. The
/// composite key gives an O(1) role lookup and a members-of-team prefix scan.
const TEAM_MEMBERS: TableDefinition<&str, &str> = TableDefinition::new("team_members");
/// Pending single-use team invites, keyed by invite token → [`TeamInvite`] JSON.
const TEAM_INVITES: TableDefinition<&str, &str> = TableDefinition::new("team_invites");
/// Public-API keys (Plan 12), keyed by the public key id → [`ApiKey`] JSON. The
/// secret itself is never stored — only its SHA-256. A `team_key:{team_id}:{id}`
/// reverse index in `CONFIG` gives a per-team listing without scanning. Empty on
/// a fresh DB, so the whole API-key layer is a no-op until a key is minted.
const API_KEYS: TableDefinition<&str, &str> = TableDefinition::new("api_keys");
/// Enterprise leads (Plan 22), keyed by lead id → [`crate::leads::Lead`] JSON.
const LEADS: TableDefinition<&str, &str> = TableDefinition::new("leads");
/// Lead thread messages, keyed `"{lead_id}:{msg_id}"` → LeadMessage JSON.
const LEAD_MSGS: TableDefinition<&str, &str> = TableDefinition::new("lead_msgs");
/// Community activity daily buckets (Plan 23). Keys:
/// - `msg:{guild}:{YYYY-MM-DD}:{user}` → [`DayUserMessages`] JSON
/// - `msgch:{guild}:{YYYY-MM-DD}:{channel}` → u32 count as decimal string
/// - `join:{guild}:{YYYY-MM-DD}` → [`DayJoinLeave`] JSON
/// - `priv:{guild}:{user}` → [`ActivityPrivacy`] JSON
/// - `voice:{guild}:{YYYY-MM-DD}:{user}` → u64 seconds (Phase 2)
const ACTIVITY: TableDefinition<&str, &str> = TableDefinition::new("activity");
/// Dashboard / operator alerts (inbox). Keyed by alert id → [`Alert`] JSON.
/// Versions that don't know [`TICKET_ALERTS`] show every row here to anyone whose
/// session lists its scope. Write only through [`put_alert_in`], which keeps
/// ticket warnings out, or change a row in place with [`set_alert_read_in`].
const ALERTS: TableDefinition<&str, &str> = TableDefinition::new("alerts");
/// Alerts of kind [`TICKET_ALERT_KIND`], keyed like [`ALERTS`]. After a rollback
/// an older version on the same file never reads this table.
const TICKET_ALERTS: TableDefinition<&str, &str> = TableDefinition::new("ticket_alerts");
/// The kind the dashboard shows only after a live Discord check.
const TICKET_ALERT_KIND: &str = "ticket_category_unconfirmed";
/// CONFIG key with the number of [`ALERTS`] rows when none was a ticket warning.
/// No older version deletes alerts, so a row one of them adds changes the number.
const ALERTS_CHECKED_KEY: &str = "alerts_without_tickets";

/// Config-blob key recording which storage-key scheme the DB uses (so the
/// one-shot legacy→multi-guild migration runs at most once).
const SCHEMA_KEY: &str = "schema_version";
/// Current scheme: per-(guild,user) keys.
const SCHEMA_GUILD: &str = "2";

/// Per-(guild, user) storage key. Guild ids and user ids are snowflakes (digits
/// only), so the `:` separator can never collide with either part.
fn gkey(guild_id: &str, user_id: &str) -> String {
    format!("{guild_id}:{user_id}")
}

/// A Telegram chat the bot is active in, recorded so the dashboard can list a
/// user's manageable groups (the Bot API can't enumerate a bot's chats, so we
/// remember the ones we see). Keyed in `CONFIG` under `"tgchat:{chat_id}"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TgChat {
    pub chat_id: i64,
    pub title: String,
    pub last_seen_unix: i64,
}

/// CONFIG-key prefix for the Telegram chat registry.
const TG_CHAT_PREFIX: &str = "tgchat:";
/// CONFIG-key prefix for the Slack workspace registry.
const SLACK_TEAM_PREFIX: &str = "slackteam:";

/// Write one alert to the table for its kind inside the caller's transaction. An
/// id stays unique across both tables, and the later write wins.
fn put_alert_in(
    w: &redb::WriteTransaction,
    cfg: &mut redb::Table<'_, &'static str, &'static str>,
    alert: &Alert,
) -> Result<(), String> {
    let json = serde_json::to_string(alert).map_err(|e| e.to_string())?;
    let mut alerts = w.open_table(ALERTS).map_err(|e| e.to_string())?;
    let mut tickets = w.open_table(TICKET_ALERTS).map_err(|e| e.to_string())?;
    let (to, from) = if alert.kind == TICKET_ALERT_KIND {
        (&mut tickets, &mut alerts)
    } else {
        (&mut alerts, &mut tickets)
    };
    from.remove(alert.id.as_str()).map_err(|e| e.to_string())?;
    to.insert(alert.id.as_str(), json.as_str())
        .map_err(|e| e.to_string())?;
    let rows = alerts.len().map_err(|e| e.to_string())?;
    cfg.insert(ALERTS_CHECKED_KEY, rows.to_string().as_str())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Set `read` in the stored JSON of one alert inside the caller's transaction. All
/// other values keep their exact text, including those of fields this version
/// doesn't know. Parsing them could round a number or fail on deep nesting. The
/// row stays in its table, so the number of rows doesn't change either.
fn set_alert_read_in(
    rows: &mut redb::Table<'_, &'static str, &'static str>,
    id: &str,
) -> Result<(), String> {
    let row: Option<std::collections::BTreeMap<String, Box<serde_json::value::RawValue>>> =
        RedbStore::json_row_in(rows, id)?;
    let mut row = row.ok_or_else(|| format!("alert {id} isn't stored as a JSON object"))?;
    let read = serde_json::value::to_raw_value(&true).map_err(|e| e.to_string())?;
    row.insert("read".into(), read);
    let json = serde_json::to_string(&row).map_err(|e| e.to_string())?;
    rows.insert(id, json.as_str()).map_err(|e| e.to_string())?;
    Ok(())
}

/// Move ticket warnings written by an older version out of [`ALERTS`], unchanged,
/// inside the transaction that opens the store. Scans only if that table has
/// gained rows since the last check. A row whose kind can't be read stays, no
/// version can load it as an alert.
fn move_ticket_alerts_in(w: &redb::WriteTransaction) -> Result<(), String> {
    let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
    let mut alerts = w.open_table(ALERTS).map_err(|e| e.to_string())?;
    let mut tickets = w.open_table(TICKET_ALERTS).map_err(|e| e.to_string())?;
    let checked = cfg
        .get(ALERTS_CHECKED_KEY)
        .map_err(|e| e.to_string())?
        .and_then(|v| v.value().parse::<u64>().ok());
    if checked == Some(alerts.len().map_err(|e| e.to_string())?) {
        return Ok(());
    }
    let mut found: Vec<(String, String)> = Vec::new();
    for row in alerts.iter().map_err(|e| e.to_string())? {
        let (id, raw) = row.map_err(|e| e.to_string())?;
        let alert = serde_json::from_str::<serde_json::Value>(raw.value());
        if alert.is_ok_and(|a| a["kind"] == TICKET_ALERT_KIND) {
            found.push((id.value().to_string(), raw.value().to_string()));
        }
    }
    for (id, raw) in &found {
        let differs = tickets
            .insert(id.as_str(), raw.as_str())
            .map_err(|e| e.to_string())?
            .is_some_and(|old| old.value() != raw.as_str());
        if differs {
            return Err(format!(
                "ticket alert {id} differs between the tables alerts and ticket_alerts"
            ));
        }
        alerts.remove(id.as_str()).map_err(|e| e.to_string())?;
    }
    let rows = alerts.len().map_err(|e| e.to_string())?;
    cfg.insert(ALERTS_CHECKED_KEY, rows.to_string().as_str())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// What an acknowledgement decides on, read in the transaction that writes it. A
/// selection before that has its own, older copy.
pub(crate) struct AlertAccess {
    pub(crate) account: Option<Account>,
    /// The raw ids of all servers its teams show the account, with its role there.
    pub(crate) roles: std::collections::HashMap<String, TeamRole>,
    /// The session row. Its content belongs to the dashboard.
    pub(crate) session: String,
}

/// The account of a session, its role on every server its teams show it, by raw
/// id, and the session row.
type SessionAccess = (Account, std::collections::HashMap<String, TeamRole>, String);

/// The alerts [`RedbStore::select_unread`] found, and the scopes it searched.
pub(crate) struct AckSelection {
    pub(crate) scopes: std::collections::HashSet<String>,
    pub(crate) alerts: Vec<AckCandidate>,
}

/// An alert as it was when it was selected. Its row is read again before it is
/// written.
pub(crate) struct AckCandidate {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) scope: String,
}

/// Why an alert was not acknowledged. Nothing was written in any of these cases.
#[derive(Debug)]
pub(crate) enum AckError {
    /// The session behind the request is revoked, expired or not this account's.
    SessionGone,
    /// There is no such alert, or the session must not learn that there is one.
    NotFound,
    /// The session sees the alert but may not acknowledge it.
    Denied,
    /// Like `Denied`, but an unfinished check could still allow it.
    Unverified,
    Store(String),
}

impl From<String> for AckError {
    fn from(e: String) -> Self {
        Self::Store(e)
    }
}

/// A Slack workspace the bot has seen (Events API).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlackTeam {
    pub team_id: String,
    pub name: String,
    pub last_seen_unix: i64,
}

/// Operator-controlled per-account preferences (session policy, notes, flags).
/// Absent / empty fields fall through to global operator settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AccountOperatorPrefs {
    /// Session lifetime override in seconds (`None` = global default).
    #[serde(default)]
    pub session_ttl_secs: Option<i64>,
    /// Max concurrent dashboard sessions for this account (`None` = global).
    #[serde(default)]
    pub max_sessions: Option<u32>,
    /// Refuse impersonation of this account (even by operators).
    #[serde(default)]
    pub block_impersonation: bool,
    /// Free-text operator notes (never shown to the end user).
    #[serde(default)]
    pub admin_notes: String,
    /// Operator tags for filtering (e.g. `vip`, `trial`, `abuse`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional short badge label in the admin accounts list.
    #[serde(default)]
    pub admin_label: Option<String>,
    /// When true, next authenticated request is rejected and sessions cleared
    /// (one-shot force re-login). Cleared after kill.
    #[serde(default)]
    pub require_relogin: bool,
}

/// A dashboard **account** (Plan 09). Email/password is optional (a user can be
/// identity-only); the linked identities are what let the account manage servers.
/// `allow(dead_code)`: the store lands first; the dashboard wiring (Plan 09
/// pieces 2+) consumes it in the following commits.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: bool,
    /// argon2id hash; `None` for an identity-only (no-password) account.
    #[serde(default)]
    pub password_hash: Option<String>,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub identities: Vec<LinkedIdentity>,
    #[serde(default)]
    pub created_unix: i64,
    /// Set by an operator to hard-block this account (login refused + live
    /// sessions dropped). Defaults false; absent in older rows deserializes false.
    #[serde(default)]
    pub disabled: bool,
    /// Optional UI theme preference JSON (`modshield_ui_theme` shape: mode/presetId/colors).
    /// Absent in older rows → `None` (client falls back to localStorage / default).
    #[serde(default)]
    pub ui_theme: Option<serde_json::Value>,
    /// Operator-only customizations for this account.
    #[serde(default)]
    pub operator: AccountOperatorPrefs,
}

/// One OAuth/platform identity linked to an [`Account`].
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LinkedIdentity {
    /// `"telegram"`, `"discord"`, `"google"`, `"github"`, …
    pub provider: String,
    pub provider_user_id: String,
    #[serde(default)]
    pub username: Option<String>,
}

#[allow(dead_code)]
impl Account {
    /// Does this account already carry the given identity?
    pub fn has_identity(&self, provider: &str, uid: &str) -> bool {
        self.identities
            .iter()
            .any(|i| i.provider == provider && i.provider_user_id == uid)
    }
}

/// A member's power within a team (Plan 10 + moderator). Power-ordered:
/// `Owner` runs team lifecycle + membership, `Admin` edits config + claims,
/// `Moderator` reads config and may act on cases/strikes/jails, `Viewer` is
/// read-only. Serialized lowercase in both the [`TeamMember`] row and the
/// `acct_team:` index value. A row whose role fails to deserialize (a future
/// variant seen by an older binary) is **skipped** on read — fail-CLOSED (no
/// access), never fail-open.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamRole {
    Owner,
    Admin,
    /// Staff: view settings + cases; forgive strikes / unjail. No config PUT,
    /// claim, invites, or API keys.
    Moderator,
    Viewer,
}

#[allow(dead_code)]
impl TeamRole {
    /// May this role WRITE guild config / claim / unclaim? Owner + Admin only.
    pub fn can_edit_guild(&self) -> bool {
        matches!(self, TeamRole::Owner | TeamRole::Admin)
    }
    /// May this role take moderation actions (forgive strikes, unjail, …)?
    /// Owner + Admin + Moderator.
    pub fn can_moderate(&self) -> bool {
        matches!(
            self,
            TeamRole::Owner | TeamRole::Admin | TeamRole::Moderator
        )
    }
    /// The lowercase token stored in the `acct_team:` index value.
    pub fn as_str(&self) -> &'static str {
        match self {
            TeamRole::Owner => "owner",
            TeamRole::Admin => "admin",
            TeamRole::Moderator => "moderator",
            TeamRole::Viewer => "viewer",
        }
    }
}

/// A dashboard **team** (Plan 10). Owns a set of opaque guild strings via
/// [`GuildClaim`]s and has members with a [`TeamRole`]. `owner_account_id` is a
/// denormalized pointer to the current owner (who also holds an `Owner`
/// [`TeamMember`] row); the membership row is authoritative, this field is kept
/// in sync in the same txn and used only for the last-owner guard + label.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Team {
    pub id: String,
    pub name: String,
    /// Optional short blurb shown on the teams list and detail header.
    #[serde(default)]
    pub description: String,
    pub owner_account_id: String,
    #[serde(default)]
    pub created_unix: i64,
}

/// One account's membership in a team, keyed `"{team_id}:{account_id}"`.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMember {
    pub team_id: String,
    pub account_id: String,
    pub role: TeamRole,
    #[serde(default)]
    pub added_unix: i64,
    /// Account id of the owner/inviter who added this member (audit seed).
    #[serde(default)]
    pub added_by: String,
}

/// A claim binding an opaque guild string to a team. Stored AS the value of the
/// `guild_team:{guild}` index (index == record, like the `tgchat:` rows).
/// `name`/`icon`/`platform` are snapshotted at claim time (the claimer is a
/// platform-admin, so has them), so an invited Viewer who is NOT a platform
/// admin can still render the server card without a fresh Discord/Telegram call.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuildClaim {
    pub guild: String,
    pub team_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// `"discord"` or `"telegram"`.
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub claimed_by: String,
    #[serde(default)]
    pub claimed_unix: i64,
}

/// Why a guild was not claimed. Nothing was written in any of these cases.
#[derive(Debug, PartialEq, Eq)]
pub enum ClaimError {
    /// The session behind the request has ended, or its account is blocked.
    SessionGone,
    /// The team role or the verified Discord identity is no longer there, or the
    /// Discord claim comes from an impersonated session.
    Forbidden,
    /// A team already holds this guild.
    Taken,
    Store(String),
}

impl From<String> for ClaimError {
    fn from(e: String) -> Self {
        Self::Store(e)
    }
}

/// Inbox alert for operators or team members (Plan: notifications).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Alert {
    pub id: String,
    pub created_unix: i64,
    /// Visibility: `operator`, `account:{id}`, or `guild:{id}`.
    pub scope: String,
    /// `info` | `warn` | `critical`
    pub severity: String,
    /// Machine kind: `lead_new`, `slash_missing_access`, `health_low`, …
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// Optional dashboard path, e.g. `/admin` or `/servers/…?tab=analytics`.
    #[serde(default)]
    pub href: String,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub meta: serde_json::Value,
}

/// A pending team invite (Plan 10). Single-use (the row is deleted on accept)
/// and short-TTL. `email` is an optional pin (the accepting account's email must
/// match). Ownership is never granted by invite — only `Admin`/`Viewer`.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamInvite {
    pub token: String,
    pub team_id: String,
    pub role: TeamRole,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub created_unix: i64,
    pub expires_unix: i64,
}

/// A public-API key (Plan 12). Team-scoped: it authorizes read/write against the
/// servers a team has claimed, and nothing else. The plaintext secret is shown
/// exactly once at creation and never stored — only [`Self::secret_hash`], the
/// SHA-256 of the secret. The full presented key is `mb_{id}_{secret}`; `id` is
/// the public half (safe to display, index and log), `secret` the private half.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ApiKey {
    /// Public key id (16 hex, colon-free) — the table key and the visible prefix.
    pub id: String,
    /// The team whose claimed servers this key may act on.
    pub team_id: String,
    /// Lowercase-hex SHA-256 of the secret half. Never the secret itself.
    pub secret_hash: String,
    /// Granted scopes: `"read"` always; `"write"` only if the creator asked.
    pub scopes: Vec<String>,
    /// Human label so an operator can tell keys apart in the dashboard.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub created_unix: i64,
    /// The account that minted it (audit only).
    #[serde(default)]
    pub created_by: String,
    /// Unix time of the last successful auth, or 0 if never used. Written lazily
    /// (only when it moves by more than a few minutes) to avoid a write per call.
    #[serde(default)]
    pub last_used_unix: i64,
}

#[allow(dead_code)]
impl ApiKey {
    /// Does this key carry the given scope? `"write"` implies `"read"`.
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
            || (scope == "read" && self.scopes.iter().any(|s| s == "write"))
    }
}

/// Open Discord voice session for activity tracking (Plan 23).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct VoiceOpenSession {
    channel_id: String,
    join_unix: i64,
}

/// One member's leveling state in one guild (the row behind `"{guild}:{user}"`).
/// Stores raw XP + the last-grant time; the level is DERIVED from XP via the core
/// curve, so the curve can change without a migration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LevelRecord {
    pub guild_id: String,
    pub user_id: String,
    /// Last-seen display name, refreshed on each grant so a leaderboard can show
    /// names even on Telegram (where a plain-text `<@id>` mention isn't possible).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub xp: u64,
    #[serde(default)]
    pub last_msg_unix: i64,
}

/// The outcome of an XP grant — what the host needs to announce + grant roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XpGain {
    pub new_xp: u64,
    pub old_level: u32,
    pub new_level: u32,
    pub leveled_up: bool,
}

/// Outstanding attempts are counted independently. After a successful retry
/// to the same parent, a subsequent GET can no longer identify which edit
/// landed. There is also no attribution for incidents predating the journal.
#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct TicketEdits {
    pub(crate) attempts: std::collections::BTreeMap<u64, u64>,
    pub(crate) unknown: bool,
}

impl TicketEdits {
    pub(crate) fn is_empty(&self) -> bool {
        !self.unknown && self.attempts.is_empty()
    }

    pub(crate) fn begin(&mut self, target: u64) {
        let n = self.attempts.entry(target).or_default();
        *n = n.saturating_add(1);
        self.unknown |= *n > 1;
    }

    pub(crate) fn confirmed(&mut self, target: u64) {
        // This is the snapshot from BEFORE dispatch. The response accounts
        // only for the current attempt. Even a single older edit can appear
        // to have landed if a human moves the ticket independently.
        self.unknown |= self.attempts.contains_key(&target);
    }
}

/// The embedded store. Cheap to clone-share behind an `Arc`; `redb::Database`
/// is `Send + Sync`.
pub struct RedbStore {
    db: Database,
    #[cfg(test)]
    pub(crate) fail_next_commit: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(crate) fail_next_journal_commit: std::sync::atomic::AtomicBool,
    /// Written once by [`RedbStore::commit_between_reads`].
    #[cfg(test)]
    alert_between_reads: std::sync::Mutex<Option<Alert>>,
}

impl RedbStore {
    /// Open (creating if absent) the database at `path` and ensure every table
    /// exists, so later read transactions never trip over a missing table.
    pub fn open(path: &str) -> Result<Self, String> {
        let db = Database::create(path).map_err(|e| e.to_string())?;
        let w = db.begin_write().map_err(|e| e.to_string())?;
        {
            w.open_table(CONFIG).map_err(|e| e.to_string())?;
            w.open_table(STRIKES).map_err(|e| e.to_string())?;
            w.open_table(JAILS).map_err(|e| e.to_string())?;
            w.open_table(CASES).map_err(|e| e.to_string())?;
            w.open_table(SUPPORT_TICKETS).map_err(|e| e.to_string())?;
            w.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
            w.open_table(TEAMS).map_err(|e| e.to_string())?;
            w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            w.open_table(TEAM_INVITES).map_err(|e| e.to_string())?;
            w.open_table(API_KEYS).map_err(|e| e.to_string())?;
            w.open_table(LEVELS).map_err(|e| e.to_string())?;
            w.open_table(LEADS).map_err(|e| e.to_string())?;
            w.open_table(LEAD_MSGS).map_err(|e| e.to_string())?;
        }
        // On an error nothing is committed and there is no store to serve from.
        move_ticket_alerts_in(&w)?;
        w.commit().map_err(|e| e.to_string())?;
        Ok(Self {
            db,
            #[cfg(test)]
            fail_next_commit: Default::default(),
            #[cfg(test)]
            fail_next_journal_commit: Default::default(),
            #[cfg(test)]
            alert_between_reads: Default::default(),
        })
    }

    fn get_str(&self, table: TableDefinition<&str, &str>, key: &str) -> Option<String> {
        let r = self.db.begin_read().ok()?;
        Self::get_str_in(&r, table, key)
    }

    /// [`Self::get_str`] inside the caller's read transaction.
    fn get_str_in(
        r: &redb::ReadTransaction,
        table: TableDefinition<&str, &str>,
        key: &str,
    ) -> Option<String> {
        let t = r.open_table(table).ok()?;
        let v = t.get(key).ok()??;
        Some(v.value().to_string())
    }

    fn put_str(
        &self,
        table: TableDefinition<&str, &str>,
        key: &str,
        val: &str,
    ) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(table).map_err(|e| e.to_string())?;
            t.insert(key, val).map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    fn del_key(&self, table: TableDefinition<&str, &str>, key: &str) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(table).map_err(|e| e.to_string())?;
            t.remove(key).map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Deserialize every value in `table` into `T`, skipping anything corrupt.
    fn all_values<T: serde::de::DeserializeOwned>(
        &self,
        table: TableDefinition<&str, &str>,
    ) -> Vec<T> {
        let Ok(r) = self.db.begin_read() else {
            return Vec::new();
        };
        Self::all_values_in(&r, table)
    }

    /// [`Self::all_values`] inside the caller's read transaction.
    fn all_values_in<T: serde::de::DeserializeOwned>(
        r: &redb::ReadTransaction,
        table: TableDefinition<&str, &str>,
    ) -> Vec<T> {
        let mut out = Vec::new();
        let Ok(t) = r.open_table(table) else {
            return out;
        };
        if t.is_empty().unwrap_or(true) {
            return out;
        }
        if let Ok(iter) = t.iter() {
            for entry in iter.flatten() {
                if let Ok(v) = serde_json::from_str::<T>(entry.1.value()) {
                    out.push(v);
                }
            }
        }
        out
    }

    // ── canonical (key-parameterised) record logic ───────────────────────────
    // The single-key trait methods and the guild-scoped `*_in` methods both
    // route through these, so the atomic-RMW / snapshot-preserving logic lives
    // exactly once and only the storage KEY differs.

    /// Decay-aware atomic read-modify-write of a strike row at `key`. The stored
    /// record keeps the real `user_id`/`guild_id` regardless of the key scheme.
    fn record_strike_keyed(
        &self,
        key: &str,
        user_id: &str,
        guild_id: &str,
        reason: &str,
        now_unix: i64,
        decay_days: u32,
    ) -> Result<u32, String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let new_count;
        {
            let mut t = w.open_table(STRIKES).map_err(|e| e.to_string())?;
            let prev: Option<LinkStrike> = t
                .get(key)
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok());
            let (prev_count, prev_first, prev_last) = match &prev {
                Some(p) => (p.count, p.first_strike_unix, p.last_strike_unix),
                None => (0, now_unix, 0),
            };
            new_count = next_strike_count(prev_count, prev_last, now_unix, decay_days);
            let first = if new_count == 1 { now_unix } else { prev_first };
            let rec = LinkStrike {
                discord_user_id: user_id.to_string(),
                guild_id: guild_id.to_string(),
                count: new_count,
                first_strike_unix: first,
                last_strike_unix: now_unix,
                last_reason: Some(reason.to_string()),
            };
            let json = serde_json::to_string(&rec).map_err(|e| e.to_string())?;
            t.insert(key, json.as_str()).map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(new_count)
    }

    /// Insert/replace a jail row at `key`, preserving the ORIGINAL role snapshot
    /// on re-jail (passing the freshly read — already stripped — roles would
    /// otherwise lose them).
    #[allow(clippy::too_many_arguments)]
    fn record_jail_keyed(
        &self,
        key: &str,
        user_id: &str,
        guild_id: &str,
        prior_roles: &[String],
        reason: &str,
        jailed_by: &str,
        jailed_at_unix: i64,
        expires_at_unix: Option<i64>,
    ) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(JAILS).map_err(|e| e.to_string())?;
            let existing: Option<JailRecord> = t
                .get(key)
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok());
            let roles = existing
                .map(|e| e.prior_roles)
                .unwrap_or_else(|| prior_roles.to_vec());
            let rec = JailRecord {
                discord_user_id: user_id.to_string(),
                guild_id: guild_id.to_string(),
                prior_roles: roles,
                reason: Some(reason.to_string()),
                jailed_by: jailed_by.to_string(),
                jailed_at_unix,
                expires_at_unix,
            };
            let json = serde_json::to_string(&rec).map_err(|e| e.to_string())?;
            t.insert(key, json.as_str()).map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    fn get_jail_by_key(&self, key: &str) -> Option<JailRecord> {
        self.get_str(JAILS, key)
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    // ── guild-scoped API (what the multi-guild bot uses) ─────────────────────

    /// Guild-scoped strike record: the same user is counted independently per
    /// server. Same atomicity guarantee as the single-guild path.
    pub fn record_link_strike_in(
        &self,
        guild_id: &str,
        user_id: &str,
        reason: &str,
        now_unix: i64,
        decay_days: u32,
    ) -> Result<u32, String> {
        self.record_strike_keyed(
            &gkey(guild_id, user_id),
            user_id,
            guild_id,
            reason,
            now_unix,
            decay_days,
        )
    }

    /// Clear a user's strikes in ONE guild. Idempotent.
    pub fn reset_link_strikes_in(&self, guild_id: &str, user_id: &str) -> Result<(), String> {
        self.del_key(STRIKES, &gkey(guild_id, user_id))
    }

    /// Most-recent strike rows for ONE guild, newest first (admin list).
    pub fn list_link_strikes_for_guild(&self, guild_id: &str, limit: u32) -> Vec<LinkStrike> {
        let mut v: Vec<LinkStrike> = self
            .all_values::<LinkStrike>(STRIKES)
            .into_iter()
            .filter(|s| s.guild_id == guild_id)
            .collect();
        v.sort_by_key(|x| Reverse(x.last_strike_unix));
        v.truncate(limit as usize);
        v
    }

    /// Guild-scoped jail record (preserves the snapshot on re-jail).
    #[allow(clippy::too_many_arguments)]
    pub fn record_jail_in(
        &self,
        guild_id: &str,
        user_id: &str,
        prior_roles: &[String],
        reason: &str,
        jailed_by: &str,
        jailed_at_unix: i64,
        expires_at_unix: Option<i64>,
    ) -> Result<(), String> {
        self.record_jail_keyed(
            &gkey(guild_id, user_id),
            user_id,
            guild_id,
            prior_roles,
            reason,
            jailed_by,
            jailed_at_unix,
            expires_at_unix,
        )
    }

    /// The active jail record for a user IN a specific guild, if any.
    pub fn get_jail_in(&self, guild_id: &str, user_id: &str) -> Option<JailRecord> {
        self.get_jail_by_key(&gkey(guild_id, user_id))
    }

    /// Remove a user's jail record in ONE guild (on unjail). Idempotent.
    pub fn remove_jail_in(&self, guild_id: &str, user_id: &str) -> Result<(), String> {
        self.del_key(JAILS, &gkey(guild_id, user_id))
    }

    /// All jail records for ONE guild, newest first (admin list).
    pub fn list_jails_for_guild(&self, guild_id: &str, limit: u32) -> Vec<JailRecord> {
        let mut v: Vec<JailRecord> = self
            .all_values::<JailRecord>(JAILS)
            .into_iter()
            .filter(|j| j.guild_id == guild_id)
            .collect();
        v.sort_by_key(|x| Reverse(x.jailed_at_unix));
        v.truncate(limit as usize);
        v
    }

    // ── flood penalty (persisted "recently tripped" memory) ──────────────────
    // Stored in CONFIG under "flood_trip:{guild}:{user}" so it survives a restart
    // (the in-RAM sliding window does not). Lets the host keep deleting an
    // in-progress raider's messages for a cooldown after a restart, instead of
    // instantly forgiving them. See `flood_filter::flood_penalty_active`.

    fn flood_trip_key(guild_id: &str, user_id: &str) -> String {
        format!("flood_trip:{}", gkey(guild_id, user_id))
    }

    /// Record that a user tripped the flood filter in a guild at `now_unix`.
    pub fn record_flood_trip_in(
        &self,
        guild_id: &str,
        user_id: &str,
        now_unix: i64,
    ) -> Result<(), String> {
        self.put_str(
            CONFIG,
            &Self::flood_trip_key(guild_id, user_id),
            &now_unix.to_string(),
        )
    }

    /// The last time a user tripped the flood filter in a guild, if recorded.
    pub fn recent_flood_trip_in(&self, guild_id: &str, user_id: &str) -> Option<i64> {
        self.get_str(CONFIG, &Self::flood_trip_key(guild_id, user_id))
            .and_then(|s| s.parse().ok())
    }

    /// Clear a user's persisted flood-trip (lifts the penalty box). Called when an
    /// admin releases them (`/unjail`, `/strikes reset`) and opportunistically by
    /// the host once a trip has expired, so the rows can't accumulate. Idempotent.
    pub fn clear_flood_trip_in(&self, guild_id: &str, user_id: &str) -> Result<(), String> {
        self.del_key(CONFIG, &Self::flood_trip_key(guild_id, user_id))
    }

    // ── AI-moderation daily call budget (per guild, self-resetting) ───────────
    // ONE CONFIG row per guild holds "{utc_day}:{count}". Reading on a new day
    // reports 0; incrementing on a new day resets to 1. One row per guild (no
    // per-day key growth), atomic RMW so concurrent messages can't lose a count.

    fn ai_usage_key(guild_id: &str) -> String {
        format!("ai_usage:{guild_id}")
    }

    /// Classifier calls already made for this guild on UTC day `today`
    /// (`"YYYYMMDD"`). `0` once the day rolls over.
    pub fn ai_calls_today(&self, guild_id: &str, today: &str) -> u32 {
        self.get_str(CONFIG, &Self::ai_usage_key(guild_id))
            .and_then(|s| {
                let (day, count) = s.split_once(':')?;
                if day == today {
                    count.parse().ok()
                } else {
                    Some(0)
                }
            })
            .unwrap_or(0)
    }

    /// Atomically reserve one classifier call for this guild on `today` **iff**
    /// the count is still under `cap`. Returns the new count on success, or `None`
    /// when the cap is already reached (or on a store error — the caller then
    /// skips the call, which is the safe direction). The compare and the increment
    /// happen in ONE write transaction, so this is a true **hard** cap: concurrent
    /// messages can't overshoot it. Resets to 1 when the stored day differs.
    pub fn try_incr_ai_calls_today(&self, guild_id: &str, today: &str, cap: u32) -> Option<u32> {
        let w = self.db.begin_write().ok()?;
        let result;
        {
            let key = Self::ai_usage_key(guild_id);
            let mut t = w.open_table(CONFIG).ok()?;
            let prev = t
                .get(key.as_str())
                .ok()?
                .and_then(|v| {
                    let (day, count) = v.value().split_once(':')?;
                    if day == today {
                        count.parse::<u32>().ok()
                    } else {
                        Some(0)
                    }
                })
                .unwrap_or(0);
            if prev >= cap {
                result = None;
            } else {
                let n = prev.saturating_add(1);
                t.insert(key.as_str(), format!("{today}:{n}").as_str())
                    .ok()?;
                result = Some(n);
            }
        }
        w.commit().ok()?;
        result
    }

    // ── cases (mod-log / case system) ────────────────────────────────────────

    /// Record a moderation case, assigning the next **per-guild** case number
    /// atomically (counter + row written in one transaction). Returns the new id.
    #[allow(clippy::too_many_arguments)]
    pub fn add_case(
        &self,
        guild_id: &str,
        user_id: &str,
        mod_id: &str,
        action: CaseAction,
        reason: &str,
        created_unix: i64,
        duration_secs: Option<u64>,
    ) -> Result<u64, String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let id;
        {
            let seq_key = format!("case_seq:{guild_id}");
            let mut cfg_t = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            let prev: u64 = cfg_t
                .get(seq_key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| v.value().parse().ok())
                .unwrap_or(0);
            id = next_case_number(prev);
            cfg_t
                .insert(seq_key.as_str(), id.to_string().as_str())
                .map_err(|e| e.to_string())?;

            let case = Case {
                id,
                guild_id: guild_id.to_string(),
                user_id: user_id.to_string(),
                mod_id: mod_id.to_string(),
                action,
                reason: reason.to_string(),
                created_unix,
                duration_secs,
                status: Default::default(),
                notes: String::new(),
                assignee_id: String::new(),
                updated_unix: created_unix,
            };
            let json = serde_json::to_string(&case).map_err(|e| e.to_string())?;
            let mut cases_t = w.open_table(CASES).map_err(|e| e.to_string())?;
            cases_t
                .insert(format!("{guild_id}:{id}").as_str(), json.as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// A specific case by guild + id.
    pub fn get_case(&self, guild_id: &str, id: u64) -> Option<Case> {
        self.get_str(CASES, &format!("{guild_id}:{id}"))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// One user's cases in a guild, newest first.
    pub fn list_cases_for_user(&self, guild_id: &str, user_id: &str, limit: u32) -> Vec<Case> {
        let mut v: Vec<Case> = self
            .all_values::<Case>(CASES)
            .into_iter()
            .filter(|c| c.guild_id == guild_id && c.user_id == user_id)
            .collect();
        v.sort_by_key(|x| Reverse(x.id));
        v.truncate(limit as usize);
        v
    }

    /// Update workflow fields on an existing case (status / notes / assignee).
    pub fn update_case(&self, case: &Case) -> Result<(), String> {
        let json = serde_json::to_string(case).map_err(|e| e.to_string())?;
        self.put_str(CASES, &format!("{}:{}", case.guild_id, case.id), &json)
    }

    /// A guild's cases, newest first. Part of the case-store API; consumed by the
    /// web dashboard (Plan 06) / a future guild-wide mod-log view.
    #[allow(dead_code)]
    pub fn list_cases_for_guild(&self, guild_id: &str, limit: u32) -> Vec<Case> {
        let mut v: Vec<Case> = self
            .all_values::<Case>(CASES)
            .into_iter()
            .filter(|c| c.guild_id == guild_id)
            .collect();
        v.sort_by_key(|x| Reverse(x.id));
        v.truncate(limit as usize);
        v
    }

    // ── Telegram chat registry (for the dashboard's group picker) ────────────
    // The Telegram Bot API can't list the chats a bot is in, so the bot records
    // each group it sees. One CONFIG row per chat under "tgchat:{chat_id}"; the
    // caller upserts only on first sight per process (see the telegram module),
    // so this is not a per-message write.

    /// Record/refresh a Telegram chat the bot is active in (title + last-seen).
    pub fn record_tg_chat(&self, chat_id: i64, title: &str, now_unix: i64) -> Result<(), String> {
        let rec = TgChat {
            chat_id,
            title: title.to_string(),
            last_seen_unix: now_unix,
        };
        let json = serde_json::to_string(&rec).map_err(|e| e.to_string())?;
        self.put_str(CONFIG, &format!("{TG_CHAT_PREFIX}{chat_id}"), &json)
    }

    /// Every Telegram chat the dashboard can offer: the ones the bot has *seen*
    /// (the `tgchat:` registry, with real titles) PLUS any it has *config* for
    /// (a `tg:<chat_id>:…` blob from a mod command) even if it hasn't seen a
    /// message since its last restart. The Bot API can't enumerate a bot's chats,
    /// so without the config fallback a just-restarted bot would show an empty
    /// picker until someone posts. Most-recently-seen first; config-only chats
    /// (last_seen 0) sort last and get their real title once a message arrives.
    pub fn known_tg_chats(&self) -> Vec<TgChat> {
        use std::collections::HashMap;
        let mut by_id: HashMap<i64, TgChat> = HashMap::new();
        let Ok(r) = self.db.begin_read() else {
            return Vec::new();
        };
        let Ok(t) = r.open_table(CONFIG) else {
            return Vec::new();
        };
        let Ok(iter) = t.iter() else {
            return Vec::new();
        };
        for entry in iter.flatten() {
            let key = entry.0.value();
            if let Some(rest) = key.strip_prefix(TG_CHAT_PREFIX) {
                // explicit registry row — has the real title. `tgchat:{chat_id}`
                let _ = rest; // chat_id is inside the value too
                if let Ok(c) = serde_json::from_str::<TgChat>(entry.1.value()) {
                    by_id.insert(c.chat_id, c);
                }
            } else if let Some(rest) = key.strip_prefix("tg:") {
                // config blob for a tg guild: `tg:{chat_id}:{base}` → surface it.
                if let Some(id) = rest.split(':').next().and_then(|s| s.parse::<i64>().ok()) {
                    by_id.entry(id).or_insert(TgChat {
                        chat_id: id,
                        title: String::new(),
                        last_seen_unix: 0,
                    });
                }
            }
        }
        let mut out: Vec<TgChat> = by_id.into_values().collect();
        out.sort_by_key(|x| Reverse(x.last_seen_unix));
        out
    }

    /// Record/refresh a Slack workspace the bot receives events for.
    pub fn record_slack_team(
        &self,
        team_id: &str,
        name: &str,
        now_unix: i64,
    ) -> Result<(), String> {
        let rec = SlackTeam {
            team_id: team_id.to_string(),
            name: name.to_string(),
            last_seen_unix: now_unix,
        };
        let json = serde_json::to_string(&rec).map_err(|e| e.to_string())?;
        self.put_str(CONFIG, &format!("{SLACK_TEAM_PREFIX}{team_id}"), &json)
    }

    /// True when this guild id is a known Slack workspace (`slack:TEAM`).
    pub fn is_known_slack_guild(&self, guild: &str) -> bool {
        let Some(team_id) = guild.strip_prefix("slack:") else {
            return false;
        };
        if team_id.is_empty() {
            return false;
        }
        self.known_slack_teams()
            .iter()
            .any(|t| t.team_id == team_id)
    }

    /// Lookup a registered Slack workspace by guild key or bare team id.
    pub fn slack_team_by_guild(&self, guild: &str) -> Option<SlackTeam> {
        let team_id = guild.strip_prefix("slack:").unwrap_or(guild);
        self.known_slack_teams()
            .into_iter()
            .find(|t| t.team_id == team_id)
    }

    /// Known Slack workspaces (registry + any `slack:{team}:…` config blobs).
    pub fn known_slack_teams(&self) -> Vec<SlackTeam> {
        use std::collections::HashMap;
        let mut by_id: HashMap<String, SlackTeam> = HashMap::new();
        let Ok(r) = self.db.begin_read() else {
            return Vec::new();
        };
        let Ok(t) = r.open_table(CONFIG) else {
            return Vec::new();
        };
        let Ok(iter) = t.iter() else {
            return Vec::new();
        };
        for entry in iter.flatten() {
            let key = entry.0.value();
            if let Some(rest) = key.strip_prefix(SLACK_TEAM_PREFIX) {
                if let Ok(c) = serde_json::from_str::<SlackTeam>(entry.1.value()) {
                    by_id.insert(c.team_id.clone(), c);
                } else {
                    by_id.insert(
                        rest.to_string(),
                        SlackTeam {
                            team_id: rest.to_string(),
                            name: String::new(),
                            last_seen_unix: 0,
                        },
                    );
                }
            } else if let Some(rest) = key.strip_prefix("slack:") {
                if let Some(id) = rest.split(':').next() {
                    if !id.is_empty() {
                        by_id.entry(id.to_string()).or_insert(SlackTeam {
                            team_id: id.to_string(),
                            name: String::new(),
                            last_seen_unix: 0,
                        });
                    }
                }
            }
        }
        let mut out: Vec<SlackTeam> = by_id.into_values().collect();
        out.sort_by_key(|x| Reverse(x.last_seen_unix));
        out
    }
}

/// Dashboard account store (Plan 09). `allow(dead_code)` until the dashboard
/// auth wiring (pieces 2+) consumes these in the following commits.
#[allow(dead_code)]
impl RedbStore {
    // ── Dashboard accounts (Plan 09) ─────────────────────────────────────────
    // Accounts live in ACCOUNTS keyed by id; two CONFIG indexes point at the id:
    // `acct_email:{email}` and `acct_idty:{provider}:{uid}`. Indexes are written
    // in the same txn as the account, and reads re-validate against the account
    // (so a stale index — e.g. after an unlink — never returns a wrong account).

    pub fn get_account(&self, id: &str) -> Option<Account> {
        self.get_str(ACCOUNTS, id)
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// Account owning `email` (case-insensitive), re-validated.
    pub fn find_account_by_email(&self, email: &str) -> Option<Account> {
        let id = self.get_str(CONFIG, &Self::acct_email_key(email))?;
        let acct = self.get_account(&id)?;
        // re-validate: the account must still claim this email.
        match &acct.email {
            Some(e) if e.eq_ignore_ascii_case(email) => Some(acct),
            _ => None,
        }
    }

    /// Account carrying the `(provider, uid)` identity, re-validated.
    pub fn find_account_by_identity(&self, provider: &str, uid: &str) -> Option<Account> {
        let id = self.get_str(CONFIG, &Self::acct_idty_key(provider, uid))?;
        let acct = self.get_account(&id)?;
        acct.has_identity(provider, uid).then_some(acct)
    }

    /// Upsert an account and (re)point its email + identity indexes at it, in one
    /// write transaction. The caller is responsible for uniqueness (check
    /// `find_account_by_*` first); the indexes here only ever ADD/refresh — an
    /// unlink must clear its own index via [`RedbStore::clear_identity_index`].
    pub fn save_account(&self, acct: &Account) -> Result<(), String> {
        let json = serde_json::to_string(acct).map_err(|e| e.to_string())?;
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut a = w.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
            a.insert(acct.id.as_str(), json.as_str())
                .map_err(|e| e.to_string())?;
            let mut c = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            if let Some(email) = &acct.email {
                c.insert(Self::acct_email_key(email).as_str(), acct.id.as_str())
                    .map_err(|e| e.to_string())?;
            }
            for idty in &acct.identities {
                c.insert(
                    Self::acct_idty_key(&idty.provider, &idty.provider_user_id).as_str(),
                    acct.id.as_str(),
                )
                .map_err(|e| e.to_string())?;
            }
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Drop the lookup index for one identity (used when unlinking it). The
    /// account row itself is updated separately via `save_account`.
    pub fn clear_identity_index(&self, provider: &str, uid: &str) -> Result<(), String> {
        self.del_key(CONFIG, &Self::acct_idty_key(provider, uid))
    }

    /// Drop the lookup index for an email (used when an account changes its
    /// address, so the old one is freed for re-registration). Reads already
    /// re-validate, so a lingering row is never *unsafe* — this keeps the address
    /// re-usable. Idempotent.
    pub fn clear_email_index(&self, email: &str) -> Result<(), String> {
        self.del_key(CONFIG, &Self::acct_email_key(email))
    }

    fn acct_email_key(email: &str) -> String {
        format!("acct_email:{}", email.trim().to_lowercase())
    }
    fn acct_idty_key(provider: &str, uid: &str) -> String {
        format!("acct_idty:{provider}:{uid}")
    }

    /// Delete a `CONFIG` blob (used for the ephemeral link/verify/reset token
    /// rows the dashboard stores there). Idempotent.
    pub fn delete_config_blob(&self, key: &str) -> Result<(), String> {
        self.del_key(CONFIG, key)
    }

    // ── config audit log (dashboard / API config writes) ─────────────────────

    fn config_audit_key(guild_id: &str) -> String {
        format!("config_audit:{guild_id}")
    }

    /// Append one config-change audit entry (newest first, capped).
    pub fn push_config_audit(&self, guild_id: &str, entry: ConfigAuditEntry) -> Result<(), String> {
        let key = Self::config_audit_key(guild_id);
        let mut list: Vec<ConfigAuditEntry> = self
            .get_config_blob(&key)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        list.insert(0, entry);
        list.truncate(200);
        let json = serde_json::to_string(&list).map_err(|e| e.to_string())?;
        self.set_config_blob(&key, &json)
    }

    /// Recent config changes for a guild (newest first).
    pub fn list_config_audit(&self, guild_id: &str, limit: u32) -> Vec<ConfigAuditEntry> {
        let key = Self::config_audit_key(guild_id);
        let mut list: Vec<ConfigAuditEntry> = self
            .get_config_blob(&key)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        list.truncate(limit.min(200) as usize);
        list
    }
}

/// One config mutation for staff audit (who changed which section).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConfigAuditEntry {
    pub unix: i64,
    pub actor_id: String,
    #[serde(default)]
    pub actor_label: String,
    /// `dashboard` | `api` | `import` | `clone`
    pub source: String,
    /// Section name, or `*` / comma list for multi-section ops.
    pub section: String,
    /// `put` | `import` | `clone`
    pub action: String,
}

/// Dashboard team store (Plan 10). Same discipline as the account store: each
/// mutation is a single write transaction that keeps the `CONFIG` reverse
/// indexes in sync with the authoritative table row, and every reverse-index
/// read re-validates against the row it points at (so a stale index — after a
/// role change, unclaim, or team delete — never grants wrong access). Guild
/// strings are opaque (`"tg:<chat>"` carries a colon), so every index embeds the
/// guild LAST, after a colon-free 32-hex id, keeping all splits unambiguous.
#[allow(dead_code)]
impl RedbStore {
    fn team_member_key(team_id: &str, account_id: &str) -> String {
        format!("{team_id}:{account_id}")
    }
    fn guild_team_key(guild: &str) -> String {
        format!("guild_team:{guild}")
    }
    fn team_guild_key(team_id: &str, guild: &str) -> String {
        format!("team_guild:{team_id}:{guild}")
    }
    fn acct_team_key(account_id: &str, team_id: &str) -> String {
        format!("acct_team:{account_id}:{team_id}")
    }

    /// Every `CONFIG` `(key, value)` whose key starts with `prefix`. Small-N
    /// helper for the reverse-index prefix scans (mirrors `known_tg_chats`).
    pub(crate) fn config_pairs_with_prefix(&self, prefix: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Ok(r) = self.db.begin_read() else {
            return out;
        };
        let Ok(t) = r.open_table(CONFIG) else {
            return out;
        };
        let Ok(iter) = t.iter() else { return out };
        for e in iter.flatten() {
            let key = e.0.value();
            if key.starts_with(prefix) {
                out.push((key.to_string(), e.1.value().to_string()));
            }
        }
        out
    }

    /// Every guild that has a config blob for `base_key`, as `(guild_id, json)`.
    /// The social-alerts poller uses this to find guilds with alerts configured
    /// without a separate guild registry. Guild ids may contain a `:` (`tg:123`),
    /// but the stored key is `"{guild}:{base_key}"`, so stripping the
    /// `":{base_key}"` suffix recovers the guild unambiguously.
    pub fn configs_with_suffix(&self, base_key: &str) -> Vec<(String, String)> {
        let suffix = format!(":{base_key}");
        let mut out = Vec::new();
        let Ok(r) = self.db.begin_read() else {
            return out;
        };
        let Ok(t) = r.open_table(CONFIG) else {
            return out;
        };
        let Ok(iter) = t.iter() else { return out };
        for e in iter.flatten() {
            if let Some(guild) = e.0.value().strip_suffix(&suffix) {
                out.push((guild.to_string(), e.1.value().to_string()));
            }
        }
        out
    }

    /// Last-seen external item id for a social watch (per guild + watch), so the
    /// poller only announces genuinely new items.
    pub fn social_last_seen(&self, guild: &str, watch_key: &str) -> Option<String> {
        self.get_str(CONFIG, &format!("social_seen:{guild}:{watch_key}"))
    }

    pub fn set_social_last_seen(
        &self,
        guild: &str,
        watch_key: &str,
        item_id: &str,
    ) -> Result<(), String> {
        self.put_str(CONFIG, &format!("social_seen:{guild}:{watch_key}"), item_id)
    }

    /// Last unix time a scheduled message fired (per guild + message key), so the
    /// recurring-message poller reposts only after the interval has elapsed.
    /// `None` = never fired (the poller seeds it and skips posting once).
    pub fn sched_last_run(&self, guild: &str, msg_key: &str) -> Option<i64> {
        self.get_str(CONFIG, &format!("sched_run:{guild}:{msg_key}"))
            .and_then(|s| s.parse().ok())
    }

    pub fn set_sched_last_run(&self, guild: &str, msg_key: &str, unix: i64) -> Result<(), String> {
        self.put_str(
            CONFIG,
            &format!("sched_run:{guild}:{msg_key}"),
            &unix.to_string(),
        )
    }

    // ── temp voice channels ──────────────────────────────────────────────────
    // A flat set of the bot-created "join to create" channels, keyed by guild +
    // channel id, so a member leaving a channel can be told whether it's one of
    // ours (delete-when-empty) or a normal channel (leave alone).

    pub fn remember_temp_vc(&self, guild: &str, channel_id: u64) -> Result<(), String> {
        self.put_str(CONFIG, &format!("tempvc:{guild}:{channel_id}"), "1")
    }

    pub fn is_temp_vc(&self, guild: &str, channel_id: u64) -> bool {
        self.get_str(CONFIG, &format!("tempvc:{guild}:{channel_id}"))
            .is_some()
    }

    pub fn forget_temp_vc(&self, guild: &str, channel_id: u64) -> Result<(), String> {
        let _ = self.del_key(CONFIG, &format!("tempvc_owner:{guild}:{channel_id}"));
        self.del_key(CONFIG, &format!("tempvc:{guild}:{channel_id}"))
    }

    /// Who created a temp VC (for owner controls: rename / limit / lock).
    pub fn remember_temp_vc_owner(
        &self,
        guild: &str,
        channel_id: u64,
        owner_id: u64,
    ) -> Result<(), String> {
        self.put_str(
            CONFIG,
            &format!("tempvc_owner:{guild}:{channel_id}"),
            &owner_id.to_string(),
        )
    }

    pub fn temp_vc_owner(&self, guild: &str, channel_id: u64) -> Option<u64> {
        self.get_str(CONFIG, &format!("tempvc_owner:{guild}:{channel_id}"))
            .and_then(|s| s.parse().ok())
    }

    // ── starboard ────────────────────────────────────────────────────────────
    // Maps a source message → the starboard post id so we update in place instead
    // of double-posting when the star count rises.

    pub fn starboard_post(&self, guild: &str, source_msg: &str) -> Option<String> {
        self.get_str(CONFIG, &format!("starboard:{guild}:{source_msg}"))
    }

    pub fn set_starboard_post(
        &self,
        guild: &str,
        source_msg: &str,
        board_msg: &str,
    ) -> Result<(), String> {
        self.put_str(
            CONFIG,
            &format!("starboard:{guild}:{source_msg}"),
            board_msg,
        )
    }

    pub fn clear_starboard_post(&self, guild: &str, source_msg: &str) -> Result<(), String> {
        self.del_key(CONFIG, &format!("starboard:{guild}:{source_msg}"))
    }

    // ── tickets ──────────────────────────────────────────────────────────────
    // Open ticket channels: channel_id → opener user id. One open ticket per user
    // is also indexed so a second 🎫 doesn't open a flood of channels.
    // Durable rows live in SUPPORT_TICKETS; `ticket_rec_ch:` maps channel → id.

    pub fn remember_ticket(
        &self,
        guild: &str,
        channel_id: u64,
        opener_id: u64,
    ) -> Result<(), String> {
        self.put_str(
            CONFIG,
            &format!("ticket:{guild}:{channel_id}"),
            &opener_id.to_string(),
        )?;
        self.put_str(
            CONFIG,
            &format!("ticket_user:{guild}:{opener_id}"),
            &channel_id.to_string(),
        )
    }

    pub fn ticket_opener(&self, guild: &str, channel_id: u64) -> Option<u64> {
        self.get_str(CONFIG, &format!("ticket:{guild}:{channel_id}"))
            .and_then(|s| s.parse().ok())
    }

    pub fn ticket_channel_for_user(&self, guild: &str, opener_id: u64) -> Option<u64> {
        self.get_str(CONFIG, &format!("ticket_user:{guild}:{opener_id}"))
            .and_then(|s| s.parse().ok())
    }

    pub fn forget_ticket(&self, guild: &str, channel_id: u64) -> Result<(), String> {
        if let Some(opener) = self.ticket_opener(guild, channel_id) {
            let _ = self.del_key(CONFIG, &format!("ticket_user:{guild}:{opener}"));
        }
        let _ = self.del_key(CONFIG, &format!("ticket_rec_ch:{guild}:{channel_id}"));
        self.del_key(CONFIG, &format!("ticket:{guild}:{channel_id}"))
    }

    /// Create a durable support-ticket row and bind channel→ticket id.
    #[allow(clippy::too_many_arguments)]
    pub fn add_support_ticket(
        &self,
        guild_id: &str,
        channel_id: u64,
        opener_id: u64,
        type_id: &str,
        priority: i32,
        label: &str,
        created_unix: i64,
    ) -> Result<SupportTicket, String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let ticket;
        {
            let seq_key = format!("ticket_seq:{guild_id}");
            let mut cfg_t = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            let prev: u64 = cfg_t
                .get(seq_key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| v.value().parse().ok())
                .unwrap_or(0);
            let id = next_case_number(prev);
            cfg_t
                .insert(seq_key.as_str(), id.to_string().as_str())
                .map_err(|e| e.to_string())?;

            let type_s = if type_id.trim().is_empty() {
                "default"
            } else {
                type_id.trim()
            };
            ticket = SupportTicket {
                id,
                guild_id: guild_id.to_string(),
                channel_id: channel_id.to_string(),
                opener_id: opener_id.to_string(),
                type_id: type_s.to_string(),
                status: TicketStatus::Open,
                assignee_id: String::new(),
                notes: String::new(),
                priority,
                label: label.to_string(),
                created_unix,
                updated_unix: created_unix,
                closed_unix: 0,
                case_id: None,
            };
            let json = serde_json::to_string(&ticket).map_err(|e| e.to_string())?;
            let mut tt = w.open_table(SUPPORT_TICKETS).map_err(|e| e.to_string())?;
            tt.insert(format!("{guild_id}:{id}").as_str(), json.as_str())
                .map_err(|e| e.to_string())?;
            cfg_t
                .insert(
                    format!("ticket_rec_ch:{guild_id}:{channel_id}").as_str(),
                    id.to_string().as_str(),
                )
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(ticket)
    }

    pub fn get_support_ticket(&self, guild_id: &str, id: u64) -> Option<SupportTicket> {
        self.get_str(SUPPORT_TICKETS, &format!("{guild_id}:{id}"))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn support_ticket_id_for_channel(&self, guild: &str, channel_id: u64) -> Option<u64> {
        self.get_str(CONFIG, &format!("ticket_rec_ch:{guild}:{channel_id}"))
            .and_then(|s| s.parse().ok())
    }

    pub fn list_support_tickets_for_guild(&self, guild_id: &str, limit: u32) -> Vec<SupportTicket> {
        let mut v: Vec<SupportTicket> = self
            .all_values::<SupportTicket>(SUPPORT_TICKETS)
            .into_iter()
            .filter(|t| t.guild_id == guild_id)
            .collect();
        v.sort_by_key(|x| Reverse(x.id));
        v.truncate(limit as usize);
        v
    }

    pub fn update_support_ticket(&self, ticket: &SupportTicket) -> Result<(), String> {
        let json = serde_json::to_string(ticket).map_err(|e| e.to_string())?;
        let key = format!("{}:{}", ticket.guild_id, ticket.id);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut tickets = w.open_table(SUPPORT_TICKETS).map_err(|e| e.to_string())?;
            tickets
                .insert(key.as_str(), json.as_str())
                .map_err(|e| e.to_string())?;
            if ticket.status == TicketStatus::Closed {
                if let Ok(ch) = ticket.channel_id.trim().parse::<u64>() {
                    let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
                    // Dashboard closure is reversible. Only the permanent Discord
                    // teardown can discard a live or unattributed edit.
                    if Self::ticket_edits_in(&cfg, ch)?.is_empty() {
                        cfg.remove(Self::moving_key(ch).as_str())
                            .map_err(|e| e.to_string())?;
                        cfg.remove(Self::incident_key(ch).as_str())
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Mark ticket closed by Discord channel (idempotent if already closed / missing).
    pub fn close_support_ticket_by_channel(
        &self,
        guild: &str,
        channel_id: u64,
        closed_unix: i64,
    ) -> Result<(), String> {
        let Some(id) = self.support_ticket_id_for_channel(guild, channel_id) else {
            return Ok(());
        };
        let Some(mut t) = self.get_support_ticket(guild, id) else {
            return Ok(());
        };
        if t.status != TicketStatus::Closed {
            t.status = TicketStatus::Closed;
            t.closed_unix = closed_unix;
            t.updated_unix = closed_unix;
            self.update_support_ticket(&t)?;
        }
        Ok(())
    }

    // ── team lifecycle ───────────────────────────────────────────────────────

    /// Create a team: writes the `Team` row, the creator's `Owner` membership,
    /// and the `acct_team:` index in one transaction. The caller supplies a
    /// colon-free id (`random_token()`).
    pub fn create_team(
        &self,
        id: &str,
        name: &str,
        owner_account_id: &str,
        now: i64,
    ) -> Result<Team, String> {
        self.create_team_with_description(id, name, "", owner_account_id, now)
    }

    pub fn create_team_with_description(
        &self,
        id: &str,
        name: &str,
        description: &str,
        owner_account_id: &str,
        now: i64,
    ) -> Result<Team, String> {
        let team = Team {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            owner_account_id: owner_account_id.to_string(),
            created_unix: now,
        };
        let member = TeamMember {
            team_id: id.to_string(),
            account_id: owner_account_id.to_string(),
            role: TeamRole::Owner,
            added_unix: now,
            added_by: owner_account_id.to_string(),
        };
        let tj = serde_json::to_string(&team).map_err(|e| e.to_string())?;
        let mj = serde_json::to_string(&member).map_err(|e| e.to_string())?;
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut teams = w.open_table(TEAMS).map_err(|e| e.to_string())?;
            teams.insert(id, tj.as_str()).map_err(|e| e.to_string())?;
            let mut members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            members
                .insert(
                    Self::team_member_key(id, owner_account_id).as_str(),
                    mj.as_str(),
                )
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.insert(
                Self::acct_team_key(owner_account_id, id).as_str(),
                TeamRole::Owner.as_str(),
            )
            .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(team)
    }

    pub fn get_team(&self, id: &str) -> Option<Team> {
        self.get_str(TEAMS, id)
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    // ── operator-panel enumeration (whole-instance views) ────────────────────

    /// Every account (operator panel). Newest first.
    pub fn list_accounts(&self) -> Vec<Account> {
        let mut v = self.all_values::<Account>(ACCOUNTS);
        v.sort_by_key(|x| Reverse(x.created_unix));
        v
    }

    /// Every team (operator panel). Newest first.
    pub fn list_teams(&self) -> Vec<Team> {
        let mut v = self.all_values::<Team>(TEAMS);
        v.sort_by_key(|x| Reverse(x.created_unix));
        v
    }

    /// Every guild claim across all teams (operator panel), skipping any whose
    /// team no longer exists (a stale index).
    pub fn all_claims(&self) -> Vec<GuildClaim> {
        self.config_pairs_with_prefix("guild_team:")
            .into_iter()
            .filter_map(|(_, v)| serde_json::from_str::<GuildClaim>(&v).ok())
            .filter(|c| self.get_team(&c.team_id).is_some())
            .collect()
    }

    /// Rename a team (owner action; authz enforced by the caller).
    pub fn rename_team(&self, id: &str, name: &str) -> Result<(), String> {
        self.update_team(id, Some(name), None)
    }

    /// Update team name and/or description. `None` leaves a field unchanged.
    pub fn update_team(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
    ) -> Result<(), String> {
        let mut team = self
            .get_team(id)
            .ok_or_else(|| "team not found".to_string())?;
        if let Some(n) = name {
            team.name = n.to_string();
        }
        if let Some(d) = description {
            team.description = d.to_string();
        }
        self.put_str(
            TEAMS,
            id,
            &serde_json::to_string(&team).map_err(|e| e.to_string())?,
        )
    }

    /// Delete a team and cascade-release everything it owns in ONE transaction:
    /// every membership + its `acct_team:` index, every guild claim
    /// (`guild_team:` + `team_guild:`), and every pending invite. Per-guild
    /// moderation config (`"{guild}:{base}"`) is untouched — claimed guilds
    /// simply revert to platform-admin-only access.
    pub fn delete_team(&self, team_id: &str) -> Result<(), String> {
        let members = self.members_of_team(team_id);
        let guilds = self.guilds_for_team(team_id);
        let invites = self.invites_for_team(team_id);
        let api_keys = self.list_api_keys(team_id);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut teams = w.open_table(TEAMS).map_err(|e| e.to_string())?;
            teams.remove(team_id).map_err(|e| e.to_string())?;
            let mut mt = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            for m in &members {
                mt.remove(Self::team_member_key(team_id, &m.account_id).as_str())
                    .map_err(|e| e.to_string())?;
                cfg.remove(Self::acct_team_key(&m.account_id, team_id).as_str())
                    .map_err(|e| e.to_string())?;
            }
            for g in &guilds {
                cfg.remove(Self::guild_team_key(&g.guild).as_str())
                    .map_err(|e| e.to_string())?;
                cfg.remove(Self::team_guild_key(team_id, &g.guild).as_str())
                    .map_err(|e| e.to_string())?;
            }
            let mut inv = w.open_table(TEAM_INVITES).map_err(|e| e.to_string())?;
            for i in &invites {
                inv.remove(i.token.as_str()).map_err(|e| e.to_string())?;
            }
            let mut keys = w.open_table(API_KEYS).map_err(|e| e.to_string())?;
            for k in &api_keys {
                keys.remove(k.id.as_str()).map_err(|e| e.to_string())?;
                cfg.remove(Self::team_key_index(team_id, &k.id).as_str())
                    .map_err(|e| e.to_string())?;
            }
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Transfer ownership: demote the current owner to `Admin`, promote `new_owner`
    /// (who must already be a member) to `Owner`, and repoint `owner_account_id`
    /// — all in one transaction (table rows + `acct_team:` indexes together).
    pub fn transfer_ownership(&self, team_id: &str, new_owner: &str) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut teams = w.open_table(TEAMS).map_err(|e| e.to_string())?;
            let mut team: Team = teams
                .get(team_id)
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .ok_or_else(|| "team not found".to_string())?;
            let old_owner = team.owner_account_id.clone();
            let mut members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            let target_key = Self::team_member_key(team_id, new_owner);
            let mut target: TeamMember = members
                .get(target_key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .ok_or_else(|| "new owner must be a member".to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            if old_owner != new_owner {
                let old_key = Self::team_member_key(team_id, &old_owner);
                // Materialize the read into an owned value first — a guard held
                // inside an `if let` scrutinee would outlive the block and clash
                // with the `members.insert` below.
                let old_member: Option<TeamMember> = members
                    .get(old_key.as_str())
                    .map_err(|e| e.to_string())?
                    .and_then(|v| serde_json::from_str(v.value()).ok());
                if let Some(mut om) = old_member {
                    om.role = TeamRole::Admin;
                    members
                        .insert(
                            old_key.as_str(),
                            serde_json::to_string(&om)
                                .map_err(|e| e.to_string())?
                                .as_str(),
                        )
                        .map_err(|e| e.to_string())?;
                    cfg.insert(
                        Self::acct_team_key(&old_owner, team_id).as_str(),
                        TeamRole::Admin.as_str(),
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            target.role = TeamRole::Owner;
            members
                .insert(
                    target_key.as_str(),
                    serde_json::to_string(&target)
                        .map_err(|e| e.to_string())?
                        .as_str(),
                )
                .map_err(|e| e.to_string())?;
            cfg.insert(
                Self::acct_team_key(new_owner, team_id).as_str(),
                TeamRole::Owner.as_str(),
            )
            .map_err(|e| e.to_string())?;
            team.owner_account_id = new_owner.to_string();
            teams
                .insert(
                    team_id,
                    serde_json::to_string(&team)
                        .map_err(|e| e.to_string())?
                        .as_str(),
                )
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    // ── membership ───────────────────────────────────────────────────────────

    /// A member's role in a team (O(1) authoritative get). `None` = not a member.
    pub fn member_role(&self, team_id: &str, account_id: &str) -> Option<TeamRole> {
        self.get_str(TEAM_MEMBERS, &Self::team_member_key(team_id, account_id))
            .and_then(|s| serde_json::from_str::<TeamMember>(&s).ok())
            .map(|m| m.role)
    }

    /// All members of a team, oldest first.
    pub fn members_of_team(&self, team_id: &str) -> Vec<TeamMember> {
        let mut v: Vec<TeamMember> = self
            .all_values::<TeamMember>(TEAM_MEMBERS)
            .into_iter()
            .filter(|m| m.team_id == team_id)
            .collect();
        v.sort_by_key(|a| a.added_unix);
        v
    }

    /// The teams an account belongs to, each with its role. Re-validates every
    /// `acct_team:` index entry against the authoritative membership row (and the
    /// team's existence), so a stale index never surfaces a phantom team.
    pub fn teams_for_account(&self, account_id: &str) -> Vec<(Team, TeamRole)> {
        let prefix = format!("acct_team:{account_id}:");
        let mut out = Vec::new();
        for (key, _) in self.config_pairs_with_prefix(&prefix) {
            let team_id = &key[prefix.len()..];
            if let (Some(role), Some(team)) = (
                self.member_role(team_id, account_id),
                self.get_team(team_id),
            ) {
                out.push((team, role));
            }
        }
        out.sort_by_key(|a| a.0.created_unix);
        out
    }

    /// Add/replace a membership row and its `acct_team:` index in one txn.
    pub fn add_member(&self, member: &TeamMember) -> Result<(), String> {
        let mj = serde_json::to_string(member).map_err(|e| e.to_string())?;
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            members
                .insert(
                    Self::team_member_key(&member.team_id, &member.account_id).as_str(),
                    mj.as_str(),
                )
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.insert(
                Self::acct_team_key(&member.account_id, &member.team_id).as_str(),
                member.role.as_str(),
            )
            .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Change a member's role (preserving `added_unix`/`added_by`), updating the
    /// row and its `acct_team:` index together.
    pub fn set_member_role(
        &self,
        team_id: &str,
        account_id: &str,
        role: TeamRole,
    ) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            let key = Self::team_member_key(team_id, account_id);
            let mut m: TeamMember = members
                .get(key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .ok_or_else(|| "not a member".to_string())?;
            m.role = role;
            members
                .insert(
                    key.as_str(),
                    serde_json::to_string(&m)
                        .map_err(|e| e.to_string())?
                        .as_str(),
                )
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.insert(
                Self::acct_team_key(account_id, team_id).as_str(),
                role.as_str(),
            )
            .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Remove a member: drop the row and its `acct_team:` index. Idempotent.
    pub fn remove_member(&self, team_id: &str, account_id: &str) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            members
                .remove(Self::team_member_key(team_id, account_id).as_str())
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.remove(Self::acct_team_key(account_id, team_id).as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    // ── guild claims ─────────────────────────────────────────────────────────

    /// The team a guild is claimed by, if any. Re-validated: a claim whose team
    /// row is gone is treated as UNCLAIMED (the None arm of the authz union).
    pub fn team_for_guild(&self, guild: &str) -> Option<GuildClaim> {
        let claim: GuildClaim = self
            .get_str(CONFIG, &Self::guild_team_key(guild))
            .and_then(|s| serde_json::from_str(&s).ok())?;
        self.get_team(&claim.team_id).map(|_| claim)
    }

    /// The guilds claimed by a team. Re-validates each `team_guild:` entry against
    /// the authoritative forward claim (`guild_team:`).
    pub fn guilds_for_team(&self, team_id: &str) -> Vec<GuildClaim> {
        let prefix = format!("team_guild:{team_id}:");
        let mut out = Vec::new();
        for (key, _) in self.config_pairs_with_prefix(&prefix) {
            let guild = &key[prefix.len()..];
            if let Some(claim) = self.team_for_guild(guild) {
                if claim.team_id == team_id {
                    out.push(claim);
                }
            }
        }
        out.sort_by(|a, b| a.guild.cmp(&b.guild));
        out
    }

    // ── public-API keys (Plan 12) ────────────────────────────────────────────
    // A key is team-scoped and stored as its SHA-256; the plaintext is returned
    // once at creation and never persisted. Same index discipline as the rest of
    // the store: the row is authoritative, a `team_key:` reverse index enables a
    // per-team listing, and every listed row is re-validated against its own team.

    fn team_key_index(team_id: &str, id: &str) -> String {
        format!("team_key:{team_id}:{id}")
    }

    /// Lowercase-hex SHA-256. API keys are high-entropy (128-bit secret), so a
    /// fast cryptographic hash is the right tool — argon2 is for low-entropy
    /// passwords, not for random tokens.
    fn sha256_hex(s: &str) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(s.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    pub(crate) fn random_hex16() -> String {
        use rand::RngCore;
        let mut bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut bytes);
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Mint a new API key for `team_id`. Returns the stored [`ApiKey`] row and the
    /// **one-time plaintext** `mb_{id}_{secret}` — the only moment the secret
    /// exists in cleartext. `scopes` is normalized to contain at least `"read"`.
    pub fn create_api_key(
        &self,
        team_id: &str,
        label: &str,
        write: bool,
        created_by: &str,
        now: i64,
    ) -> Result<(ApiKey, String), String> {
        if self.get_team(team_id).is_none() {
            return Err("team not found".to_string());
        }
        let id = Self::random_hex16();
        let secret = Self::random_hex16();
        let plaintext = format!("mb_{id}_{secret}");
        let scopes = if write {
            vec!["read".to_string(), "write".to_string()]
        } else {
            vec!["read".to_string()]
        };
        let key = ApiKey {
            id: id.clone(),
            team_id: team_id.to_string(),
            secret_hash: Self::sha256_hex(&secret),
            scopes,
            label: label.to_string(),
            created_unix: now,
            created_by: created_by.to_string(),
            last_used_unix: 0,
        };
        let kj = serde_json::to_string(&key).map_err(|e| e.to_string())?;
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut keys = w.open_table(API_KEYS).map_err(|e| e.to_string())?;
            keys.insert(id.as_str(), kj.as_str())
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.insert(Self::team_key_index(team_id, &id).as_str(), "")
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok((key, plaintext))
    }

    /// The keys belonging to a team, newest first. Re-validates each `team_key:`
    /// index entry against the authoritative row's `team_id` (a stale index never
    /// leaks another team's key).
    pub fn list_api_keys(&self, team_id: &str) -> Vec<ApiKey> {
        let prefix = format!("team_key:{team_id}:");
        let mut out: Vec<ApiKey> = self
            .config_pairs_with_prefix(&prefix)
            .into_iter()
            .filter_map(|(key, _)| {
                let id = &key[prefix.len()..];
                self.get_api_key(id).filter(|k| k.team_id == team_id)
            })
            .collect();
        out.sort_by_key(|x| Reverse(x.created_unix));
        out
    }

    pub fn get_api_key(&self, id: &str) -> Option<ApiKey> {
        self.get_str(API_KEYS, id)
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// Authenticate a presented `mb_{id}_{secret}` string. Returns the key row on
    /// a constant-time hash match, `None` otherwise (unknown id, malformed, or
    /// wrong secret). Never distinguishes those cases to the caller.
    pub fn verify_api_key(&self, presented: &str) -> Option<ApiKey> {
        let rest = presented.strip_prefix("mb_")?;
        let (id, secret) = rest.split_once('_')?;
        let key = self.get_api_key(id)?;
        let want = Self::sha256_hex(secret);
        // Constant-time compare of the two equal-length hex digests.
        if ct_eq(want.as_bytes(), key.secret_hash.as_bytes()) {
            Some(key)
        } else {
            None
        }
    }

    /// Record that a key was just used, but only if the stored timestamp is more
    /// than 5 minutes stale — so a burst of calls doesn't cause a write each time.
    pub fn touch_api_key(&self, id: &str, now: i64) {
        if let Some(mut key) = self.get_api_key(id) {
            if now - key.last_used_unix > 300 {
                key.last_used_unix = now;
                if let Ok(j) = serde_json::to_string(&key) {
                    let _ = self.put_str(API_KEYS, id, &j);
                }
            }
        }
    }

    /// Revoke a key. Verifies it belongs to `team_id` first (so a team can only
    /// delete its own keys), then removes the row and its index in one txn.
    pub fn revoke_api_key(&self, team_id: &str, id: &str) -> Result<(), String> {
        let key = self
            .get_api_key(id)
            .ok_or_else(|| "key not found".to_string())?;
        if key.team_id != team_id {
            return Err("key not found".to_string());
        }
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut keys = w.open_table(API_KEYS).map_err(|e| e.to_string())?;
            keys.remove(id).map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.remove(Self::team_key_index(team_id, id).as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    // ── leveling / XP ─────────────────────────────────────────────────────────
    // Keyed `"{guild}:{user}"`. Level is derived from XP via the core curve, so
    // only raw XP + the last-grant time are stored.

    fn level_key(guild: &str, user: &str) -> String {
        format!("{guild}:{user}")
    }

    /// Atomic read-modify-write XP grant with the anti-farm cooldown baked in:
    /// returns `None` if the member is still within `cooldown_secs` of their last
    /// grant (no write happens), otherwise adds `amount` and returns the
    /// before/after levels so the host can announce + apply role rewards.
    pub fn add_xp_in(
        &self,
        guild: &str,
        user: &str,
        name: &str,
        amount: u32,
        now_unix: i64,
        cooldown_secs: u32,
    ) -> Result<Option<XpGain>, String> {
        let key = Self::level_key(guild, user);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let gain;
        {
            let mut t = w.open_table(LEVELS).map_err(|e| e.to_string())?;
            let prev: Option<LevelRecord> = t
                .get(key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok());
            let (prev_xp, prev_last) = prev
                .as_ref()
                .map(|r| (r.xp, r.last_msg_unix))
                .unwrap_or((0, 0));
            if now_unix - prev_last < cooldown_secs as i64 {
                // Still cooling down — no grant, no write.
                gain = None;
            } else {
                let old_level = level_for_xp(prev_xp);
                let new_xp = prev_xp.saturating_add(amount as u64);
                let new_level = level_for_xp(new_xp);
                let rec = LevelRecord {
                    guild_id: guild.to_string(),
                    user_id: user.to_string(),
                    name: name.to_string(),
                    xp: new_xp,
                    last_msg_unix: now_unix,
                };
                let json = serde_json::to_string(&rec).map_err(|e| e.to_string())?;
                t.insert(key.as_str(), json.as_str())
                    .map_err(|e| e.to_string())?;
                gain = Some(XpGain {
                    new_xp,
                    old_level,
                    new_level,
                    leveled_up: new_level > old_level,
                });
            }
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(gain)
    }

    /// One member's leveling row (for `/rank`). `None` = no XP yet.
    pub fn get_level_in(&self, guild: &str, user: &str) -> Option<LevelRecord> {
        self.get_str(LEVELS, &Self::level_key(guild, user))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// This member's 1-based rank within their guild (how many members have more
    /// XP, plus one). `None` if the member has no XP row.
    pub fn rank_in(&self, guild: &str, user: &str) -> Option<u64> {
        let me = self.get_level_in(guild, user)?;
        let ahead = self
            .levels_for_guild(guild)
            .into_iter()
            .filter(|r| r.xp > me.xp || (r.xp == me.xp && r.user_id < me.user_id))
            .count() as u64;
        Some(ahead + 1)
    }

    /// Every leveling row for a guild (re-validated to the guild), unsorted.
    fn levels_for_guild(&self, guild: &str) -> Vec<LevelRecord> {
        let prefix = format!("{guild}:");
        self.config_pairs_in_table(LEVELS, &prefix)
            .into_iter()
            .filter_map(|(_, v)| serde_json::from_str::<LevelRecord>(&v).ok())
            .filter(|r| r.guild_id == guild)
            .collect()
    }

    /// Leaderboard: the top `limit` members of a guild by XP (desc), ties broken
    /// by user id for a stable order.
    pub fn top_levels_in(&self, guild: &str, limit: u32) -> Vec<LevelRecord> {
        let mut v = self.levels_for_guild(guild);
        v.sort_by(|a, b| b.xp.cmp(&a.xp).then_with(|| a.user_id.cmp(&b.user_id)));
        v.truncate(limit as usize);
        v
    }

    // ── community activity (Plan 23) ───────────────────────────────────────────

    fn act_msg_key(guild: &str, day: &str, user: &str) -> String {
        format!("msg:{guild}:{day}:{user}")
    }
    fn act_msgch_key(guild: &str, day: &str, channel: &str) -> String {
        format!("msgch:{guild}:{day}:{channel}")
    }
    fn act_join_key(guild: &str, day: &str) -> String {
        format!("join:{guild}:{day}")
    }
    fn act_priv_key(guild: &str, user: &str) -> String {
        format!("priv:{guild}:{user}")
    }
    fn act_voice_key(guild: &str, day: &str, user: &str) -> String {
        format!("voice:{guild}:{day}:{user}")
    }
    fn act_voice_open_key(guild: &str, user: &str) -> String {
        format!("vopen:{guild}:{user}")
    }
    fn act_help_key(guild: &str, user: &str) -> String {
        format!("help:{guild}:{user}")
    }
    fn act_help_thread_key(guild: &str, thread_id: &str) -> String {
        format!("helpthr:{guild}:{thread_id}")
    }

    /// UTC calendar day `YYYY-MM-DD` from a unix timestamp.
    pub fn activity_day_utc(unix: i64) -> String {
        use chrono::{TimeZone, Utc};
        Utc.timestamp_opt(unix, 0)
            .single()
            .map(|dt| dt.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| "1970-01-01".into())
    }

    /// List of UTC day labels ending at `end_unix`, going back `days` (inclusive).
    pub fn activity_day_window(end_unix: i64, days: u32) -> Vec<String> {
        let days = days.clamp(1, 90) as i64;
        let mut out = Vec::with_capacity(days as usize);
        for i in (0..days).rev() {
            let ts = end_unix.saturating_sub(i * 86_400);
            out.push(Self::activity_day_utc(ts));
        }
        out.sort();
        out.dedup();
        out
    }

    pub fn get_activity_privacy(
        &self,
        guild: &str,
        user: &str,
    ) -> airforce_modbot_core::ActivityPrivacy {
        self.get_str(ACTIVITY, &Self::act_priv_key(guild, user))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn set_activity_privacy(
        &self,
        guild: &str,
        user: &str,
        priv_: &airforce_modbot_core::ActivityPrivacy,
    ) -> Result<(), String> {
        let json = serde_json::to_string(priv_).map_err(|e| e.to_string())?;
        self.put_str(ACTIVITY, &Self::act_priv_key(guild, user), &json)
    }

    /// +1 message for user on `day` in `channel` (atomic RMW).
    pub fn bump_activity_message(
        &self,
        guild: &str,
        day: &str,
        user: &str,
        channel: &str,
    ) -> Result<(), String> {
        use airforce_modbot_core::bump_user_message_day;
        let ukey = Self::act_msg_key(guild, day, user);
        let ckey = Self::act_msgch_key(guild, day, channel);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(ACTIVITY).map_err(|e| e.to_string())?;
            let prev: airforce_modbot_core::DayUserMessages = t
                .get(ukey.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .unwrap_or_default();
            let next = bump_user_message_day(&prev, channel);
            let json = serde_json::to_string(&next).map_err(|e| e.to_string())?;
            t.insert(ukey.as_str(), json.as_str())
                .map_err(|e| e.to_string())?;

            if !channel.is_empty() {
                let prev_ch: u32 = t
                    .get(ckey.as_str())
                    .map_err(|e| e.to_string())?
                    .and_then(|v| v.value().parse().ok())
                    .unwrap_or(0);
                let n = prev_ch.saturating_add(1);
                t.insert(ckey.as_str(), n.to_string().as_str())
                    .map_err(|e| e.to_string())?;
            }
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Record a join (`true`) or leave (`false`) on `day`.
    pub fn bump_activity_join_leave(
        &self,
        guild: &str,
        day: &str,
        is_join: bool,
    ) -> Result<(), String> {
        let key = Self::act_join_key(guild, day);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(ACTIVITY).map_err(|e| e.to_string())?;
            let mut prev: airforce_modbot_core::DayJoinLeave = t
                .get(key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .unwrap_or_default();
            if is_join {
                prev.joins = prev.joins.saturating_add(1);
            } else {
                prev.leaves = prev.leaves.saturating_add(1);
            }
            let json = serde_json::to_string(&prev).map_err(|e| e.to_string())?;
            t.insert(key.as_str(), json.as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Add `seconds` of voice time for `user` on `day`.
    pub fn bump_activity_voice(
        &self,
        guild: &str,
        day: &str,
        user: &str,
        seconds: u64,
    ) -> Result<(), String> {
        if seconds == 0 {
            return Ok(());
        }
        let key = Self::act_voice_key(guild, day, user);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(ACTIVITY).map_err(|e| e.to_string())?;
            let prev: u64 = t
                .get(key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| v.value().parse().ok())
                .unwrap_or(0);
            let n = prev.saturating_add(seconds);
            t.insert(key.as_str(), n.to_string().as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Open or switch a voice session. Closes any previous open session for this user
    /// (crediting elapsed seconds to the join day). `join_unix` is now.
    pub fn voice_session_join(
        &self,
        guild: &str,
        user: &str,
        channel_id: &str,
        join_unix: i64,
    ) -> Result<(), String> {
        // Close prior session first (channel switch or re-join).
        let _ = self.voice_session_leave(guild, user, join_unix, 6 * 3600);
        let open = VoiceOpenSession {
            channel_id: channel_id.to_string(),
            join_unix,
        };
        let json = serde_json::to_string(&open).map_err(|e| e.to_string())?;
        self.put_str(ACTIVITY, &Self::act_voice_open_key(guild, user), &json)
    }

    /// Close open voice session if any; credit seconds (capped) to the join day's bucket.
    /// Returns credited seconds.
    pub fn voice_session_leave(
        &self,
        guild: &str,
        user: &str,
        now_unix: i64,
        max_session_secs: i64,
    ) -> Result<u64, String> {
        let key = Self::act_voice_open_key(guild, user);
        let Some(raw) = self.get_str(ACTIVITY, &key) else {
            return Ok(0);
        };
        let open: VoiceOpenSession = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let _ = self.del_key(ACTIVITY, &key);
        let mut elapsed = now_unix.saturating_sub(open.join_unix);
        if elapsed < 0 {
            elapsed = 0;
        }
        if elapsed > max_session_secs {
            elapsed = max_session_secs;
        }
        let secs = elapsed as u64;
        if secs == 0 {
            return Ok(0);
        }
        let day = Self::activity_day_utc(open.join_unix);
        self.bump_activity_voice(guild, &day, user, secs)?;
        Ok(secs)
    }

    /// Close orphan open voice sessions older than `max_session_secs` (boot cleanup).
    pub fn close_orphan_voice_sessions(
        &self,
        now_unix: i64,
        max_session_secs: i64,
    ) -> Result<u32, String> {
        let pairs = self.config_pairs_in_table(ACTIVITY, "vopen:");
        let mut n = 0u32;
        for (k, raw) in pairs {
            let Ok(open) = serde_json::from_str::<VoiceOpenSession>(&raw) else {
                let _ = self.del_key(ACTIVITY, &k);
                continue;
            };
            if now_unix.saturating_sub(open.join_unix) < max_session_secs {
                continue;
            }
            // key = vopen:{guild}:{user} — guild may contain ':'
            let rest = k.strip_prefix("vopen:").unwrap_or("");
            if let Some((guild, user)) = rest.rsplit_once(':') {
                let _ = self.voice_session_leave(guild, user, now_unix, max_session_secs);
                n += 1;
            }
        }
        Ok(n)
    }

    /// Load and merge activity for `days` ending at `now_unix`.
    pub fn summarize_community_activity(
        &self,
        guild: &str,
        now_unix: i64,
        days: u32,
        top_limit: usize,
    ) -> airforce_modbot_core::ActivitySummary {
        use airforce_modbot_core::{summarize_activity, DayJoinLeave, DayUserMessages};
        let day_list = Self::activity_day_window(now_unix, days);
        let mut user_days: Vec<(String, String, DayUserMessages)> = Vec::new();
        let mut channel_days: Vec<(String, String, u32)> = Vec::new();
        let mut join_days: Vec<(String, DayJoinLeave)> = Vec::new();
        let mut voice_days: Vec<(String, String, u64)> = Vec::new();
        let helper_scores = self.list_helper_scores(guild);

        for day in &day_list {
            let msg_prefix = format!("msg:{guild}:{day}:");
            for (k, v) in self.config_pairs_in_table(ACTIVITY, &msg_prefix) {
                let user = k.strip_prefix(&msg_prefix).unwrap_or("").to_string();
                if user.is_empty() {
                    continue;
                }
                if let Ok(d) = serde_json::from_str::<DayUserMessages>(&v) {
                    user_days.push((day.clone(), user, d));
                }
            }
            let ch_prefix = format!("msgch:{guild}:{day}:");
            for (k, v) in self.config_pairs_in_table(ACTIVITY, &ch_prefix) {
                let ch = k.strip_prefix(&ch_prefix).unwrap_or("").to_string();
                if ch.is_empty() {
                    continue;
                }
                let count: u32 = v.parse().unwrap_or(0);
                channel_days.push((day.clone(), ch, count));
            }
            let voice_prefix = format!("voice:{guild}:{day}:");
            for (k, v) in self.config_pairs_in_table(ACTIVITY, &voice_prefix) {
                let user = k.strip_prefix(&voice_prefix).unwrap_or("").to_string();
                if user.is_empty() {
                    continue;
                }
                let secs: u64 = v.parse().unwrap_or(0);
                if secs > 0 {
                    voice_days.push((day.clone(), user, secs));
                }
            }
            if let Some(raw) = self.get_str(ACTIVITY, &Self::act_join_key(guild, day)) {
                if let Ok(jl) = serde_json::from_str::<DayJoinLeave>(&raw) {
                    join_days.push((day.clone(), jl));
                }
            }
        }

        // Monthly compact aggregates (Phase 4) overlapping the window.
        let mut months: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for day in &day_list {
            if day.len() >= 7 {
                months.insert(day[..7].to_string());
            }
        }
        for month in months {
            let msg_prefix = format!("mmsg:{guild}:{month}:");
            for (k, v) in self.config_pairs_in_table(ACTIVITY, &msg_prefix) {
                let user = k.strip_prefix(&msg_prefix).unwrap_or("").to_string();
                if user.is_empty() {
                    continue;
                }
                if let Ok(d) = serde_json::from_str::<DayUserMessages>(&v) {
                    // Attribute to first day of month for series bucketing.
                    user_days.push((format!("{month}-01"), user, d));
                }
            }
            let ch_prefix = format!("mmsgch:{guild}:{month}:");
            for (k, v) in self.config_pairs_in_table(ACTIVITY, &ch_prefix) {
                let ch = k.strip_prefix(&ch_prefix).unwrap_or("").to_string();
                if ch.is_empty() {
                    continue;
                }
                let count: u32 = v.parse().unwrap_or(0);
                channel_days.push((format!("{month}-01"), ch, count));
            }
            let voice_prefix = format!("mvoice:{guild}:{month}:");
            for (k, v) in self.config_pairs_in_table(ACTIVITY, &voice_prefix) {
                let user = k.strip_prefix(&voice_prefix).unwrap_or("").to_string();
                if user.is_empty() {
                    continue;
                }
                let secs: u64 = v.parse().unwrap_or(0);
                if secs > 0 {
                    voice_days.push((format!("{month}-01"), user, secs));
                }
            }
            if let Some(raw) = self.get_str(ACTIVITY, &format!("mjoin:{guild}:{month}")) {
                if let Ok(jl) = serde_json::from_str::<DayJoinLeave>(&raw) {
                    join_days.push((format!("{month}-01"), jl));
                }
            }
        }

        summarize_activity(
            days,
            &user_days,
            &channel_days,
            &join_days,
            &voice_days,
            &helper_scores,
            top_limit,
        )
    }

    /// One user's message total in the window (sum of day buckets).
    pub fn user_message_count_window(
        &self,
        guild: &str,
        user: &str,
        now_unix: i64,
        days: u32,
    ) -> u64 {
        let day_list = Self::activity_day_window(now_unix, days);
        let mut total = 0u64;
        for day in day_list {
            if let Some(raw) = self.get_str(ACTIVITY, &Self::act_msg_key(guild, &day, user)) {
                if let Ok(d) = serde_json::from_str::<airforce_modbot_core::DayUserMessages>(&raw) {
                    total = total.saturating_add(d.count as u64);
                }
            }
        }
        total
    }

    pub fn user_voice_seconds_window(
        &self,
        guild: &str,
        user: &str,
        now_unix: i64,
        days: u32,
    ) -> u64 {
        let day_list = Self::activity_day_window(now_unix, days);
        let mut total = 0u64;
        for day in day_list {
            if let Some(raw) = self.get_str(ACTIVITY, &Self::act_voice_key(guild, &day, user)) {
                total = total.saturating_add(raw.parse().unwrap_or(0));
            }
        }
        total
    }

    pub fn get_helper_score(&self, guild: &str, user: &str) -> airforce_modbot_core::HelperScore {
        self.get_str(ACTIVITY, &Self::act_help_key(guild, user))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Record a thanks: helper helped the thread owner (thanker). One grant per thread.
    /// Returns `Ok(Some(new_given))` on success, `Ok(None)` if already thanked / invalid.
    pub fn record_helper_thanks(
        &self,
        guild: &str,
        thread_id: &str,
        helper_id: &str,
        thanker_id: &str,
        now_unix: i64,
    ) -> Result<Option<u64>, String> {
        if helper_id == thanker_id || helper_id.is_empty() || thanker_id.is_empty() {
            return Ok(None);
        }
        let thr_key = Self::act_help_thread_key(guild, thread_id);
        if self.get_str(ACTIVITY, &thr_key).is_some() {
            return Ok(None);
        }
        let help_key = Self::act_help_key(guild, helper_id);
        let recv_key = Self::act_help_key(guild, thanker_id);
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let new_given;
        {
            let mut t = w.open_table(ACTIVITY).map_err(|e| e.to_string())?;
            if t.get(thr_key.as_str())
                .map_err(|e| e.to_string())?
                .is_some()
            {
                return Ok(None);
            }
            let mut helper: airforce_modbot_core::HelperScore = t
                .get(help_key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .unwrap_or_default();
            helper.given = helper.given.saturating_add(1);
            new_given = helper.given;
            let hj = serde_json::to_string(&helper).map_err(|e| e.to_string())?;
            t.insert(help_key.as_str(), hj.as_str())
                .map_err(|e| e.to_string())?;

            let mut thanker: airforce_modbot_core::HelperScore = t
                .get(recv_key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .unwrap_or_default();
            thanker.received = thanker.received.saturating_add(1);
            let tj = serde_json::to_string(&thanker).map_err(|e| e.to_string())?;
            t.insert(recv_key.as_str(), tj.as_str())
                .map_err(|e| e.to_string())?;

            let meta = serde_json::json!({
                "helper_id": helper_id,
                "owner_id": thanker_id,
                "unix": now_unix,
            });
            let mj = meta.to_string();
            t.insert(thr_key.as_str(), mj.as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(Some(new_given))
    }

    /// True if the user has any recorded message-day activity (any day key).
    pub fn user_has_message_activity(&self, guild: &str, user: &str) -> bool {
        let prefix = format!("msg:{guild}:");
        let suffix = format!(":{user}");
        for (k, _) in self.config_pairs_in_table(ACTIVITY, &prefix) {
            if k.ends_with(&suffix) {
                return true;
            }
        }
        // Monthly compact keys
        let mprefix = format!("mmsg:{guild}:");
        for (k, _) in self.config_pairs_in_table(ACTIVITY, &mprefix) {
            if k.ends_with(&suffix) {
                return true;
            }
        }
        false
    }

    /// Fold day buckets older than `keep_daily_days` into monthly aggregates, then
    /// drop those day keys. Returns number of day keys compacted.
    pub fn compact_activity_months(
        &self,
        now_unix: i64,
        keep_daily_days: u32,
    ) -> Result<u32, String> {
        let keep_daily_days = keep_daily_days.max(7) as i64;
        let cutoff = Self::activity_day_utc(now_unix.saturating_sub(keep_daily_days * 86_400));
        let pairs = self.config_pairs_in_table(ACTIVITY, "");
        // Accumulate merges: (month_key -> json or count string)
        let mut mon_user: std::collections::HashMap<String, airforce_modbot_core::DayUserMessages> =
            std::collections::HashMap::new();
        let mut mon_ch: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
        let mut mon_join: std::collections::HashMap<String, airforce_modbot_core::DayJoinLeave> =
            std::collections::HashMap::new();
        let mut mon_voice: std::collections::HashMap<String, u64> =
            std::collections::HashMap::new();
        let mut dead: Vec<String> = Vec::new();

        for (k, v) in pairs {
            if !(k.starts_with("msg:")
                || k.starts_with("msgch:")
                || k.starts_with("join:")
                || k.starts_with("voice:"))
            {
                continue;
            }
            let Some(day) = k.split(':').find(|p| {
                p.len() == 10
                    && p.as_bytes().get(4) == Some(&b'-')
                    && p.as_bytes().get(7) == Some(&b'-')
            }) else {
                continue;
            };
            if day >= cutoff.as_str() {
                continue;
            }
            let month = &day[..7]; // YYYY-MM
            dead.push(k.clone());
            if let Some(rest) = k.strip_prefix("msg:") {
                // rest = guild:day:user — guild may have colons
                if let Some((guild_day, user)) = rest.rsplit_once(':') {
                    if let Some((guild, d)) = guild_day.rsplit_once(':') {
                        if d == day {
                            let mk = format!("mmsg:{guild}:{month}:{user}");
                            let prev = mon_user.remove(&mk).unwrap_or_else(|| {
                                self.get_str(ACTIVITY, &mk)
                                    .and_then(|s| serde_json::from_str(&s).ok())
                                    .unwrap_or_default()
                            });
                            if let Ok(day_row) =
                                serde_json::from_str::<airforce_modbot_core::DayUserMessages>(&v)
                            {
                                let mut next = prev;
                                next.count = next.count.saturating_add(day_row.count);
                                if day_row.top_channel_count > next.top_channel_count {
                                    next.top_channel_id = day_row.top_channel_id;
                                    next.top_channel_count = day_row.top_channel_count;
                                }
                                mon_user.insert(mk, next);
                            }
                        }
                    }
                }
            } else if let Some(rest) = k.strip_prefix("msgch:") {
                if let Some((guild_day, ch)) = rest.rsplit_once(':') {
                    if let Some((guild, d)) = guild_day.rsplit_once(':') {
                        if d == day {
                            let mk = format!("mmsgch:{guild}:{month}:{ch}");
                            let prev = mon_ch.remove(&mk).unwrap_or_else(|| {
                                self.get_str(ACTIVITY, &mk)
                                    .and_then(|s| s.parse().ok())
                                    .unwrap_or(0)
                            });
                            let add: u32 = v.parse().unwrap_or(0);
                            mon_ch.insert(mk, prev.saturating_add(add));
                        }
                    }
                }
            } else if let Some(rest) = k.strip_prefix("join:") {
                // join:guild:day
                if let Some((guild, d)) = rest.rsplit_once(':') {
                    if d == day {
                        let mk = format!("mjoin:{guild}:{month}");
                        let mut prev = mon_join.remove(&mk).unwrap_or_else(|| {
                            self.get_str(ACTIVITY, &mk)
                                .and_then(|s| serde_json::from_str(&s).ok())
                                .unwrap_or_default()
                        });
                        if let Ok(jl) =
                            serde_json::from_str::<airforce_modbot_core::DayJoinLeave>(&v)
                        {
                            prev.joins = prev.joins.saturating_add(jl.joins);
                            prev.leaves = prev.leaves.saturating_add(jl.leaves);
                        }
                        mon_join.insert(mk, prev);
                    }
                }
            } else if let Some(rest) = k.strip_prefix("voice:") {
                if let Some((guild_day, user)) = rest.rsplit_once(':') {
                    if let Some((guild, d)) = guild_day.rsplit_once(':') {
                        if d == day {
                            let mk = format!("mvoice:{guild}:{month}:{user}");
                            let prev = mon_voice.remove(&mk).unwrap_or_else(|| {
                                self.get_str(ACTIVITY, &mk)
                                    .and_then(|s| s.parse().ok())
                                    .unwrap_or(0)
                            });
                            let add: u64 = v.parse().unwrap_or(0);
                            mon_voice.insert(mk, prev.saturating_add(add));
                        }
                    }
                }
            }
        }

        if dead.is_empty()
            && mon_user.is_empty()
            && mon_ch.is_empty()
            && mon_join.is_empty()
            && mon_voice.is_empty()
        {
            return Ok(0);
        }

        let n = dead.len() as u32;
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(ACTIVITY).map_err(|e| e.to_string())?;
            for (mk, row) in &mon_user {
                let json = serde_json::to_string(row).map_err(|e| e.to_string())?;
                t.insert(mk.as_str(), json.as_str())
                    .map_err(|e| e.to_string())?;
            }
            for (mk, c) in &mon_ch {
                t.insert(mk.as_str(), c.to_string().as_str())
                    .map_err(|e| e.to_string())?;
            }
            for (mk, jl) in &mon_join {
                let json = serde_json::to_string(jl).map_err(|e| e.to_string())?;
                t.insert(mk.as_str(), json.as_str())
                    .map_err(|e| e.to_string())?;
            }
            for (mk, secs) in &mon_voice {
                t.insert(mk.as_str(), secs.to_string().as_str())
                    .map_err(|e| e.to_string())?;
            }
            for k in &dead {
                let _ = t.remove(k.as_str());
            }
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// All helper scores for a guild with given > 0: (user_id, given).
    pub fn list_helper_scores(&self, guild: &str) -> Vec<(String, u64)> {
        let prefix = format!("help:{guild}:");
        let mut out = Vec::new();
        for (k, v) in self.config_pairs_in_table(ACTIVITY, &prefix) {
            let user = k.strip_prefix(&prefix).unwrap_or("").to_string();
            if user.is_empty() {
                continue;
            }
            if let Ok(s) = serde_json::from_str::<airforce_modbot_core::HelperScore>(&v) {
                if s.given > 0 {
                    out.push((user, s.given));
                }
            }
        }
        out
    }

    /// Drop activity keys whose day is older than `retain_days` from `now_unix`.
    /// Returns number of keys deleted.
    pub fn retain_activity(&self, now_unix: i64, retain_days: u32) -> Result<u64, String> {
        let retain_days = retain_days.max(1) as i64;
        let cutoff = Self::activity_day_utc(now_unix.saturating_sub(retain_days * 86_400));
        let pairs = self.config_pairs_in_table(ACTIVITY, "");
        let mut dead: Vec<String> = Vec::new();
        for (k, _) in pairs {
            // priv / help / helpthr / vopen: no day segment — keep
            if k.starts_with("priv:")
                || k.starts_with("help:")
                || k.starts_with("helpthr:")
                || k.starts_with("vopen:")
            {
                continue;
            }
            // Find YYYY-MM-DD segment (guild ids may contain `:` e.g. tg:chat).
            if let Some(d) = k.split(':').find(|p| {
                p.len() == 10
                    && p.as_bytes().get(4) == Some(&b'-')
                    && p.as_bytes().get(7) == Some(&b'-')
            }) {
                if d < cutoff.as_str() {
                    dead.push(k);
                }
            }
        }
        let n = dead.len() as u64;
        if dead.is_empty() {
            return Ok(0);
        }
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(ACTIVITY).map_err(|e| e.to_string())?;
            for k in &dead {
                let _ = t.remove(k.as_str());
            }
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// Prefix scan of an arbitrary `&str→&str` table (mirrors
    /// `config_pairs_with_prefix`, which is hard-wired to `CONFIG`).
    fn config_pairs_in_table(
        &self,
        table: TableDefinition<&str, &str>,
        prefix: &str,
    ) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Ok(r) = self.db.begin_read() else {
            return out;
        };
        let Ok(t) = r.open_table(table) else {
            return out;
        };
        let Ok(iter) = t.iter() else { return out };
        for e in iter.flatten() {
            let key = e.0.value();
            if key.starts_with(prefix) {
                out.push((key.to_string(), e.1.value().to_string()));
            }
        }
        out
    }

    /// Claim a guild into a team for `claim.claimed_by`. What the caller checked
    /// can have changed since, so this transaction decides: the session at
    /// `session_key` is live and belongs to that account, the account is active,
    /// the Discord identity the live check confirmed is still linked, and the
    /// account's team role may claim. An impersonated session also needs a
    /// delegation that is still valid. Exclusive: of two racing claims only one
    /// wins. A Discord claim is refused without a `discord_uid` and from any
    /// impersonated session.
    pub fn commit_guild_claim(
        &self,
        claim: &GuildClaim,
        session_key: &str,
        discord_uid: Option<&str>,
        is_operator: impl Fn(&Account) -> bool,
    ) -> Result<(), ClaimError> {
        let account_id = claim.claimed_by.as_str();
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        // Only now: waiting for the transaction can outlast the session.
        let now = chrono::Utc::now().timestamp();
        {
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            let session = cfg
                .get(session_key)
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str::<serde_json::Value>(v.value()).ok())
                .filter(|s| {
                    s["account_id"] == account_id
                        && s["expires_unix"].as_i64().is_some_and(|t| t > now)
                })
                .ok_or(ClaimError::SessionGone)?;
            // A forced re-login doesn't end an impersonated session.
            let impersonated = !session["impersonator_id"].is_null();
            let accounts = w.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
            let account = accounts
                .get(account_id)
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str::<Account>(v.value()).ok())
                .filter(|a| !a.disabled && (impersonated || !a.operator.require_relogin))
                .ok_or(ClaimError::SessionGone)?;
            let members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            if impersonated {
                let actor_id = session["impersonator_id"].as_str().unwrap_or_default();
                let actor = accounts
                    .get(actor_id)
                    .map_err(|e| e.to_string())?
                    .and_then(|v| serde_json::from_str::<Account>(v.value()).ok())
                    .filter(|a| !a.disabled && !a.operator.require_relogin)
                    .ok_or(ClaimError::SessionGone)?;
                let delegated = match session["impersonation_via"].as_str() {
                    Some("operator") => is_operator(&actor),
                    Some("team") => Self::owns_team_of(&members, actor_id, account_id)?,
                    _ => false,
                };
                if !delegated || account.operator.block_impersonation || is_operator(&account) {
                    return Err(ClaimError::SessionGone);
                }
            }
            let linked = match discord_uid {
                Some(uid) => account.has_identity("discord", uid),
                None => claim.platform != "discord",
            };
            // The linked identity is the account's own. Nobody acting for the
            // account may turn it into lasting access to a server.
            let direct = claim.platform != "discord" || !impersonated;
            let may_claim = members
                .get(Self::team_member_key(&claim.team_id, account_id).as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str::<TeamMember>(v.value()).ok())
                .is_some_and(|m| m.role.can_edit_guild());
            if !direct || !linked || !may_claim {
                return Err(ClaimError::Forbidden);
            }
            if !Self::claim_in(&mut cfg, claim)? {
                return Err(ClaimError::Taken);
            }
        }
        self.commit_checked(w)?;
        Ok(())
    }

    /// Whether `actor_id` owns a team `account_id` is a member of, inside the
    /// caller's transaction. An impersonated session doesn't record which team
    /// allowed it, so every team that would allow it now counts.
    fn owns_team_of(
        members: &redb::Table<'_, &'static str, &'static str>,
        actor_id: &str,
        account_id: &str,
    ) -> Result<bool, String> {
        for row in members.iter().map_err(|e| e.to_string())? {
            let (_, raw) = row.map_err(|e| e.to_string())?;
            let Ok(m) = serde_json::from_str::<TeamMember>(raw.value()) else {
                continue;
            };
            if m.account_id != actor_id || m.role != TeamRole::Owner {
                continue;
            }
            let key = Self::team_member_key(&m.team_id, account_id);
            if members
                .get(key.as_str())
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str::<TeamMember>(v.value()).ok())
                .is_some()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Write `guild_team:` + `team_guild:` inside the caller's transaction.
    /// Returns `false` (nothing written) if the guild is already claimed.
    fn claim_in(
        cfg: &mut redb::Table<'_, &'static str, &'static str>,
        claim: &GuildClaim,
    ) -> Result<bool, String> {
        let key = Self::guild_team_key(&claim.guild);
        if cfg.get(key.as_str()).map_err(|e| e.to_string())?.is_some() {
            return Ok(false);
        }
        let json = serde_json::to_string(claim).map_err(|e| e.to_string())?;
        cfg.insert(key.as_str(), json.as_str())
            .map_err(|e| e.to_string())?;
        let index = Self::team_guild_key(&claim.team_id, &claim.guild);
        cfg.insert(index.as_str(), "").map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// A claim for fixtures. Checks only that the guild is free, not who claims it.
    #[cfg(test)]
    pub fn claim_guild(&self, claim: &GuildClaim) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            if !Self::claim_in(&mut cfg, claim)? {
                return Err("that server is already claimed by a team".to_string());
            }
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Release a guild claim (both index rows). Idempotent.
    pub fn unclaim_guild(&self, team_id: &str, guild: &str) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.remove(Self::guild_team_key(guild).as_str())
                .map_err(|e| e.to_string())?;
            cfg.remove(Self::team_guild_key(team_id, guild).as_str())
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    // ── invites ──────────────────────────────────────────────────────────────

    pub fn save_invite(&self, inv: &TeamInvite) -> Result<(), String> {
        self.put_str(
            TEAM_INVITES,
            &inv.token,
            &serde_json::to_string(inv).map_err(|e| e.to_string())?,
        )
    }
    pub fn get_invite(&self, token: &str) -> Option<TeamInvite> {
        self.get_str(TEAM_INVITES, token)
            .and_then(|s| serde_json::from_str(&s).ok())
    }
    pub fn delete_invite(&self, token: &str) -> Result<(), String> {
        self.del_key(TEAM_INVITES, token)
    }
    pub fn invites_for_team(&self, team_id: &str) -> Vec<TeamInvite> {
        let mut v: Vec<TeamInvite> = self
            .all_values::<TeamInvite>(TEAM_INVITES)
            .into_iter()
            .filter(|i| i.team_id == team_id)
            .collect();
        v.sort_by_key(|x| Reverse(x.created_unix));
        v
    }

    /// Accept an invite: consume it (single-use delete) and add the member with
    /// the invite's role, in one transaction. The caller validates expiry, the
    /// email pin, and not-already-a-member first; this re-checks the invite still
    /// exists so a double-submit can't add the member twice.
    pub fn accept_invite(
        &self,
        token: &str,
        account_id: &str,
        now: i64,
    ) -> Result<TeamMember, String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let member;
        {
            let mut inv_t = w.open_table(TEAM_INVITES).map_err(|e| e.to_string())?;
            let inv: TeamInvite = inv_t
                .get(token)
                .map_err(|e| e.to_string())?
                .and_then(|v| serde_json::from_str(v.value()).ok())
                .ok_or_else(|| "invite not found or already used".to_string())?;
            inv_t.remove(token).map_err(|e| e.to_string())?;
            let m = TeamMember {
                team_id: inv.team_id.clone(),
                account_id: account_id.to_string(),
                role: inv.role,
                added_unix: now,
                added_by: inv.created_by.clone(),
            };
            let mut members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
            members
                .insert(
                    Self::team_member_key(&inv.team_id, account_id).as_str(),
                    serde_json::to_string(&m)
                        .map_err(|e| e.to_string())?
                        .as_str(),
                )
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.insert(
                Self::acct_team_key(account_id, &inv.team_id).as_str(),
                inv.role.as_str(),
            )
            .map_err(|e| e.to_string())?;
            member = m;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(member)
    }
}

impl RedbStore {
    // ── one-shot legacy → multi-guild migration ──────────────────────────────

    /// Migrate a legacy single-guild DB (bare `user_id` / bare config keys) to
    /// the guild-scoped scheme, so an existing single-guild DB's strikes, jails, and
    /// config survive the multi-guild upgrade. Idempotent (guarded by the
    /// `schema_version` blob); uses the `guild_id` already stored in each
    /// record/config. A row without a guild id is left untouched (it was never
    /// multi-guild-reachable anyway). Safe to call on every startup.
    pub fn migrate_legacy_to_guild_keys(&self) -> Result<(), String> {
        if self.get_config_blob(SCHEMA_KEY).as_deref() == Some(SCHEMA_GUILD) {
            return Ok(());
        }
        // 1) Per-feature config blobs: copy each bare blob to its guild-scoped key.
        for base in ["link_filter_config", "jail_config", "flood_filter_config"] {
            if let Some(blob) = self.get_config_blob(base) {
                let guild = serde_json::from_str::<serde_json::Value>(&blob)
                    .ok()
                    .and_then(|v| v.get("guild_id").and_then(|g| g.as_str()).map(String::from))
                    .filter(|g| !g.is_empty());
                if let Some(guild) = guild {
                    let gk = guild_blob_key(&guild, base);
                    if self.get_config_blob(&gk).is_none() {
                        self.set_config_blob(&gk, &blob)?;
                    }
                }
            }
        }
        // 2) Per-user tables: re-key bare rows to "{guild}:{user}".
        self.rekey_table_to_guild::<LinkStrike>(STRIKES, |s| {
            (s.guild_id.clone(), s.discord_user_id.clone())
        })?;
        self.rekey_table_to_guild::<JailRecord>(JAILS, |j| {
            (j.guild_id.clone(), j.discord_user_id.clone())
        })?;

        self.set_config_blob(SCHEMA_KEY, SCHEMA_GUILD)
    }

    /// Re-key any bare-keyed (no `:`) row in `table` to `gkey(guild, user)` using
    /// the `(guild, user)` extracted from its value. Rows already guild-scoped or
    /// lacking a guild id are skipped. A pre-existing guild-scoped row is never
    /// clobbered. Two passes (read, then one write txn) so we don't mutate the
    /// table while iterating it.
    fn rekey_table_to_guild<T: serde::de::DeserializeOwned>(
        &self,
        table: TableDefinition<&str, &str>,
        ids: impl Fn(&T) -> (String, String),
    ) -> Result<(), String> {
        let mut moves: Vec<(String, String, String)> = Vec::new(); // (old_key, new_key, json)
        {
            let r = self.db.begin_read().map_err(|e| e.to_string())?;
            let t = r.open_table(table).map_err(|e| e.to_string())?;
            if let Ok(iter) = t.iter() {
                for entry in iter.flatten() {
                    let key = entry.0.value().to_string();
                    if key.contains(':') {
                        continue; // already guild-scoped
                    }
                    let json = entry.1.value().to_string();
                    if let Ok(val) = serde_json::from_str::<T>(&json) {
                        let (guild, user) = ids(&val);
                        if !guild.is_empty() && !user.is_empty() {
                            moves.push((key, gkey(&guild, &user), json));
                        }
                    }
                }
            }
        }
        if moves.is_empty() {
            return Ok(());
        }
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(table).map_err(|e| e.to_string())?;
            for (old, new, json) in &moves {
                if t.get(new.as_str()).map_err(|e| e.to_string())?.is_none() {
                    t.insert(new.as_str(), json.as_str())
                        .map_err(|e| e.to_string())?;
                }
                t.remove(old.as_str()).map_err(|e| e.to_string())?;
            }
        }
        w.commit().map_err(|e| e.to_string())
    }
}

impl ConfigStore for RedbStore {
    fn get_config_blob(&self, key: &str) -> Option<String> {
        self.get_str(CONFIG, key)
    }
    fn set_config_blob(&self, key: &str, value_json: &str) -> Result<(), String> {
        self.put_str(CONFIG, key, value_json)
    }
}

/// Length-independent, byte-wise constant-time equality — no early return on the
/// first mismatch, so a comparison of two API-key hashes can't be timed. Unequal
/// lengths still return false, but the loop runs over the shorter length either
/// way (both hex SHA-256 digests are 64 chars in practice).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

impl StrikeStore for RedbStore {
    /// Single-guild path (legacy / api.airforce-backend parity): keyed by the
    /// bare user id. The multi-guild bot uses [`RedbStore::record_link_strike_in`].
    fn record_link_strike(
        &self,
        discord_user_id: &str,
        guild_id: &str,
        reason: &str,
        now_unix: i64,
        decay_days: u32,
    ) -> Result<u32, String> {
        self.record_strike_keyed(
            discord_user_id,
            discord_user_id,
            guild_id,
            reason,
            now_unix,
            decay_days,
        )
    }

    fn list_link_strikes(&self, limit: u32) -> Vec<LinkStrike> {
        let mut v = self.all_values::<LinkStrike>(STRIKES);
        v.sort_by_key(|x| Reverse(x.last_strike_unix));
        v.truncate(limit as usize);
        v
    }

    fn reset_link_strikes(&self, discord_user_id: &str) -> Result<(), String> {
        self.del_key(STRIKES, discord_user_id)
    }
}

impl JailStore for RedbStore {
    fn record_jail(
        &self,
        discord_user_id: &str,
        guild_id: &str,
        prior_roles: &[String],
        reason: &str,
        jailed_by: &str,
        jailed_at_unix: i64,
        expires_at_unix: Option<i64>,
    ) -> Result<(), String> {
        self.record_jail_keyed(
            discord_user_id,
            discord_user_id,
            guild_id,
            prior_roles,
            reason,
            jailed_by,
            jailed_at_unix,
            expires_at_unix,
        )
    }

    fn get_jail(&self, discord_user_id: &str) -> Option<JailRecord> {
        self.get_jail_by_key(discord_user_id)
    }

    fn remove_jail(&self, discord_user_id: &str) -> Result<(), String> {
        self.del_key(JAILS, discord_user_id)
    }

    fn list_jails(&self, limit: u32) -> Vec<JailRecord> {
        let mut v = self.all_values::<JailRecord>(JAILS);
        v.sort_by_key(|x| Reverse(x.jailed_at_unix));
        v.truncate(limit as usize);
        v
    }

    fn jails_due_for_unjail(&self, now_unix: i64) -> Vec<JailRecord> {
        self.all_values::<JailRecord>(JAILS)
            .into_iter()
            .filter(|j| j.expires_at_unix.is_some_and(|e| e <= now_unix))
            .collect()
    }
}

// ── Enterprise leads (Plan 22) ───────────────────────────────────────────────

impl RedbStore {
    fn lead_list_key(created_unix: i64, id: &str) -> String {
        // Zero-pad so string sort by key approximates time order when scanning.
        format!("lead_list:{created_unix:020}:{id}")
    }

    /// Create a lead + initial form message. Returns the lead id.
    pub fn create_lead(
        &self,
        submit: &crate::leads::LeadSubmit,
        now: i64,
        ip_hash: &str,
        user_agent: &str,
    ) -> Result<crate::leads::Lead, String> {
        use crate::leads::{
            normalize_submit, validate_submit, Lead, LeadMessage, LeadMsgChannel, LeadMsgDirection,
            LeadStatus,
        };
        validate_submit(submit)?;
        let s = normalize_submit(submit);
        let id = Self::random_hex16();
        let msg_id = Self::random_hex16();
        let mut account_id = s.account_id.clone();
        if account_id.trim().is_empty() {
            if let Some(acc) = self.find_account_by_email(&s.email) {
                account_id = acc.id;
            }
        }
        let lead = Lead {
            id: id.clone(),
            created_unix: now,
            updated_unix: now,
            company: s.company,
            contact_name: s.contact_name,
            email: s.email,
            phone: s.phone,
            website: s.website,
            use_case: s.use_case,
            expected_volume: s.expected_volume,
            message: s.message.clone(),
            status: LeadStatus::New,
            admin_notes: String::new(),
            account_id,
            source: "site".into(),
            ip_hash: ip_hash.to_string(),
            user_agent: user_agent.chars().take(400).collect(),
            last_outbound_unix: 0,
            unread_inbound: false,
        };
        let first = LeadMessage {
            id: msg_id.clone(),
            lead_id: id.clone(),
            created_unix: now,
            direction: LeadMsgDirection::Inbound,
            channel: LeadMsgChannel::Form,
            from: lead.email.clone(),
            to: String::new(),
            subject: String::new(),
            body: s.message,
            provider_id: String::new(),
            actor_account_id: String::new(),
        };
        let lj = serde_json::to_string(&lead).map_err(|e| e.to_string())?;
        let mj = serde_json::to_string(&first).map_err(|e| e.to_string())?;
        let list_key = Self::lead_list_key(now, &id);
        let msg_key = format!("{id}:{msg_id}");
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut leads = w.open_table(LEADS).map_err(|e| e.to_string())?;
            leads
                .insert(id.as_str(), lj.as_str())
                .map_err(|e| e.to_string())?;
            let mut msgs = w.open_table(LEAD_MSGS).map_err(|e| e.to_string())?;
            msgs.insert(msg_key.as_str(), mj.as_str())
                .map_err(|e| e.to_string())?;
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            cfg.insert(list_key.as_str(), "")
                .map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(lead)
    }

    pub fn get_lead(&self, id: &str) -> Option<crate::leads::Lead> {
        self.get_str(LEADS, id)
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn save_lead(&self, lead: &crate::leads::Lead) -> Result<(), String> {
        let j = serde_json::to_string(lead).map_err(|e| e.to_string())?;
        self.put_str(LEADS, &lead.id, &j)
    }

    /// Newest-first list; optional status filter + case-insensitive search.
    /// When `status` is empty, **archived** leads are hidden (use `status=archived` to see them).
    pub fn list_leads(
        &self,
        status: Option<&str>,
        search: Option<&str>,
        limit: u32,
    ) -> Vec<crate::leads::Lead> {
        let mut out: Vec<crate::leads::Lead> = self.all_values(LEADS);
        if let Some(st) = status.filter(|s| !s.is_empty()) {
            out.retain(|l| l.status.as_str() == st);
        } else {
            out.retain(|l| l.status != crate::leads::LeadStatus::Archived);
        }
        if let Some(q) = search
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        {
            out.retain(|l| {
                l.company.to_ascii_lowercase().contains(&q)
                    || l.email.to_ascii_lowercase().contains(&q)
                    || l.contact_name.to_ascii_lowercase().contains(&q)
                    || l.message.to_ascii_lowercase().contains(&q)
                    || l.website.to_ascii_lowercase().contains(&q)
            });
        }
        out.sort_by_key(|x| Reverse(x.created_unix));
        out.truncate(limit.clamp(1, 500) as usize);
        out
    }

    const LEAD_TEMPLATES_KEY: &'static str = "lead_reply_templates";

    pub fn get_lead_templates(&self) -> Vec<crate::leads::LeadTemplate> {
        self.get_str(CONFIG, Self::LEAD_TEMPLATES_KEY)
            .and_then(|s| serde_json::from_str(&s).ok())
            .filter(|v: &Vec<crate::leads::LeadTemplate>| !v.is_empty())
            .unwrap_or_else(crate::leads::default_templates)
    }

    pub fn set_lead_templates(
        &self,
        templates: &[crate::leads::LeadTemplate],
    ) -> Result<(), String> {
        if templates.len() > 50 {
            return Err("max 50 templates".into());
        }
        for t in templates {
            if t.title.trim().is_empty() || t.title.chars().count() > 80 {
                return Err("each template needs a title (max 80 chars)".into());
            }
            if t.body.trim().is_empty() || t.body.chars().count() > 8000 {
                return Err("each template body required (max 8000 chars)".into());
            }
        }
        let j = serde_json::to_string(templates).map_err(|e| e.to_string())?;
        self.put_str(CONFIG, Self::LEAD_TEMPLATES_KEY, &j)
    }

    /// Hard-delete terminal leads older than `max_age_secs` (closed/spam/archived).
    /// Returns number of deleted leads.
    pub fn retain_old_leads(&self, now: i64, max_age_secs: i64) -> Result<u32, String> {
        if max_age_secs <= 0 {
            return Ok(0);
        }
        let cutoff = now.saturating_sub(max_age_secs);
        let doomed: Vec<String> = self
            .all_values::<crate::leads::Lead>(LEADS)
            .into_iter()
            .filter(|l| l.status.is_terminal() && l.updated_unix > 0 && l.updated_unix < cutoff)
            .map(|l| l.id)
            .collect();
        let n = doomed.len() as u32;
        for id in doomed {
            let _ = self.delete_lead(&id);
        }
        Ok(n)
    }

    /// Counts per status for kanban-style headers.
    pub fn lead_status_counts(&self) -> std::collections::HashMap<String, u64> {
        let mut m = std::collections::HashMap::new();
        for l in self.all_values::<crate::leads::Lead>(LEADS) {
            *m.entry(l.status.as_str().to_string()).or_insert(0) += 1;
        }
        m
    }

    pub fn delete_lead(&self, id: &str) -> Result<(), String> {
        let lead = self
            .get_lead(id)
            .ok_or_else(|| "lead not found".to_string())?;
        let list_key = Self::lead_list_key(lead.created_unix, id);
        let prefix = format!("{id}:");
        let msg_keys: Vec<String> = {
            let r = self.db.begin_read().map_err(|e| e.to_string())?;
            let t = r.open_table(LEAD_MSGS).map_err(|e| e.to_string())?;
            t.iter()
                .map_err(|e| e.to_string())?
                .filter_map(|row| {
                    let (k, _) = row.ok()?;
                    let key = k.value().to_string();
                    key.starts_with(&prefix).then_some(key)
                })
                .collect()
        };
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut leads = w.open_table(LEADS).map_err(|e| e.to_string())?;
            let _ = leads.remove(id);
            let mut msgs = w.open_table(LEAD_MSGS).map_err(|e| e.to_string())?;
            for k in &msg_keys {
                let _ = msgs.remove(k.as_str());
            }
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            let _ = cfg.remove(list_key.as_str());
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_lead_messages(&self, lead_id: &str) -> Vec<crate::leads::LeadMessage> {
        let prefix = format!("{lead_id}:");
        let mut out: Vec<crate::leads::LeadMessage> = {
            let r = match self.db.begin_read() {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            let t = match r.open_table(LEAD_MSGS) {
                Ok(t) => t,
                Err(_) => return Vec::new(),
            };
            t.iter()
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let (k, v) = row.ok()?;
                    let key = k.value();
                    if !key.starts_with(&prefix) {
                        return None;
                    }
                    serde_json::from_str(v.value()).ok()
                })
                .collect()
        };
        out.sort_by_key(|a| a.created_unix);
        out
    }

    pub fn append_lead_message(&self, msg: &crate::leads::LeadMessage) -> Result<(), String> {
        let key = format!("{}:{}", msg.lead_id, msg.id);
        let j = serde_json::to_string(msg).map_err(|e| e.to_string())?;
        self.put_str(LEAD_MSGS, &key, &j)
    }

    // ── alerts (operator / account / guild inbox) ────────────────────────────

    fn moving_key(channel: u64) -> String {
        format!("ticket_pending_parents:{channel}")
    }

    /// The caller holds the channel lifecycle guard. Write the intent before
    /// sending the PATCH, so cancellation or restart cannot forget a late edit.
    /// No transaction spans the network request. Zero means no parent.
    pub(crate) fn ticket_edits(&self, channel: u64) -> Result<TicketEdits, String> {
        let r = self.db.begin_read().map_err(|e| e.to_string())?;
        let cfg = r.open_table(CONFIG).map_err(|e| e.to_string())?;
        Self::ticket_edits_in(&cfg, channel)
    }

    fn ticket_edits_in(
        cfg: &impl ReadableTable<&'static str, &'static str>,
        channel: u64,
    ) -> Result<TicketEdits, String> {
        let value = cfg
            .get(Self::moving_key(channel).as_str())
            .map_err(|e| e.to_string())?;
        match value {
            Some(raw) => serde_json::from_str(raw.value()).map_err(|e| e.to_string()),
            None => {
                let legacy = cfg
                    .get(Self::incident_key(channel).as_str())
                    .map_err(|e| e.to_string())?
                    .is_some();
                Ok(TicketEdits {
                    unknown: legacy,
                    ..Default::default()
                })
            }
        }
    }

    pub(crate) fn save_ticket_edits(
        &self,
        channel: u64,
        pending: &TicketEdits,
    ) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let key = Self::moving_key(channel);
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            // An empty journal accompanying an incident is distinct from a
            // legacy marker with no journal. Preserve it until commit or close.
            if pending.is_empty()
                && cfg
                    .get(Self::incident_key(channel).as_str())
                    .map_err(|e| e.to_string())?
                    .is_none()
            {
                cfg.remove(key.as_str()).map_err(|e| e.to_string())?;
            } else {
                let targets = serde_json::to_string(pending).map_err(|e| e.to_string())?;
                cfg.insert(key.as_str(), targets.as_str())
                    .map_err(|e| e.to_string())?;
            }
        }
        #[cfg(test)]
        if self
            .fail_next_journal_commit
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err("injected journal commit failure".into());
        }
        w.commit().map_err(|e| e.to_string())
    }

    fn incident_key(channel: u64) -> String {
        format!("ticket_reconciliation:{channel}")
    }

    pub(crate) fn ticket_alert_active(&self, channel: u64) -> bool {
        self.get_str(CONFIG, &Self::incident_key(channel)).is_some()
    }

    /// The alert and suppression marker must survive a restart together.
    /// Discord channel IDs are globally unique. Acknowledgement does not
    /// resolve an incident, and a later incident gets a fresh alert ID.
    pub(crate) fn push_ticket_alert(&self, channel: u64, alert: &Alert) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let key = Self::incident_key(channel);
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            if cfg.get(key.as_str()).map_err(|e| e.to_string())?.is_some() {
                return Ok(());
            }
            let journal = Self::moving_key(channel);
            if cfg
                .get(journal.as_str())
                .map_err(|e| e.to_string())?
                .is_none()
            {
                let empty =
                    serde_json::to_string(&TicketEdits::default()).map_err(|e| e.to_string())?;
                cfg.insert(journal.as_str(), empty.as_str())
                    .map_err(|e| e.to_string())?;
            }
            put_alert_in(&w, &mut cfg, alert)?;
            cfg.insert(key.as_str(), alert.id.as_str())
                .map_err(|e| e.to_string())?;
        }
        self.commit_checked(w)
    }

    fn commit_checked(&self, w: redb::WriteTransaction) -> Result<(), String> {
        #[cfg(test)]
        if self
            .fail_next_commit
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err("injected commit failure".into());
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Persist placement, returning whether the journal permitted clearing the
    /// incident in the same commit. A later move cannot account for an earlier one.
    /// A repair of the current status has no queue state to write.
    pub(crate) fn confirm_ticket_placement(
        &self,
        channel: u64,
        state: Option<&TicketQueueState>,
        after_ack: Option<&TicketEdits>,
    ) -> Result<bool, String> {
        let cleared;
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            if let Some(state) = state {
                if state.channel_id != channel.to_string() {
                    return Err("ticket channel mismatch".into());
                }
                let key = TicketQueueState::key(&state.guild_id, &state.channel_id);
                let json = serde_json::to_string(state).map_err(|e| e.to_string())?;
                cfg.insert(key.as_str(), json.as_str())
                    .map_err(|e| e.to_string())?;
            }
            // The caller holds the channel lock. Only a matching PATCH receipt
            // supplies the pre-dispatch journal. Never retire an attempt based
            // on a read-back. Both records become durable in this commit.
            if let Some(remaining) = after_ack {
                let value = serde_json::to_string(remaining).map_err(|e| e.to_string())?;
                cfg.insert(Self::moving_key(channel).as_str(), value.as_str())
                    .map_err(|e| e.to_string())?;
            }
            cleared = state.is_none() || Self::ticket_edits_in(&cfg, channel)?.is_empty();
            if cleared {
                cfg.remove(Self::moving_key(channel).as_str())
                    .map_err(|e| e.to_string())?;
                cfg.remove(Self::incident_key(channel).as_str())
                    .map_err(|e| e.to_string())?;
            }
        }
        self.commit_checked(w)?;
        Ok(cleared)
    }

    pub fn push_alert(&self, alert: &Alert) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            put_alert_in(&w, &mut cfg, alert)?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// The alerts of both tables in id order, ticket warnings included. Callers
    /// decide who may see those. One transaction covers both tables. Otherwise an
    /// alert that changes tables in between would show up twice or not at all.
    fn all_alerts(&self) -> Vec<Alert> {
        let Ok(r) = self.db.begin_read() else {
            return Vec::new();
        };
        let mut v = Self::all_values_in::<Alert>(&r, ALERTS);
        #[cfg(test)]
        self.commit_between_reads();
        v.extend(Self::all_values_in::<Alert>(&r, TICKET_ALERTS));
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }

    /// Commit the alert a test has queued. `all_alerts` and `get_alert` call this
    /// after their first table, while their read transaction is open.
    #[cfg(test)]
    fn commit_between_reads(&self) {
        let queued = self.alert_between_reads.lock().unwrap().take();
        if let Some(alert) = queued {
            self.push_alert(&alert).unwrap();
        }
    }

    /// Insert unless the same `dedupe_key` was written within `window_secs`.
    pub fn push_alert_deduped(
        &self,
        alert: &Alert,
        dedupe_key: &str,
        window_secs: i64,
    ) -> Result<bool, String> {
        let key = format!("alert_dedupe:{dedupe_key}");
        let now = alert.created_unix;
        if let Some(raw) = self.get_config_blob(&key) {
            if let Ok(prev) = raw.parse::<i64>() {
                if now.saturating_sub(prev) < window_secs {
                    return Ok(false);
                }
            }
        }
        self.push_alert(alert)?;
        self.set_config_blob(&key, &now.to_string())?;
        Ok(true)
    }

    #[cfg(test)]
    pub fn get_alert(&self, id: &str) -> Option<Alert> {
        // One transaction for both tables, as in `all_alerts`.
        let r = self.db.begin_read().ok()?;
        let ordinary = Self::get_str_in(&r, ALERTS, id);
        self.commit_between_reads();
        ordinary
            .or_else(|| Self::get_str_in(&r, TICKET_ALERTS, id))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// All alerts newest-first (operator-wide dump / retention helpers).
    #[allow(dead_code)]
    pub fn list_alerts(&self, limit: usize) -> Vec<Alert> {
        let mut v = self.all_alerts();
        v.sort_by_key(|x| Reverse(x.created_unix));
        v.truncate(limit.clamp(1, 500));
        v
    }

    /// Return all candidates. Authorization must precede pagination so
    /// hidden alerts cannot push visible rows off the page or leak counts.
    pub(crate) fn scoped_alerts(&self, scopes: &[String]) -> Vec<Alert> {
        let set: std::collections::HashSet<&str> = scopes.iter().map(|s| s.as_str()).collect();
        let mut v: Vec<Alert> = self
            .all_alerts()
            .into_iter()
            .filter(|a| set.contains(a.scope.as_str()))
            .collect();
        v.sort_by(|a, b| {
            b.created_unix
                .cmp(&a.created_unix)
                .then_with(|| a.id.cmp(&b.id))
        });
        v
    }

    #[cfg(test)]
    pub fn list_alerts_for_scopes(&self, scopes: &[String], limit: usize) -> Vec<Alert> {
        let mut v = self.scoped_alerts(scopes);
        v.truncate(limit.clamp(1, 500));
        v
    }

    /// Not for requests, see [`Self::acknowledge_alert`].
    #[cfg(test)]
    pub fn mark_alert_read(&self, id: &str, read: bool) -> Result<(), String> {
        let mut a = self
            .get_alert(id)
            .ok_or_else(|| "alert not found".to_string())?;
        a.read = read;
        self.push_alert(&a)
    }

    /// No page limit: bulk acknowledgement also handles older alerts.
    pub(crate) fn scoped_unread(&self, scopes: &[String]) -> Vec<Alert> {
        let visible: std::collections::HashSet<_> = scopes.iter().collect();
        self.all_alerts()
            .into_iter()
            .filter(|a| !a.read && visible.contains(&a.scope))
            .collect()
    }

    /// [`Self::alert_access_in`] in a read transaction of its own.
    #[cfg(test)]
    pub fn alert_access_snapshot(
        &self,
        account_id: &str,
    ) -> Result<(Option<Account>, std::collections::HashSet<String>), String> {
        let r = self.db.begin_read().map_err(|e| e.to_string())?;
        Self::alert_access_in(&r, account_id)
    }

    /// [`Self::account_roles_in`] for a request of the session at `key`, or `None`
    /// if [`Self::alert_session_in`] refuses it in the same transaction. The last
    /// part is the session row it has accepted, with the servers stored in it.
    pub fn alert_session_snapshot(
        &self,
        key: &str,
        account_id: &str,
        actor: Option<&str>,
        is_operator: impl Fn(&Account) -> bool,
    ) -> Result<Option<SessionAccess>, String> {
        let r = self.db.begin_read().map_err(|e| e.to_string())?;
        let cfg = r.open_table(CONFIG).map_err(|e| e.to_string())?;
        let teams = r.open_table(TEAMS).map_err(|e| e.to_string())?;
        let members = r.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
        let accounts = r.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
        if !Self::alert_session_in(
            &cfg,
            &accounts,
            &members,
            key,
            account_id,
            actor,
            is_operator,
        )? {
            return Ok(None);
        }
        let row = cfg.get(key).map_err(|e| e.to_string())?;
        let session = row.map(|v| v.value().to_string());
        let (account, roles) =
            Self::account_roles_in(&cfg, &teams, &members, &accounts, account_id)?;
        Ok(account
            .zip(session)
            .map(|(account, session)| (account, roles, session)))
    }

    /// Whether the session at `key` is live, belongs to `expected` and was opened
    /// by `actor`, if any, whose delegation is still valid. The rules are those of
    /// [`Self::commit_guild_claim`], applied inside the caller's read or write
    /// transaction. `is_operator` must not access the store.
    fn alert_session_in(
        cfg: &impl ReadableTable<&'static str, &'static str>,
        accounts: &impl ReadableTable<&'static str, &'static str>,
        members: &impl ReadableTable<&'static str, &'static str>,
        key: &str,
        expected: &str,
        actor: Option<&str>,
        is_operator: impl Fn(&Account) -> bool,
    ) -> Result<bool, String> {
        let now = chrono::Utc::now().timestamp();
        let session: Option<serde_json::Value> = Self::json_row_in(cfg, key)?;
        let session = session.filter(|s| {
            s["account_id"] == expected
                && s["impersonator_id"] == serde_json::json!(actor)
                && s["expires_unix"].as_i64().is_some_and(|t| t > now)
        });
        let enabled = |id: &str| -> Result<Option<Account>, String> {
            let account: Option<Account> = Self::json_row_in(accounts, id)?;
            Ok(account.filter(|a| !a.disabled))
        };
        let (Some(session), Some(account)) = (session, enabled(expected)?) else {
            return Ok(false);
        };
        // A forced re-login doesn't end an impersonated session.
        let Some(actor_id) = actor else {
            return Ok(!account.operator.require_relogin);
        };
        let Some(actor) = enabled(actor_id)?.filter(|a| !a.operator.require_relogin) else {
            return Ok(false);
        };
        if account.operator.block_impersonation || is_operator(&account) {
            return Ok(false);
        }
        let role = |team_id: &str, id: &str| -> Result<Option<TeamRole>, String> {
            let key = Self::team_member_key(team_id, id);
            let member: Option<TeamMember> = Self::json_row_in(members, &key)?;
            Ok(member.map(|m| m.role))
        };
        match session["impersonation_via"].as_str() {
            Some("operator") => Ok(is_operator(&actor)),
            // The row doesn't say which team allowed it, so every team that
            // would allow it now counts.
            Some("team") => {
                for team_id in Self::index_rests_in(cfg, &Self::acct_team_key(actor_id, ""))? {
                    let owner = role(&team_id, actor_id)? == Some(TeamRole::Owner);
                    if owner && role(&team_id, expected)?.is_some() {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    /// [`Self::account_roles_in`] without the roles.
    #[cfg(test)]
    fn alert_access_in(
        r: &redb::ReadTransaction,
        account_id: &str,
    ) -> Result<(Option<Account>, std::collections::HashSet<String>), String> {
        let cfg = r.open_table(CONFIG).map_err(|e| e.to_string())?;
        let teams = r.open_table(TEAMS).map_err(|e| e.to_string())?;
        let members = r.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
        let accounts = r.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
        let (account, roles) =
            Self::account_roles_in(&cfg, &teams, &members, &accounts, account_id)?;
        Ok((account, roles.into_keys().collect()))
    }

    /// The account and its role on every server its teams show it now, by raw id
    /// and on every platform. Both come from the tables of one transaction, so a
    /// change meanwhile is in the whole result or not at all. An index row alone
    /// grants nothing: the team, the membership and the claim it stands for must
    /// exist. A failed read is an error, not a missing server.
    fn account_roles_in(
        cfg: &impl ReadableTable<&'static str, &'static str>,
        teams: &impl ReadableTable<&'static str, &'static str>,
        members: &impl ReadableTable<&'static str, &'static str>,
        accounts: &impl ReadableTable<&'static str, &'static str>,
        account_id: &str,
    ) -> Result<(Option<Account>, std::collections::HashMap<String, TeamRole>), String> {
        let raw = accounts.get(account_id).map_err(|e| e.to_string())?;
        let account: Option<Account> = raw
            .map(|v| serde_json::from_str(v.value()).map_err(|e| e.to_string()))
            .transpose()?;
        let mut roles = std::collections::HashMap::new();
        for team_id in Self::index_rests_in(cfg, &Self::acct_team_key(account_id, ""))? {
            let key = Self::team_member_key(&team_id, account_id);
            let team: Option<Team> = Self::json_row_in(teams, &team_id)?;
            let member: Option<TeamMember> = Self::json_row_in(members, &key)?;
            let (Some(_), Some(member)) = (team, member) else {
                continue;
            };
            for guild in Self::index_rests_in(cfg, &Self::team_guild_key(&team_id, ""))? {
                let key = Self::guild_team_key(&guild);
                let claim: Option<GuildClaim> = Self::json_row_in(cfg, &key)?;
                if claim.is_some_and(|c| c.team_id == team_id) {
                    roles.insert(guild, member.role);
                }
            }
        }
        Ok((account, roles))
    }

    /// What follows `prefix` in every key that starts with it. Reads only those rows.
    fn index_rests_in(
        t: &impl ReadableTable<&'static str, &'static str>,
        prefix: &str,
    ) -> Result<Vec<String>, String> {
        let mut rests = Vec::new();
        for row in t.range(prefix..).map_err(|e| e.to_string())? {
            let (key, _) = row.map_err(|e| e.to_string())?;
            let Some(rest) = key.value().strip_prefix(prefix) else {
                break;
            };
            rests.push(rest.to_string());
        }
        Ok(rests)
    }

    /// One JSON row. `None` if it is missing or this version can't read it, for
    /// example a role it doesn't know.
    fn json_row_in<T: serde::de::DeserializeOwned>(
        t: &impl ReadableTable<&'static str, &'static str>,
        key: &str,
    ) -> Result<Option<T>, String> {
        let raw = t.get(key).map_err(|e| e.to_string())?;
        Ok(raw.and_then(|v| serde_json::from_str(v.value()).ok()))
    }

    /// Not for requests: rights can change between its transactions. Those use
    /// [`Self::acknowledge_alerts`].
    #[cfg(test)]
    pub fn mark_scopes_read(
        &self,
        scopes: &[String],
        allowed: impl Fn(&Alert) -> bool,
    ) -> Result<u32, String> {
        let set: std::collections::HashSet<&str> = scopes.iter().map(|s| s.as_str()).collect();
        let mut n = 0u32;
        for mut a in self.all_alerts() {
            if !a.read && set.contains(a.scope.as_str()) && allowed(&a) {
                a.read = true;
                self.push_alert(&a)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Acknowledge one alert for the session stored under `key`. That session, the
    /// rights of its account and the alert are read in the transaction that
    /// writes, so none of them can change before the commit. `check` decides on
    /// this state alone. Neither callback may use the store.
    pub(crate) fn acknowledge_alert(
        &self,
        id: &str,
        key: &str,
        account_id: &str,
        actor: Option<&str>,
        is_operator: impl Fn(&Account) -> bool,
        check: impl FnOnce(&AlertAccess, &Alert) -> Result<(), AckError>,
    ) -> Result<(), AckError> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            let access = Self::ack_access_in(&w, &cfg, key, account_id, actor, is_operator)?;
            let mut found = None;
            for table in [ALERTS, TICKET_ALERTS] {
                let rows = w.open_table(table).map_err(|e| e.to_string())?;
                let row: Option<Alert> = Self::json_row_in(&rows, id)?;
                found = found.or(row.map(|alert| (rows, alert)));
            }
            let (mut rows, alert) = found.ok_or(AckError::NotFound)?;
            check(&access, &alert)?;
            set_alert_read_in(&mut rows, id)?;
        }
        self.commit_checked(w).map_err(AckError::Store)
    }

    /// Select the unread alerts for [`Self::acknowledge_alerts`]. `scopes` names
    /// those to search. Without `tickets` the table of the ticket warnings isn't
    /// read at all. The search reads every other alert, so it must not hold up the
    /// only writer. It allows nothing: the session, the rights and the alerts are
    /// all checked again in the transaction that writes.
    pub(crate) fn select_unread(
        &self,
        key: &str,
        account_id: &str,
        tickets: bool,
        scopes: impl FnOnce(&AlertAccess) -> Result<std::collections::HashSet<String>, AckError>,
    ) -> Result<AckSelection, AckError> {
        let r = self.db.begin_read().map_err(|e| e.to_string())?;
        let cfg = r.open_table(CONFIG).map_err(|e| e.to_string())?;
        let teams = r.open_table(TEAMS).map_err(|e| e.to_string())?;
        let members = r.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
        let accounts = r.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
        let access = Self::access_rows_in(&cfg, &teams, &members, &accounts, key, account_id)?;
        let scopes = scopes(&access)?;
        let mut alerts = Vec::new();
        let tickets = tickets.then_some(TICKET_ALERTS);
        for table in std::iter::once(ALERTS).chain(tickets) {
            let rows = r.open_table(table).map_err(|e| e.to_string())?;
            for row in rows.iter().map_err(|e| e.to_string())? {
                let (_, raw) = row.map_err(|e| e.to_string())?;
                // No list shows a row this version can't read.
                let Ok(alert) = serde_json::from_str::<Alert>(raw.value()) else {
                    continue;
                };
                if !alert.read && scopes.contains(&alert.scope) {
                    alerts.push(AckCandidate {
                        id: alert.id,
                        kind: alert.kind,
                        scope: alert.scope,
                    });
                }
            }
        }
        Ok(AckSelection { scopes, alerts })
    }

    /// [`Self::acknowledge_alert`] for an earlier selection. `decide` drops what
    /// the session may not acknowledge now, before any of these alerts is read. A
    /// row that is left is written only if it is still unread and has the kind and
    /// scope `decide` allowed. This also runs for an empty selection. Returns the
    /// number of alerts marked and the result of `decide`.
    pub(crate) fn acknowledge_alerts<R>(
        &self,
        selection: &AckSelection,
        key: &str,
        account_id: &str,
        actor: Option<&str>,
        is_operator: impl Fn(&Account) -> bool,
        decide: impl FnOnce(&AlertAccess, &mut Vec<&AckCandidate>) -> Result<R, AckError>,
    ) -> Result<(usize, R), AckError> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let marked = {
            let cfg = w.open_table(CONFIG).map_err(|e| e.to_string())?;
            let access = Self::ack_access_in(&w, &cfg, key, account_id, actor, is_operator)?;
            let mut due: Vec<&AckCandidate> = selection.alerts.iter().collect();
            let rights = decide(&access, &mut due)?;
            let mut n = 0;
            for (ticket, table) in [(false, ALERTS), (true, TICKET_ALERTS)] {
                let mut rows = w.open_table(table).map_err(|e| e.to_string())?;
                for c in &due {
                    if (c.kind == TICKET_ALERT_KIND) != ticket {
                        continue;
                    }
                    let row: Option<Alert> = Self::json_row_in(&rows, &c.id)?;
                    let same = |a: &Alert| !a.read && a.scope == c.scope && a.kind == c.kind;
                    if row.as_ref().is_some_and(same) {
                        set_alert_read_in(&mut rows, &c.id)?;
                        n += 1;
                    }
                }
            }
            (n, rights)
        };
        self.commit_checked(w)?;
        Ok(marked)
    }

    /// Check the session of an acknowledgement and read what its account may
    /// access, inside the caller's write transaction.
    fn ack_access_in(
        w: &redb::WriteTransaction,
        cfg: &impl ReadableTable<&'static str, &'static str>,
        key: &str,
        account_id: &str,
        actor: Option<&str>,
        is_operator: impl Fn(&Account) -> bool,
    ) -> Result<AlertAccess, AckError> {
        let teams = w.open_table(TEAMS).map_err(|e| e.to_string())?;
        let members = w.open_table(TEAM_MEMBERS).map_err(|e| e.to_string())?;
        let accounts = w.open_table(ACCOUNTS).map_err(|e| e.to_string())?;
        let live = Self::alert_session_in(
            cfg,
            &accounts,
            &members,
            key,
            account_id,
            actor,
            is_operator,
        )?;
        if !live {
            return Err(AckError::SessionGone);
        }
        Self::access_rows_in(cfg, &teams, &members, &accounts, key, account_id)
    }

    /// The rows behind [`AlertAccess`], from the tables of one transaction. This
    /// doesn't check the session.
    fn access_rows_in(
        cfg: &impl ReadableTable<&'static str, &'static str>,
        teams: &impl ReadableTable<&'static str, &'static str>,
        members: &impl ReadableTable<&'static str, &'static str>,
        accounts: &impl ReadableTable<&'static str, &'static str>,
        key: &str,
        account_id: &str,
    ) -> Result<AlertAccess, AckError> {
        let row = cfg.get(key).map_err(|e| e.to_string())?;
        let session = row
            .map(|v| v.value().to_string())
            .ok_or(AckError::SessionGone)?;
        let (account, roles) = Self::account_roles_in(cfg, teams, members, accounts, account_id)?;
        Ok(AlertAccess {
            account,
            roles,
            session,
        })
    }

    /// Discord slash-command registration health for a guild.
    pub fn set_guild_slash_ok(&self, guild: &str, ok: bool) -> Result<(), String> {
        self.set_config_blob(&format!("slash_ok:{guild}"), if ok { "1" } else { "0" })
    }

    pub fn guild_slash_ok(&self, guild: &str) -> Option<bool> {
        self.get_config_blob(&format!("slash_ok:{guild}"))
            .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
    }

    pub fn new_alert_id() -> String {
        use std::time::{SystemTime, UNIX_EPOCH};
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("al{t:x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A throwaway store on a unique temp file (in-process; cleaned up on drop).
    struct TempStore {
        path: std::path::PathBuf,
        store: RedbStore,
    }
    impl TempStore {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static N: AtomicU64 = AtomicU64::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "modbot-{}-{}-{}.redb",
                tag,
                std::process::id(),
                n
            ));
            let _ = std::fs::remove_file(&path);
            let store = RedbStore::open(path.to_str().unwrap()).unwrap();
            Self { path, store }
        }
    }
    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    #[test]
    fn strike_rmw_increments_and_resets() {
        let ts = TempStore::new("strike");
        let s = &ts.store;
        // first strike => 1, second => 2 (decay off)
        assert_eq!(s.record_link_strike("u1", "g", "ad", 1000, 0).unwrap(), 1);
        assert_eq!(s.record_link_strike("u1", "g", "ad", 1001, 0).unwrap(), 2);
        assert_eq!(s.list_link_strikes(10).len(), 1);
        assert_eq!(s.list_link_strikes(10)[0].count, 2);
        // reset => gone
        s.reset_link_strikes("u1").unwrap();
        assert!(s.list_link_strikes(10).is_empty());
    }

    #[test]
    fn strike_decay_resets_old_streak() {
        let ts = TempStore::new("decay");
        let s = &ts.store;
        let day = 86_400;
        assert_eq!(s.record_link_strike("u", "g", "ad", 0, 30).unwrap(), 1);
        // 31 days later with a 30-day window => streak lapsed => back to 1
        assert_eq!(
            s.record_link_strike("u", "g", "ad", 31 * day, 30).unwrap(),
            1
        );
    }

    #[test]
    fn config_blob_roundtrip() {
        let ts = TempStore::new("cfg");
        let s = &ts.store;
        assert!(s.get_config_blob("k").is_none());
        s.set_config_blob("k", r#"{"a":1}"#).unwrap();
        assert_eq!(s.get_config_blob("k").as_deref(), Some(r#"{"a":1}"#));
    }

    #[test]
    fn api_key_mint_verify_revoke_and_scope() {
        let ts = TempStore::new("apikey");
        let s = &ts.store;
        s.create_team("t0000000000000000000000000000001", "T", "acct1", 100)
            .unwrap();

        // read-only key
        let (row, plain) = s
            .create_api_key(
                "t0000000000000000000000000000001",
                "ci",
                false,
                "acct1",
                200,
            )
            .unwrap();
        assert!(plain.starts_with(&format!("mb_{}_", row.id)));
        assert!(row.has_scope("read"));
        assert!(!row.has_scope("write"));
        // the secret is never stored in cleartext
        assert!(!s.get_api_key(&row.id).unwrap().secret_hash.contains(&plain));

        // the presented plaintext authenticates back to the same row
        let got = s.verify_api_key(&plain).expect("valid key verifies");
        assert_eq!(got.id, row.id);
        assert_eq!(got.team_id, "t0000000000000000000000000000001");
        // a tampered secret does not
        assert!(s.verify_api_key(&format!("{plain}x")).is_none());
        assert!(s.verify_api_key("mb_deadbeef_nope").is_none());
        assert!(s.verify_api_key("not-a-key").is_none());

        // write scope implies read
        let (w, _) = s
            .create_api_key("t0000000000000000000000000000001", "rw", true, "acct1", 201)
            .unwrap();
        assert!(w.has_scope("read") && w.has_scope("write"));

        // listing is per-team and revocation removes it + rejects cross-team revoke
        assert_eq!(s.list_api_keys("t0000000000000000000000000000001").len(), 2);
        assert!(s.revoke_api_key("other-team", &row.id).is_err());
        s.revoke_api_key("t0000000000000000000000000000001", &row.id)
            .unwrap();
        assert!(s.verify_api_key(&plain).is_none());
        assert_eq!(s.list_api_keys("t0000000000000000000000000000001").len(), 1);
    }

    #[test]
    fn xp_grant_respects_cooldown_and_levels_up() {
        let ts = TempStore::new("xp");
        let s = &ts.store;
        // first grant at t=1000 (cooldown 60): 100 XP => reaches level 1
        let g = s.add_xp_in("g", "u1", "n", 100, 1000, 60).unwrap().unwrap();
        assert_eq!(g.new_xp, 100);
        assert_eq!(g.old_level, 0);
        assert_eq!(g.new_level, 1);
        assert!(g.leveled_up);
        // within cooldown => no grant, no change
        assert!(s
            .add_xp_in("g", "u1", "n", 100, 1030, 60)
            .unwrap()
            .is_none());
        assert_eq!(s.get_level_in("g", "u1").unwrap().xp, 100);
        // after cooldown => grants again, no level-up this time
        let g2 = s.add_xp_in("g", "u1", "n", 10, 1100, 60).unwrap().unwrap();
        assert_eq!(g2.new_xp, 110);
        assert!(!g2.leveled_up);
    }

    #[test]
    fn leaderboard_and_rank_are_per_guild() {
        let ts = TempStore::new("lb");
        let s = &ts.store;
        s.add_xp_in("g", "low", "low", 100, 0, 0).unwrap();
        s.add_xp_in("g", "high", "high", 1000, 0, 0).unwrap();
        s.add_xp_in("g", "mid", "mid", 500, 0, 0).unwrap();
        s.add_xp_in("other", "x", "x", 9999, 0, 0).unwrap(); // different guild, ignored
        let top = s.top_levels_in("g", 10);
        assert_eq!(
            top.iter().map(|r| r.user_id.as_str()).collect::<Vec<_>>(),
            vec!["high", "mid", "low"]
        );
        assert_eq!(s.rank_in("g", "high"), Some(1));
        assert_eq!(s.rank_in("g", "mid"), Some(2));
        assert_eq!(s.rank_in("g", "low"), Some(3));
        assert_eq!(s.rank_in("g", "nobody"), None);
    }

    #[test]
    fn support_ticket_lifecycle() {
        let ts = TempStore::new("sptix");
        let s = &ts.store;
        let t = s
            .add_support_ticket("g1", 99, 42, "default", 50, "VIP", 1000)
            .unwrap();
        assert_eq!(t.id, 1);
        assert_eq!(t.status, TicketStatus::Open);
        assert_eq!(s.support_ticket_id_for_channel("g1", 99), Some(1));
        let list = s.list_support_tickets_for_guild("g1", 10);
        assert_eq!(list.len(), 1);
        s.remember_ticket("g1", 99, 42).unwrap();
        assert_eq!(s.ticket_opener("g1", 99), Some(42));
        s.close_support_ticket_by_channel("g1", 99, 2000).unwrap();
        let closed = s.get_support_ticket("g1", 1).unwrap();
        assert_eq!(closed.status, TicketStatus::Closed);
        assert_eq!(closed.closed_unix, 2000);
        s.forget_ticket("g1", 99).unwrap();
        assert!(s.ticket_opener("g1", 99).is_none());
        // row retained for inbox history
        assert!(s.get_support_ticket("g1", 1).is_some());
        assert!(s.support_ticket_id_for_channel("g1", 99).is_none());
    }

    #[test]
    fn delete_team_cascades_api_keys() {
        let ts = TempStore::new("apikeycascade");
        let s = &ts.store;
        s.create_team("t0000000000000000000000000000002", "T", "acct1", 100)
            .unwrap();
        let (_, plain) = s
            .create_api_key("t0000000000000000000000000000002", "k", true, "acct1", 200)
            .unwrap();
        assert!(s.verify_api_key(&plain).is_some());
        s.delete_team("t0000000000000000000000000000002").unwrap();
        assert!(s.verify_api_key(&plain).is_none());
        assert!(s
            .list_api_keys("t0000000000000000000000000000002")
            .is_empty());
    }

    #[test]
    fn tg_chat_registry_roundtrips_upserts_and_sorts_by_last_seen() {
        let ts = TempStore::new("tgchat");
        let s = &ts.store;
        assert!(s.known_tg_chats().is_empty());
        s.record_tg_chat(-100, "Alpha", 1000).unwrap();
        s.record_tg_chat(-200, "Beta", 2000).unwrap();
        // re-recording the same chat upserts (title + last_seen), not duplicates.
        s.record_tg_chat(-100, "Alpha Renamed", 3000).unwrap();
        let chats = s.known_tg_chats();
        assert_eq!(chats.len(), 2, "upsert, not duplicate");
        // newest-seen first: -100 was refreshed to 3000, so it leads.
        assert_eq!(chats[0].chat_id, -100);
        assert_eq!(chats[0].title, "Alpha Renamed");
        assert_eq!(chats[1].chat_id, -200);
        // the registry must not leak into unrelated config reads.
        assert!(s.get_config_blob("tgchat:-100").is_some());

        // a chat the bot has CONFIG for (from a mod command) but hasn't seen a
        // message from this run still surfaces — with an empty (fallback) title.
        s.set_config_blob("tg:-500:link_filter_config", r#"{"enabled":true}"#)
            .unwrap();
        let chats2 = s.known_tg_chats();
        assert_eq!(chats2.len(), 3, "2 seen + 1 config-only");
        let cfg_only = chats2
            .iter()
            .find(|c| c.chat_id == -500)
            .expect("config-only chat present");
        assert!(
            cfg_only.title.is_empty(),
            "config-only chat has a fallback (empty) title"
        );
        // a chat that is BOTH seen and configured is not double-counted.
        s.set_config_blob("tg:-100:flood_filter_config", r#"{"enabled":true}"#)
            .unwrap();
        assert_eq!(
            s.known_tg_chats().len(),
            3,
            "seen+configured chat stays single"
        );
    }

    #[test]
    fn accounts_roundtrip_and_lookups_revalidate() {
        let ts = TempStore::new("accounts");
        let s = &ts.store;
        assert!(s.get_account("a1").is_none());
        assert!(s.find_account_by_email("me@x.io").is_none());

        let acct = Account {
            id: "a1".into(),
            email: Some("Me@X.io".into()),
            email_verified: false,
            password_hash: Some("argon2$…".into()),
            display_name: "Me".into(),
            identities: vec![LinkedIdentity {
                provider: "telegram".into(),
                provider_user_id: "6078325033".into(),
                username: Some("EloTelegramm".into()),
            }],
            created_unix: 100,
            disabled: false,
            ui_theme: None,
            operator: Default::default(),
        };
        s.save_account(&acct).unwrap();

        // by id, by email (case-insensitive), by identity
        assert_eq!(s.get_account("a1").unwrap().display_name, "Me");
        assert_eq!(s.find_account_by_email("me@x.io").unwrap().id, "a1");
        assert_eq!(
            s.find_account_by_identity("telegram", "6078325033")
                .unwrap()
                .id,
            "a1"
        );
        assert!(s
            .find_account_by_identity("discord", "6078325033")
            .is_none());

        // linking a second identity keeps both reachable
        let mut acct2 = acct.clone();
        acct2.identities.push(LinkedIdentity {
            provider: "discord".into(),
            provider_user_id: "42".into(),
            username: None,
        });
        s.save_account(&acct2).unwrap();
        assert_eq!(
            s.find_account_by_identity("discord", "42").unwrap().id,
            "a1"
        );

        // a STALE index (points at an account that no longer claims the identity)
        // must NOT return the account — the read re-validates against the row.
        s.set_config_blob("acct_idty:github:zzz", "a1").unwrap(); // a1 has no github identity
        assert!(
            s.find_account_by_identity("github", "zzz").is_none(),
            "stale index re-validated away"
        );
        // and clearing an identity index is idempotent
        s.clear_identity_index("discord", "42").unwrap();
        s.clear_identity_index("discord", "42").unwrap();
    }

    #[test]
    fn changing_email_frees_the_old_address() {
        let ts = TempStore::new("emailchange");
        let s = &ts.store;
        let mut acct = Account {
            id: "a1".into(),
            email: Some("old@x.io".into()),
            email_verified: true,
            password_hash: Some("h".into()),
            display_name: "U".into(),
            identities: Vec::new(),
            created_unix: 1,
            disabled: false,
            ui_theme: None,
            operator: Default::default(),
        };
        s.save_account(&acct).unwrap();
        assert_eq!(s.find_account_by_email("old@x.io").unwrap().id, "a1");

        // change the address: save the new email, then free the old index
        acct.email = Some("new@x.io".into());
        s.save_account(&acct).unwrap();
        s.clear_email_index("old@x.io").unwrap();

        assert!(
            s.find_account_by_email("old@x.io").is_none(),
            "old address is free again"
        );
        assert_eq!(s.find_account_by_email("new@x.io").unwrap().id, "a1");
        // even WITHOUT clearing, a stale old-index would re-validate away (the
        // account no longer claims it) — clearing just frees it for re-registration.
        s.clear_email_index("old@x.io").unwrap(); // idempotent
    }

    #[test]
    fn team_lifecycle_membership_claims_and_revalidating_indexes() {
        let ts = TempStore::new("teams");
        let s = &ts.store;

        // create → owner membership + team-for-account, both reachable
        let t = s
            .create_team("team01", "Airforce Mods", "owner_acct", 100)
            .unwrap();
        assert_eq!(t.owner_account_id, "owner_acct");
        assert_eq!(s.get_team("team01").unwrap().name, "Airforce Mods");
        assert_eq!(s.member_role("team01", "owner_acct"), Some(TeamRole::Owner));
        assert_eq!(s.teams_for_account("owner_acct").len(), 1);
        assert_eq!(s.teams_for_account("owner_acct")[0].1, TeamRole::Owner);

        // add a viewer → member_role, members_of_team, teams_for_account
        s.add_member(&TeamMember {
            team_id: "team01".into(),
            account_id: "viewer_acct".into(),
            role: TeamRole::Viewer,
            added_unix: 101,
            added_by: "owner_acct".into(),
        })
        .unwrap();
        assert_eq!(
            s.member_role("team01", "viewer_acct"),
            Some(TeamRole::Viewer)
        );
        assert!(!TeamRole::Viewer.can_edit_guild());
        assert!(!TeamRole::Viewer.can_moderate());
        assert!(!TeamRole::Moderator.can_edit_guild());
        assert!(TeamRole::Moderator.can_moderate());
        assert!(TeamRole::Admin.can_edit_guild() && TeamRole::Owner.can_edit_guild());
        assert!(TeamRole::Admin.can_moderate() && TeamRole::Owner.can_moderate());
        assert_eq!(s.members_of_team("team01").len(), 2);
        assert_eq!(s.teams_for_account("viewer_acct").len(), 1);

        // promote viewer → admin
        s.set_member_role("team01", "viewer_acct", TeamRole::Admin)
            .unwrap();
        assert_eq!(
            s.member_role("team01", "viewer_acct"),
            Some(TeamRole::Admin)
        );
        assert_eq!(s.teams_for_account("viewer_acct")[0].1, TeamRole::Admin);

        // claim a Discord guild + a colon-bearing Telegram guild
        s.claim_guild(&GuildClaim {
            guild: "999123".into(),
            team_id: "team01".into(),
            name: "DC".into(),
            icon: None,
            platform: "discord".into(),
            claimed_by: "owner_acct".into(),
            claimed_unix: 102,
        })
        .unwrap();
        s.claim_guild(&GuildClaim {
            guild: "tg:-100500".into(),
            team_id: "team01".into(),
            name: "TG".into(),
            icon: None,
            platform: "telegram".into(),
            claimed_by: "owner_acct".into(),
            claimed_unix: 103,
        })
        .unwrap();
        assert_eq!(s.team_for_guild("999123").unwrap().team_id, "team01");
        // colon-safe: the tg: guild round-trips through both indexes
        assert_eq!(s.team_for_guild("tg:-100500").unwrap().name, "TG");
        assert_eq!(s.guilds_for_team("team01").len(), 2);
        // exclusive: a second claim of the same guild is refused
        assert!(s
            .claim_guild(&GuildClaim {
                guild: "999123".into(),
                team_id: "team01".into(),
                name: "x".into(),
                icon: None,
                platform: "discord".into(),
                claimed_by: "z".into(),
                claimed_unix: 104
            })
            .is_err());

        // unclaim releases both index rows
        s.unclaim_guild("team01", "999123").unwrap();
        assert!(s.team_for_guild("999123").is_none());
        assert_eq!(s.guilds_for_team("team01").len(), 1);

        // transfer ownership: owner→admin, target→owner, denorm pointer updated
        s.transfer_ownership("team01", "viewer_acct").unwrap();
        assert_eq!(
            s.member_role("team01", "viewer_acct"),
            Some(TeamRole::Owner)
        );
        assert_eq!(s.member_role("team01", "owner_acct"), Some(TeamRole::Admin));
        assert_eq!(
            s.get_team("team01").unwrap().owner_account_id,
            "viewer_acct"
        );
        assert_eq!(s.teams_for_account("owner_acct")[0].1, TeamRole::Admin);

        // stale acct_team index (points at a non-member) is re-validated away
        s.set_config_blob("acct_team:ghost_acct:team01", "admin")
            .unwrap();
        assert!(
            s.teams_for_account("ghost_acct").is_empty(),
            "stale index → no phantom team"
        );

        // a claim whose team is gone reads as unclaimed
        s.claim_guild(&GuildClaim {
            guild: "orphan_guild".into(),
            team_id: "gone_team".into(),
            name: "o".into(),
            icon: None,
            platform: "discord".into(),
            claimed_by: "x".into(),
            claimed_unix: 105,
        })
        .unwrap();
        assert!(
            s.team_for_guild("orphan_guild").is_none(),
            "claim on a missing team → unclaimed"
        );
    }

    #[test]
    fn a_claim_checks_role_identity_account_and_session_as_it_writes() {
        let ts = TempStore::new("claimcheck");
        let s = &ts.store;
        let now = chrono::Utc::now().timestamp();
        let key = "dash_session:claimer";
        let sign_in = |account: &str, expires: i64, actor: Option<&str>| {
            let row = serde_json::json!({
                "account_id": account,
                "expires_unix": expires,
                "impersonator_id": actor,
                "impersonation_via": actor.map(|_| "team"),
            });
            s.set_config_blob(key, &row.to_string()).unwrap();
        };
        let admin = Account {
            id: "admin".into(),
            email: None,
            email_verified: false,
            password_hash: None,
            display_name: "Admin".into(),
            identities: vec![LinkedIdentity {
                provider: "discord".into(),
                provider_user_id: "42".into(),
                username: None,
            }],
            created_unix: 1,
            disabled: false,
            ui_theme: None,
            operator: Default::default(),
        };
        s.save_account(&admin).unwrap();
        s.create_team("team01", "T", "owner", 1).unwrap();
        let member = |role: TeamRole| TeamMember {
            team_id: "team01".into(),
            account_id: "admin".into(),
            role,
            added_unix: 2,
            added_by: "owner".into(),
        };
        let claim = |guild: &str, platform: &str| GuildClaim {
            guild: guild.into(),
            team_id: "team01".into(),
            name: "G".into(),
            icon: None,
            platform: platform.into(),
            claimed_by: "admin".into(),
            claimed_unix: now,
        };
        let server = claim("999123", "discord");
        let attempt = |uid: Option<&str>| s.commit_guild_claim(&server, key, uid, |_| false);
        let refused = |uid: Option<&str>, why: ClaimError| {
            assert_eq!(attempt(uid), Err(why));
            assert!(s.get_config_blob("guild_team:999123").is_none());
            assert!(s.get_config_blob("team_guild:team01:999123").is_none());
        };
        sign_in("admin", now + 300, None);

        // The role was enough when the request started and ends before the write.
        for role in [TeamRole::Moderator, TeamRole::Viewer] {
            s.add_member(&member(TeamRole::Admin)).unwrap();
            s.set_member_role("team01", "admin", role).unwrap();
            refused(Some("42"), ClaimError::Forbidden);
        }
        s.remove_member("team01", "admin").unwrap();
        refused(Some("42"), ClaimError::Forbidden);

        // A demotion that commits while the claim waits for its transaction.
        s.add_member(&member(TeamRole::Admin)).unwrap();
        let w = s.db.begin_write().unwrap();
        {
            let mut members = w.open_table(TEAM_MEMBERS).unwrap();
            let row = RedbStore::team_member_key("team01", "admin");
            let json = serde_json::to_string(&member(TeamRole::Moderator)).unwrap();
            members.insert(row.as_str(), json.as_str()).unwrap();
        }
        let waited = std::thread::scope(|scope| {
            let waiting = scope.spawn(|| attempt(Some("42")));
            // Enough time for a claim that reads the role too early to read it.
            std::thread::sleep(std::time::Duration::from_millis(200));
            w.commit().unwrap();
            waiting.join().unwrap()
        });
        assert_eq!(waited, Err(ClaimError::Forbidden));
        refused(Some("42"), ClaimError::Forbidden);
        s.add_member(&member(TeamRole::Admin)).unwrap();

        // Only the identity Discord confirmed counts, and only while it is linked.
        refused(Some("43"), ClaimError::Forbidden);
        refused(None, ClaimError::Forbidden);

        for (disabled, require_relogin) in [(true, false), (false, true)] {
            let mut blocked = admin.clone();
            blocked.disabled = disabled;
            blocked.operator.require_relogin = require_relogin;
            s.save_account(&blocked).unwrap();
            refused(Some("42"), ClaimError::SessionGone);
        }
        s.save_account(&admin).unwrap();

        sign_in("admin", now - 1, None);
        refused(Some("42"), ClaimError::SessionGone);
        sign_in("owner", now + 300, None);
        refused(Some("42"), ClaimError::SessionGone);
        s.delete_config_blob(key).unwrap();
        refused(Some("42"), ClaimError::SessionGone);

        // With everything in place it goes through once. The other platforms
        // need no Discord identity, and there an impersonated session may claim.
        sign_in("admin", now + 300, None);
        assert_eq!(attempt(Some("42")), Ok(()));
        assert_eq!(attempt(Some("42")), Err(ClaimError::Taken));
        let chat = claim("tg:-100500", "telegram");
        assert_eq!(s.commit_guild_claim(&chat, key, None, |_| false), Ok(()));
        let owner = Account {
            id: "owner".into(),
            display_name: "Owner".into(),
            identities: Vec::new(),
            ..admin.clone()
        };
        s.save_account(&owner).unwrap();
        sign_in("admin", now + 300, Some("owner"));
        let workspace = claim("slack:T1", "slack");
        assert_eq!(
            s.commit_guild_claim(&workspace, key, None, |_| false),
            Ok(())
        );
        assert_eq!(s.team_for_guild("999123").unwrap().claimed_by, "admin");
        assert_eq!(s.guilds_for_team("team01").len(), 3);
    }

    /// "admin" may claim for team01, which "owner" owns. "heir" is a viewer there,
    /// "operator" is no member. Returns a Telegram claim made as "admin".
    fn seed_delegated_claim(s: &RedbStore) -> GuildClaim {
        for id in ["owner", "admin", "heir", "operator"] {
            s.save_account(&Account {
                id: id.into(),
                email: None,
                email_verified: false,
                password_hash: None,
                display_name: id.into(),
                identities: vec![LinkedIdentity {
                    provider: "discord".into(),
                    provider_user_id: format!("uid-{id}"),
                    username: None,
                }],
                created_unix: 1,
                disabled: false,
                ui_theme: None,
                operator: Default::default(),
            })
            .unwrap();
        }
        s.create_team("team01", "T", "owner", 1).unwrap();
        for (id, role) in [("admin", TeamRole::Admin), ("heir", TeamRole::Viewer)] {
            s.add_member(&TeamMember {
                team_id: "team01".into(),
                account_id: id.into(),
                role,
                added_unix: 2,
                added_by: "owner".into(),
            })
            .unwrap();
        }
        GuildClaim {
            guild: "tg:-100500".into(),
            team_id: "team01".into(),
            name: "G".into(),
            icon: None,
            platform: "telegram".into(),
            claimed_by: "admin".into(),
            claimed_unix: 3,
        }
    }

    /// A session of "admin", opened by `actor` as `via` ("team" or "operator").
    fn put_delegated_session(s: &RedbStore, key: &str, actor: &str, via: &str, expires: i64) {
        let row = serde_json::json!({
            "account_id": "admin",
            "expires_unix": expires,
            "impersonator_id": actor,
            "impersonation_via": via,
        });
        s.set_config_blob(key, &row.to_string()).unwrap();
    }

    #[test]
    fn a_claim_by_an_impersonated_session_ends_with_the_rights_behind_it() {
        let ts = TempStore::new("claimrights");
        let s = &ts.store;
        let expires = chrono::Utc::now().timestamp() + 300;
        let key = "dash_session:delegated";
        let claim = seed_delegated_claim(s);
        let attempt = |guild: &str, is_operator: fn(&Account) -> bool| {
            let chat = GuildClaim {
                guild: guild.into(),
                ..claim.clone()
            };
            s.commit_guild_claim(&chat, key, None, is_operator)
        };
        let refused = |why: &str| {
            assert_eq!(
                attempt("tg:-100500", |_| false),
                Err(ClaimError::SessionGone),
                "{why}"
            );
            assert!(s.get_config_blob("guild_team:tg:-100500").is_none());
            assert!(s.get_config_blob("team_guild:team01:tg:-100500").is_none());
        };

        // The session row stays as the request found it. Only the ownership
        // changes before the write, and "admin" may claim throughout.
        for (actor, next, guild) in [("owner", "heir", "tg:-1"), ("heir", "admin", "tg:-2")] {
            put_delegated_session(s, key, actor, "team", expires);
            assert_eq!(attempt(guild, |_| false), Ok(()), "{actor} owns the team");
            s.transfer_ownership("team01", next).unwrap();
            let role = s.member_role("team01", "admin").unwrap();
            assert!(role.can_edit_guild());
            refused(actor);
        }

        // An operator needs no role in the team, only the operator rights.
        put_delegated_session(s, key, "operator", "operator", expires);
        assert_eq!(attempt("tg:-3", |a| a.id == "operator"), Ok(()));
        refused("no longer an operator");
    }

    #[test]
    fn a_discord_claim_needs_a_direct_session_as_it_writes() {
        let ts = TempStore::new("claimdirect");
        let s = &ts.store;
        let expires = chrono::Utc::now().timestamp() + 300;
        let key = "dash_session:delegated";
        let seeded = seed_delegated_claim(s);
        let attempt = |guild: &str, platform: &str, uid: Option<&str>| {
            let claim = GuildClaim {
                guild: guild.into(),
                platform: platform.into(),
                ..seeded.clone()
            };
            s.commit_guild_claim(&claim, key, uid, |a| a.id == "operator")
        };
        let server = || attempt("999123", "discord", Some("uid-admin"));

        // Both delegations are valid: a chat and a workspace go through. Role and
        // confirmed identity are there too, so only the actor is in the way.
        for (actor, via, chat, workspace) in [
            ("owner", "team", "tg:-1", "slack:T1"),
            ("operator", "operator", "tg:-2", "slack:T2"),
        ] {
            put_delegated_session(s, key, actor, via, expires);
            assert_eq!(server(), Err(ClaimError::Forbidden), "{via}");
            assert!(s.get_config_blob("guild_team:999123").is_none());
            assert!(s.get_config_blob("team_guild:team01:999123").is_none());
            assert_eq!(attempt(chat, "telegram", None), Ok(()), "{via}");
            assert_eq!(attempt(workspace, "slack", None), Ok(()), "{via}");
        }

        let direct = serde_json::json!({"account_id": "admin", "expires_unix": expires});
        s.set_config_blob(key, &direct.to_string()).unwrap();
        assert_eq!(server(), Ok(()));
        assert_eq!(s.team_for_guild("999123").unwrap().claimed_by, "admin");
    }

    #[test]
    fn a_claim_by_an_impersonated_session_ends_with_session_role_or_account() {
        let ts = TempStore::new("claimactor");
        let s = &ts.store;
        let now = chrono::Utc::now().timestamp();
        let key = "dash_session:delegated";
        let chat = seed_delegated_claim(s);
        let sign_in = |expires: i64| put_delegated_session(s, key, "owner", "team", expires);
        let attempt = || s.commit_guild_claim(&chat, key, None, |_| false);
        let refused = |why: ClaimError| {
            assert_eq!(attempt(), Err(why));
            assert!(s.get_config_blob("guild_team:tg:-100500").is_none());
            assert!(s.get_config_blob("team_guild:team01:tg:-100500").is_none());
        };

        sign_in(now - 1);
        refused(ClaimError::SessionGone);
        sign_in(now + 300);
        s.delete_config_blob(key).unwrap();
        refused(ClaimError::SessionGone);

        sign_in(now + 300);
        s.set_member_role("team01", "admin", TeamRole::Viewer)
            .unwrap();
        refused(ClaimError::Forbidden);
        s.set_member_role("team01", "admin", TeamRole::Admin)
            .unwrap();

        let mut blocked = s.get_account("admin").unwrap();
        blocked.disabled = true;
        s.save_account(&blocked).unwrap();
        refused(ClaimError::SessionGone);

        // A forced re-login of the account is for its own sessions only.
        blocked.disabled = false;
        blocked.operator.require_relogin = true;
        s.save_account(&blocked).unwrap();
        assert_eq!(attempt(), Ok(()));
    }

    #[test]
    fn operator_enumeration_lists_accounts_teams_and_live_claims() {
        let ts = TempStore::new("adminlist");
        let s = &ts.store;
        assert!(
            s.list_accounts().is_empty() && s.list_teams().is_empty() && s.all_claims().is_empty()
        );

        let mk = |id: &str, disabled: bool, created: i64| Account {
            id: id.into(),
            email: None,
            email_verified: false,
            password_hash: None,
            display_name: id.into(),
            identities: Vec::new(),
            created_unix: created,
            disabled,
            ui_theme: None,
            operator: Default::default(),
        };
        s.save_account(&mk("acc_new", true, 200)).unwrap();
        s.save_account(&mk("acc_old", false, 100)).unwrap();
        // list is newest-first, and the disabled flag round-trips
        let accts = s.list_accounts();
        assert_eq!(accts.len(), 2);
        assert_eq!(accts[0].id, "acc_new");
        assert!(accts[0].disabled && !accts[1].disabled);

        s.create_team("t1", "T1", "acc_old", 300).unwrap();
        s.claim_guild(&GuildClaim {
            guild: "g1".into(),
            team_id: "t1".into(),
            name: "G1".into(),
            icon: None,
            platform: "discord".into(),
            claimed_by: "acc_old".into(),
            claimed_unix: 301,
        })
        .unwrap();
        assert_eq!(s.list_teams().len(), 1);
        assert_eq!(s.all_claims().len(), 1);
        // a claim whose team is gone is not surfaced (stale index skipped)
        s.set_config_blob(
            "guild_team:ghost",
            r#"{"guild":"ghost","team_id":"gone","name":"x","platform":"discord"}"#,
        )
        .unwrap();
        assert_eq!(s.all_claims().len(), 1, "orphan claim skipped");
    }

    #[test]
    fn team_invites_are_single_use_and_delete_cascades() {
        let ts = TempStore::new("teaminv");
        let s = &ts.store;
        s.create_team("t1", "T", "owner", 100).unwrap();
        s.claim_guild(&GuildClaim {
            guild: "g1".into(),
            team_id: "t1".into(),
            name: "G".into(),
            icon: None,
            platform: "discord".into(),
            claimed_by: "owner".into(),
            claimed_unix: 101,
        })
        .unwrap();

        // invite → get → accept adds the member and consumes the token
        let inv = TeamInvite {
            token: "invtok1".into(),
            team_id: "t1".into(),
            role: TeamRole::Viewer,
            email: None,
            created_by: "owner".into(),
            created_unix: 102,
            expires_unix: 9_999_999_999,
        };
        s.save_invite(&inv).unwrap();
        assert_eq!(s.invites_for_team("t1").len(), 1);
        assert!(s.get_invite("invtok1").is_some());
        let m = s.accept_invite("invtok1", "joiner", 103).unwrap();
        assert_eq!(m.role, TeamRole::Viewer);
        assert_eq!(s.member_role("t1", "joiner"), Some(TeamRole::Viewer));
        // single-use: token is gone, a second accept fails
        assert!(s.get_invite("invtok1").is_none());
        assert!(s.accept_invite("invtok1", "joiner2", 104).is_err());

        // delete_team cascades: team, members, claims, and indexes all vanish
        s.save_invite(&TeamInvite {
            token: "invtok2".into(),
            team_id: "t1".into(),
            role: TeamRole::Admin,
            email: None,
            created_by: "owner".into(),
            created_unix: 105,
            expires_unix: 9_999_999_999,
        })
        .unwrap();
        s.delete_team("t1").unwrap();
        assert!(s.get_team("t1").is_none());
        assert!(s.member_role("t1", "owner").is_none());
        assert!(s.member_role("t1", "joiner").is_none());
        assert!(s.team_for_guild("g1").is_none());
        assert!(s.teams_for_account("owner").is_empty());
        assert!(s.teams_for_account("joiner").is_empty());
        assert!(s.invites_for_team("t1").is_empty());
    }

    #[test]
    fn jail_record_preserves_snapshot_on_rejail_and_expiry_filters() {
        let ts = TempStore::new("jail");
        let s = &ts.store;
        s.record_jail(
            "u",
            "g",
            &["r1".into(), "r2".into()],
            "spam",
            "mod",
            100,
            Some(200),
        )
        .unwrap();
        // re-jail with DIFFERENT (post-strip) roles must KEEP the original snapshot
        s.record_jail("u", "g", &[], "again", "mod", 150, None)
            .unwrap();
        let rec = s.get_jail("u").unwrap();
        assert_eq!(rec.prior_roles, vec!["r1".to_string(), "r2".to_string()]);
        assert_eq!(rec.expires_at_unix, None); // sentence refreshed to indefinite

        // expiry filter: "u" is indefinite (never due); "v" expires at 300.
        s.record_jail("v", "g", &[], "x", "mod", 100, Some(300))
            .unwrap();
        assert_eq!(s.jails_due_for_unjail(250).len(), 0); // 300 > 250 => not yet due
        let due = s.jails_due_for_unjail(350); // 300 <= 350 => v is due
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].discord_user_id, "v");

        // remove clears it
        s.remove_jail("u").unwrap();
        assert!(s.get_jail("u").is_none());
        assert_eq!(s.list_jails(10).len(), 1); // only "v" remains
    }

    // ── multi-guild isolation (the guild-scoped API) ─────────────────────────

    #[test]
    fn strikes_are_isolated_per_guild() {
        let ts = TempStore::new("g-strike");
        let s = &ts.store;
        assert_eq!(
            s.record_link_strike_in("g1", "u", "ad", 1000, 0).unwrap(),
            1
        );
        assert_eq!(
            s.record_link_strike_in("g1", "u", "ad", 1001, 0).unwrap(),
            2
        );
        // same user, DIFFERENT guild => its own counter starts at 1
        assert_eq!(
            s.record_link_strike_in("g2", "u", "ad", 1002, 0).unwrap(),
            1
        );
        assert_eq!(s.list_link_strikes_for_guild("g1", 10)[0].count, 2);
        assert_eq!(s.list_link_strikes_for_guild("g2", 10)[0].count, 1);
        assert_eq!(s.list_link_strikes_for_guild("g1", 10).len(), 1);
        // reset in one guild leaves the other intact
        s.reset_link_strikes_in("g1", "u").unwrap();
        assert!(s.list_link_strikes_for_guild("g1", 10).is_empty());
        assert_eq!(s.list_link_strikes_for_guild("g2", 10).len(), 1);
    }

    #[test]
    fn jails_are_isolated_per_guild() {
        let ts = TempStore::new("g-jail");
        let s = &ts.store;
        s.record_jail_in("g1", "u", &["r1".into()], "spam", "mod", 100, None)
            .unwrap();
        assert!(s.get_jail_in("g1", "u").is_some());
        assert!(s.get_jail_in("g2", "u").is_none()); // other guild unaffected
        assert_eq!(s.list_jails_for_guild("g1", 10).len(), 1);
        assert!(s.list_jails_for_guild("g2", 10).is_empty());
        // snapshot preserved across re-jail, isolated per guild
        s.record_jail_in("g1", "u", &[], "again", "mod", 150, None)
            .unwrap();
        assert_eq!(
            s.get_jail_in("g1", "u").unwrap().prior_roles,
            vec!["r1".to_string()]
        );
        s.remove_jail_in("g1", "u").unwrap();
        assert!(s.get_jail_in("g1", "u").is_none());
    }

    #[test]
    fn flood_trip_memory_roundtrips_and_is_guild_scoped() {
        let ts = TempStore::new("floodtrip");
        let s = &ts.store;
        assert!(s.recent_flood_trip_in("g1", "u").is_none());
        s.record_flood_trip_in("g1", "u", 12_345).unwrap();
        assert_eq!(s.recent_flood_trip_in("g1", "u"), Some(12_345));
        // same user, different guild => independent
        assert!(s.recent_flood_trip_in("g2", "u").is_none());
        // refresh overwrites
        s.record_flood_trip_in("g1", "u", 99_999).unwrap();
        assert_eq!(s.recent_flood_trip_in("g1", "u"), Some(99_999));
        // clearing lifts the penalty box (and frees the row); idempotent
        s.clear_flood_trip_in("g1", "u").unwrap();
        assert!(s.recent_flood_trip_in("g1", "u").is_none());
        s.clear_flood_trip_in("g1", "u").unwrap();
    }

    #[test]
    fn ai_call_budget_is_a_hard_cap_and_resets_per_day() {
        let ts = TempStore::new("aibudget");
        let s = &ts.store;
        assert_eq!(s.ai_calls_today("g1", "20260624"), 0);
        // reserve up to the cap of 3
        assert_eq!(s.try_incr_ai_calls_today("g1", "20260624", 3), Some(1));
        assert_eq!(s.try_incr_ai_calls_today("g1", "20260624", 3), Some(2));
        assert_eq!(s.try_incr_ai_calls_today("g1", "20260624", 3), Some(3));
        assert_eq!(s.ai_calls_today("g1", "20260624"), 3);
        // at the cap => None, and the count does NOT climb past it (hard cap)
        assert_eq!(s.try_incr_ai_calls_today("g1", "20260624", 3), None);
        assert_eq!(s.ai_calls_today("g1", "20260624"), 3);
        // a new UTC day resets the count (read reports 0, next reserve starts at 1)
        assert_eq!(s.ai_calls_today("g1", "20260625"), 0);
        assert_eq!(s.try_incr_ai_calls_today("g1", "20260625", 3), Some(1));
        // other guild is independent
        assert_eq!(s.ai_calls_today("g2", "20260624"), 0);
    }

    #[test]
    fn lead_create_list_thread_and_delete() {
        let ts = TempStore::new("leads");
        let s = &ts.store;
        let sub = crate::leads::LeadSubmit {
            company: "Example Studio".into(),
            contact_name: "CEO".into(),
            email: "contact@example.com".into(),
            phone: "".into(),
            website: "https://example.com".into(),
            use_case: "reselling".into(),
            expected_volume: "1000".into(),
            message: "Can I configure separate moderation rules for two community servers on one account?".into(),
            website_url: "".into(),
            account_id: "".into(),
        };
        let lead = s
            .create_lead(&sub, 1_700_000_000, "abcd", "test-agent")
            .unwrap();
        assert_eq!(lead.status, crate::leads::LeadStatus::New);
        assert_eq!(s.list_leads(None, None, 10).len(), 1);
        assert_eq!(s.list_leads(Some("new"), Some("studio"), 10).len(), 1);
        let msgs = s.list_lead_messages(&lead.id);
        assert_eq!(msgs.len(), 1);
        assert!(matches!(
            msgs[0].channel,
            crate::leads::LeadMsgChannel::Form
        ));
        s.delete_lead(&lead.id).unwrap();
        assert!(s.get_lead(&lead.id).is_none());
        assert!(s.list_lead_messages(&lead.id).is_empty());
    }

    #[test]
    fn cases_number_monotonically_and_isolate_per_guild() {
        let ts = TempStore::new("cases");
        let s = &ts.store;
        assert_eq!(
            s.add_case("g1", "u", "mod", CaseAction::Warn, "a", 100, None)
                .unwrap(),
            1
        );
        assert_eq!(
            s.add_case("g1", "u", "mod", CaseAction::Ban, "b", 101, None)
                .unwrap(),
            2
        );
        // a different guild numbers independently, starting at 1
        assert_eq!(
            s.add_case("g2", "u", "mod", CaseAction::Kick, "c", 102, None)
                .unwrap(),
            1
        );
        // lookup is guild-scoped
        assert_eq!(s.get_case("g1", 2).unwrap().action, CaseAction::Ban);
        assert!(s.get_case("g2", 2).is_none());
        // listing per user + per guild, newest first
        s.add_case("g1", "v", "mod", CaseAction::Note, "n", 103, None)
            .unwrap(); // id 3, user v
        assert_eq!(s.list_cases_for_user("g1", "u", 10).len(), 2); // u has #1, #2
        assert_eq!(s.list_cases_for_user("g1", "u", 10)[0].id, 2); // newest first
        assert_eq!(s.list_cases_for_guild("g1", 10).len(), 3);
        assert_eq!(s.list_cases_for_guild("g2", 10).len(), 1);
    }

    #[test]
    fn migration_rekeys_legacy_single_guild_data_idempotently() {
        let ts = TempStore::new("migrate");
        let s = &ts.store;
        // Simulate a legacy single-guild DB: bare-keyed strike + jail + config.
        s.record_link_strike("u1", "g", "ad", 1000, 0).unwrap();
        s.record_jail("u1", "g", &["r1".into()], "x", "mod", 100, None)
            .unwrap();
        s.set_config_blob(
            "link_filter_config",
            r#"{"enabled":true,"guild_id":"g","strike_threshold":3}"#,
        )
        .unwrap();

        s.migrate_legacy_to_guild_keys().unwrap();

        // Now reachable through the guild-scoped API…
        assert!(s.get_jail_in("g", "u1").is_some());
        assert_eq!(s.list_link_strikes_for_guild("g", 10).len(), 1);
        // …and the config blob copied to its guild-scoped key.
        assert_eq!(
            s.get_config_blob(&guild_blob_key("g", "link_filter_config"))
                .as_deref(),
            Some(r#"{"enabled":true,"guild_id":"g","strike_threshold":3}"#),
        );
        // Bare per-user rows were moved, not duplicated.
        assert!(s.get_jail("u1").is_none());
        // Idempotent: a second run is a no-op (no duplicate rows).
        s.migrate_legacy_to_guild_keys().unwrap();
        assert_eq!(s.list_link_strikes_for_guild("g", 10).len(), 1);
        assert_eq!(s.list_jails_for_guild("g", 10).len(), 1);
    }

    #[test]
    fn activity_message_join_summarize_and_retain() {
        let ts = TempStore::new("activity");
        let s = &ts.store;
        let day = "2026-07-10";
        s.bump_activity_message("g1", day, "u1", "c1").unwrap();
        s.bump_activity_message("g1", day, "u1", "c1").unwrap();
        s.bump_activity_message("g1", day, "u2", "c2").unwrap();
        s.bump_activity_join_leave("g1", day, true).unwrap();
        s.bump_activity_join_leave("g1", day, false).unwrap();

        let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, 2026, 7, 10, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let sum = s.summarize_community_activity("g1", now, 7, 10);
        assert_eq!(sum.messages_total, 3);
        assert_eq!(sum.joins, 1);
        assert_eq!(sum.leaves, 1);
        assert_eq!(sum.top_messagers[0].user_id, "u1");
        assert_eq!(sum.top_messagers[0].count, 2);
        assert_eq!(sum.top_channels[0].channel_id, "c1");

        let p = airforce_modbot_core::ActivityPrivacy {
            no_messages: true,
            no_voice: false,
        };
        s.set_activity_privacy("g1", "u1", &p).unwrap();
        assert!(s.get_activity_privacy("g1", "u1").no_messages);

        s.bump_activity_message("g1", "2020-01-01", "u9", "c9")
            .unwrap();
        let n = s.retain_activity(now, 30).unwrap();
        assert!(n >= 1);
        let sum2 = s.summarize_community_activity("g1", now, 7, 10);
        assert_eq!(sum2.messages_total, 3);

        // Voice session open/leave credits seconds
        s.voice_session_join("g1", "u1", "vc1", now - 120).unwrap();
        let credited = s.voice_session_leave("g1", "u1", now, 6 * 3600).unwrap();
        assert!((100..=130).contains(&credited));
        let vsum = s.summarize_community_activity("g1", now, 7, 10);
        assert!(vsum.voice_seconds_total >= 100);

        // Helper thanks: one per thread
        assert_eq!(
            s.record_helper_thanks("g1", "thr1", "helper", "owner", now)
                .unwrap(),
            Some(1)
        );
        assert_eq!(
            s.record_helper_thanks("g1", "thr1", "helper", "owner", now)
                .unwrap(),
            None
        );
        assert_eq!(s.get_helper_score("g1", "helper").given, 1);
        assert_eq!(s.get_helper_score("g1", "owner").received, 1);
        assert_eq!(
            s.record_helper_thanks("g1", "thr2", "helper", "owner", now)
                .unwrap(),
            Some(2)
        );
        let hsum = s.summarize_community_activity("g1", now, 7, 10);
        assert_eq!(hsum.top_helpers[0].user_id, "helper");
        assert_eq!(hsum.top_helpers[0].count, 2);
    }

    // ── ticket warnings and older versions on the same file ──────────────────

    /// The alert paths of versions without TICKET_ALERTS. They read and mark every
    /// row of ALERTS by scope alone. Opening the file like this moves nothing.
    struct OldVersion(Database);
    impl OldVersion {
        fn open(path: &str) -> Self {
            Self(Database::create(path).unwrap())
        }

        fn put(&self, table: TableDefinition<&str, &str>, key: &str, value: &str) {
            let w = self.0.begin_write().unwrap();
            {
                let mut t = w.open_table(table).unwrap();
                t.insert(key, value).unwrap();
            }
            w.commit().unwrap();
        }

        fn push(&self, alert: &Alert) {
            self.put(ALERTS, &alert.id, &serde_json::to_string(alert).unwrap());
        }

        fn listed(&self, scopes: &[String]) -> Vec<Alert> {
            let r = self.0.begin_read().unwrap();
            let t = r.open_table(ALERTS).unwrap();
            let rows = t.iter().unwrap().flatten();
            rows.filter_map(|(_, raw)| serde_json::from_str::<Alert>(raw.value()).ok())
                .filter(|a| scopes.contains(&a.scope))
                .collect()
        }

        /// The bulk acknowledgement. Returns the number it reports.
        fn read_all(&self, scopes: &[String]) -> usize {
            let mut unread = self.listed(scopes);
            unread.retain(|a| !a.read);
            for a in &mut unread {
                a.read = true;
                self.push(a);
            }
            unread.len()
        }
    }

    /// An unread alert for server 100.
    fn alert(id: &str, kind: &str, created_unix: i64) -> Alert {
        Alert {
            id: id.into(),
            created_unix,
            scope: "guild:100".into(),
            severity: "warn".into(),
            kind: kind.into(),
            title: "Placement".into(),
            body: String::new(),
            href: String::new(),
            read: false,
            meta: serde_json::Value::Null,
        }
    }

    fn ids(alerts: &[Alert]) -> Vec<&str> {
        alerts.iter().map(|a| a.id.as_str()).collect()
    }

    /// The path of a database that a test opens more than once.
    fn alert_db(tag: &str) -> String {
        let name = format!("modbot-{tag}-{}.redb", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        path.to_str().unwrap().to_string()
    }

    #[test]
    fn older_version_on_the_same_file_never_reads_a_ticket_warning() {
        let path = alert_db("alerts-rollback");
        // The scopes cached in a session. The old version checks nothing else,
        // even if the user lost access to the server in the meantime.
        let cached = ["guild:100".to_string()];
        let warning = |n: i64| alert(&format!("w{n}"), TICKET_ALERT_KIND, n);
        let notice = |n: i64| alert(&format!("n{n}"), "notice", n);

        // A build that still kept warnings in ALERTS, with an open incident.
        let old = OldVersion::open(&path);
        old.push(&warning(1));
        old.push(&notice(1));
        old.put(CONFIG, &RedbStore::incident_key(77), "w1");
        drop(old);

        let s = RedbStore::open(&path).unwrap();
        assert_eq!(ids(&s.scoped_alerts(&cached)), ["n1", "w1"]);
        // The incident stays open, so it doesn't get a second warning.
        s.push_ticket_alert(77, &warning(9)).unwrap();
        assert!(s.get_alert("w9").is_none());
        // New warnings on every path, then updates of a moved and a new one.
        s.push_ticket_alert(78, &warning(2)).unwrap();
        s.push_alert(&warning(3)).unwrap();
        assert!(s.push_alert_deduped(&warning(4), "k", 60).unwrap());
        assert!(!s.push_alert_deduped(&warning(5), "k", 60).unwrap());
        s.push_alert(&notice(2)).unwrap();
        s.mark_alert_read("w1", true).unwrap();
        s.mark_alert_read("w2", true).unwrap();
        s.mark_alert_read("w2", false).unwrap();
        let unread = s.scoped_unread(&cached);
        assert_eq!(ids(&unread), ["n1", "n2", "w2", "w3", "w4"]);
        drop(s);

        // After the rollback its list, count and bulk action get ordinary
        // alerts only. A build like the first one could add a warning again.
        let old = OldVersion::open(&path);
        assert_eq!(ids(&old.listed(&cached)), ["n1", "n2"]);
        assert_eq!(old.read_all(&cached), 2);
        old.push(&notice(3));
        old.push(&warning(6));
        drop(old);

        // Nothing got lost or acknowledged, and the added warning moved too.
        let s = RedbStore::open(&path).unwrap();
        let unread = s.scoped_unread(&cached);
        assert_eq!(ids(&unread), ["n3", "w2", "w3", "w4", "w6"]);
        assert!(s.get_alert("w1").unwrap().read);
        let ordinary = |a: &Alert| a.kind != TICKET_ALERT_KIND;
        assert_eq!(s.mark_scopes_read(&cached, ordinary).unwrap(), 1);
        assert_eq!(s.mark_scopes_read(&cached, |_| true).unwrap(), 4);
        assert!(s.scoped_unread(&cached).is_empty());
        drop(s);
        let old = OldVersion::open(&path);
        assert_eq!(ids(&old.listed(&cached)), ["n1", "n2", "n3"]);
        drop(old);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn ticket_warnings_move_unchanged_and_restarts_need_no_scan() {
        let path = alert_db("alerts-move");
        // `later` stands for a field this version doesn't know. Parsed as a Value,
        // `large` would lose digits and `nested` would fail.
        let row = |id: &str, kind: &str, later: &str| {
            format!(
                r#"{{"id":"{id}","created_unix":1,"scope":"guild:100","severity":"warn","kind":"{kind}","title":"T","later":{later}}}"#
            )
        };
        let large = r#"[1,null,{"x":18446744073709551617}]"#;
        let nested = "[".repeat(200) + &"]".repeat(200);
        assert!(serde_json::from_str::<serde_json::Value>(&nested).is_err());
        let w1 = row("w1", TICKET_ALERT_KIND, large);
        let w2 = row("w2", TICKET_ALERT_KIND, large);
        let n1 = row("n1", "notice", large);
        let deep = row("deep", "notice", &nested);
        // No version can load this one as an alert.
        let broken = "{".to_string();
        let old = OldVersion::open(&path);
        for (table, id, raw) in [
            (ALERTS, "w1", &w1),
            (ALERTS, "w2", &w2),
            // An identical copy is no conflict.
            (TICKET_ALERTS, "w2", &w2),
            (ALERTS, "n1", &n1),
            (ALERTS, "deep", &deep),
            (ALERTS, "broken", &broken),
        ] {
            old.put(table, id, raw);
        }
        drop(old);

        // A start skips the scan while the stored number matches the rows.
        let rows = |s: &RedbStore| s.config_pairs_in_table(ALERTS, "").len().to_string();
        for _ in 0..2 {
            let s = RedbStore::open(&path).unwrap();
            for (id, raw) in [("w1", &w1), ("w2", &w2)] {
                assert_eq!(s.get_str(TICKET_ALERTS, id).as_ref(), Some(raw));
                assert!(s.get_str(ALERTS, id).is_none());
            }
            assert_eq!(s.get_str(ALERTS, "n1").as_ref(), Some(&n1));
            assert_eq!(s.get_str(ALERTS, "deep").as_ref(), Some(&deep));
            assert_eq!(s.get_str(ALERTS, "broken").as_ref(), Some(&broken));
            assert_eq!(rows(&s), "3");
            assert_eq!(s.get_str(CONFIG, ALERTS_CHECKED_KEY), Some(rows(&s)));
        }

        // Acknowledging, alone or in bulk, changes nothing in a row but `read`.
        let s = RedbStore::open(&path).unwrap();
        let account: Account = serde_json::from_str(r#"{"id":"a"}"#).unwrap();
        s.save_account(&account).unwrap();
        let key = "dash_session:own";
        let session = format!(r#"{{"account_id":"a","expires_unix":{}}}"#, i64::MAX);
        s.put_str(CONFIG, key, &session).unwrap();
        let all = [("w1", &w1), ("w2", &w2), ("n1", &n1), ("deep", &deep)];
        let table = |id: &str| match id {
            "n1" | "deep" => ALERTS,
            _ => TICKET_ALERTS,
        };
        // The stored text of each field.
        let texts = |raw: &str| {
            let fields: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>> =
                serde_json::from_str(raw).unwrap();
            let texts = fields.into_iter().map(|(k, v)| (k, v.get().to_string()));
            texts.collect::<std::collections::BTreeMap<_, _>>()
        };
        let assert_only_read_changed = |step: &str| {
            for (id, raw) in all {
                let stored = s.get_str(table(id), id).unwrap();
                let mut expected = texts(raw);
                expected.insert("read".into(), "true".into());
                assert_eq!(texts(&stored), expected, "{step} {id}");
            }
            assert_eq!(rows(&s), "3", "{step}");
            assert_eq!(s.get_str(CONFIG, ALERTS_CHECKED_KEY), Some(rows(&s)));
        };
        for (id, _) in all {
            let done = s.acknowledge_alert(id, key, "a", None, |_| false, |_, _| Ok(()));
            done.unwrap();
        }
        assert_only_read_changed("single");
        for (id, raw) in all {
            s.put_str(table(id), id, raw).unwrap();
        }
        let scopes = std::collections::HashSet::from(["guild:100".to_string()]);
        let selection = s.select_unread(key, "a", true, |_| Ok(scopes)).unwrap();
        let marked = s.acknowledge_alerts(&selection, key, "a", None, |_| false, |_, _| Ok(()));
        assert_eq!(marked.unwrap().0, 4);
        assert_only_read_changed("bulk");

        // Each write keeps the number current.
        s.push_alert(&alert("n2", "notice", 2)).unwrap();
        let warning = alert("w3", TICKET_ALERT_KIND, 3);
        s.push_ticket_alert(77, &warning).unwrap();
        s.mark_alert_read("w3", true).unwrap();
        assert_eq!(rows(&s), "4");
        assert_eq!(s.get_str(CONFIG, ALERTS_CHECKED_KEY), Some(rows(&s)));
        drop(s);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn conflicting_ticket_warning_keeps_the_store_closed_and_the_file_unchanged() {
        let path = alert_db("alerts-conflict");
        let scopes = ["guild:100".to_string()];
        let mut other = alert("w2", TICKET_ALERT_KIND, 2);
        let old = OldVersion::open(&path);
        old.push(&alert("w1", TICKET_ALERT_KIND, 1));
        old.push(&other);
        other.read = true;
        let json = serde_json::to_string(&other).unwrap();
        old.put(TICKET_ALERTS, "w2", &json);
        drop(old);

        for _ in 0..2 {
            assert!(RedbStore::open(&path).is_err());
        }
        // w1 has no conflict and comes first, but it wasn't moved on its own.
        let old = OldVersion::open(&path);
        assert_eq!(ids(&old.listed(&scopes)), ["w1", "w2"]);
        old.push(&other);
        drop(old);

        // With the conflict resolved both move.
        let s = RedbStore::open(&path).unwrap();
        assert_eq!(ids(&s.scoped_alerts(&scopes)), ["w2", "w1"]);
        assert!(s.get_str(ALERTS, "w1").is_none() && s.get_str(ALERTS, "w2").is_none());
        drop(s);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn alert_id_stays_unique_across_both_tables() {
        let ts = TempStore::new("alertid");
        let s = &ts.store;
        for kind in ["notice", TICKET_ALERT_KIND, "notice"] {
            s.push_alert(&alert("a1", kind, 1)).unwrap();
            assert_eq!(s.get_alert("a1").unwrap().kind, kind);
            assert_eq!(s.list_alerts(10).len(), 1);
        }
    }

    /// Account "a" owns team "own" and is a viewer in team "ops" of account "b".
    /// Team "other" with server 300 is none of its business.
    fn seed_alert_access(s: &RedbStore) {
        let account: Account = serde_json::from_str(r#"{"id":"a"}"#).unwrap();
        s.save_account(&account).unwrap();
        for (team, owner) in [("own", "a"), ("ops", "b"), ("other", "b")] {
            s.create_team(team, "Team", owner, 1).unwrap();
        }
        s.add_member(&TeamMember {
            team_id: "ops".into(),
            account_id: "a".into(),
            role: TeamRole::Viewer,
            added_unix: 2,
            added_by: "b".into(),
        })
        .unwrap();
        for (team, owner, guild) in [
            ("own", "a", "100"),
            ("ops", "b", "slack:T1"),
            ("ops", "b", "tg:-5"),
            ("other", "b", "300"),
        ] {
            s.claim_guild(&GuildClaim {
                guild: guild.into(),
                team_id: team.into(),
                name: "Server".into(),
                icon: None,
                platform: String::new(),
                claimed_by: owner.into(),
                claimed_unix: 3,
            })
            .unwrap();
        }
    }

    /// The servers in the snapshot of account "a", sorted.
    fn alert_guilds(s: &RedbStore) -> Vec<String> {
        let (_, guilds) = s.alert_access_snapshot("a").unwrap();
        let mut guilds: Vec<String> = guilds.into_iter().collect();
        guilds.sort();
        guilds
    }

    #[test]
    fn alert_access_covers_all_teams_roles_and_platforms() {
        let ts = TempStore::new("alertaccess");
        let s = &ts.store;
        seed_alert_access(s);
        for role in [TeamRole::Viewer, TeamRole::Moderator, TeamRole::Admin] {
            s.set_member_role("ops", "a", role).unwrap();
            assert_eq!(alert_guilds(s), ["100", "slack:T1", "tg:-5"], "{role:?}");
        }
        let (account, _) = s.alert_access_snapshot("a").unwrap();
        assert_eq!(account.unwrap().id, "a");
        let (account, guilds) = s.alert_access_snapshot("nobody").unwrap();
        assert!(account.is_none() && guilds.is_empty());

        // A damaged account is an error, not an unknown one.
        s.put_str(ACCOUNTS, "a", "{").unwrap();
        assert!(s.alert_access_snapshot("a").is_err());
    }

    #[test]
    fn alert_access_ignores_index_rows_that_outlived_their_team_or_claim() {
        let ts = TempStore::new("alertaccessindex");
        let s = &ts.store;
        seed_alert_access(s);
        let servers = ["100", "slack:T1", "tg:-5"];
        // "a" isn't in "other", and server 300 isn't claimed by "own".
        let key = RedbStore::acct_team_key("a", "other");
        s.put_str(CONFIG, &key, "owner").unwrap();
        let key = RedbStore::team_guild_key("own", "300");
        s.put_str(CONFIG, &key, "").unwrap();
        assert_eq!(alert_guilds(s), servers);
        // A role from a newer version grants nothing either.
        let member = r#"{"team_id":"other","account_id":"a","role":"later"}"#;
        let key = RedbStore::team_member_key("other", "a");
        s.put_str(TEAM_MEMBERS, &key, member).unwrap();
        assert_eq!(alert_guilds(s), servers);
        // Membership and claims of "ops" are still there, the team isn't.
        s.del_key(TEAMS, "ops").unwrap();
        assert_eq!(alert_guilds(s), ["100"]);
    }

    #[test]
    fn alert_session_needs_its_row_its_actor_and_a_valid_delegation() {
        let ts = TempStore::new("alertsession");
        let s = &ts.store;
        let now = chrono::Utc::now().timestamp();
        let key = "dash_session:delegated";
        let claim = seed_delegated_claim(s);
        s.claim_guild(&claim).unwrap();
        let live = |actor: Option<&str>, is_operator: fn(&Account) -> bool| {
            let found = s.alert_session_snapshot(key, "admin", actor, is_operator);
            found.unwrap().is_some()
        };
        let sign_in = |actor: &str, via: &str| put_delegated_session(s, key, actor, via, now + 300);
        let own_until = |expires: i64| {
            let row = serde_json::json!({ "account_id": "admin", "expires_unix": expires });
            s.set_config_blob(key, &row.to_string()).unwrap();
        };
        let (owner, heir, operator) = (Some("owner"), Some("heir"), Some("operator"));

        // The row names the account and the actor of the request, or it is the
        // row of another one.
        own_until(now + 300);
        let own = s.alert_session_snapshot(key, "admin", None, |_| false);
        let (account, roles, row) = own.unwrap().unwrap();
        assert_eq!(account.id, "admin");
        assert_eq!(roles.get(&claim.guild), Some(&TeamRole::Admin));
        assert_eq!(s.get_config_blob(key), Some(row));
        // A demotion keeps the server and the session, with the lower role.
        for role in [TeamRole::Moderator, TeamRole::Viewer] {
            s.set_member_role("team01", "admin", role).unwrap();
            let own = s.alert_session_snapshot(key, "admin", None, |_| false);
            let (_, roles, _) = own.unwrap().unwrap();
            assert_eq!(roles.get(&claim.guild), Some(&role));
        }
        assert!(!live(owner, |_| false));
        let other = s.alert_session_snapshot(key, "heir", None, |_| false);
        assert!(other.unwrap().is_none());
        sign_in("owner", "team");
        assert!(live(owner, |_| false));
        assert!(!live(None, |_| false) && !live(heir, |_| false));

        // A writer gets the same answer from its own tables.
        let w = s.db.begin_write().unwrap();
        {
            let cfg = w.open_table(CONFIG).unwrap();
            let accounts = w.open_table(ACCOUNTS).unwrap();
            let mut members = w.open_table(TEAM_MEMBERS).unwrap();
            let check = |members: &redb::Table<'_, &'static str, &'static str>| {
                let none = |_: &Account| false;
                RedbStore::alert_session_in(&cfg, &accounts, members, key, "admin", owner, none)
            };
            assert_eq!(check(&members), Ok(true));
            let row = RedbStore::team_member_key("team01", "owner");
            members.remove(row.as_str()).unwrap();
            assert_eq!(check(&members), Ok(false));
        }
        drop(w);

        // The delegation is still there, but one of the two accounts is blocked.
        // A forced re-login of the target ends only sessions of its own.
        assert!(live(owner, |_| false));
        assert!(!live(owner, |a| a.id == "admin"), "target is an operator");
        for (id, disabled, require_relogin, block_impersonation) in [
            ("owner", true, false, false),
            ("owner", false, true, false),
            ("admin", true, false, false),
            ("admin", false, true, false),
            ("admin", false, false, true),
        ] {
            let account = s.get_account(id).unwrap();
            let mut blocked = account.clone();
            blocked.disabled = disabled;
            blocked.operator.require_relogin = require_relogin;
            blocked.operator.block_impersonation = block_impersonation;
            s.save_account(&blocked).unwrap();
            let relogin_of_target = id == "admin" && require_relogin;
            assert_eq!(live(owner, |_| false), relogin_of_target, "{id}");
            if relogin_of_target {
                own_until(now + 300);
                assert!(!live(None, |_| false));
                sign_in("owner", "team");
            }
            s.save_account(&account).unwrap();
        }

        // The row stays, but the delegation ends with the ownership or with the
        // membership of the target.
        s.transfer_ownership("team01", "heir").unwrap();
        assert!(!live(owner, |_| false));
        sign_in("heir", "team");
        assert!(live(heir, |_| false));
        s.remove_member("team01", "admin").unwrap();
        assert!(!live(heir, |_| false));

        sign_in("operator", "operator");
        assert!(live(operator, |a| a.id == "operator"));
        assert!(!live(operator, |_| false));

        // An own session ends with its time or its row.
        own_until(now - 1);
        assert!(!live(None, |_| false));
        own_until(now + 300);
        assert!(live(None, |_| false));
        s.delete_config_blob(key).unwrap();
        assert!(!live(None, |_| false));
    }

    #[test]
    fn alert_access_takes_account_teams_and_claims_from_one_moment() {
        let ts = TempStore::new("alertaccesssnapshot");
        let s = &ts.store;
        seed_alert_access(s);
        let before = s.db.begin_read().unwrap();
        s.remove_member("ops", "a").unwrap();
        s.unclaim_guild("own", "100").unwrap();
        let mut account = s.get_account("a").unwrap();
        account.disabled = true;
        s.save_account(&account).unwrap();

        // A read that began before the three changes sees none of them.
        let (account, guilds) = RedbStore::alert_access_in(&before, "a").unwrap();
        assert!(!account.unwrap().disabled);
        assert_eq!(guilds.len(), 3);
        let (account, guilds) = s.alert_access_snapshot("a").unwrap();
        assert!(account.unwrap().disabled);
        assert!(guilds.is_empty());
    }

    /// The change commits right after the first table was read. With one
    /// transaction per table the list would have the alert twice on its way to
    /// TICKET_ALERTS, and both readers would miss it on its way back.
    #[test]
    fn alert_that_changes_tables_meanwhile_is_read_exactly_once() {
        type Reader = fn(&RedbStore) -> Vec<Alert>;
        let ts = TempStore::new("alertsnapshot");
        let s = &ts.store;
        let readers: [(&str, Reader); 2] = [
            ("all_alerts", |s| s.all_alerts()),
            ("get_alert", |s| s.get_alert("a1").into_iter().collect()),
        ];
        for (name, read) in readers {
            for (old, new) in [("notice", TICKET_ALERT_KIND), (TICKET_ALERT_KIND, "notice")] {
                let kinds = || -> Vec<String> { read(s).into_iter().map(|a| a.kind).collect() };
                s.push_alert(&alert("a1", old, 1)).unwrap();
                assert_eq!(kinds(), [old], "{name} before {old} -> {new}");

                *s.alert_between_reads.lock().unwrap() = Some(alert("a1", new, 1));
                assert_eq!(kinds(), [old], "{name} during {old} -> {new}");
                // Only that read can have taken the queued change and committed it.
                assert!(s.alert_between_reads.lock().unwrap().is_none(), "{name}");
                assert_eq!(kinds(), [new], "{name} after {old} -> {new}");
            }
        }
    }
}
