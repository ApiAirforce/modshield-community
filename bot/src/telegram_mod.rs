//! Telegram **group moderation** — the same pure core filters that guard Discord
//! guilds (flood → automod → threat → AI → link), enforced with Telegram mechanics:
//! `deleteMessage` for removal and `restrictChatMember` (mute) where Discord
//! would jail. The per-chat configuration lives in the SAME store as Discord
//! guild config, keyed `tg:<chat_id>` — the core treats guild ids as opaque
//! strings, so every `load_for_guild`/`save_for_guild`/strike method works
//! unchanged. No core edits.
//!
//! Config is edited in-chat by group **admins** (creator/administrator, or a
//! config-file owner) with the same command names Discord uses, in `key=value`
//! form: `/setfilter`, `/whitelist`, `/setflood`, `/setautomod`, `/blocklist`,
//! `/setthreat`, `/modstatus`. Members: `/report` (reply or user id + reason).
//!
//! Scope notes (deviations from Discord):
//! * "Jail" = permanent mute (admins lift it in Telegram's UI); automod
//!   `timeout` uses configured minutes. `restrictChatMember` is supergroup-only.
//! * Channel-scoped exemptions map to the whole chat (no sub-channels).
//! * Bot must be a group ADMIN with Delete messages + Ban users.
//! * Anonymous-admin / channel auto-forwards / service uid 777000 are skipped.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use chrono::Utc;

use airforce_modbot_core::link_filter::{extract_link_hosts, offending_hosts};
use airforce_modbot_core::{
    find_threats, AiModConfig, AutomodAction, AutomodConfig, AutomodVerdict, CaseAction,
    CommunityInsightsConfig, CompiledBlocklist, CustomCommandsConfig, DuplicateTracker,
    FloodAction, FloodFilterConfig, FloodScope, FloodTracker, LevelingConfig, LinkFilterConfig,
    MatchMode, ModConfig, ReportsConfig, ThreatUrlsConfig, WatchlistConfig, WelcomeConfig,
    EVENT_CASE, EVENT_REPORT, EVENT_THREAT,
};

use crate::ai::AiClassifier;
use crate::config::BotConfig;
use crate::store::RedbStore;
use crate::telegram::TgApi;

/// The chat operations moderation performs. `TgApi` is the real implementation;
/// tests substitute a recorder, which is what lets the enforcement path —
/// *violation → delete → strike → mute* — be executed and asserted without
/// touching Telegram. Every method swallows its own transport errors, except
/// `mute_member`, whose success the caller must not misreport (mutes are
/// supergroup-only), and `chat_member_status`, whose `None` means "lookup
/// failed" rather than "not an admin".
#[serenity::async_trait]
pub trait ChatOps: Send + Sync {
    async fn send(&self, chat_id: i64, text: &str);
    async fn delete_message(&self, chat_id: i64, message_id: i64);
    async fn delete_messages(&self, chat_id: i64, message_ids: &[i64]);
    async fn mute_member(&self, chat_id: i64, user_id: i64, minutes: u32) -> bool;
    async fn chat_member_status(&self, chat_id: i64, user_id: i64) -> Option<String>;
}

#[serenity::async_trait]
impl ChatOps for TgApi<'_> {
    async fn send(&self, chat_id: i64, text: &str) {
        TgApi::send(self, chat_id, text).await
    }
    async fn delete_message(&self, chat_id: i64, message_id: i64) {
        TgApi::delete_message(self, chat_id, message_id).await
    }
    async fn delete_messages(&self, chat_id: i64, message_ids: &[i64]) {
        TgApi::delete_messages(self, chat_id, message_ids).await
    }
    async fn mute_member(&self, chat_id: i64, user_id: i64, minutes: u32) -> bool {
        TgApi::mute_member(self, chat_id, user_id, minutes).await
    }
    async fn chat_member_status(&self, chat_id: i64, user_id: i64) -> Option<String> {
        TgApi::chat_member_status(self, chat_id, user_id).await
    }
}

/// Admin-status cache TTL — getChatMember is rate-limited, moderation is hot.
const ADMIN_CACHE_TTL_MS: u64 = 60_000;
/// Hard cap on cached admin verdicts; a raid must not grow the map without end.
const ADMIN_CACHE_MAX: usize = 4096;
/// Telegram's service account, the author of linked-channel auto-forwards.
const TELEGRAM_SERVICE_UID: i64 = 777000;

/// The store's "guild" key for a Telegram chat. The `tg:` prefix keeps these
/// rows disjoint from Discord snowflakes (and safe from the legacy-key
/// migration, whose guard is `key.contains(':')`).
pub fn tg_guild(chat_id: i64) -> String {
    format!("tg:{chat_id}")
}

/// Leveling on Telegram: grant XP for one message and, on a level-up, announce in
/// the chat. Telegram has no roles, so reward roles and role exemptions don't
/// apply here — XP, cooldown and the announcement are identical to Discord. The
/// template's `**bold**` markers are stripped since we send plain text.
/// Plan 23: count a surviving Telegram group message toward community activity.
fn track_tg_activity_message(store: &RedbStore, guild: &str, m: &GroupMsg) {
    if m.user_id == 0 {
        return;
    }
    let cfg = CommunityInsightsConfig::load_for_guild(store, guild);
    if !cfg.enabled || !cfg.track_messages {
        return;
    }
    let channel = m.chat_id.to_string();
    if cfg.is_channel_ignored(&channel) {
        return;
    }
    let user = m.user_id.to_string();
    if store.get_activity_privacy(guild, &user).no_messages {
        return;
    }
    let day = RedbStore::activity_day_utc(Utc::now().timestamp());
    let _ = store.bump_activity_message(guild, &day, &user, &channel);
}

fn track_tg_activity_join(store: &RedbStore, guild: &str, is_bot: bool) {
    if is_bot {
        return;
    }
    let cfg = CommunityInsightsConfig::load_for_guild(store, guild);
    if !cfg.enabled || !cfg.track_joins {
        return;
    }
    let day = RedbStore::activity_day_utc(Utc::now().timestamp());
    let _ = store.bump_activity_join_leave(guild, &day, true);
}

async fn award_tg_xp(api: &dyn ChatOps, store: &RedbStore, guild: &str, m: &GroupMsg) {
    let cfg = LevelingConfig::load_for_guild(store, guild);
    if !cfg.enabled {
        return;
    }
    let chat_s = m.chat_id.to_string();
    if cfg.is_channel_exempt(&chat_s) {
        return;
    }
    let user_s = m.user_id.to_string();
    let base = {
        use rand::Rng;
        rand::thread_rng().gen_range(cfg.xp_min..=cfg.xp_max)
    };
    let amount = cfg.apply_multiplier(base).max(1);
    if let Ok(Some(gain)) = store.add_xp_in(
        guild,
        &user_s,
        &m.first_name,
        amount,
        Utc::now().timestamp(),
        cfg.cooldown_secs,
    ) {
        if gain.leveled_up && cfg.announce_level_up {
            let text = cfg
                .render_announcement(&m.first_name, gain.new_level)
                .replace("**", "");
            api.send(m.chat_id, &text).await;
        }
    }
}

/// Welcome new Telegram members: one message naming each joiner (skipping bots).
/// No roles or DMs on Telegram — the bot can't DM a group member unprompted.
async fn tg_welcome(
    api: &dyn ChatOps,
    store: &RedbStore,
    guild: &str,
    chat_id: i64,
    server: &str,
    joined: &[serde_json::Value],
) {
    let cfg = WelcomeConfig::load_for_guild(store, guild);
    for member in joined {
        let is_bot = member.get("is_bot").and_then(|v| v.as_bool()) == Some(true);
        if is_bot {
            continue;
        }
        track_tg_activity_join(store, guild, false);
        let name = member
            .get("first_name")
            .and_then(|v| v.as_str())
            .unwrap_or("there");
        if let Some(text) = cfg.welcome_text(name, server) {
            api.send(chat_id, &text.replace("**", "")).await;
        }
        if let Some(uid) = member.get("id").and_then(|v| v.as_i64()) {
            tg_watchlist_alert(api, store, guild, &uid.to_string(), "join", None).await;
        }
    }
}

/// Staff watchlist alert (join / message) → alert chat + optional webhook.
async fn tg_watchlist_alert(
    api: &dyn ChatOps,
    store: &RedbStore,
    guild: &str,
    user_id: &str,
    kind: &str,
    channel_id: Option<i64>,
) {
    let label = channel_id.map(|c| c.to_string());
    let Some((alert_ch, line, reason)) =
        crate::watchlist_host::take_alert(store, guild, user_id, kind, label.as_deref())
    else {
        return;
    };
    if let Ok(ch) = alert_ch.parse::<i64>() {
        api.send(ch, &line).await;
    }
    crate::watchlist_host::emit_webhook(store, guild, user_id, kind, &reason, label.as_deref());
}

/// Goodbye message when a Telegram member leaves.
async fn tg_goodbye(
    api: &dyn ChatOps,
    store: &RedbStore,
    guild: &str,
    chat_id: i64,
    server: &str,
    name: &str,
) {
    let cfg = WelcomeConfig::load_for_guild(store, guild);
    if let Some(text) = cfg.goodbye_text(name, server) {
        api.send(chat_id, &text.replace("**", "")).await;
    }
}

/// `/rank` on Telegram — the sender's level, XP, progress and rank in this chat.
fn tg_rank_text(store: &RedbStore, guild: &str, m: &GroupMsg) -> String {
    let cfg = LevelingConfig::load_for_guild(store, guild);
    if !cfg.enabled {
        return "Leveling isn't enabled in this chat.".to_string();
    }
    let uid = m.user_id.to_string();
    match store.get_level_in(guild, &uid) {
        Some(rec) => {
            let level = airforce_modbot_core::level_for_xp(rec.xp);
            let (into, need) = airforce_modbot_core::level_progress(rec.xp);
            let rank = store.rank_in(guild, &uid).unwrap_or(0);
            format!(
                "🏆 {} — Level {level} · {into}/{need} XP to next · {} XP total · rank #{rank}",
                m.first_name, rec.xp
            )
        }
        None => format!(
            "{} hasn't earned any XP yet — start chatting!",
            m.first_name
        ),
    }
}

/// `/levels` on Telegram — the chat's top ten members by XP (names, since a
/// plain-text id can't be rendered as a mention).
fn tg_leaderboard_text(store: &RedbStore, guild: &str) -> String {
    let cfg = LevelingConfig::load_for_guild(store, guild);
    if !cfg.enabled {
        return "Leveling isn't enabled in this chat.".to_string();
    }
    let top = store.top_levels_in(guild, 10);
    if top.is_empty() {
        return "No one has earned any XP yet.".to_string();
    }
    let lines: Vec<String> = top
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let badge = match i {
                0 => "🥇 ".to_string(),
                1 => "🥈 ".to_string(),
                2 => "🥉 ".to_string(),
                n => format!("{}. ", n + 1),
            };
            let who = if r.name.trim().is_empty() {
                r.user_id.clone()
            } else {
                r.name.clone()
            };
            format!(
                "{badge}{who} — Level {} ({} XP)",
                airforce_modbot_core::level_for_xp(r.xp),
                r.xp
            )
        })
        .collect();
    format!("🏆 Leaderboard\n{}", lines.join("\n"))
}

fn monotonic_ms() -> u64 {
    static EPOCH: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    EPOCH.elapsed().as_millis() as u64
}

/// Cached compiled blocklist (mirror of the Discord handler's cache — compiling
/// a regex per message is a CPU-DoS).
struct AutomodCacheEntry {
    blocklist: Vec<String>,
    match_mode: MatchMode,
    case_insensitive: bool,
    compiled: CompiledBlocklist,
}

/// Live moderation state for the Telegram transport. One per process.
#[derive(Default)]
pub struct TgModState {
    flood: Mutex<FloodTracker>,
    dup: Mutex<DuplicateTracker>,
    automod_cache: Mutex<HashMap<String, AutomodCacheEntry>>,
    /// `"chat:user"` → (is_admin, checked_at_ms).
    admin_cache: Mutex<HashMap<String, (bool, u64)>>,
    /// Chats already written to the store's registry this process, so we upsert a
    /// chat at most once per run instead of on every message.
    seen_chats: Mutex<HashSet<i64>>,
}

impl TgModState {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Everything we need out of one group-message update, pre-parsed.
struct GroupMsg {
    chat_id: i64,
    message_id: i64,
    user_id: i64,
    first_name: String,
    /// Visible message text (or media caption).
    text: String,
    /// `text` plus every URL hidden behind a `text_link` entity. Link detection
    /// MUST run over this: Telegram lets a sender mask `https://phish.example`
    /// behind the words "click here", and the URL never appears in `text`.
    link_scan: String,
    has_attachment: bool,
    /// `(filename, size_bytes)` for automod attachment rules.
    files: Vec<(String, u64)>,
}

/// Posts that are not member speech: anonymous-admin messages and channel
/// auto-forwards (`sender_chat`), and Telegram's service account. Their author
/// cannot be restricted, and deleting them is a false positive.
fn is_unmoderatable_sender(msg: &serde_json::Value) -> bool {
    msg.get("sender_chat").is_some()
        || msg.get("is_automatic_forward").and_then(|v| v.as_bool()) == Some(true)
        || msg.pointer("/from/id").and_then(|v| v.as_i64()) == Some(TELEGRAM_SERVICE_UID)
}

/// URLs carried by `text_link` entities (in the body or a media caption). The
/// visible text of such an entity is arbitrary, so this is where masked spam
/// links live.
fn entity_urls(msg: &serde_json::Value) -> Vec<&str> {
    ["entities", "caption_entities"]
        .iter()
        .filter_map(|k| msg.get(*k))
        .filter_map(|v| v.as_array())
        .flatten()
        .filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("text_link"))
        .filter_map(|e| e.get("url").and_then(|u| u.as_str()))
        .collect()
}

/// Attachment metadata for automod size/extension rules.
fn attachment_files(msg: &serde_json::Value) -> Vec<(String, u64)> {
    let mut files = Vec::new();
    if let Some(doc) = msg.get("document") {
        let name = doc
            .get("file_name")
            .and_then(|n| n.as_str())
            .unwrap_or("document")
            .to_string();
        let size = doc.get("file_size").and_then(|s| s.as_u64()).unwrap_or(0);
        files.push((name, size));
    }
    if let Some(photos) = msg.get("photo").and_then(|p| p.as_array()) {
        if let Some(last) = photos.last() {
            let size = last.get("file_size").and_then(|s| s.as_u64()).unwrap_or(0);
            files.push(("photo.jpg".into(), size));
        }
    }
    for (key, default_name) in [
        ("video", "video.mp4"),
        ("audio", "audio"),
        ("voice", "voice.ogg"),
        ("animation", "animation.gif"),
        ("video_note", "video_note.mp4"),
        ("sticker", "sticker.webp"),
    ] {
        if let Some(obj) = msg.get(key) {
            let name = obj
                .get("file_name")
                .and_then(|n| n.as_str())
                .unwrap_or(default_name)
                .to_string();
            let size = obj.get("file_size").and_then(|s| s.as_u64()).unwrap_or(0);
            files.push((name, size));
        }
    }
    files
}

fn parse_group_msg(msg: &serde_json::Value) -> Option<GroupMsg> {
    let chat_id = msg.pointer("/chat/id").and_then(|v| v.as_i64())?;
    let message_id = msg.get("message_id").and_then(|v| v.as_i64())?;
    let user_id = msg.pointer("/from/id").and_then(|v| v.as_i64())?;
    let first_name = msg
        .pointer("/from/first_name")
        .and_then(|v| v.as_str())
        .unwrap_or("user")
        .to_string();
    // `caption` carries the text of media posts — the filters must see it too.
    let text = msg
        .get("text")
        .or_else(|| msg.get("caption"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let urls = entity_urls(msg);
    let link_scan = if urls.is_empty() {
        text.clone()
    } else {
        format!("{text} {}", urls.join(" "))
    };
    let files = attachment_files(msg);
    let has_attachment = !files.is_empty();
    Some(GroupMsg {
        chat_id,
        message_id,
        user_id,
        first_name,
        text,
        link_scan,
        has_attachment,
        files,
    })
}

/// Handle one group/supergroup message: public + admin commands, then
/// flood → automod → threat → AI → link (Discord order).
pub async fn handle_group_message(
    api: &dyn ChatOps,
    state: &TgModState,
    store: &RedbStore,
    bot_cfg: &BotConfig,
    msg: &serde_json::Value,
    is_edit: bool,
    ai: Option<&dyn AiClassifier>,
) {
    // Register this chat (once per process) so the dashboard can list the groups
    // the bot is in — the Bot API can't enumerate them, so we remember them here.
    if let Some(chat_id) = msg.pointer("/chat/id").and_then(|v| v.as_i64()) {
        let newly_seen = state
            .seen_chats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(chat_id);
        if newly_seen {
            let title = msg
                .pointer("/chat/title")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if let Err(e) = store.record_tg_chat(chat_id, title, chrono::Utc::now().timestamp()) {
                eprintln!("⚠️ telegram: could not record chat {chat_id} in registry: {e}");
            }
        }
    }

    // Welcome / goodbye: join + leave arrive as service messages on a normal
    // `message` update. Handle them here (they carry no moderatable text) and
    // stop — a join/leave is never moderation.
    if !is_edit {
        if let Some(chat_id) = msg.pointer("/chat/id").and_then(|v| v.as_i64()) {
            let guild = tg_guild(chat_id);
            let server = msg
                .pointer("/chat/title")
                .and_then(|v| v.as_str())
                .unwrap_or("this group");
            if let Some(joined) = msg.pointer("/new_chat_members").and_then(|v| v.as_array()) {
                tg_welcome(api, store, &guild, chat_id, server, joined).await;
                return;
            }
            if let Some(left) = msg.pointer("/left_chat_member") {
                let name = left
                    .get("first_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("A member");
                tg_goodbye(api, store, &guild, chat_id, server, name).await;
                return;
            }
        }
    }

    if is_unmoderatable_sender(msg) {
        return;
    }
    let Some(m) = parse_group_msg(msg) else {
        return;
    };
    let guild = tg_guild(m.chat_id);
    let user_s = m.user_id.to_string();

    // Watchlist on message (before filters; staff still want to know).
    if !is_edit {
        tg_watchlist_alert(api, store, &guild, &user_s, "message", Some(m.chat_id)).await;
    }

    // ── commands ──
    // A command is only consumed when the sender is actually authorised (for
    // admin cmds). Anyone else falls THROUGH to the pipeline so
    // "/whitelist buy followers http://spam…" is never an exemption.
    // Edits never run commands.
    if !is_edit {
        if let Some((cmd, args)) = crate::skills::split_command(&m.text) {
            // Public leveling — any member.
            match cmd.as_str() {
                "rank" | "level" | "xp" => {
                    api.send(m.chat_id, &tg_rank_text(store, &guild, &m)).await;
                    return;
                }
                "levels" | "top" | "leaderboard" => {
                    api.send(m.chat_id, &tg_leaderboard_text(store, &guild))
                        .await;
                    return;
                }
                "report" => {
                    let reply = run_tg_report(api, store, &guild, &m, msg, &args).await;
                    api.send(m.chat_id, &reply).await;
                    return;
                }
                _ => {}
            }
            if is_mod_command(&cmd) {
                let owner = bot_cfg.is_owner(&user_s);
                let allowed = owner
                    || chat_admin_status(api, state, m.chat_id, m.user_id).await == Some(true);
                if allowed {
                    let reply = if cmd == "watch" {
                        crate::watchlist_host::run_watch_command(store, &guild, &user_s, &args)
                    } else if matches!(
                        cmd.as_str(),
                        "warn" | "note" | "timeout" | "mute" | "kick" | "ban" | "unban" | "unjail"
                    ) {
                        tg_mod_action(api, store, bot_cfg, &guild, &user_s, &cmd, &args).await
                    } else if cmd == "cases" {
                        tg_cases(store, &guild, &args)
                    } else {
                        run_mod_command(store, &guild, &cmd, &args)
                    };
                    api.send(m.chat_id, &reply).await;
                    return;
                }
            }
        }
    }

    if m.text.is_empty() && !m.has_attachment {
        return; // service messages (joins, pins, …)
    }

    // Leveling: award XP before filter early-returns so admins still earn XP.
    if !is_edit {
        award_tg_xp(api, store, &guild, &m).await;
        // Activity: count before filters (same as XP path for TG — no delete
        // mid-pipeline hook). Privacy opt-out still honored.
        track_tg_activity_message(store, &guild, &m);
    }

    // Custom commands: post match but do NOT return — spam still gets filtered.
    if !is_edit {
        let cc = CustomCommandsConfig::load_for_guild(store, &guild);
        if let Some(response) = cc.match_message(&m.text) {
            let server = msg
                .pointer("/chat/title")
                .and_then(|v| v.as_str())
                .unwrap_or("this group");
            let text =
                CustomCommandsConfig::render(response, &m.first_name, server).replace("**", "");
            api.send(m.chat_id, &text).await;
        }
    }

    let flood_cfg = FloodFilterConfig::load_for_guild(store, &guild);
    let automod_cfg = AutomodConfig::load_for_guild(store, &guild);
    let link_cfg = LinkFilterConfig::load_for_guild(store, &guild);
    let threat_cfg = ThreatUrlsConfig::load_for_guild(store, &guild);
    let ai_cfg = AiModConfig::load_for_guild(store, &guild);
    let ai_live = ai.is_some() && ai_cfg.enabled && !ai_cfg.model.trim().is_empty();
    let act_on = CommunityInsightsConfig::load_for_guild(store, &guild).enabled;
    if !flood_cfg.enabled
        && !automod_cfg.enabled
        && !link_cfg.enabled
        && !threat_cfg.enabled
        && !ai_live
        && !act_on
    {
        return;
    }

    // Admins + owners exempt. Failed status lookup also exempts (fail-open for
    // moderation — never punish a possible admin because Telegram rate-limited us).
    if bot_cfg.is_owner(&user_s)
        || chat_admin_status(api, state, m.chat_id, m.user_id).await != Some(false)
    {
        return;
    }

    let chat_s = m.chat_id.to_string();
    let msg_id_s = m.message_id.to_string();
    let has_link = !extract_link_hosts(&m.link_scan).is_empty();

    // ── 1. flood ──
    if !is_edit
        && flood_cfg.enabled
        && flood_cfg.message_counts(m.has_attachment, has_link)
        && !flood_cfg.exempt_channel_ids.iter().any(|c| c == &chat_s)
        && !flood_cfg.is_user_channel_exempt(&user_s, &chat_s)
    {
        let (ch_thr, msg_thr) = flood_cfg.thresholds_for(&user_s);
        let key = format!("{guild}:{user_s}");
        let verdict = {
            let mut t = state.flood.lock().unwrap();
            t.record_and_check_content(
                &key,
                &chat_s,
                &msg_id_s,
                Some(&m.text),
                monotonic_ms(),
                &flood_cfg,
                ch_thr,
                msg_thr,
            )
        };
        if let Some(v) = verdict {
            let ids: Vec<i64> = v
                .messages_to_delete
                .iter()
                .filter_map(|(_c, mid)| mid.parse().ok())
                .collect();
            api.delete_messages(m.chat_id, &ids).await;
            let count = store
                .record_link_strike_in(
                    &guild,
                    &user_s,
                    &v.reason,
                    Utc::now().timestamp(),
                    flood_cfg.decay_days,
                )
                .unwrap_or(0);
            println!(
                "🌊 tg-flood: {} in {guild} — {} (strike {count})",
                user_s, v.reason
            );
            tg_log_case(api, store, &guild, &user_s, &format!("flood: {}", v.reason)).await;
            match flood_cfg.action {
                FloodAction::Jail => {
                    let muted = api.mute_member(m.chat_id, m.user_id, 0).await;
                    if flood_cfg.warn_user {
                        let note = if muted {
                            format!("🔇 {} has been muted ({}).", m.first_name, v.reason)
                        } else {
                            format!(
                                "🧹 Removed a message burst from {} ({}) — could not mute (needs a supergroup + Ban-users right).",
                                m.first_name, v.reason
                            )
                        };
                        api.send(m.chat_id, &note).await;
                    }
                }
                FloodAction::Warn => {
                    api.send(
                        m.chat_id,
                        &format!("⚠️ {}: slow down — {}.", m.first_name, v.reason),
                    )
                    .await;
                }
                FloodAction::Delete => {
                    if flood_cfg.warn_user {
                        api.send(
                            m.chat_id,
                            &format!(
                                "🧹 Removed a message burst from {} ({}).",
                                m.first_name, v.reason
                            ),
                        )
                        .await;
                    }
                }
            }
            return;
        }
    }

    // ── 2. automod (attachments first, then text + duplicates) ──
    if automod_cfg.enabled
        && !automod_cfg.exempt_channel_ids.iter().any(|c| c == &chat_s)
        && !automod_cfg.is_user_channel_exempt(&user_s, &chat_s)
    {
        let mut verdict = automod_cfg.evaluate_attachments(&m.files);
        if verdict.is_none() && !m.text.is_empty() {
            verdict = {
                let mut cache = state.automod_cache.lock().unwrap();
                let stale = cache.get(&guild).is_none_or(|e| {
                    e.blocklist != automod_cfg.blocklist
                        || e.match_mode != automod_cfg.match_mode
                        || e.case_insensitive != automod_cfg.case_insensitive
                });
                if stale {
                    cache.insert(
                        guild.clone(),
                        AutomodCacheEntry {
                            blocklist: automod_cfg.blocklist.clone(),
                            match_mode: automod_cfg.match_mode,
                            case_insensitive: automod_cfg.case_insensitive,
                            compiled: CompiledBlocklist::build(&automod_cfg),
                        },
                    );
                }
                automod_cfg.evaluate(&m.text, &cache.get(&guild).unwrap().compiled)
            };
            if verdict.is_none() && automod_cfg.duplicate_threshold >= 2 {
                let key = format!("{guild}:{user_s}");
                let tripped = {
                    let mut t = state.dup.lock().unwrap();
                    t.record_and_check(
                        &key,
                        &m.text,
                        monotonic_ms(),
                        automod_cfg.duplicate_threshold,
                        automod_cfg.duplicate_window_secs,
                    )
                };
                if tripped {
                    verdict = Some(AutomodVerdict {
                        rule: "duplicate",
                        reason: format!(
                            "{}x duplicate in {}s",
                            automod_cfg.duplicate_threshold, automod_cfg.duplicate_window_secs
                        ),
                    });
                }
            }
        }
        if let Some(v) = verdict {
            api.delete_message(m.chat_id, m.message_id).await;
            let reason = format!("automod [{}]: {}", v.rule, v.reason);
            if automod_cfg.action != AutomodAction::Warn {
                let count = store
                    .record_link_strike_in(&guild, &user_s, &reason, Utc::now().timestamp(), 0)
                    .unwrap_or(0);
                println!("🧽 tg-automod: {user_s} in {guild} — {reason} (strike {count})");
            } else {
                println!("🧽 tg-automod: {user_s} in {guild} — {reason} (warn only)");
            }
            tg_log_case(api, store, &guild, &user_s, &reason).await;
            match automod_cfg.action {
                AutomodAction::Timeout => {
                    api.mute_member(m.chat_id, m.user_id, automod_cfg.timeout_minutes)
                        .await;
                }
                AutomodAction::Jail => {
                    api.mute_member(m.chat_id, m.user_id, 0).await;
                }
                AutomodAction::Warn | AutomodAction::Delete => {}
            }
            if automod_cfg.warn_user {
                api.send(
                    m.chat_id,
                    &format!("🚫 {}: message removed ({}).", m.first_name, v.rule),
                )
                .await;
            }
            return;
        }
    }

    // ── 3. threat-URL intel ──
    if threat_cfg.enabled
        && !m.link_scan.is_empty()
        && !threat_cfg.exempt_channel_ids.iter().any(|c| c == &chat_s)
    {
        let hits = find_threats(&m.link_scan, &threat_cfg);
        if !hits.is_empty() {
            api.delete_message(m.chat_id, m.message_id).await;
            let detail = hits
                .iter()
                .map(|(h, r)| format!("{h} ({})", r.label()))
                .collect::<Vec<_>>()
                .join(", ");
            println!("☠️ tg-threat: {user_s} in {guild} — {detail}");
            crate::webhooks_out::emit(
                store,
                &guild,
                EVENT_THREAT,
                serde_json::json!({
                    "user_id": user_s,
                    "detail": detail,
                    "channel_id": chat_s,
                }),
            );
            if threat_cfg.log_case {
                tg_log_case(
                    api,
                    store,
                    &guild,
                    &user_s,
                    &format!("threat URL: {detail}"),
                )
                .await;
            }
            if threat_cfg.count_strike {
                let count = store
                    .record_link_strike_in(
                        &guild,
                        &user_s,
                        &format!("threat URL: {detail}"),
                        Utc::now().timestamp(),
                        threat_cfg.decay_days,
                    )
                    .unwrap_or(0);
                if count >= threat_cfg.strike_threshold {
                    api.mute_member(m.chat_id, m.user_id, 0).await;
                }
            }
            if threat_cfg.warn_user {
                api.send(
                    m.chat_id,
                    &format!(
                        "🚫 {}: message removed — link looks like phishing or brand abuse.",
                        m.first_name
                    ),
                )
                .await;
            }
            return;
        }
    }

    // ── 4. AI moderation ──
    if ai_live {
        if let Some(classifier) = ai {
            if !ai_cfg.exempt_channel_ids.iter().any(|c| c == &chat_s)
                && !ai_cfg.is_user_channel_exempt(&user_s, &chat_s)
                && ai_cfg.should_classify(&m.text)
            {
                let today = Utc::now().format("%Y%m%d").to_string();
                let premium = store.guild_has_premium(&guild, Utc::now().timestamp());
                if crate::billing::model_allowed_for_tier(&ai_cfg.model, premium) {
                    let cap =
                        crate::billing::effective_ai_daily_cap(ai_cfg.daily_call_cap, premium);
                    if store.try_incr_ai_calls_today(&guild, &today, cap).is_some() {
                        let text = ai_cfg.truncate_for_call(&m.text);
                        let verdict = classifier
                            .classify(text.as_ref(), &ai_cfg.policy, &ai_cfg.model)
                            .await;
                        if let Some(action) = ai_cfg.action_for(&verdict) {
                            api.delete_message(m.chat_id, m.message_id).await;
                            let detail = if verdict.reason.trim().is_empty() {
                                verdict.category.clone()
                            } else {
                                format!("{} — {}", verdict.category, verdict.reason)
                            };
                            let reason = format!("ai-mod: {detail}");
                            println!("🤖 tg-ai: {user_s} in {guild} — {reason}");
                            if action != AutomodAction::Warn {
                                let _ = store.record_link_strike_in(
                                    &guild,
                                    &user_s,
                                    &reason,
                                    Utc::now().timestamp(),
                                    0,
                                );
                            }
                            tg_log_case(api, store, &guild, &user_s, &reason).await;
                            match action {
                                AutomodAction::Timeout => {
                                    api.mute_member(m.chat_id, m.user_id, ai_cfg.timeout_minutes)
                                        .await;
                                }
                                AutomodAction::Jail => {
                                    api.mute_member(m.chat_id, m.user_id, 0).await;
                                }
                                AutomodAction::Warn | AutomodAction::Delete => {}
                            }
                            if ai_cfg.warn_user {
                                api.send(
                                    m.chat_id,
                                    &format!(
                                        "🚫 {}: message removed (AI: {}).",
                                        m.first_name, verdict.category
                                    ),
                                )
                                .await;
                            }
                            return;
                        }
                    }
                }
            }
        }
    }

    // ── 5. link filter ──
    if link_cfg.enabled
        && !m.link_scan.is_empty()
        && !link_cfg.exempt_channel_ids.iter().any(|c| c == &chat_s)
        && !link_cfg.is_user_channel_exempt(&user_s, &chat_s)
    {
        let offenders = offending_hosts(&m.link_scan, &link_cfg.whitelist);
        if !offenders.is_empty() {
            api.delete_message(m.chat_id, m.message_id).await;
            let reason = format!("ad link: {}", offenders.join(", "));
            let threshold = link_cfg.threshold_for(&user_s);
            let count = store
                .record_link_strike_in(
                    &guild,
                    &user_s,
                    &reason,
                    Utc::now().timestamp(),
                    link_cfg.decay_days,
                )
                .unwrap_or(0);
            println!(
                "🔗 tg-link-filter: removed message from {user_s} in {guild} (strike {count}/{threshold}) — {reason}"
            );
            tg_log_case(api, store, &guild, &user_s, &reason).await;
            let muted = count >= threshold && api.mute_member(m.chat_id, m.user_id, 0).await;
            if link_cfg.warn_user {
                api.send(
                    m.chat_id,
                    &format!(
                        "🚫 {}: links to non-approved sites aren't allowed here. Strike {count}/{threshold}.{}",
                        m.first_name,
                        if muted { " You have been muted." } else { "" }
                    ),
                )
                .await;
            }
        }
    }
}

/// Record a Case + optional mod-log channel post + webhook.
async fn tg_log_case(api: &dyn ChatOps, store: &RedbStore, guild: &str, user: &str, reason: &str) {
    let id = store
        .add_case(
            guild,
            user,
            "AutoMod",
            CaseAction::Note,
            reason,
            Utc::now().timestamp(),
            None,
        )
        .unwrap_or(0);
    if id == 0 {
        return;
    }
    let mc = ModConfig::load_for_guild(store, guild);
    let ch = mc.mod_log_channel_id.trim();
    if !ch.is_empty() {
        if let Ok(chat_id) = ch.parse::<i64>() {
            api.send(
                chat_id,
                &format!("Case #{id} · Note · user {user}\n{reason}"),
            )
            .await;
        }
    }
    crate::webhooks_out::emit(
        store,
        guild,
        EVENT_CASE,
        serde_json::json!({
            "case_id": id,
            "user_id": user,
            "action": "note",
            "reason": reason,
            "moderator_id": "AutoMod",
        }),
    );
}

async fn tg_mod_action(
    _api: &dyn ChatOps,
    store: &RedbStore,
    bot_cfg: &BotConfig,
    guild: &str,
    actor: &str,
    cmd: &str,
    args: &str,
) -> String {
    let action = match cmd {
        "mute" => "timeout",
        other => other,
    };
    // `/warn <user_id> reason…` or `/timeout <user_id> [minutes] reason…`
    let mut parts = args.splitn(3, char::is_whitespace);
    let uid = parts.next().unwrap_or("").trim();
    if uid.is_empty() {
        return format!("Usage: /{cmd} <user_id> [minutes] reason");
    }
    let mut minutes = None;
    let reason;
    if action == "timeout" {
        let second = parts.next().unwrap_or("").trim();
        if let Ok(m) = second.parse::<u32>() {
            minutes = Some(m);
            reason = parts.next().unwrap_or("").trim().to_string();
        } else {
            reason = if second.is_empty() {
                String::new()
            } else {
                format!("{second} {}", parts.next().unwrap_or(""))
                    .trim()
                    .to_string()
            };
        }
    } else {
        reason = parts
            .next()
            .map(|a| {
                format!("{a} {}", parts.next().unwrap_or(""))
                    .trim()
                    .to_string()
            })
            .unwrap_or_default();
    }
    let body = crate::api_actions::ActionBody {
        user_id: uid.to_string(),
        reason,
        minutes,
        delete_message_days: None,
    };
    let tg = std::env::var(&bot_cfg.telegram.token_env).unwrap_or_default();
    match crate::api_actions::execute(store, "", &tg, None, guild, action, actor, &body).await {
        Ok(r) => format!(
            "✅ {} · case #{} · {} ({})",
            r.action,
            r.case_id,
            r.detail,
            if r.applied { "applied" } else { "recorded" }
        ),
        Err(e) => format!("❌ {e}"),
    }
}

fn tg_cases(store: &RedbStore, guild: &str, args: &str) -> String {
    let uid = args.trim();
    let rows = if uid.is_empty() {
        store.list_cases_for_guild(guild, 10)
    } else {
        store.list_cases_for_user(guild, uid, 10)
    };
    if rows.is_empty() {
        return "No cases.".into();
    }
    let lines: Vec<String> = rows
        .iter()
        .map(|c| {
            format!(
                "• #{} {} · user {} · {}",
                c.id,
                c.action.label(),
                c.user_id,
                if c.reason.is_empty() {
                    "—"
                } else {
                    c.reason.as_str()
                }
            )
        })
        .collect();
    format!("Cases:\n{}", lines.join("\n"))
}

fn report_cooldown_ok(guild: &str, user: &str, secs: u32) -> Result<(), u64> {
    use std::sync::OnceLock;
    static CD: OnceLock<Mutex<HashMap<(String, String), i64>>> = OnceLock::new();
    if secs == 0 {
        return Ok(());
    }
    let now = Utc::now().timestamp();
    let mut map = CD
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let key = (guild.to_string(), user.to_string());
    if let Some(until) = map.get(&key) {
        if *until > now {
            return Err((*until - now) as u64);
        }
    }
    map.insert(key, now + secs as i64);
    Ok(())
}

/// `/report` — reply to a message with a reason, or `/report <user_id> reason`.
async fn run_tg_report(
    api: &dyn ChatOps,
    store: &RedbStore,
    guild: &str,
    m: &GroupMsg,
    msg: &serde_json::Value,
    args: &str,
) -> String {
    let cfg = ReportsConfig::load_for_guild(store, guild);
    if !cfg.enabled {
        return "Reports are not enabled in this chat. Enable them in the dashboard.".into();
    }
    let reporter = m.user_id.to_string();
    let (target, reason) = if let Some(rid) = msg
        .pointer("/reply_to_message/from/id")
        .and_then(|v| v.as_i64())
    {
        let r = args.trim();
        if r.is_empty() {
            return "Usage: reply to a message with `/report <reason>`, or `/report <user_id> <reason>`."
                .into();
        }
        (rid.to_string(), r.to_string())
    } else {
        let mut parts = args.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("").trim();
        let rest = parts.next().unwrap_or("").trim();
        if first.is_empty() || rest.is_empty() {
            return "Usage: reply with `/report <reason>`, or `/report <user_id> <reason>`.".into();
        }
        // Accept bare numeric id or @username left as-is for staff context.
        let tid = first.trim_start_matches('@').to_string();
        (tid, rest.to_string())
    };
    if target == reporter {
        return "You can't report yourself.".into();
    }
    if let Err(e) = cfg.reason_ok(&reason) {
        return format!("❌ {e}");
    }
    if let Err(wait) = report_cooldown_ok(guild, &reporter, cfg.cooldown_secs) {
        return format!("Slow down — try again in {wait}s.");
    }
    let staff = cfg.staff_channel_id.trim();
    if staff.is_empty() {
        return "Staff channel is misconfigured.".into();
    }
    let Ok(staff_chat) = staff.parse::<i64>() else {
        return "Staff channel must be a Telegram chat id (number).".into();
    };

    let mut case_id = 0u64;
    if cfg.log_case {
        case_id = store
            .add_case(
                guild,
                &target,
                &reporter,
                CaseAction::Note,
                &format!("report by {reporter}: {reason}"),
                Utc::now().timestamp(),
                None,
            )
            .unwrap_or(0);
        if case_id > 0 {
            let mc = ModConfig::load_for_guild(store, guild);
            let log_ch = mc.mod_log_channel_id.trim();
            if !log_ch.is_empty() {
                if let Ok(ch) = log_ch.parse::<i64>() {
                    api.send(
                        ch,
                        &format!(
                            "Case #{case_id} · Note · user {target}\nreport by {reporter}: {reason}"
                        ),
                    )
                    .await;
                }
            }
        }
    }

    let body = format!(
        "Member report\n• Reported: {target}\n• Reporter: {reporter} ({})\n• From chat: {}\n• Reason: {reason}",
        m.first_name, m.chat_id
    );
    api.send(staff_chat, &body).await;

    crate::webhooks_out::emit(
        store,
        guild,
        EVENT_REPORT,
        serde_json::json!({
            "reporter_id": reporter,
            "target_id": target,
            "reason": reason,
            "channel_id": m.chat_id.to_string(),
            "case_id": case_id,
        }),
    );

    if cfg.ephemeral_ack {
        if case_id > 0 {
            format!("✅ Report sent to staff (case #{case_id}). Thank you.")
        } else {
            "✅ Report sent to staff. Thank you.".into()
        }
    } else {
        "✅ Report sent.".into()
    }
}

/// Is `user` a creator/administrator of `chat`? `None` when the lookup failed —
/// callers decide which way to fail (authorisation denies, moderation exempts).
/// Only definite answers are cached, for a minute; a transient API error must
/// never harden into "not an admin".
async fn chat_admin_status(
    api: &dyn ChatOps,
    state: &TgModState,
    chat_id: i64,
    user_id: i64,
) -> Option<bool> {
    let key = format!("{chat_id}:{user_id}");
    let now = monotonic_ms();
    if let Some(&(is_admin, at)) = state.admin_cache.lock().unwrap().get(&key) {
        if now.saturating_sub(at) < ADMIN_CACHE_TTL_MS {
            return Some(is_admin);
        }
    }
    let status = api.chat_member_status(chat_id, user_id).await?;
    let is_admin = status == "creator" || status == "administrator";
    {
        let mut cache = state.admin_cache.lock().unwrap();
        // Bound the map: drop stale entries once it grows past the cap (a raid
        // brings one new sender per message).
        if cache.len() >= ADMIN_CACHE_MAX {
            cache.retain(|_, (_, at)| now.saturating_sub(*at) < ADMIN_CACHE_TTL_MS);
        }
        cache.insert(key, (is_admin, now));
    }
    Some(is_admin)
}

// ─────────────────────────── admin commands ───────────────────────────

fn is_mod_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "modstatus"
            | "setfilter"
            | "whitelist"
            | "setflood"
            | "setautomod"
            | "blocklist"
            | "setthreat"
            | "setmodlog"
            | "setai"
            | "strikes"
            | "watch"
            | "warn"
            | "note"
            | "timeout"
            | "mute"
            | "kick"
            | "ban"
            | "unban"
            | "unjail"
            | "cases"
    )
}

/// Parse `key=value` pairs (whitespace-separated). Values must not contain
/// spaces — matching the slash-command style these mirror.
fn parse_kv(args: &str) -> HashMap<String, String> {
    args.split_whitespace()
        .filter_map(|tok| {
            let (k, v) = tok.split_once('=')?;
            (!k.is_empty() && !v.is_empty()).then(|| (k.to_lowercase(), v.to_string()))
        })
        .collect()
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.to_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// Execute one admin config command against this chat's (`tg:<id>`) config.
/// Same load → mutate → validate → save shape as the Discord commands; an
/// invalid write is rejected with the core's own error and nothing persists.
fn run_mod_command(store: &RedbStore, guild: &str, cmd: &str, args: &str) -> String {
    match cmd {
        "modstatus" => {
            let l = LinkFilterConfig::load_for_guild(store, guild);
            let f = FloodFilterConfig::load_for_guild(store, guild);
            let a = AutomodConfig::load_for_guild(store, guild);
            let t = ThreatUrlsConfig::load_for_guild(store, guild);
            let ai = AiModConfig::load_for_guild(store, guild);
            let r = ReportsConfig::load_for_guild(store, guild);
            let w = WatchlistConfig::load_for_guild(store, guild);
            let m = ModConfig::load_for_guild(store, guild);
            format!(
                "Moderation for this chat:\n\
                 • link filter: {} (threshold {}, {} whitelisted domains, decay {}d)\n\
                 • flood: {} (channel {}/{}s, burst {}/{}s, same-content {}, action {:?})\n\
                 • automod: {} (blocklist {}, caps {}%, mentions {}, emojis {}, dup {}x, att_ext {}, action {:?})\n\
                 • threat-URL: {} (discord lookalike {}, steam {})\n\
                 • AI: {} model={}\n\
                 • reports: {} staff={}\n\
                 • watchlist: {} entries={} alert={}\n\
                 • mod-log chat id: {}",
                onoff(l.enabled),
                l.strike_threshold,
                l.whitelist.len(),
                l.decay_days,
                onoff(f.enabled),
                f.channel_threshold,
                f.channel_window_secs,
                f.msg_threshold,
                f.msg_window_secs,
                f.same_content_threshold,
                f.action,
                onoff(a.enabled),
                a.blocklist.len(),
                a.max_caps_ratio,
                a.max_mentions,
                a.max_emojis,
                a.duplicate_threshold,
                a.block_extensions.len(),
                a.action,
                onoff(t.enabled),
                t.discord_lookalike,
                t.steam_lookalike,
                onoff(ai.enabled),
                if ai.model.is_empty() { "(unset)" } else { ai.model.as_str() },
                onoff(r.enabled),
                if r.staff_channel_id.is_empty() {
                    "(unset)"
                } else {
                    r.staff_channel_id.as_str()
                },
                onoff(w.enabled),
                w.entries.len(),
                if w.alert_channel_id.is_empty() {
                    "(unset)"
                } else {
                    w.alert_channel_id.as_str()
                },
                if m.mod_log_channel_id.is_empty() {
                    "(unset)"
                } else {
                    m.mod_log_channel_id.as_str()
                },
            )
        }
        "setfilter" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setfilter enabled=true threshold=3 decay_days=30 warn=true".into();
            }
            let mut cfg = LinkFilterConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("threshold").and_then(|v| v.parse().ok()) {
                cfg.strike_threshold = v;
            }
            if let Some(v) = kv.get("decay_days").and_then(|v| v.parse().ok()) {
                cfg.decay_days = v;
            }
            if let Some(v) = kv.get("warn").and_then(|v| parse_bool(v)) {
                cfg.warn_user = v;
            }
            save(
                &cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "link filter updated",
            )
        }
        "whitelist" => {
            let mut cfg = LinkFilterConfig::load_for_guild(store, guild);
            match args
                .split_once(char::is_whitespace)
                .map(|(a, b)| (a, b.trim()))
            {
                Some(("add", dom)) if !dom.is_empty() => {
                    let dom = dom.to_lowercase();
                    if !cfg.whitelist.contains(&dom) {
                        cfg.whitelist.push(dom);
                    }
                    save(
                        &cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "domain added",
                    )
                }
                Some(("remove", dom)) if !dom.is_empty() => {
                    let dom = dom.to_lowercase();
                    cfg.whitelist.retain(|d| d != &dom);
                    save(
                        &cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "domain removed",
                    )
                }
                _ if args.trim() == "list" => {
                    if cfg.whitelist.is_empty() {
                        "Whitelist is empty.".into()
                    } else {
                        format!("Whitelisted domains:\n{}", cfg.whitelist.join("\n"))
                    }
                }
                _ => "Usage: /whitelist add <domain> | remove <domain> | list".into(),
            }
        }
        "setflood" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setflood enabled=true msg_threshold=5 msg_window=15 same_content=3 action=jail scope=all".into();
            }
            let mut cfg = FloodFilterConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("channel_threshold").and_then(|v| v.parse().ok()) {
                cfg.channel_threshold = v;
            }
            if let Some(v) = kv.get("channel_window").and_then(|v| v.parse().ok()) {
                cfg.channel_window_secs = v;
            }
            if let Some(v) = kv.get("msg_threshold").and_then(|v| v.parse().ok()) {
                cfg.msg_threshold = v;
            }
            if let Some(v) = kv.get("msg_window").and_then(|v| v.parse().ok()) {
                cfg.msg_window_secs = v;
            }
            if let Some(v) = kv.get("same_content").and_then(|v| v.parse().ok()) {
                cfg.same_content_threshold = v;
            }
            if let Some(v) = kv.get("decay_days").and_then(|v| v.parse().ok()) {
                cfg.decay_days = v;
            }
            if let Some(v) = kv.get("warn").and_then(|v| parse_bool(v)) {
                cfg.warn_user = v;
            }
            if let Some(v) = kv.get("action") {
                cfg.action = match v.to_lowercase().as_str() {
                    "warn" => FloodAction::Warn,
                    "delete" => FloodAction::Delete,
                    "jail" | "mute" => FloodAction::Jail,
                    other => return format!("unknown action '{other}' (warn|delete|jail)"),
                };
            }
            if let Some(v) = kv.get("scope") {
                cfg.scope = match v.to_lowercase().as_str() {
                    "all" => FloodScope::All,
                    "attachments" => FloodScope::Attachments,
                    "attachments_or_links" | "links" => FloodScope::AttachmentsOrLinks,
                    other => {
                        return format!(
                            "unknown scope '{other}' (all|attachments|attachments_or_links)"
                        )
                    }
                };
            }
            save(
                &cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "flood filter updated",
            )
        }
        "setautomod" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setautomod enabled=true max_mentions=8 max_emojis=20 caps=80 min_caps_letters=12 zalgo=40 dup=3 dup_window=30 action=delete timeout_minutes=10 warn=true".into();
            }
            let mut cfg = AutomodConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("max_mentions").and_then(|v| v.parse().ok()) {
                cfg.max_mentions = v;
            }
            if let Some(v) = kv.get("max_emojis").and_then(|v| v.parse().ok()) {
                cfg.max_emojis = v;
            }
            if let Some(v) = kv.get("caps").and_then(|v| v.parse().ok()) {
                cfg.max_caps_ratio = v;
            }
            if let Some(v) = kv.get("min_caps_letters").and_then(|v| v.parse().ok()) {
                cfg.min_caps_letters = v;
            }
            if let Some(v) = kv.get("zalgo").and_then(|v| v.parse().ok()) {
                cfg.max_zalgo_ratio = v;
            }
            if let Some(v) = kv.get("dup").and_then(|v| v.parse().ok()) {
                cfg.duplicate_threshold = v;
            }
            if let Some(v) = kv.get("dup_window").and_then(|v| v.parse().ok()) {
                cfg.duplicate_window_secs = v;
            }
            if let Some(v) = kv.get("timeout_minutes").and_then(|v| v.parse().ok()) {
                cfg.timeout_minutes = v;
            }
            if let Some(v) = kv.get("warn").and_then(|v| parse_bool(v)) {
                cfg.warn_user = v;
            }
            if let Some(v) = kv.get("action") {
                cfg.action = match v.to_lowercase().as_str() {
                    "warn" => AutomodAction::Warn,
                    "delete" => AutomodAction::Delete,
                    "timeout" => AutomodAction::Timeout,
                    "jail" | "mute" => AutomodAction::Jail,
                    other => return format!("unknown action '{other}' (warn|delete|timeout|jail)"),
                };
            }
            save(
                &cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "automod updated",
            )
        }
        "blocklist" => {
            let mut cfg = AutomodConfig::load_for_guild(store, guild);
            match args
                .split_once(char::is_whitespace)
                .map(|(a, b)| (a, b.trim()))
            {
                Some(("add", pat)) if !pat.is_empty() => {
                    let pat = pat.to_string();
                    if !cfg.blocklist.contains(&pat) {
                        cfg.blocklist.push(pat);
                    }
                    save(
                        &cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "pattern added",
                    )
                }
                Some(("remove", pat)) if !pat.is_empty() => {
                    cfg.blocklist.retain(|p| p != pat);
                    save(
                        &cfg.validate(),
                        || cfg.save_for_guild(store, guild),
                        "pattern removed",
                    )
                }
                _ if args.trim() == "list" => {
                    if cfg.blocklist.is_empty() {
                        "Blocklist is empty.".into()
                    } else {
                        format!("Blocklist:\n{}", cfg.blocklist.join("\n"))
                    }
                }
                _ => "Usage: /blocklist add <pattern> | remove <pattern> | list".into(),
            }
        }
        "setthreat" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setthreat enabled=true".into();
            }
            let mut cfg = ThreatUrlsConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("warn").and_then(|v| parse_bool(v)) {
                cfg.warn_user = v;
            }
            if let Some(v) = kv.get("count_strike").and_then(|v| parse_bool(v)) {
                cfg.count_strike = v;
            }
            save(
                &cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "threat-URL updated",
            )
        }
        "setmodlog" => {
            let ch = args.trim();
            if ch.is_empty() {
                return "Usage: /setmodlog <chat_id>  (Telegram chat id for case posts)".into();
            }
            let mut mc = ModConfig::load_for_guild(store, guild);
            mc.mod_log_channel_id = ch.to_string();
            save(
                &mc.validate(),
                || mc.save_for_guild(store, guild),
                "mod-log chat set",
            )
        }
        "setai" => {
            let kv = parse_kv(args);
            if kv.is_empty() {
                return "Usage: /setai enabled=true model=gpt-4o-mini".into();
            }
            let mut cfg = AiModConfig::load_for_guild(store, guild);
            if let Some(v) = kv.get("enabled").and_then(|v| parse_bool(v)) {
                cfg.enabled = v;
            }
            if let Some(v) = kv.get("model") {
                cfg.model = v.clone();
            }
            if let Some(v) = kv.get("threshold").and_then(|v| v.parse().ok()) {
                cfg.confidence_threshold = v;
            }
            save(
                &cfg.validate(),
                || cfg.save_for_guild(store, guild),
                "AI moderation updated",
            )
        }
        "strikes" => {
            let rows = store.list_link_strikes_for_guild(guild, 10);
            if rows.is_empty() {
                "No strikes recorded in this chat.".into()
            } else {
                let mut out = String::from("Recent strikes:\n");
                for r in rows {
                    out.push_str(&format!(
                        "• user {}: {} ({})\n",
                        r.discord_user_id,
                        r.count,
                        r.last_reason.as_deref().unwrap_or("-")
                    ));
                }
                out
            }
        }
        _ => "unknown moderation command".into(),
    }
}

fn onoff(b: bool) -> &'static str {
    if b {
        "ON"
    } else {
        "off"
    }
}

/// Validate-then-save shape shared by every config command.
fn save(
    validation: &Result<(), String>,
    persist: impl FnOnce() -> Result<(), String>,
    ok_msg: &str,
) -> String {
    match validation {
        Err(e) => format!("❌ not saved: {e}"),
        Ok(()) => match persist() {
            Ok(()) => format!("✅ {ok_msg}"),
            Err(e) => format!("❌ store error: {e}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ─────────────── the enforcement harness ───────────────
    //
    // `handle_group_message` is the code that actually removes spam. Driving it
    // needs a Telegram; `ChatOps` lets us hand it a recorder instead, so the
    // whole chain — violation → delete → strike → mute — runs for real against
    // a real store, and every side effect is asserted.

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Send(i64, String),
        Delete(i64, i64),
        DeleteMany(i64, Vec<i64>),
        Mute(i64, i64, u32),
    }

    struct FakeOps {
        calls: Mutex<Vec<Call>>,
        /// What `getChatMember` reports. `None` = the lookup itself failed.
        status: Option<&'static str>,
        /// Whether a mute "succeeds" (false models a basic group).
        mute_ok: bool,
    }

    impl FakeOps {
        fn member() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                status: Some("member"),
                mute_ok: true,
            }
        }
        fn admin() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                status: Some("administrator"),
                mute_ok: true,
            }
        }
        /// getChatMember failed (rate limit / network).
        fn lookup_failed() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                status: None,
                mute_ok: true,
            }
        }
        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }
        fn deleted(&self) -> Vec<i64> {
            self.calls()
                .into_iter()
                .flat_map(|c| match c {
                    Call::Delete(_, m) => vec![m],
                    Call::DeleteMany(_, ms) => ms,
                    _ => vec![],
                })
                .collect()
        }
        fn muted(&self) -> Vec<(i64, u32)> {
            self.calls()
                .into_iter()
                .filter_map(|c| match c {
                    Call::Mute(_, u, mins) => Some((u, mins)),
                    _ => None,
                })
                .collect()
        }
        fn sent(&self) -> Vec<String> {
            self.calls()
                .into_iter()
                .filter_map(|c| match c {
                    Call::Send(_, t) => Some(t),
                    _ => None,
                })
                .collect()
        }
    }

    #[serenity::async_trait]
    impl ChatOps for FakeOps {
        async fn send(&self, chat_id: i64, text: &str) {
            self.calls
                .lock()
                .unwrap()
                .push(Call::Send(chat_id, text.to_string()));
        }
        async fn delete_message(&self, chat_id: i64, message_id: i64) {
            self.calls
                .lock()
                .unwrap()
                .push(Call::Delete(chat_id, message_id));
        }
        async fn delete_messages(&self, chat_id: i64, message_ids: &[i64]) {
            self.calls
                .lock()
                .unwrap()
                .push(Call::DeleteMany(chat_id, message_ids.to_vec()));
        }
        async fn mute_member(&self, chat_id: i64, user_id: i64, minutes: u32) -> bool {
            self.calls
                .lock()
                .unwrap()
                .push(Call::Mute(chat_id, user_id, minutes));
            self.mute_ok
        }
        async fn chat_member_status(&self, _chat_id: i64, _user_id: i64) -> Option<String> {
            self.status.map(str::to_string)
        }
    }

    const CHAT: i64 = -1001234567890;
    const USER: i64 = 4242;

    /// A fresh store in a unique temp file (tests run in parallel).
    fn store_for(name: &str) -> (RedbStore, std::path::PathBuf) {
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "tgmod-{}-{}-{}.redb",
            name,
            std::process::id(),
            CHAT.unsigned_abs()
        ));
        let _ = std::fs::remove_file(&path);
        (RedbStore::open(path.to_str().unwrap()).unwrap(), path)
    }

    fn text_msg(mid: i64, text: &str) -> serde_json::Value {
        serde_json::json!({
            "message_id": mid,
            "chat": {"id": CHAT, "type": "supergroup"},
            "from": {"id": USER, "first_name": "Spammer"},
            "text": text,
        })
    }

    fn masked_link_msg(mid: i64, visible: &str, hidden_url: &str) -> serde_json::Value {
        serde_json::json!({
            "message_id": mid,
            "chat": {"id": CHAT, "type": "supergroup"},
            "from": {"id": USER, "first_name": "Spammer"},
            "text": visible,
            "entities": [{"type": "text_link", "offset": 0, "length": 5, "url": hidden_url}],
        })
    }

    fn enable_link_filter(store: &RedbStore, threshold: u32) {
        let guild = tg_guild(CHAT);
        LinkFilterConfig {
            enabled: true,
            guild_id: guild.clone(),
            strike_threshold: threshold,
            warn_user: true,
            ..Default::default()
        }
        .save_for_guild(store, &guild)
        .unwrap();
    }

    fn strike_count(store: &RedbStore) -> u32 {
        store
            .list_link_strikes_for_guild(&tg_guild(CHAT), 10)
            .first()
            .map(|s| s.count)
            .unwrap_or(0)
    }

    async fn run(ops: &FakeOps, store: &RedbStore, msg: &serde_json::Value, is_edit: bool) {
        let state = TgModState::new();
        let cfg = BotConfig::default();
        handle_group_message(ops, &state, store, &cfg, msg, is_edit, None).await;
    }

    // ─────────────── the enforcement chain ───────────────

    #[tokio::test]
    async fn non_admin_ad_link_is_deleted_and_struck_but_not_yet_muted() {
        let (store, path) = store_for("adlink");
        enable_link_filter(&store, 2);
        let ops = FakeOps::member();

        run(
            &ops,
            &store,
            &text_msg(7, "kauf jetzt http://spam.example/deal"),
            false,
        )
        .await;

        assert_eq!(
            ops.deleted(),
            vec![7],
            "the offending message must be removed"
        );
        assert_eq!(strike_count(&store), 1, "a strike must be recorded");
        assert!(ops.muted().is_empty(), "1/2 strikes must NOT mute");
        assert!(
            ops.sent().iter().any(|t| t.contains("Strike 1/2")),
            "user is told: {:?}",
            ops.sent()
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn reaching_the_threshold_mutes_indefinitely() {
        let (store, path) = store_for("threshold");
        enable_link_filter(&store, 2);
        let ops = FakeOps::member();

        run(&ops, &store, &text_msg(1, "http://spam.example"), false).await;
        run(&ops, &store, &text_msg(2, "http://spam.example"), false).await;

        assert_eq!(ops.deleted(), vec![1, 2]);
        assert_eq!(strike_count(&store), 2);
        assert_eq!(ops.muted(), vec![(USER, 0)], "0 minutes = indefinite mute");
        assert!(ops.sent().last().unwrap().contains("muted"));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_mute_that_failed_is_not_announced() {
        // Basic group: restrictChatMember is supergroup-only and returns false.
        let (store, path) = store_for("mutefail");
        enable_link_filter(&store, 1);
        let ops = FakeOps {
            mute_ok: false,
            ..FakeOps::member()
        };

        run(&ops, &store, &text_msg(3, "http://spam.example"), false).await;

        assert_eq!(ops.muted().len(), 1, "the mute is attempted");
        let notice = ops.sent().pop().unwrap();
        assert!(
            !notice.contains("muted"),
            "must not claim a mute that failed: {notice}"
        );
        let _ = std::fs::remove_file(path);
    }

    // ─────────────── the three bypasses the review found ───────────────

    #[tokio::test]
    async fn masked_text_link_is_caught_even_though_the_url_is_hidden() {
        let (store, path) = store_for("masked");
        enable_link_filter(&store, 2);
        let ops = FakeOps::member();

        // The visible text has no URL at all; it lives only in the entity.
        run(
            &ops,
            &store,
            &masked_link_msg(9, "hier klicken", "https://phish.example/login"),
            false,
        )
        .await;

        assert_eq!(ops.deleted(), vec![9], "masked link must be removed");
        assert_eq!(strike_count(&store), 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_reserved_command_word_does_not_exempt_a_non_admin_from_moderation() {
        // The bypass: `/whitelist <spam+link>` used to return before the filters.
        let (store, path) = store_for("bypass");
        enable_link_filter(&store, 2);
        let ops = FakeOps::member();

        run(
            &ops,
            &store,
            &text_msg(11, "/whitelist kauf follower http://spam.example"),
            false,
        )
        .await;

        assert_eq!(
            ops.deleted(),
            vec![11],
            "the message must be moderated, not swallowed as a command"
        );
        assert_eq!(strike_count(&store), 1);
        // …and the non-admin must not have changed the config.
        let cfg = LinkFilterConfig::load_for_guild(&store, &tg_guild(CHAT));
        assert!(
            cfg.whitelist.is_empty(),
            "a non-admin must not edit the whitelist"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn an_edited_message_is_re_moderated_but_does_not_feed_the_flood_window() {
        let (store, path) = store_for("edit");
        let guild = tg_guild(CHAT);
        enable_link_filter(&store, 2);
        // Flood would trip at 2 messages; edits must not count toward it.
        FloodFilterConfig {
            enabled: true,
            guild_id: guild.clone(),
            msg_threshold: 2,
            channel_threshold: 0,
            ..Default::default()
        }
        .save_for_guild(&store, &guild)
        .unwrap();
        let ops = FakeOps::member();

        run(&ops, &store, &text_msg(21, "http://spam.example"), true).await;
        run(&ops, &store, &text_msg(22, "http://spam.example"), true).await;

        // Both edits were link-filtered…
        assert_eq!(ops.deleted(), vec![21, 22]);
        // …and none of them tripped flood (which would have bulk-deleted).
        assert!(
            !ops.calls()
                .iter()
                .any(|c| matches!(c, Call::DeleteMany(..))),
            "an editor must not trip their own burst rule: {:?}",
            ops.calls()
        );
        let _ = std::fs::remove_file(path);
    }

    // ─────────────── exemptions + fail-safe ───────────────

    #[tokio::test]
    async fn admins_are_never_moderated() {
        let (store, path) = store_for("admin");
        enable_link_filter(&store, 2);
        let ops = FakeOps::admin();

        run(&ops, &store, &text_msg(31, "http://spam.example"), false).await;

        assert!(
            ops.calls().is_empty(),
            "an admin's message is untouched: {:?}",
            ops.calls()
        );
        assert_eq!(strike_count(&store), 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_failed_admin_lookup_never_punishes_and_never_authorises() {
        let (store, path) = store_for("lookupfail");
        enable_link_filter(&store, 2);

        // Moderation fails SAFE: a rate-limited getChatMember must not get a
        // real admin deleted and struck.
        let ops = FakeOps::lookup_failed();
        run(&ops, &store, &text_msg(41, "http://spam.example"), false).await;
        assert!(
            ops.calls().is_empty(),
            "unknown status must not punish: {:?}",
            ops.calls()
        );
        assert_eq!(strike_count(&store), 0);

        // Authorisation fails CLOSED: the same unknown status must not let a
        // stranger reconfigure the filter.
        let ops2 = FakeOps::lookup_failed();
        run(
            &ops2,
            &store,
            &text_msg(42, "/whitelist add evil.example"),
            false,
        )
        .await;
        let cfg = LinkFilterConfig::load_for_guild(&store, &tg_guild(CHAT));
        assert!(
            cfg.whitelist.is_empty(),
            "unknown status must not authorise a config write"
        );
        let _ = std::fs::remove_file(path);
    }

    // ─────────────── flood + automod side effects ───────────────

    #[tokio::test]
    async fn a_flood_burst_is_bulk_deleted_and_muted() {
        let (store, path) = store_for("flood");
        let guild = tg_guild(CHAT);
        FloodFilterConfig {
            enabled: true,
            guild_id: guild.clone(),
            msg_threshold: 2,
            channel_threshold: 0,
            action: FloodAction::Jail,
            warn_user: true,
            ..Default::default()
        }
        .save_for_guild(&store, &guild)
        .unwrap();
        let ops = FakeOps::member();

        // The tracker lives in TgModState, so both messages need the same state.
        let state = TgModState::new();
        let cfg = BotConfig::default();
        handle_group_message(
            &ops,
            &state,
            &store,
            &cfg,
            &text_msg(51, "spam"),
            false,
            None,
        )
        .await;
        handle_group_message(
            &ops,
            &state,
            &store,
            &cfg,
            &text_msg(52, "spam"),
            false,
            None,
        )
        .await;

        let bulk: Vec<_> = ops
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::DeleteMany(_, ms) => Some(ms),
                _ => None,
            })
            .collect();
        assert_eq!(
            bulk,
            vec![vec![51, 52]],
            "the whole burst goes in ONE bulk delete"
        );
        assert_eq!(ops.muted(), vec![(USER, 0)]);
        assert_eq!(
            strike_count(&store),
            1,
            "a burst is one strike, not one per message"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn automod_warn_deletes_but_does_not_strike() {
        // A Warn must not silently pre-load the shared link-filter mute threshold.
        let (store, path) = store_for("warn");
        let guild = tg_guild(CHAT);
        AutomodConfig {
            enabled: true,
            guild_id: guild.clone(),
            blocklist: vec!["verboten".into()],
            action: AutomodAction::Warn,
            warn_user: true,
            ..Default::default()
        }
        .save_for_guild(&store, &guild)
        .unwrap();
        let ops = FakeOps::member();

        run(&ops, &store, &text_msg(61, "das ist verboten"), false).await;

        assert_eq!(ops.deleted(), vec![61], "warn still removes the message");
        assert!(ops.muted().is_empty(), "warn must not mute");
        assert_eq!(strike_count(&store), 0, "warn must NOT record a strike");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn automod_jail_does_strike_and_mute() {
        let (store, path) = store_for("automodjail");
        let guild = tg_guild(CHAT);
        AutomodConfig {
            enabled: true,
            guild_id: guild.clone(),
            blocklist: vec!["verboten".into()],
            action: AutomodAction::Jail,
            ..Default::default()
        }
        .save_for_guild(&store, &guild)
        .unwrap();
        let ops = FakeOps::member();

        run(&ops, &store, &text_msg(71, "das ist verboten"), false).await;

        assert_eq!(ops.deleted(), vec![71]);
        assert_eq!(ops.muted(), vec![(USER, 0)]);
        assert_eq!(strike_count(&store), 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn blocked_attachment_extension_is_deleted() {
        let (store, path) = store_for("attext");
        let guild = tg_guild(CHAT);
        AutomodConfig {
            enabled: true,
            guild_id: guild.clone(),
            block_extensions: vec!["exe".into()],
            action: AutomodAction::Delete,
            warn_user: false,
            ..Default::default()
        }
        .save_for_guild(&store, &guild)
        .unwrap();
        let ops = FakeOps::member();
        let msg = serde_json::json!({
            "message_id": 91,
            "chat": {"id": CHAT, "type": "supergroup"},
            "from": {"id": USER, "first_name": "Spammer"},
            "document": { "file_name": "payload.EXE", "file_size": 12 },
        });
        run(&ops, &store, &msg, false).await;
        assert_eq!(ops.deleted(), vec![91]);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn threat_url_deletes_and_logs_case() {
        let (store, path) = store_for("threat");
        let guild = tg_guild(CHAT);
        ThreatUrlsConfig {
            enabled: true,
            guild_id: guild.clone(),
            extra_blocklist: vec!["evil-phish.example".into()],
            discord_lookalike: false,
            steam_lookalike: false,
            count_strike: false,
            warn_user: false,
            log_case: true,
            ..Default::default()
        }
        .save_for_guild(&store, &guild)
        .unwrap();
        let ops = FakeOps::member();
        run(
            &ops,
            &store,
            &text_msg(92, "check https://evil-phish.example/login"),
            false,
        )
        .await;
        assert_eq!(ops.deleted(), vec![92]);
        let cases = store.list_cases_for_user(&guild, &USER.to_string(), 5);
        assert!(!cases.is_empty(), "threat should open a case note");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn service_senders_are_never_moderated() {
        let (store, path) = store_for("service");
        enable_link_filter(&store, 2);
        let ops = FakeOps::member();

        // A linked-channel auto-forward carrying a link.
        let fwd = serde_json::json!({
            "message_id": 81,
            "chat": {"id": CHAT, "type": "supergroup"},
            "from": {"id": TELEGRAM_SERVICE_UID, "first_name": "Telegram"},
            "is_automatic_forward": true,
            "text": "http://spam.example",
        });
        run(&ops, &store, &fwd, false).await;

        assert!(
            ops.calls().is_empty(),
            "channel forwards are not member spam"
        );
        assert_eq!(strike_count(&store), 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn kv_parsing() {
        let kv = parse_kv("enabled=true threshold=3 junk noval= =nokey");
        assert_eq!(kv.get("enabled").map(String::as_str), Some("true"));
        assert_eq!(kv.get("threshold").map(String::as_str), Some("3"));
        assert_eq!(kv.len(), 2);
        assert_eq!(parse_bool("ON"), Some(true));
        assert_eq!(parse_bool("0"), Some(false));
        assert_eq!(parse_bool("maybe"), None);
    }

    #[test]
    fn tg_guild_key_shape() {
        // Negative group ids keep the platform prefix; ':' keeps them clear of
        // the legacy-key migration (guard is key.contains(':')).
        assert_eq!(tg_guild(-1001234), "tg:-1001234");
        assert!(tg_guild(-1001234).contains(':'));
    }

    #[test]
    fn group_msg_parsing_text_caption_attachment() {
        let m = parse_group_msg(&serde_json::json!({
            "message_id": 7, "chat": {"id": -100, "type": "supergroup"},
            "from": {"id": 42, "first_name": "Ann"},
            "photo": [{}], "caption": "check https://spam.example now"
        }))
        .unwrap();
        assert!(m.has_attachment);
        assert_eq!(m.text, "check https://spam.example now");
        assert_eq!(m.chat_id, -100);
        assert_eq!(m.message_id, 7);
        // plain text message, no attachment
        let t = parse_group_msg(&serde_json::json!({
            "message_id": 8, "chat": {"id": -100}, "from": {"id": 42}, "text": "hi"
        }))
        .unwrap();
        assert!(!t.has_attachment);
        assert_eq!(t.text, "hi");
    }

    #[test]
    fn mod_command_routing() {
        assert!(is_mod_command("setfilter"));
        assert!(is_mod_command("modstatus"));
        assert!(is_mod_command("setthreat"));
        assert!(is_mod_command("watch"));
        assert!(!is_mod_command("balance"));
        assert!(!is_mod_command("help"));
        assert!(!is_mod_command("report")); // public, not admin-gated
    }

    #[test]
    fn attachment_files_from_document() {
        let m = parse_group_msg(&serde_json::json!({
            "message_id": 1, "chat": {"id": -1}, "from": {"id": 2},
            "document": { "file_name": "virus.exe", "file_size": 999 },
            "caption": "get this"
        }))
        .unwrap();
        assert!(m.has_attachment);
        assert_eq!(m.files, vec![("virus.exe".into(), 999)]);
        assert_eq!(m.text, "get this");
    }

    #[test]
    fn masked_text_link_urls_reach_the_link_scan() {
        // Visible text is innocuous; the real URL lives only in the entity.
        let m = parse_group_msg(&serde_json::json!({
            "message_id": 1, "chat": {"id": -100}, "from": {"id": 5},
            "text": "click here",
            "entities": [{"type": "text_link", "offset": 6, "length": 4, "url": "https://phish.example/login"}]
        }))
        .unwrap();
        assert_eq!(m.text, "click here");
        assert!(m.link_scan.contains("phish.example"), "{}", m.link_scan);
        assert!(!extract_link_hosts(&m.link_scan).is_empty());
        // and the same for a media caption
        let c = parse_group_msg(&serde_json::json!({
            "message_id": 2, "chat": {"id": -100}, "from": {"id": 5},
            "photo": [{}], "caption": "nice pic",
            "caption_entities": [{"type": "text_link", "url": "http://spam.example"}]
        }))
        .unwrap();
        assert!(c.link_scan.contains("spam.example"));
        // non-link entities (bold, mention) must not pollute the scan
        let b = parse_group_msg(&serde_json::json!({
            "message_id": 3, "chat": {"id": -100}, "from": {"id": 5},
            "text": "hello", "entities": [{"type": "bold", "offset": 0, "length": 5}]
        }))
        .unwrap();
        assert_eq!(b.link_scan, "hello");
    }

    #[test]
    fn unmoderatable_senders_are_skipped() {
        let anon_admin = serde_json::json!({"sender_chat": {"id": -100}, "from": {"id": 1}});
        assert!(is_unmoderatable_sender(&anon_admin));
        let auto_fwd = serde_json::json!({"is_automatic_forward": true, "from": {"id": 1}});
        assert!(is_unmoderatable_sender(&auto_fwd));
        let service = serde_json::json!({"from": {"id": 777000}});
        assert!(is_unmoderatable_sender(&service));
        let normal = serde_json::json!({"from": {"id": 42}, "text": "hi"});
        assert!(!is_unmoderatable_sender(&normal));
    }

    #[test]
    fn config_commands_roundtrip_via_store() {
        let dir = std::env::temp_dir().join(format!("tgmod-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("t.redb");
        let store = RedbStore::open(path.to_str().unwrap()).unwrap();
        let guild = tg_guild(-42);

        // enable + threshold, then verify persisted
        let r = run_mod_command(&store, &guild, "setfilter", "enabled=true threshold=2");
        assert!(r.starts_with('✅'), "{r}");
        let r = run_mod_command(&store, &guild, "whitelist", "add Example.COM");
        assert!(r.starts_with('✅'), "{r}");
        let cfg = LinkFilterConfig::load_for_guild(&store, &guild);
        assert!(cfg.enabled);
        assert_eq!(cfg.strike_threshold, 2);
        assert_eq!(cfg.whitelist, vec!["example.com".to_string()]);

        // invalid value is rejected by core validate() and NOT saved
        let r = run_mod_command(&store, &guild, "setflood", "enabled=true msg_window=999999");
        assert!(r.starts_with('❌'), "{r}");
        assert!(!FloodFilterConfig::load_for_guild(&store, &guild).enabled);

        // unknown action string is rejected up front
        let r = run_mod_command(&store, &guild, "setautomod", "action=nuke");
        assert!(r.contains("unknown action"));

        let _ = std::fs::remove_file(&path);
    }
}
