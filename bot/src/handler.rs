//! The serenity gateway event handler: the anti-ad link filter, the manual
//! jail-role watcher, escape-proof re-apply on rejoin, and the timed-jail
//! expiry sweep. Slash commands (runtime configuration) are added on top of
//! this in `commands.rs`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serenity::all::{
    AuditLogEntry, ChannelId, ChannelType, Context, CreateChannel, EditChannel, EditMember,
    EventHandler, GuildId, GuildMemberUpdateEvent, Interaction, Member, Message,
    PermissionOverwrite, PermissionOverwriteType, Permissions, Reaction, ReactionType, Ready,
    RoleId, User, UserId, VoiceState,
};
use serenity::async_trait;

use airforce_modbot_core::link_filter::offending_hosts;
use airforce_modbot_core::tickets::OPEN_EMOJI as TICKET_EMOJI;
use airforce_modbot_core::{
    find_threats, is_close_command, ActionTracker, AiModConfig, AntinukeConfig, AppealsConfig,
    AutomodAction, AutomodConfig, AutomodVerdict, CaseAction, CommunityInsightsConfig,
    CompiledBlocklist, CustomCommandsConfig, DestructiveAction, DuplicateTracker, FloodAction,
    FloodFilterConfig, FloodTracker, GateAction, JailConfig, JailStore, JoinTracker,
    LevelingConfig, LinkFilterConfig, MatchMode, ModConfig, RaidConfig, ReactionRolesConfig,
    StickyConfig, TempVoiceConfig, ThreatUrlsConfig, TicketsConfig, VerificationConfig,
    WatchlistConfig, WelcomeConfig, EVENT_ANTINUKE, EVENT_THREAT, EVENT_WATCH,
};

use crate::ai::AiClassifier;
use crate::config::BotConfig;
use crate::store::RedbStore;
use crate::{appeals, commands, jail, starboard_host, tickets};

/// Monotonic process clock in milliseconds, shared by the raid/anti-nuke
/// trackers (a steady local clock is all the sliding windows need).
fn monotonic_ms() -> u64 {
    static EPOCH: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    EPOCH.elapsed().as_millis() as u64
}

/// How many members are currently connected to `channel` in `guild`, read from
/// the gateway cache. serenity updates the cache before dispatching
/// `voice_state_update`, so the leaver is already excluded — a return of 0 means
/// the channel is truly empty and a temp channel can be torn down.
fn voice_member_count(ctx: &Context, guild_id: GuildId, channel: ChannelId) -> usize {
    ctx.cache
        .guild(guild_id)
        .map(|g| {
            g.voice_states
                .values()
                .filter(|vs| vs.channel_id == Some(channel))
                .count()
        })
        .unwrap_or(0)
}

/// Map a destructive audit-log action to the anti-nuke counter type (`None` =>
/// not a tracked destructive action, so it is ignored).
fn map_destructive(entry: &AuditLogEntry) -> Option<DestructiveAction> {
    use serenity::model::guild::audit_log::{Action, ChannelAction, MemberAction, RoleAction};
    // Only genuinely *destructive* privileged actions feed the burst counter.
    // Webhook-create is intentionally NOT counted: it deletes nothing, and wiring
    // up several logging/integration webhooks during normal server setup would
    // otherwise trip anti-nuke and strip a real admin (webhook *spam* is a content
    // problem the flood/automod filters handle, not a nuke).
    match entry.action {
        Action::Channel(ChannelAction::Delete) => Some(DestructiveAction::ChannelDelete),
        Action::Role(RoleAction::Delete) => Some(DestructiveAction::RoleDelete),
        Action::Member(MemberAction::BanAdd) => Some(DestructiveAction::Ban),
        Action::Member(MemberAction::Kick) => Some(DestructiveAction::Kick),
        _ => None,
    }
}

/// Cached compiled blocklist for a guild + the config fields it was built from,
/// so the (expensive) regex compilation runs only when an admin changes the
/// blocklist — never per message, which would be a CPU-DoS.
struct AutomodCacheEntry {
    blocklist: Vec<String>,
    match_mode: MatchMode,
    case_insensitive: bool,
    compiled: CompiledBlocklist,
}

pub struct Handler {
    pub store: Arc<RedbStore>,
    pub config: Arc<BotConfig>,
    /// Guards the expiry-sweep task so a gateway reconnect (another `ready`)
    /// doesn't spawn a second one.
    sweep_started: AtomicBool,
    /// Resolve-cache for the Discord-invite sub-filter (code → allowed verdict).
    invite_cache: crate::invite_filter::InviteCache,
    /// Live per-user sliding window for the cross-channel flood filter. In
    /// memory only (state, not config); locked solely for record/evaluate.
    flood_tracker: std::sync::Mutex<FloodTracker>,
    /// Live per-(guild,user) recent-message window for automod's duplicate rule.
    dup_tracker: std::sync::Mutex<DuplicateTracker>,
    /// Per-guild compiled-blocklist cache (rebuilt only when the config changes).
    automod_cache: std::sync::Mutex<HashMap<String, AutomodCacheEntry>>,
    /// Per-guild join-velocity window (raid detection).
    join_tracker: std::sync::Mutex<JoinTracker>,
    /// Per-(guild,actor) destructive-action window (anti-nuke).
    action_tracker: std::sync::Mutex<ActionTracker>,
    /// The bot's own user id (set on `ready`); anti-nuke never acts on it.
    bot_id: AtomicU64,
    /// The AI-moderation classifier (an api.airforce adapter), or `None` when no
    /// `AIRFORCE_API_KEY` is configured — then AI moderation is simply off.
    ai: Option<Arc<dyn AiClassifier>>,
    /// User-facing assistant skills, served in DMs (and by the Telegram loop).
    /// An empty registry keeps the historical behavior: DMs are ignored.
    skills: Arc<crate::skills::SkillRegistry>,
}

impl Handler {
    pub fn new(
        store: Arc<RedbStore>,
        config: Arc<BotConfig>,
        ai: Option<Arc<dyn AiClassifier>>,
        skills: Arc<crate::skills::SkillRegistry>,
    ) -> Self {
        Self {
            store,
            config,
            sweep_started: AtomicBool::new(false),
            invite_cache: crate::invite_filter::InviteCache::default(),
            flood_tracker: std::sync::Mutex::new(FloodTracker::new()),
            dup_tracker: std::sync::Mutex::new(DuplicateTracker::new()),
            automod_cache: std::sync::Mutex::new(HashMap::new()),
            join_tracker: std::sync::Mutex::new(JoinTracker::new()),
            action_tracker: std::sync::Mutex::new(ActionTracker::new()),
            bot_id: AtomicU64::new(0),
            ai,
            skills,
        }
    }

    /// Serve one DM through the skill registry. Never touches moderation state.
    async fn skill_dm(&self, ctx: &Context, message: &Message) {
        let text = message.content.trim();
        let (cmd, args) = crate::skills::split_command(text)
            .unwrap_or_else(|| ("help".to_string(), String::new()));
        let user_id = message.author.id.get().to_string();
        let chat_id = message.channel_id.get().to_string();
        let sctx = crate::skills::SkillCtx {
            platform: "discord",
            user_id: &user_id,
            chat_id: &chat_id,
            username: Some(&message.author.name),
        };
        let reply = match self.skills.dispatch(&cmd, &args, &sctx).await {
            Some(r) => r,
            None => self.skills.help_text(),
        };
        if let Err(e) = message.channel_id.say(&ctx.http, reply).await {
            eprintln!("⚠️ skills: DM reply failed: {e}");
        }
    }

    /// The anti-advertising link / invite filter — runs for every surviving
    /// human guild message. Returns `true` when the message was removed.
    async fn link_filter_check(&self, ctx: &Context, message: &Message) -> bool {
        let Some(msg_guild) = message.guild_id.map(|g| g.get().to_string()) else {
            return false;
        };
        let cfg = LinkFilterConfig::load_for_guild(&*self.store, &msg_guild);
        if !cfg.enabled {
            return false;
        }
        let channel_id = message.channel_id.get().to_string();
        if cfg.exempt_channel_ids.iter().any(|c| c == &channel_id) {
            return false;
        }
        let author_id = message.author.id.get().to_string();

        // Exemptions: bot owners (config), exempt roles, per-(user, channel).
        let is_owner = self.config.is_owner(&author_id);
        let has_exempt_role = message.member.as_ref().is_some_and(|m| {
            m.roles.iter().any(|r| {
                cfg.exempt_role_ids
                    .iter()
                    .any(|er| er == &r.get().to_string())
            })
        });
        let user_channel_exempt = cfg.is_user_channel_exempt(&author_id, &channel_id);
        if is_owner || has_exempt_role || user_channel_exempt {
            return false;
        }

        let threshold = cfg.threshold_for(&author_id);
        let offenders = offending_hosts(&message.content, &cfg.whitelist);
        // The Discord-invite sub-filter is independent of the host whitelist: a
        // server invite for any guild other than ours (or an allowlisted
        // partner) is advertising too, even when discord.gg is whitelisted.
        let offending_invite = if cfg.filter_invites {
            crate::invite_filter::first_offending_invite(
                ctx,
                &message.content,
                &cfg,
                &self.invite_cache,
            )
            .await
        } else {
            None
        };
        if offenders.is_empty() && offending_invite.is_none() {
            return false;
        }

        // 1) delete the offending message (needs Manage Messages).
        let _ = message.delete(&ctx.http).await;

        // 2) record the strike (atomic + decay-aware).
        let reason = match offending_invite.as_deref() {
            Some(form) if offenders.is_empty() => {
                format!("ad: non-whitelisted Discord invite {form}")
            }
            Some(form) => {
                format!("ad: links {} + Discord invite {form}", offenders.join(", "))
            }
            None => format!("ad link: {}", offenders.join(", ")),
        };
        let new_count = self
            .store
            .record_link_strike_in(
                &msg_guild,
                &author_id,
                &reason,
                Utc::now().timestamp(),
                cfg.decay_days,
            )
            .unwrap_or(0);
        println!("🔗 link-filter: removed message from {author_id} (strike {new_count}/{threshold}) — {reason}");

        // 3) private DM notice.
        if cfg.warn_user {
            if let Ok(dm) = message.author.create_dm_channel(&ctx.http).await {
                let hit = new_count >= threshold;
                let _ = dm
                    .say(
                        &ctx.http,
                        format!(
                            "🚫 Your message was removed — links to non-approved sites aren't allowed here. Strike {new_count}/{threshold}.{}",
                            if hit { " You have been restricted." } else { "" }
                        ),
                    )
                    .await;
            }
        }

        // 4) auto-jail at threshold: prefer the real jail; otherwise fall back to
        //    simply adding the link-filter's own jail role.
        if new_count >= threshold {
            if let Some(gid) = message.guild_id {
                let jailed = jail::try_jail(
                    ctx,
                    &self.store,
                    gid,
                    message.author.id,
                    "link filter: repeated non-whitelisted links",
                    "link-filter",
                )
                .await;
                if !jailed && !cfg.jail_role_id.is_empty() {
                    if let Ok(rid) = cfg.jail_role_id.parse::<u64>() {
                        match ctx
                            .http
                            .add_member_role(gid, message.author.id, RoleId::new(rid), Some("link-filter: strike threshold"))
                            .await
                        {
                            Ok(()) => println!("🔒 link-filter: added jail role {rid} to {author_id}"),
                            Err(e) => eprintln!(
                                "❌ link-filter: FAILED to add jail role {rid} to {author_id}: {e} — check Manage Roles + role hierarchy"
                            ),
                        }
                    }
                }
            }
        }
        true
    }
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        println!("✅ connected as {} ({})", ready.user.name, ready.user.id);
        self.bot_id.store(ready.user.id.get(), Ordering::Relaxed);

        // Register the admin slash commands. A `guild_id` in config.toml registers
        // to that one guild instantly (best for dev or a single server); leaving it
        // empty registers GLOBALLY so the bot works in every server it is in
        // (multi-guild — global propagation can take up to ~1h).
        match self.config.guild_id.parse::<u64>() {
            Ok(gid) => commands::register(&ctx, GuildId::new(gid), Some(self.store.as_ref())).await,
            Err(_) if self.config.guild_id.is_empty() => commands::register_global(&ctx).await,
            Err(_) => eprintln!(
                "⚠️ config guild_id `{}` is not a valid id — slash commands not registered",
                self.config.guild_id
            ),
        }

        // Per-feature config is per-guild now (each config command stamps its own
        // guild_id), so there is nothing to seed here. An existing single-guild DB
        // was migrated to guild-scoped keys at startup (see main.rs).

        // Plan 25 Phase B: re-apply per-guild bot nicknames from brand config.
        {
            let guild_ids: Vec<_> = ready.guilds.iter().map(|g| g.id).collect();
            let http = ctx.http.clone();
            let store = self.store.clone();
            tokio::spawn(async move {
                crate::brand::apply_all_cached_nicknames(&http, &store, guild_ids).await;
            });
        }

        // Spawn the timed-jail expiry sweep exactly once. Uses a Context cloned
        // from this event so it needs no separate token handling.
        if !self.sweep_started.swap(true, Ordering::SeqCst) {
            let store = self.store.clone();
            let sweep_ctx = ctx.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(60));
                loop {
                    interval.tick().await;
                    let now = Utc::now().timestamp();
                    for rec in store.jails_due_for_unjail(now) {
                        let gid = rec.guild_id.parse::<u64>().ok().map(GuildId::new);
                        let uid = rec.discord_user_id.parse::<u64>().ok().map(UserId::new);
                        if let (Some(g), Some(u)) = (gid, uid) {
                            if let Err(e) =
                                jail::unjail_member(&sweep_ctx, &store, g, u, "expiry").await
                            {
                                eprintln!("❌ expiry unjail {} failed: {e}", rec.discord_user_id);
                            }
                        }
                    }
                }
            });
        }
    }

    /// Admin slash commands (runtime configuration).
    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(cmd) = interaction {
            commands::dispatch(&ctx, &cmd, &self.store, &self.config).await;
        }
    }

    /// Re-apply the jail when a jailed user rejoins (escape-proofing). Needs the
    /// GUILD_MEMBERS privileged intent.
    async fn guild_member_addition(&self, ctx: Context, new_member: Member) {
        jail::reapply_if_jailed(&ctx, &self.store, new_member.guild_id, new_member.user.id).await;
        self.raid_check(&ctx, &new_member).await;
        self.apply_unverified_role(&ctx, &new_member).await;
        self.watchlist_alert(
            &ctx,
            &new_member.guild_id.get().to_string(),
            new_member.user.id,
            "join",
            None,
        )
        .await;
        self.welcome_member(&ctx, &new_member).await;
        self.log_member_event(&ctx, new_member.guild_id, &new_member.user, true)
            .await;
        self.track_activity_join_leave(
            &new_member.guild_id.get().to_string(),
            true,
            new_member.user.bot,
        );
        self.maybe_update_member_count_channel(&ctx, new_member.guild_id)
            .await;
    }

    /// Goodbye message when a member leaves. `member` may be `None` if it wasn't
    /// cached; the `user` is always present.
    async fn guild_member_removal(
        &self,
        ctx: Context,
        guild_id: GuildId,
        user: User,
        _member: Option<Member>,
    ) {
        let guild = guild_id.get().to_string();
        let cfg = WelcomeConfig::load_for_guild(&*self.store, &guild);
        let server = guild_id.name(&ctx.cache).unwrap_or_default();
        if let Some(text) = cfg.goodbye_text(&user.name, &server) {
            let chan = cfg.goodbye_channel_id.trim().parse::<u64>();
            if let Ok(id) = chan {
                let _ = ChannelId::new(id).say(&ctx.http, text).await;
            }
        }
        self.log_member_event(&ctx, guild_id, &user, false).await;
        self.track_activity_join_leave(&guild, false, user.bot);
        self.maybe_update_member_count_channel(&ctx, guild_id).await;
    }

    /// Temp voice ("join to create"): joining the configured hub voice channel
    /// spins up a personal voice channel and moves the member into it; the temp
    /// channel is deleted the moment it empties. Off unless a guild sets a hub.
    /// Needs GUILD_VOICE_STATES (non-privileged) + the Manage Channels / Move
    /// Members permissions.
    async fn voice_state_update(&self, ctx: Context, old: Option<VoiceState>, new: VoiceState) {
        let Some(guild_id) = new
            .guild_id
            .or_else(|| old.as_ref().and_then(|o| o.guild_id))
        else {
            return;
        };
        let guild = guild_id.get().to_string();
        // Plan 23: voice activity sessions (independent of temp-voice hub).
        self.track_activity_voice(&guild, old.as_ref(), &new);
        let cfg = TempVoiceConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled {
            return;
        }

        // A member left a channel (had one, and it isn't where they are now).
        // If it's one of ours and now empty, tear it down.
        let left = old
            .as_ref()
            .and_then(|o| o.channel_id)
            .filter(|c| Some(*c) != new.channel_id);
        if let Some(chan) = left {
            if self.store.is_temp_vc(&guild, chan.get())
                && voice_member_count(&ctx, guild_id, chan) == 0
            {
                let _ = chan.delete(&ctx.http).await;
                let _ = self.store.forget_temp_vc(&guild, chan.get());
            }
        }

        // A member joined the hub → create their room and move them in.
        if let Ok(hub) = cfg.hub_channel_id.trim().parse::<u64>() {
            if new.channel_id.map(|c| c.get()) == Some(hub) {
                self.spawn_temp_channel(&ctx, guild_id, &cfg, &new).await;
            }
        }
    }

    /// Anti-nuke: watch the audit log for destructive privileged actions and, when
    /// one actor crosses the threshold inside the window, strip their (non-managed)
    /// roles + alert — or just alert, in dry-run. Needs VIEW_AUDIT_LOG.
    async fn guild_audit_log_entry_create(
        &self,
        ctx: Context,
        entry: AuditLogEntry,
        guild_id: GuildId,
    ) {
        self.antinuke_check(&ctx, entry, guild_id).await;
    }

    /// Manual jail-role watcher: a moderator hand-assigning the jail role runs
    /// the real-jail snapshot/strip; hand-removing it restores the snapshot.
    /// `jail_member` writes the record before stripping and `unjail_member`
    /// clears it before restoring, so the self-induced GUILD_MEMBER_UPDATE
    /// matches neither branch — no loop, no snapshot-loss race.
    async fn guild_member_update(
        &self,
        ctx: Context,
        old: Option<Member>,
        _new: Option<Member>,
        event: GuildMemberUpdateEvent,
    ) {
        let guild_str = event.guild_id.get().to_string();
        let user_id = event.user.id;
        let uid = user_id.to_string();

        // Optional role-change lines in mod-log.
        if let Some(old_m) = old.as_ref() {
            let mc = ModConfig::load_for_guild(&*self.store, &guild_str);
            if mc.log_role_changes {
                if let Ok(chan) = mc.mod_log_channel_id.trim().parse::<u64>() {
                    let old_set: std::collections::HashSet<_> =
                        old_m.roles.iter().map(|r| r.get()).collect();
                    let new_set: std::collections::HashSet<_> =
                        event.roles.iter().map(|r| r.get()).collect();
                    let added: Vec<_> = new_set.difference(&old_set).copied().collect();
                    let removed: Vec<_> = old_set.difference(&new_set).copied().collect();
                    if !added.is_empty() || !removed.is_empty() {
                        let mut parts = Vec::new();
                        if !added.is_empty() {
                            parts.push(format!(
                                "added {}",
                                added
                                    .iter()
                                    .map(|id| format!("<@&{id}>"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ));
                        }
                        if !removed.is_empty() {
                            parts.push(format!(
                                "removed {}",
                                removed
                                    .iter()
                                    .map(|id| format!("<@&{id}>"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ));
                        }
                        let line = format!(
                            "🎭 **Roles** · {} ({uid}) · {}",
                            event.user.name,
                            parts.join(" · ")
                        );
                        let _ = ChannelId::new(chan).say(&ctx.http, line).await;
                    }
                }
            }
        }

        let cfg = JailConfig::load_for_guild(&*self.store, &guild_str);
        if !cfg.enabled {
            return;
        }
        let Some(jail_role) = cfg.jail_role_id.trim().parse::<u64>().ok().map(RoleId::new) else {
            return;
        };
        let has_jail_role = event.roles.contains(&jail_role);
        let already_jailed = self.store_has_jail(&guild_str, &uid);

        if has_jail_role && !already_jailed {
            if let Err(e) = jail::jail_member(
                &ctx,
                &self.store,
                event.guild_id,
                user_id,
                "jail role assigned manually",
                None,
                "manual-role",
            )
            .await
            {
                eprintln!("❌ manual-jail (role added) for {uid}: {e}");
            }
        } else if !has_jail_role && already_jailed {
            if let Err(e) =
                jail::unjail_member(&ctx, &self.store, event.guild_id, user_id, "manual-role").await
            {
                eprintln!("❌ manual-unjail (role removed) for {uid}: {e}");
            }
        }
    }

    async fn message_delete(
        &self,
        ctx: Context,
        channel_id: ChannelId,
        deleted_message_id: serenity::all::MessageId,
        guild_id: Option<GuildId>,
    ) {
        let Some(guild_id) = guild_id else { return };
        let guild = guild_id.get().to_string();
        let mc = ModConfig::load_for_guild(&*self.store, &guild);
        if !mc.log_message_deletes {
            return;
        }
        let Ok(chan) = mc.mod_log_channel_id.trim().parse::<u64>() else {
            return;
        };
        // Don't echo deletes that happen inside the mod-log itself.
        if channel_id.get() == chan {
            return;
        }
        // Prefer cache for author + content. Clone out of CacheRef before any await
        // (CacheRef is !Send).
        let line = {
            let cached = ctx.cache.message(channel_id, deleted_message_id);
            if let Some(m) = cached.as_ref() {
                let author = format!("{} ({})", m.author.name, m.author.id.get());
                let body = m.content.trim();
                let att_n = m.attachments.len();
                let snippet = if body.is_empty() {
                    if att_n == 0 {
                        "_(empty / embed only)_".to_string()
                    } else {
                        format!("_({att_n} attachment(s))_")
                    }
                } else {
                    let mut s = body.chars().take(400).collect::<String>();
                    if body.chars().count() > 400 {
                        s.push('…');
                    }
                    s
                };
                format!(
                    "🗑️ **Message deleted** · <#{}> · **{author}** · `{mid}`\n>>> {snippet}",
                    channel_id.get(),
                    mid = deleted_message_id.get()
                )
            } else {
                format!(
                    "🗑️ **Message deleted** · channel <#{ch}> · message `{mid}` _(not in cache)_",
                    ch = channel_id.get(),
                    mid = deleted_message_id.get()
                )
            }
        };
        let _ = ChannelId::new(chan).say(&ctx.http, line).await;
    }

    /// The anti-advertising link filter — runs for every human message in the
    /// configured guild.
    async fn message(&self, ctx: Context, message: Message) {
        if message.author.bot {
            return;
        }
        // Private messages are the assistant surface (skills) and never reach the
        // moderation pipeline. With no skills configured, DMs stay ignored as
        // before. Guild messages fall through unchanged.
        if message.guild_id.is_none() {
            if !self.skills.is_empty() {
                self.skill_dm(&ctx, &message).await;
            }
            return;
        }
        // Ticket close + temp-voice owner controls run before moderation (they're
        // intentional staff/owner actions in special channels).
        if self.ticket_close_maybe(&ctx, &message).await {
            return;
        }
        // Staff-only `!ticket status …` inside a ticket (queue enabled only). It
        // still passes every message-removal filter below and is handled at the
        // end. Watchlist alerts must still run even when the command is denied.
        let ticket_status_cmd = crate::ticket_queue::is_status_command(&self.store, &message);
        if !ticket_status_cmd {
            self.temp_vc_command(&ctx, &message).await;
        }
        if let Some(gid) = message.guild_id {
            self.watchlist_alert(
                &ctx,
                &gid.get().to_string(),
                message.author.id,
                "message",
                Some(message.channel_id),
            )
            .await;
        }
        if !ticket_status_cmd {
            // Sticky re-post after a human message (async, non-blocking for filters).
            self.sticky_refresh(&ctx, &message).await;
        }
        // Cross-channel flood / raid filter runs first (its own config + gates).
        // If it acted on this message, we're done.
        if self.flood_check(&ctx, &message).await {
            return;
        }
        // Content automod (blocklist/caps/mentions/emoji/zalgo/duplicate).
        if self.automod_check(&ctx, &message).await {
            return;
        }
        // Threat-URL intel (phishing / brand abuse) — before XP so bait earns nothing.
        if self.threat_url_check(&ctx, &message).await {
            return;
        }
        // AI moderation (context-aware; opt-in, gated by pre-filter + budget).
        if self.ai_check(&ctx, &message).await {
            return;
        }
        if !ticket_status_cmd {
            // Leveling: award XP for this surviving message (opt-in, never blocks).
            // Runs after the delete-filters so removed spam earns nothing.
            self.award_xp(&ctx, &message).await;
            // Community activity counters (Plan 23) — same survival path as XP.
            self.track_activity_message(&message);
            // Custom commands / auto-responder (opt-in, only ever posts a reply).
            self.custom_commands(&ctx, &message).await;
        }
        // Link / invite filter (deletes offending messages).
        if self.link_filter_check(&ctx, &message).await {
            return;
        }
        // Ticket queue: status commands and routing only see messages that every
        // enabled removal filter kept (no-op unless the queue is enabled).
        if ticket_status_cmd {
            crate::ticket_queue::on_command(&ctx, &self.store, &message).await;
            return;
        }
        crate::ticket_queue::on_reply(&ctx, &self.store, &message).await;
    }

    async fn reaction_add(&self, ctx: Context, reaction: Reaction) {
        self.handle_reaction(&ctx, &reaction, true).await;
    }

    async fn reaction_remove(&self, ctx: Context, reaction: Reaction) {
        self.handle_reaction(&ctx, &reaction, false).await;
    }
}

/// The Discord match key for a reaction emoji: the Unicode character itself, or a
/// custom emoji's id (stable across renames). Anything else yields an empty key
/// that matches nothing.
fn reaction_key(emoji: &ReactionType) -> String {
    match emoji {
        ReactionType::Unicode(s) => s.clone(),
        ReactionType::Custom { id, .. } => id.get().to_string(),
        _ => String::new(),
    }
}

impl Handler {
    fn store_has_jail(&self, guild_id: &str, uid: &str) -> bool {
        self.store.get_jail_in(guild_id, uid).is_some()
    }

    /// Staff watchlist: alert when a watched user joins or speaks (cooldown per user).
    async fn watchlist_alert(
        &self,
        ctx: &Context,
        guild: &str,
        user_id: UserId,
        kind: &str,
        channel: Option<ChannelId>,
    ) {
        let cfg = WatchlistConfig::load_for_guild(&*self.store, guild);
        let Some(entry) = cfg.entry(&user_id.get().to_string()) else {
            return;
        };
        if kind == "join" && !cfg.alert_on_join {
            return;
        }
        if kind == "message" && !cfg.alert_on_message {
            return;
        }
        // Cooldown 5 minutes per (guild, user, kind) to avoid spam.
        {
            use std::collections::HashMap;
            use std::sync::{Mutex, OnceLock};
            /// Last-fired timestamp per (guild, channel, kind) cooldown bucket.
            type CooldownMap = Mutex<HashMap<(String, u64, String), i64>>;
            static CD: OnceLock<CooldownMap> = OnceLock::new();
            let now = Utc::now().timestamp();
            let mut map = CD
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .unwrap();
            let key = (guild.to_string(), user_id.get(), kind.to_string());
            if let Some(until) = map.get(&key) {
                if *until > now {
                    return;
                }
            }
            map.insert(key, now + 300);
        }
        let reason = if entry.reason.is_empty() {
            "no reason".to_string()
        } else {
            entry.reason.clone()
        };
        let ch_txt = channel
            .map(|c| format!(" in <#{}>", c.get()))
            .unwrap_or_default();
        let line = format!(
            "👀 **Watchlist** · <@{uid}> (`{uid}`) · **{kind}**{ch_txt}\nReason: {reason}",
            uid = user_id.get()
        );
        if let Ok(chan) = cfg.alert_channel_id.trim().parse::<u64>() {
            let _ = ChannelId::new(chan).say(&ctx.http, &line).await;
        }
        crate::webhooks_out::emit(
            &self.store,
            guild,
            EVENT_WATCH,
            serde_json::json!({
                "user_id": user_id.get().to_string(),
                "kind": kind,
                "reason": reason,
                "channel_id": channel.map(|c| c.get().to_string()),
            }),
        );
    }

    /// Threat-URL intel: delete phishing / brand-abuse links even when link filter is off.
    /// Returns `true` when it handled (deleted) the message.
    async fn threat_url_check(&self, ctx: &Context, message: &Message) -> bool {
        let Some(msg_guild) = message.guild_id.map(|g| g.get().to_string()) else {
            return false;
        };
        let cfg = ThreatUrlsConfig::load_for_guild(&*self.store, &msg_guild);
        if !cfg.enabled {
            return false;
        }
        let channel_id = message.channel_id.get().to_string();
        if cfg.exempt_channel_ids.iter().any(|c| c == &channel_id) {
            return false;
        }
        let author_id = message.author.id.get().to_string();
        if self.config.is_owner(&author_id) {
            return false;
        }
        let has_exempt_role = message.member.as_ref().is_some_and(|m| {
            m.roles.iter().any(|r| {
                cfg.exempt_role_ids
                    .iter()
                    .any(|er| er == &r.get().to_string())
            })
        });
        if has_exempt_role {
            return false;
        }

        let hits = find_threats(&message.content, &cfg);
        if hits.is_empty() {
            return false;
        }
        let _ = message.delete(&ctx.http).await;
        let detail = hits
            .iter()
            .map(|(h, r)| format!("{h} ({})", r.label()))
            .collect::<Vec<_>>()
            .join(", ");
        println!("☠️ threat-url: removed message from {author_id} — {detail}");
        crate::webhooks_out::emit(
            &self.store,
            &msg_guild,
            EVENT_THREAT,
            serde_json::json!({
                "user_id": author_id,
                "detail": detail,
                "channel_id": channel_id,
            }),
        );

        if cfg.warn_user {
            if let Ok(dm) = message.author.create_dm_channel(&ctx.http).await {
                let _ = dm
                    .say(
                        &ctx.http,
                        "🚫 Your message was removed — it contained a link that looks like phishing or brand abuse.",
                    )
                    .await;
            }
        }

        let now = Utc::now().timestamp();
        if cfg.log_case {
            let id = self
                .store
                .add_case(
                    &msg_guild,
                    &author_id,
                    "AutoMod",
                    CaseAction::Note,
                    &format!("threat URL: {detail}"),
                    now,
                    None,
                )
                .unwrap_or(0);
            commands::post_modlog(
                ctx,
                &self.store,
                &msg_guild,
                id,
                CaseAction::Note,
                message.author.id,
                "AutoMod",
                &format!("threat URL: {detail}"),
                None,
            )
            .await;
        }

        if cfg.count_strike {
            let new_count = self
                .store
                .record_link_strike_in(
                    &msg_guild,
                    &author_id,
                    &format!("threat URL: {detail}"),
                    now,
                    cfg.decay_days,
                )
                .unwrap_or(0);
            if new_count >= cfg.strike_threshold {
                if let Some(gid) = message.guild_id {
                    let _ = jail::try_jail(
                        ctx,
                        &self.store,
                        gid,
                        message.author.id,
                        "threat URL: repeated phishing / brand-abuse links",
                        "threat-url",
                    )
                    .await;
                }
            }
        }
        true
    }

    /// Reaction roles + starboard + tickets + appeals + verification + helper thanks.
    async fn handle_reaction(&self, ctx: &Context, reaction: &Reaction, added: bool) {
        let Some(guild_id) = reaction.guild_id else {
            return;
        };
        let Some(user_id) = reaction.user_id else {
            return;
        };
        if user_id == ctx.cache.current_user().id {
            return;
        }
        let guild = guild_id.get().to_string();
        let key = reaction_key(&reaction.emoji);
        let msg_id = reaction.message_id.get().to_string();

        // Plan 23 helpers: thanks emoji on a helper's message in a thread.
        if added {
            self.try_helper_thanks_reaction(ctx, reaction, &guild, user_id, &key)
                .await;
        }

        // Tickets: 🎫 on the panel opens a private channel (add only).
        if added && key == TICKET_EMOJI {
            let tcfg = TicketsConfig::load_for_guild(&*self.store, &guild);
            if tcfg.is_panel_message(&msg_id) {
                let display = reaction
                    .member
                    .as_ref()
                    .map(|m| m.display_name().to_string())
                    .unwrap_or_else(|| user_id.get().to_string());
                // Roles from reaction payload, or fetch member when missing.
                let mut role_ids: Vec<String> = reaction
                    .member
                    .as_ref()
                    .map(|m| m.roles.iter().map(|r| r.get().to_string()).collect())
                    .unwrap_or_default();
                if role_ids.is_empty()
                    && (!tcfg.allowed_role_ids.is_empty() || !tcfg.priority_rules.is_empty())
                {
                    if let Ok(m) = guild_id.member(&ctx.http, user_id).await {
                        role_ids = m.roles.iter().map(|r| r.get().to_string()).collect();
                    }
                }
                tickets::open_ticket(
                    &ctx.http,
                    &self.store,
                    guild_id,
                    &tcfg,
                    user_id,
                    &display,
                    &role_ids,
                )
                .await;
                let _ = ctx
                    .http
                    .delete_reaction(
                        reaction.channel_id,
                        reaction.message_id,
                        user_id,
                        &reaction.emoji,
                    )
                    .await;
            }
        }

        // Appeals: 📝 on the appeals panel.
        if added {
            let acfg = AppealsConfig::load_for_guild(&*self.store, &guild);
            if acfg.matches_open_reaction(&msg_id, &key) {
                let display = reaction
                    .member
                    .as_ref()
                    .map(|m| m.display_name().to_string())
                    .unwrap_or_else(|| user_id.get().to_string());
                appeals::open_appeal(&ctx.http, &self.store, guild_id, &acfg, user_id, &display)
                    .await;
                let _ = ctx
                    .http
                    .delete_reaction(
                        reaction.channel_id,
                        reaction.message_id,
                        user_id,
                        &reaction.emoji,
                    )
                    .await;
            }
        }

        // Verification: grant verified role on panel reaction.
        {
            let vcfg = VerificationConfig::load_for_guild(&*self.store, &guild);
            if vcfg.matches_reaction(&msg_id, &key) {
                if let Ok(rid) = vcfg.verified_role_id.trim().parse::<u64>() {
                    if added {
                        let _ = ctx
                            .http
                            .add_member_role(
                                guild_id,
                                user_id,
                                RoleId::new(rid),
                                Some("member verified"),
                            )
                            .await;
                        if let Ok(urid) = vcfg.unverified_role_id.trim().parse::<u64>() {
                            let _ = ctx
                                .http
                                .remove_member_role(
                                    guild_id,
                                    user_id,
                                    RoleId::new(urid),
                                    Some("verified — remove unverified"),
                                )
                                .await;
                        }
                    } else if vcfg.strip_on_unreact {
                        let _ = ctx
                            .http
                            .remove_member_role(
                                guild_id,
                                user_id,
                                RoleId::new(rid),
                                Some("verification reaction removed"),
                            )
                            .await;
                    }
                }
            }
        }

        // Starboard (add + remove both recompute count).
        starboard_host::on_reaction(ctx, &self.store, reaction, &key).await;

        // Reaction roles.
        let cfg = ReactionRolesConfig::load_for_guild(&*self.store, &guild);
        if !cfg.watches_message(&msg_id) {
            return;
        }
        let Some(role_id) = cfg.role_for(&msg_id, &key) else {
            return;
        };
        let Ok(rid) = role_id.parse::<u64>() else {
            return;
        };
        let role = RoleId::new(rid);
        if added {
            let _ = ctx
                .http
                .add_member_role(guild_id, user_id, role, Some("reaction role"))
                .await;
        } else {
            let _ = ctx
                .http
                .remove_member_role(guild_id, user_id, role, Some("reaction role removed"))
                .await;
        }
    }

    /// `!close` inside an open ticket channel → delete + log.
    async fn ticket_close_maybe(&self, ctx: &Context, message: &Message) -> bool {
        let Some(guild_id) = message.guild_id else {
            return false;
        };
        if !is_close_command(&message.content) {
            return false;
        }
        let guild = guild_id.get().to_string();
        if self
            .store
            .ticket_opener(&guild, message.channel_id.get())
            .is_none()
        {
            return false;
        }
        let cfg = TicketsConfig::load_for_guild(&*self.store, &guild);
        tickets::close_ticket(
            &ctx.http,
            &self.store,
            &guild,
            message.channel_id,
            message.author.id,
            &cfg,
        )
        .await;
        true
    }

    /// Temp-voice owner controls. Owner of a temp VC they're currently in can:
    /// `!vc name <x>`, `!vc limit <n>`, `!vc lock`, `!vc unlock`.
    async fn temp_vc_command(&self, ctx: &Context, message: &Message) {
        let Some(guild_id) = message.guild_id else {
            return;
        };
        let content = message.content.trim();
        let Some(rest) = content
            .strip_prefix("!vc ")
            .or_else(|| content.strip_prefix("!vc\n"))
        else {
            if content == "!vc" {
                let _ = message
                    .channel_id
                    .say(&ctx.http, "Temp voice: `!vc name <n>` · `!vc limit <0-99>` · `!vc lock` · `!vc unlock`")
                    .await;
            }
            return;
        };
        let guild = guild_id.get().to_string();
        // Find a temp VC this author owns and is currently sitting in.
        let Some(vc) = ctx.cache.guild(guild_id).and_then(|g| {
            g.voice_states
                .get(&message.author.id)
                .and_then(|vs| vs.channel_id)
                .filter(|c| {
                    self.store.is_temp_vc(&guild, c.get())
                        && self.store.temp_vc_owner(&guild, c.get())
                            == Some(message.author.id.get())
                })
        }) else {
            let _ = message
                .channel_id
                .say(&ctx.http, "Join a temp voice channel you own first.")
                .await;
            return;
        };

        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim();
        match cmd.as_str() {
            "name" if !arg.is_empty() => {
                let name: String = arg.chars().take(100).collect();
                match vc.edit(&ctx.http, EditChannel::new().name(name)).await {
                    Ok(_) => {
                        let _ = message.channel_id.say(&ctx.http, "Channel renamed.").await;
                    }
                    Err(e) => {
                        let _ = message
                            .channel_id
                            .say(&ctx.http, format!("Rename failed: {e}"))
                            .await;
                    }
                }
            }
            "limit" => {
                let n: u32 = arg.parse().unwrap_or(999);
                if n > 99 {
                    let _ = message
                        .channel_id
                        .say(&ctx.http, "Limit must be 0–99 (0 = unlimited).")
                        .await;
                    return;
                }
                match vc.edit(&ctx.http, EditChannel::new().user_limit(n)).await {
                    Ok(_) => {
                        let _ = message
                            .channel_id
                            .say(&ctx.http, format!("User limit set to {n}."))
                            .await;
                    }
                    Err(e) => {
                        let _ = message
                            .channel_id
                            .say(&ctx.http, format!("Limit failed: {e}"))
                            .await;
                    }
                }
            }
            "lock" => {
                let overwrite = PermissionOverwrite {
                    allow: Permissions::empty(),
                    deny: Permissions::CONNECT,
                    kind: PermissionOverwriteType::Role(RoleId::new(guild_id.get())),
                };
                match vc.create_permission(&ctx.http, overwrite).await {
                    Ok(_) => {
                        let _ = message
                            .channel_id
                            .say(&ctx.http, "Channel locked (others can't join).")
                            .await;
                    }
                    Err(e) => {
                        let _ = message
                            .channel_id
                            .say(&ctx.http, format!("Lock failed: {e}"))
                            .await;
                    }
                }
            }
            "unlock" => {
                let overwrite = PermissionOverwrite {
                    allow: Permissions::empty(),
                    deny: Permissions::empty(),
                    kind: PermissionOverwriteType::Role(RoleId::new(guild_id.get())),
                };
                // Clear CONNECT deny by deleting the overwrite if possible; otherwise set empty.
                let _ = vc
                    .delete_permission(
                        &ctx.http,
                        PermissionOverwriteType::Role(RoleId::new(guild_id.get())),
                    )
                    .await;
                let _ = vc.create_permission(&ctx.http, overwrite).await;
                let _ = message.channel_id.say(&ctx.http, "Channel unlocked.").await;
            }
            _ => {
                let _ = message
                    .channel_id
                    .say(
                        &ctx.http,
                        "Usage: `!vc name <n>` · `!vc limit <0-99>` · `!vc lock` · `!vc unlock`",
                    )
                    .await;
            }
        }
    }

    /// Custom commands / auto-responder: if the message matches an admin-defined
    /// trigger, post the (placeholder-filled) response in the same channel. Opt-in
    /// per guild; never deletes or moderates.
    async fn custom_commands(&self, ctx: &Context, message: &Message) {
        let Some(guild_id) = message.guild_id else {
            return;
        };
        let guild = guild_id.get().to_string();
        let cfg = CustomCommandsConfig::load_for_guild(&*self.store, &guild);
        let Some(response) = cfg.match_message(&message.content) else {
            return;
        };
        let server = guild_id.name(&ctx.cache).unwrap_or_default();
        let mention = format!("<@{}>", message.author.id.get());
        let text = CustomCommandsConfig::render(response, &mention, &server);
        let _ = message.channel_id.say(&ctx.http, text).await;
    }

    /// Create a personal temp voice channel for the member described by `vs` and
    /// move them into it. Records it so it's torn down when it empties. Best-effort:
    /// a missing permission or a rate limit just leaves the member in the hub.
    async fn spawn_temp_channel(
        &self,
        ctx: &Context,
        guild_id: GuildId,
        cfg: &TempVoiceConfig,
        vs: &VoiceState,
    ) {
        let display = vs
            .member
            .as_ref()
            .map(|m| m.display_name().to_string())
            .unwrap_or_else(|| vs.user_id.get().to_string());
        let mut builder = CreateChannel::new(cfg.channel_name(&display)).kind(ChannelType::Voice);
        if let Ok(cat) = cfg.category_id.trim().parse::<u64>() {
            builder = builder.category(ChannelId::new(cat));
        }
        if cfg.user_limit > 0 {
            builder = builder.user_limit(cfg.user_limit);
        }
        match guild_id.create_channel(&ctx.http, builder).await {
            Ok(ch) => {
                let g = guild_id.get().to_string();
                let _ = self.store.remember_temp_vc(&g, ch.id.get());
                let _ = self
                    .store
                    .remember_temp_vc_owner(&g, ch.id.get(), vs.user_id.get());
                let _ = guild_id
                    .edit_member(
                        &ctx.http,
                        vs.user_id,
                        EditMember::new().voice_channel(ch.id),
                    )
                    .await;
            }
            Err(e) => eprintln!("temp-voice: could not create channel: {e}"),
        }
    }

    /// Re-post sticky content after a human message in a sticky channel.
    async fn sticky_refresh(&self, ctx: &Context, message: &Message) {
        let Some(guild_id) = message.guild_id else {
            return;
        };
        if message.author.bot {
            return;
        }
        let guild = guild_id.get().to_string();
        let mut cfg = StickyConfig::load_for_guild(&*self.store, &guild);
        let ch = message.channel_id.get().to_string();
        let Some(entry) = cfg.entry_for_channel(&ch).cloned() else {
            return;
        };
        // Delete previous sticky if we know it.
        if let Ok(mid) = entry.last_message_id.trim().parse::<u64>() {
            let _ = message
                .channel_id
                .delete_message(&ctx.http, serenity::all::MessageId::new(mid))
                .await;
        }
        match message
            .channel_id
            .say(&ctx.http, entry.content.trim())
            .await
        {
            Ok(m) => {
                if let Some(e) = cfg.entry_for_channel_mut(&ch) {
                    e.last_message_id = m.id.get().to_string();
                }
                let _ = cfg.save_for_guild(&*self.store, &guild);
            }
            Err(e) => eprintln!("⚠️ sticky repost failed in {guild}/#{ch}: {e}"),
        }
    }

    /// If verification is on and an unverified role is set, grant it on join.
    async fn apply_unverified_role(&self, ctx: &Context, member: &Member) {
        let guild = member.guild_id.get().to_string();
        let v = VerificationConfig::load_for_guild(&*self.store, &guild);
        if !v.enabled {
            return;
        }
        let Ok(rid) = v.unverified_role_id.trim().parse::<u64>() else {
            return;
        };
        let _ = ctx
            .http
            .add_member_role(
                member.guild_id,
                member.user.id,
                RoleId::new(rid),
                Some("verification: unverified on join"),
            )
            .await;
    }

    /// Optional join/leave lines in the mod-log channel (`ModConfig.log_joins` /
    /// `log_leaves`). Off by default so existing servers stay quiet.
    async fn log_member_event(&self, ctx: &Context, guild_id: GuildId, user: &User, joined: bool) {
        let guild = guild_id.get().to_string();
        let mc = ModConfig::load_for_guild(&*self.store, &guild);
        let want = if joined { mc.log_joins } else { mc.log_leaves };
        if !want {
            return;
        }
        let Ok(chan) = mc.mod_log_channel_id.trim().parse::<u64>() else {
            return;
        };
        let tag = format!("{} ({})", user.name, user.id.get());
        let line = if joined {
            format!("📥 **Join** · {tag}")
        } else {
            format!("📤 **Leave** · {tag}")
        };
        let _ = ChannelId::new(chan).say(&ctx.http, line).await;
    }

    /// Welcome a joining member: optional auto-roles, an in-channel welcome, and
    /// an optional DM. Opt-in per guild, off by default.
    async fn welcome_member(&self, ctx: &Context, member: &Member) {
        let guild_id = member.guild_id;
        let guild = guild_id.get().to_string();
        let cfg = WelcomeConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled {
            return;
        }
        let server = guild_id.name(&ctx.cache).unwrap_or_default();
        let mention = format!("<@{}>", member.user.id.get());

        // Auto-roles.
        for rid in cfg
            .autorole_ids
            .iter()
            .filter_map(|r| r.parse::<u64>().ok())
        {
            let _ = ctx
                .http
                .add_member_role(
                    guild_id,
                    member.user.id,
                    RoleId::new(rid),
                    Some("autorole on join"),
                )
                .await;
        }
        // In-channel welcome.
        if let Some(text) = cfg.welcome_text(&mention, &server) {
            if let Ok(id) = cfg.welcome_channel_id.trim().parse::<u64>() {
                let _ = ChannelId::new(id).say(&ctx.http, text).await;
            }
        }
        // DM the joiner.
        if let Some(text) = cfg.dm_text(&server) {
            if let Ok(dm) = member.user.create_dm_channel(&ctx.http).await {
                let _ = dm.say(&ctx.http, text).await;
            }
        }
    }

    /// Plan 23 helpers: thread owner reacts with thanks emoji on helper's message.
    async fn try_helper_thanks_reaction(
        &self,
        ctx: &Context,
        reaction: &Reaction,
        guild: &str,
        thanker: UserId,
        emoji_key: &str,
    ) {
        let cfg = CommunityInsightsConfig::load_for_guild(&*self.store, guild);
        if !cfg.enabled || !cfg.helpers_enabled || !cfg.is_thanks_emoji(emoji_key) {
            return;
        }
        let channel = match reaction.channel_id.to_channel(&ctx.http).await {
            Ok(c) => c,
            Err(_) => return,
        };
        let Some(gc) = channel.guild() else { return };
        let is_thread = matches!(
            gc.kind,
            ChannelType::PublicThread | ChannelType::PrivateThread | ChannelType::NewsThread
        );
        if cfg.helpers_threads_only && !is_thread {
            return;
        }
        // Thread owner (or staff with Manage Guild) may thank.
        let owner_ok = gc.owner_id == Some(thanker);
        let staff_ok = reaction.member.as_ref().is_some_and(|m| {
            m.permissions
                .map(|p| p.manage_guild() || p.administrator())
                .unwrap_or(false)
        });
        if !owner_ok && !staff_ok {
            return;
        }
        let msg = match reaction.message(&ctx.http).await {
            Ok(m) => m,
            Err(_) => return,
        };
        if msg.author.bot {
            return;
        }
        let helper = msg.author.id.get().to_string();
        let thanker_s = thanker.get().to_string();
        // Prefer thread id for dedup; fall back to message id for non-thread staff thanks.
        let thread_key = if is_thread {
            reaction.channel_id.get().to_string()
        } else {
            format!("msg:{}", reaction.message_id.get())
        };
        let now = Utc::now().timestamp();
        let Ok(Some(given)) =
            self.store
                .record_helper_thanks(guild, &thread_key, &helper, &thanker_s, now)
        else {
            return;
        };
        // Optional role rewards for the helper.
        for r in cfg.helper_roles_for(given) {
            if let Ok(rid) = r.role_id.trim().parse::<u64>() {
                let _ = ctx
                    .http
                    .add_member_role(
                        reaction.guild_id.unwrap(),
                        msg.author.id,
                        RoleId::new(rid),
                        Some("helper score reward"),
                    )
                    .await;
            }
        }
        let _ = reaction
            .channel_id
            .say(
                &ctx.http,
                format!("🙏 Thanks recorded for <@{helper}> (**{given}** helps)."),
            )
            .await;
    }

    /// Plan 23: count a surviving message toward community activity (daily buckets).
    fn track_activity_message(&self, message: &Message) {
        if message.author.bot {
            return;
        }
        let Some(guild_id) = message.guild_id else {
            return;
        };
        let guild = guild_id.get().to_string();
        let cfg = CommunityInsightsConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled || !cfg.track_messages {
            return;
        }
        let channel = message.channel_id.get().to_string();
        if cfg.is_channel_ignored(&channel) {
            return;
        }
        if let Some(m) = &message.member {
            let role_ids: Vec<String> = m.roles.iter().map(|r| r.get().to_string()).collect();
            if cfg.is_role_ignored(role_ids.iter().map(|s| s.as_str())) {
                return;
            }
        }
        let user = message.author.id.get().to_string();
        if self.store.get_activity_privacy(&guild, &user).no_messages {
            return;
        }
        let day = crate::store::RedbStore::activity_day_utc(Utc::now().timestamp());
        let _ = self
            .store
            .bump_activity_message(&guild, &day, &user, &channel);
    }

    /// Plan 23: human join/leave day counters.
    fn track_activity_join_leave(&self, guild: &str, is_join: bool, is_bot: bool) {
        if is_bot {
            return;
        }
        let cfg = CommunityInsightsConfig::load_for_guild(&*self.store, guild);
        if !cfg.enabled || !cfg.track_joins {
            return;
        }
        let day = crate::store::RedbStore::activity_day_utc(Utc::now().timestamp());
        let _ = self.store.bump_activity_join_leave(guild, &day, is_join);
    }

    /// Plan 23: open/close voice sessions for activity hours.
    fn track_activity_voice(&self, guild: &str, old: Option<&VoiceState>, new: &VoiceState) {
        let cfg = CommunityInsightsConfig::load_for_guild(&*self.store, guild);
        if !cfg.enabled || !cfg.track_voice {
            return;
        }
        let user = new.user_id.get().to_string();
        // Skip bots when we can tell from cache later; user_id alone — if bot,
        // still cheap; privacy opt-out checked here.
        if self.store.get_activity_privacy(guild, &user).no_voice {
            return;
        }
        let now = Utc::now().timestamp();
        let old_ch = old.and_then(|o| o.channel_id);
        let new_ch = new.channel_id;
        match (old_ch, new_ch) {
            (None, Some(ch)) => {
                let _ = self
                    .store
                    .voice_session_join(guild, &user, &ch.get().to_string(), now);
            }
            (Some(_), None) => {
                if let Ok(secs) = self.store.voice_session_leave(guild, &user, now, 6 * 3600) {
                    self.award_voice_xp(guild, &user, secs, now);
                }
            }
            (Some(a), Some(b)) if a != b => {
                if let Ok(secs) = self.store.voice_session_leave(guild, &user, now, 6 * 3600) {
                    self.award_voice_xp(guild, &user, secs, now);
                }
                let _ = self
                    .store
                    .voice_session_join(guild, &user, &b.get().to_string(), now);
            }
            _ => {}
        }
    }

    /// Plan 23 Phase 4: optional XP from voice session length.
    fn award_voice_xp(&self, guild: &str, user: &str, seconds: u64, now: i64) {
        if seconds < 60 {
            return;
        }
        let cfg = LevelingConfig::load_for_guild(&*self.store, guild);
        if !cfg.enabled || !cfg.voice_xp_enabled {
            return;
        }
        let amount = cfg.voice_xp_for_seconds(seconds);
        if amount == 0 {
            return;
        }
        let _ = self
            .store
            .add_xp_in(guild, user, user, amount, now, cfg.cooldown_secs);
    }

    /// Rename configured member-count channel (rate-limited lightly via name check).
    async fn maybe_update_member_count_channel(&self, ctx: &Context, guild_id: GuildId) {
        let guild = guild_id.get().to_string();
        let cfg = CommunityInsightsConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled {
            return;
        }
        let chan_s = cfg.member_count_channel_id.trim();
        if chan_s.is_empty() {
            return;
        }
        let Ok(cid) = chan_s.parse::<u64>() else {
            return;
        };
        let humans = guild_id
            .to_guild_cached(&ctx.cache)
            .map(|g| g.members.values().filter(|m| !m.user.bot).count())
            .unwrap_or(0);
        let name = format!("Members: {humans}");
        let ch = ChannelId::new(cid);
        if let Ok(channel) = ch.to_channel(&ctx.http).await {
            let current = channel
                .guild()
                .map(|gc| gc.name.clone())
                .unwrap_or_default();
            if current == name {
                return;
            }
        }
        let _ = ch.edit(&ctx.http, EditChannel::new().name(name)).await;
    }

    /// Leveling: grant XP for one surviving guild message, then (only on a
    /// level-up) announce and apply reward roles. Opt-in per guild, off by
    /// default; it never deletes or blocks — it only ever adds.
    async fn award_xp(&self, ctx: &Context, message: &Message) {
        let Some(guild_id) = message.guild_id else {
            return;
        };
        let guild = guild_id.get().to_string();
        let cfg = LevelingConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled {
            return;
        }
        let channel = message.channel_id.get().to_string();
        if cfg.is_channel_exempt(&channel) {
            return;
        }
        if let Some(m) = &message.member {
            let role_ids: Vec<String> = m.roles.iter().map(|r| r.get().to_string()).collect();
            if cfg.is_role_exempt(role_ids.iter().map(|s| s.as_str())) {
                return;
            }
        }
        let author = message.author.id.get().to_string();
        let base = {
            use rand::Rng;
            rand::thread_rng().gen_range(cfg.xp_min..=cfg.xp_max)
        };
        let amount = cfg.apply_multiplier(base).max(1);
        let gain = match self.store.add_xp_in(
            &guild,
            &author,
            &message.author.name,
            amount,
            Utc::now().timestamp(),
            cfg.cooldown_secs,
        ) {
            Ok(Some(g)) => g,
            _ => return, // still cooling down, or a write error — silent by design
        };
        if !gain.leveled_up {
            return;
        }

        // Level-up announcement.
        if cfg.announce_level_up {
            let text = cfg.render_announcement(&format!("<@{author}>"), gain.new_level);
            let chan = cfg
                .announce_channel_id
                .trim()
                .parse::<u64>()
                .map(ChannelId::new)
                .unwrap_or(message.channel_id);
            let _ = chan.say(&ctx.http, text).await;
        }

        // Reward roles (Discord only — Telegram has no roles).
        let earned = cfg.rewards_up_to(gain.new_level);
        if earned.is_empty() {
            return;
        }
        let keep: std::collections::HashSet<u64> = earned
            .iter()
            .filter_map(|r| r.role_id.parse().ok())
            .collect();
        for rid in &keep {
            let _ = ctx
                .http
                .add_member_role(
                    guild_id,
                    message.author.id,
                    RoleId::new(*rid),
                    Some("level reward"),
                )
                .await;
        }
        // Non-stacking: strip any lower reward roles the member should no longer wear.
        if !cfg.stack_rewards {
            for r in &cfg.role_rewards {
                if let Ok(rid) = r.role_id.parse::<u64>() {
                    if !keep.contains(&rid) {
                        let _ = ctx
                            .http
                            .remove_member_role(
                                guild_id,
                                message.author.id,
                                RoleId::new(rid),
                                Some("level reward superseded"),
                            )
                            .await;
                    }
                }
            }
        }
    }

    /// Post a plain alert to the configured mod-log channel (no-op if unset).
    async fn alert(&self, ctx: &Context, guild: &str, text: &str) {
        let mc = ModConfig::load_for_guild(&*self.store, guild);
        if let Ok(chan) = mc.mod_log_channel_id.parse::<u64>() {
            let _ = ChannelId::new(chan).say(&ctx.http, text).await;
        }
    }

    /// Join-raid defense: screen each new member (account age / avatar) and track
    /// join velocity. A burst latches a server lockdown (every join then gets
    /// `gate_action`); a member that fails the gate or arrives during a lockdown
    /// is kicked / banned / quarantined, with a case + mod-log entry.
    async fn raid_check(&self, ctx: &Context, member: &Member) {
        let guild = member.guild_id.get().to_string();
        let cfg = RaidConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled {
            return;
        }
        let now = Utc::now().timestamp();
        let age_secs = now - member.user.id.created_at().unix_timestamp();
        let has_avatar = member.user.avatar.is_some();

        // Join velocity → latch lockdown on a burst.
        let raid = {
            let mut t = self.join_tracker.lock().unwrap();
            t.record_join(
                &guild,
                monotonic_ms(),
                cfg.join_threshold,
                cfg.join_window_secs,
            )
        };
        let mut lockdown = cfg.lockdown_active;
        if raid && !cfg.lockdown_active {
            let mut latched = cfg.clone();
            latched.lockdown_active = true;
            let _ = latched.save_for_guild(&*self.store, &guild);
            lockdown = true;
            self.alert(ctx, &guild, &format!(
                "🚨 **Raid lockdown engaged** — {}+ joins in {}s. Every new join is now met with `{:?}`. Lift with `/lockdown off`.",
                cfg.join_threshold, cfg.join_window_secs, cfg.gate_action
            )).await;
        }

        // Act when locked down, otherwise when the member fails the join gate.
        let action = if lockdown {
            Some(cfg.gate_action)
        } else {
            cfg.screen_join(age_secs, has_avatar)
        };
        let Some(act) = action else {
            return;
        };
        let reason = if lockdown {
            "raid lockdown"
        } else {
            "join gate (account age / avatar)"
        };
        let uid = member.user.id;
        // Enforce, then log — but only write the case + mod-log entry if the
        // Discord action actually SUCCEEDED. Logging a "kicked/banned/jailed" case
        // for an enforcement that failed would fill the mod-log with phantom
        // actions exactly when admins triage a raid (the same reason the warn
        // escalation calls jail_member directly instead of try_jail).
        let outcome: Result<CaseAction, String> = match act {
            GateAction::Kick => member
                .guild_id
                .kick_with_reason(&ctx.http, uid, reason)
                .await
                .map(|_| CaseAction::Kick)
                .map_err(|e| e.to_string()),
            GateAction::Ban => member
                .guild_id
                .ban_with_reason(&ctx.http, uid, 0, reason)
                .await
                .map(|_| CaseAction::Ban)
                .map_err(|e| e.to_string()),
            GateAction::Quarantine => {
                jail::jail_member(ctx, &self.store, member.guild_id, uid, reason, None, "raid")
                    .await
                    .map(|_| CaseAction::Jail)
            }
        };
        let case_action = match outcome {
            Ok(a) => a,
            Err(e) => {
                eprintln!("❌ raid gate: failed to {act:?} {uid}: {e}");
                return;
            }
        };
        let detail = format!("raid: {reason}");
        let id = self
            .store
            .add_case(
                &guild,
                &uid.get().to_string(),
                "AutoMod",
                case_action,
                &detail,
                now,
                None,
            )
            .unwrap_or(0);
        commands::post_modlog(
            ctx,
            &self.store,
            &guild,
            id,
            case_action,
            uid,
            "AutoMod",
            &detail,
            None,
        )
        .await;
    }

    /// Anti-nuke core (called from the audit-log event): count one actor's
    /// destructive actions and, on a trip, strip their non-managed roles + alert
    /// (or alert only, in dry-run). The bot itself, the guild owner, and trusted
    /// actors never trip.
    async fn antinuke_check(&self, ctx: &Context, entry: AuditLogEntry, guild_id: GuildId) {
        let guild = guild_id.get().to_string();
        let cfg = AntinukeConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled || cfg.max_actions == 0 {
            return;
        }
        let Some(kind) = map_destructive(&entry) else {
            return;
        };
        let actor = entry.user_id;
        let actor_s = actor.get().to_string();
        if actor.get() == self.bot_id.load(Ordering::Relaxed) || cfg.is_trusted(&actor_s) {
            return;
        }
        let tripped = {
            let mut t = self.action_tracker.lock().unwrap();
            t.record_action(
                &format!("{guild}:{actor_s}"),
                monotonic_ms(),
                cfg.max_actions,
                cfg.window_secs,
            )
        };
        if !tripped {
            return;
        }
        let now = Utc::now().timestamp();
        let detail = format!(
            "anti-nuke: {}+ destructive actions (last: {}) in {}s",
            cfg.max_actions,
            kind.label(),
            cfg.window_secs
        );

        // The guild owner is ALWAYS exempt. Resolve the owner fail-CLOSED: if we
        // cannot determine who it is, take NO action — a missed nuke is
        // recoverable, but stripping the legitimate owner is catastrophic. Try the
        // cache first (no network, and it stays populated even while the HTTP API
        // is rate-limited by the very flood a nuke produces); fall back to HTTP.
        let cached_owner = guild_id.to_guild_cached(&ctx.cache).map(|g| g.owner_id);
        let owner_id = match cached_owner {
            Some(id) => Some(id),
            None => guild_id
                .to_partial_guild(&ctx.http)
                .await
                .map(|g| g.owner_id)
                .ok(),
        };
        let Some(owner_id) = owner_id else {
            eprintln!("⚠️ anti-nuke: could not resolve owner of guild {guild} — refusing to strip {actor_s} (fail-closed)");
            self.alert(ctx, &guild, &format!("⚠️ **Anti-nuke** detected <@{actor_s}> ({detail}) but could NOT verify the guild owner — taking no action to avoid stripping the owner by mistake. Investigate manually.")).await;
            return;
        };
        if owner_id == actor {
            return;
        }

        if cfg.dry_run {
            self.alert(
                ctx,
                &guild,
                &format!("🚨 **[DRY-RUN]** anti-nuke would strip <@{actor_s}> — {detail}"),
            )
            .await;
            return;
        }

        // Strip the rogue actor's roles, preserving managed ones (Discord rejects
        // the edit otherwise — same constraint as the jail). Resolve the role set
        // fail-CLOSED: on a fetch error do NOT fall back to an empty keep-set —
        // that would try to remove ALL roles (incl. managed) and Discord rejects
        // the whole edit, so the strip would silently no-op. Alert + skip the
        // strip instead; the detection is still logged as a case below.
        match (
            guild_id.member(&ctx.http, actor).await,
            guild_id.roles(&ctx.http).await,
        ) {
            (Ok(member), Ok(roles)) => {
                let keep: Vec<RoleId> = member
                    .roles
                    .iter()
                    .filter(|r| roles.get(r).is_some_and(|role| role.managed))
                    .copied()
                    .collect();
                match guild_id
                    .edit_member(&ctx.http, actor, EditMember::new().roles(keep).audit_log_reason("anti-nuke"))
                    .await
                {
                    Ok(_) => self.alert(ctx, &guild, &format!("🚨 **Anti-nuke triggered** — stripped <@{actor_s}>'s roles. {detail}")).await,
                    Err(e) => {
                        eprintln!("❌ anti-nuke: failed to strip {actor_s}: {e}");
                        self.alert(ctx, &guild, &format!("🚨 **Anti-nuke** detected <@{actor_s}> ({detail}) but FAILED to strip roles ({e}) — check the bot's role hierarchy.")).await;
                    }
                }
            }
            _ => {
                eprintln!("❌ anti-nuke: could not resolve {actor_s}'s roles — not stripping (fail-closed)");
                self.alert(ctx, &guild, &format!("🚨 **Anti-nuke** detected <@{actor_s}> ({detail}) but could NOT resolve their roles to strip safely — manual intervention needed.")).await;
            }
        }
        let id = self
            .store
            .add_case(
                &guild,
                &actor_s,
                "AutoMod",
                CaseAction::Note,
                &detail,
                now,
                None,
            )
            .unwrap_or(0);
        commands::post_modlog(
            ctx,
            &self.store,
            &guild,
            id,
            CaseAction::Note,
            actor,
            "AutoMod",
            &detail,
            None,
        )
        .await;
        crate::webhooks_out::emit(
            &self.store,
            &guild,
            EVENT_ANTINUKE,
            serde_json::json!({
                "actor_id": actor_s,
                "detail": detail,
                "case_id": id,
                "dry_run": false,
            }),
        );

        // Point operators at the pre-nuke structure snapshot if one exists
        // (never capture here — post-trip state is already damaged).
        if let Some(snap) = self.store.get_structure_snapshot(&guild) {
            self.alert(
                ctx,
                &guild,
                &format!(
                    "💾 Structure snapshot available ({} roles, {} channels, taken <t:{}:R>). Restore missing channels/roles from the dashboard → Settings → Structure recovery.",
                    snap.role_count(),
                    snap.channel_count(),
                    snap.taken_unix
                ),
            )
            .await;
        } else if cfg.auto_snapshot {
            self.alert(
                ctx,
                &guild,
                "⚠️ Anti-nuke auto_snapshot is on but no structure snapshot was stored yet — take one from the dashboard after cleanup.",
            )
            .await;
        }
    }

    /// Content automod: scans message text for the configured rules (blocklist /
    /// caps / mentions / emoji / zalgo + duplicate-in-a-window) and, on a trip,
    /// deletes the message and applies the configured action (warn / delete /
    /// timeout / jail) with a shared strike, a numbered case, and a mod-log entry.
    /// Returns `true` when it handled the message.
    async fn automod_check(&self, ctx: &Context, message: &Message) -> bool {
        let Some(msg_guild) = message.guild_id.map(|g| g.get().to_string()) else {
            return false;
        };
        let cfg = AutomodConfig::load_for_guild(&*self.store, &msg_guild);
        if !cfg.enabled {
            return false;
        }
        let channel_id = message.channel_id.get().to_string();
        if cfg.exempt_channel_ids.iter().any(|c| c == &channel_id) {
            return false;
        }
        let author_id = message.author.id.get().to_string();
        let is_owner = self.config.is_owner(&author_id);
        let has_exempt_role = message.member.as_ref().is_some_and(|m| {
            m.roles.iter().any(|r| {
                cfg.exempt_role_ids
                    .iter()
                    .any(|er| er == &r.get().to_string())
            })
        });
        if is_owner || has_exempt_role || cfg.is_user_channel_exempt(&author_id, &channel_id) {
            return false;
        }

        // Attachments first (independent of text), then content rules.
        let files: Vec<(String, u64)> = message
            .attachments
            .iter()
            .map(|a| (a.filename.clone(), a.size as u64))
            .collect();
        let mut verdict = cfg.evaluate_attachments(&files);
        // Stateless text rules (CACHED compiled blocklist — rebuilt only when
        // this guild's blocklist/mode/case config changes), then duplicates.
        if verdict.is_none() {
            verdict = {
                let mut cache = self.automod_cache.lock().unwrap();
                let stale = cache.get(&msg_guild).is_none_or(|e| {
                    e.blocklist != cfg.blocklist
                        || e.match_mode != cfg.match_mode
                        || e.case_insensitive != cfg.case_insensitive
                });
                if stale {
                    cache.insert(
                        msg_guild.clone(),
                        AutomodCacheEntry {
                            blocklist: cfg.blocklist.clone(),
                            match_mode: cfg.match_mode,
                            case_insensitive: cfg.case_insensitive,
                            compiled: CompiledBlocklist::build(&cfg),
                        },
                    );
                }
                cfg.evaluate(&message.content, &cache.get(&msg_guild).unwrap().compiled)
            };
        }
        if verdict.is_none() && cfg.duplicate_threshold >= 2 {
            let now_ms = {
                static EPOCH: std::sync::LazyLock<std::time::Instant> =
                    std::sync::LazyLock::new(std::time::Instant::now);
                EPOCH.elapsed().as_millis() as u64
            };
            let key = format!("{msg_guild}:{author_id}");
            let tripped = {
                let mut t = self.dup_tracker.lock().unwrap();
                t.record_and_check(
                    &key,
                    &message.content,
                    now_ms,
                    cfg.duplicate_threshold,
                    cfg.duplicate_window_secs,
                )
            };
            if tripped {
                verdict = Some(AutomodVerdict {
                    rule: "duplicate",
                    reason: format!(
                        "{}x duplicate in {}s",
                        cfg.duplicate_threshold, cfg.duplicate_window_secs
                    ),
                });
            }
        }
        let Some(v) = verdict else {
            return false;
        };

        self.apply_content_action(
            ctx,
            message,
            &msg_guild,
            cfg.action,
            cfg.timeout_minutes,
            cfg.warn_user,
            "automod",
            "AutoMod",
            v.rule,
            &v.reason,
        )
        .await;
        true
    }

    /// Apply a content-moderation outcome to a message: delete it, strike (per
    /// action), apply the Discord action (timeout / jail), record a numbered case
    /// with a mod-log entry, and DM the user. Shared by content automod and AI
    /// moderation so both feed the **identical** action path. `tag` is the
    /// lowercase label used in the strike reason / audit / DM (`"automod"` or
    /// `"ai-mod"`); `mod_id` is the case author shown in the log (`"AutoMod"` or
    /// `"AI-Mod"`); `rule` and `detail` describe what fired.
    #[allow(clippy::too_many_arguments)]
    async fn apply_content_action(
        &self,
        ctx: &Context,
        message: &Message,
        guild: &str,
        action: AutomodAction,
        timeout_minutes: u32,
        warn_user: bool,
        tag: &str,
        mod_id: &str,
        rule: &str,
        detail: &str,
    ) {
        let author_id = message.author.id.get().to_string();

        // 1) delete the offending message.
        let _ = message.delete(&ctx.http).await;

        let now = Utc::now().timestamp();
        let reason = format!("{tag} [{rule}]: {detail}");
        let (case_action, duration_secs, strike) = match action {
            AutomodAction::Warn => (CaseAction::Warn, None, false),
            AutomodAction::Delete => (CaseAction::Warn, None, true),
            AutomodAction::Timeout => (
                CaseAction::Timeout,
                Some(timeout_minutes.clamp(1, 40_320) as u64 * 60),
                true,
            ),
            AutomodAction::Jail => (CaseAction::Jail, None, true),
        };

        // 2) strike (shared with the link/flood quarantine system).
        if strike {
            let _ = self
                .store
                .record_link_strike_in(guild, &author_id, &reason, now, 0);
        }

        // 3) apply the Discord action.
        if let Some(gid) = message.guild_id {
            match action {
                AutomodAction::Timeout => {
                    let mins = timeout_minutes.clamp(1, 40_320);
                    if let Ok(ts) =
                        serenity::all::Timestamp::from_unix_timestamp(now + mins as i64 * 60)
                    {
                        if let Err(e) = gid
                            .edit_member(
                                &ctx.http,
                                message.author.id,
                                serenity::all::EditMember::new()
                                    .disable_communication_until_datetime(ts)
                                    .audit_log_reason(tag),
                            )
                            .await
                        {
                            eprintln!("❌ {tag} timeout failed for {author_id}: {e}");
                        }
                    }
                }
                AutomodAction::Jail => {
                    jail::try_jail(ctx, &self.store, gid, message.author.id, &reason, tag).await;
                }
                AutomodAction::Warn | AutomodAction::Delete => {}
            }
        }

        // 4) numbered case + mod-log embed.
        let id = self
            .store
            .add_case(
                guild,
                &author_id,
                mod_id,
                case_action,
                &reason,
                now,
                duration_secs,
            )
            .unwrap_or(0);
        commands::post_modlog(
            ctx,
            &self.store,
            guild,
            id,
            case_action,
            message.author.id,
            mod_id,
            &reason,
            duration_secs,
        )
        .await;

        // 5) DM notice.
        if warn_user {
            if let Ok(dm) = message.author.create_dm_channel(&ctx.http).await {
                let _ = dm
                    .say(
                        &ctx.http,
                        format!("🛡️ Your message was removed by {tag} ({rule})."),
                    )
                    .await;
            }
        }
    }

    /// AI moderation: when enabled + the message passes the cheap pre-filter,
    /// exemptions, and the per-guild daily budget, classify it with the guild's
    /// model + policy (over the owner's api.airforce account) and, if the verdict
    /// is a confident flag, run it through the shared content-action path. Fails
    /// open everywhere (a down/over-budget classifier never blocks chat). Returns
    /// `true` when it acted on the message.
    async fn ai_check(&self, ctx: &Context, message: &Message) -> bool {
        let Some(classifier) = self.ai.as_ref() else {
            return false;
        };
        let Some(guild) = message.guild_id.map(|g| g.get().to_string()) else {
            return false;
        };
        let cfg = AiModConfig::load_for_guild(&*self.store, &guild);
        if !cfg.enabled || cfg.model.trim().is_empty() {
            return false;
        }
        // Same exemption surface as the other content filters.
        let channel_id = message.channel_id.get().to_string();
        if cfg.exempt_channel_ids.iter().any(|c| c == &channel_id) {
            return false;
        }
        let author_id = message.author.id.get().to_string();
        let has_exempt_role = message.member.as_ref().is_some_and(|m| {
            m.roles.iter().any(|r| {
                cfg.exempt_role_ids
                    .iter()
                    .any(|er| er == &r.get().to_string())
            })
        });
        if self.config.is_owner(&author_id)
            || has_exempt_role
            || cfg.is_user_channel_exempt(&author_id, &channel_id)
        {
            return false;
        }
        // Cost guard 1: cheap pre-filter (skip too-short messages).
        if !cfg.should_classify(&message.content) {
            return false;
        }
        // Cost guard 1b: only-first-message mode (Plan 23 Phase 4) — skip AI once
        // the member already has any tracked activity message in this guild.
        if cfg.only_first_message && self.store.user_has_message_activity(&guild, &author_id) {
            return false;
        }
        // Cost guard 2: per-guild daily budget on the owner's account, enforced as
        // a HARD cap via an atomic reserve (compare-and-increment in one txn, so
        // concurrent messages can't overshoot). At the cap we fail open (stop
        // calling), never block the message. A reserved slot is intentionally NOT
        // refunded if the call then fails open: counting attempts also
        // circuit-breaks a sustained api.airforce outage (stop after `cap` tries
        // for the day) instead of retrying on every message, and the cap is a
        // spend ceiling, not an exact success counter.
        let today = Utc::now().format("%Y%m%d").to_string();
        // Premium team owners get a higher AI call ceiling (Plan 21).
        let premium = self.store.guild_has_premium(&guild, Utc::now().timestamp());
        if !crate::billing::model_allowed_for_tier(&cfg.model, premium) {
            return false;
        }
        let cap = crate::billing::effective_ai_daily_cap(cfg.daily_call_cap, premium);
        if self
            .store
            .try_incr_ai_calls_today(&guild, &today, cap)
            .is_none()
        {
            return false;
        }

        // Classify (fails open internally) and act only on a confident flag.
        let text = cfg.truncate_for_call(&message.content);
        let verdict = classifier.classify(&text, &cfg.policy, &cfg.model).await;
        println!(
            "🤖 ai-mod[{}]: flagged={} category={:?} confidence={}/{} → {}",
            cfg.model,
            verdict.flagged,
            verdict.category,
            verdict.confidence,
            cfg.confidence_threshold,
            if cfg.action_for(&verdict).is_some() {
                "act"
            } else {
                "allow"
            },
        );
        let Some(action) = cfg.action_for(&verdict) else {
            return false;
        };
        let detail = if verdict.reason.trim().is_empty() {
            verdict.category.clone()
        } else {
            format!("{} — {}", verdict.category, verdict.reason)
        };
        self.apply_content_action(
            ctx,
            message,
            &guild,
            action,
            cfg.timeout_minutes,
            cfg.warn_user,
            "ai-mod",
            "AI-Mod",
            &verdict.category,
            &detail,
        )
        .await;
        true
    }

    /// Cross-channel flood / raid filter. Records every counting message into a
    /// per-user sliding window; on a trip it bulk-deletes the burst across
    /// channels, records a strike, and (by config) jails + DMs. Returns `true`
    /// when it handled the message so the caller stops processing it.
    async fn flood_check(&self, ctx: &Context, message: &Message) -> bool {
        let Some(msg_guild) = message.guild_id.map(|g| g.get().to_string()) else {
            return false;
        };
        let cfg = FloodFilterConfig::load_for_guild(&*self.store, &msg_guild);
        if !cfg.enabled {
            return false;
        }
        let channel_id = message.channel_id.get().to_string();
        if cfg.exempt_channel_ids.iter().any(|c| c == &channel_id) {
            return false;
        }
        let author_id = message.author.id.get().to_string();
        let is_owner = self.config.is_owner(&author_id);
        let has_exempt_role = message.member.as_ref().is_some_and(|m| {
            m.roles.iter().any(|r| {
                cfg.exempt_role_ids
                    .iter()
                    .any(|er| er == &r.get().to_string())
            })
        });
        if is_owner || has_exempt_role || cfg.is_user_channel_exempt(&author_id, &channel_id) {
            return false;
        }

        // Only messages matching the configured scope count toward the window.
        let has_attachment = !message.attachments.is_empty();
        let has_link = {
            let c = message.content.to_ascii_lowercase();
            c.contains("http://") || c.contains("https://") || c.contains("discord.gg/")
        };
        if !cfg.message_counts(has_attachment, has_link) {
            return false;
        }

        // Persisted penalty box: if this user tripped recently (a memory that
        // survives a restart, unlike the in-RAM window), keep deleting their
        // counting messages for the cooldown — no new strike/case spam, just a
        // silent continuation so a restart mid-raid doesn't forgive an
        // in-progress raider. Config-gated (default off).
        if cfg.trip_cooldown_secs > 0 {
            if let Some(trip_at) = self.store.recent_flood_trip_in(&msg_guild, &author_id) {
                if airforce_modbot_core::flood_penalty_active(
                    trip_at,
                    Utc::now().timestamp(),
                    cfg.trip_cooldown_secs,
                ) {
                    let _ = message
                        .channel_id
                        .delete_message(&ctx.http, message.id)
                        .await;
                    // Refresh so a still-posting raider stays boxed (sliding).
                    let _ = self.store.record_flood_trip_in(
                        &msg_guild,
                        &author_id,
                        Utc::now().timestamp(),
                    );
                    return true;
                }
                // Expired: free the persisted row so trip records can't accumulate.
                let _ = self.store.clear_flood_trip_in(&msg_guild, &author_id);
            }
        }

        // Monotonic process clock (ms). Serenity's Timestamp is `time`-based; a
        // steady local clock is all the sliding window needs.
        let now_ms = {
            static EPOCH: std::sync::LazyLock<std::time::Instant> =
                std::sync::LazyLock::new(std::time::Instant::now);
            EPOCH.elapsed().as_millis() as u64
        };
        let (ch_thr, ms_thr) = cfg.thresholds_for(&author_id);
        // Key the sliding window per (guild, user) so a user's floods never merge
        // across servers; thresholds still resolve on the bare user id (overrides).
        let flood_key = format!("{msg_guild}:{author_id}");
        // Hold the lock ONLY for record/evaluate — never across an await below.
        let verdict = {
            let mut tracker = self.flood_tracker.lock().unwrap();
            tracker.record_and_check_content(
                &flood_key,
                &channel_id,
                &message.id.get().to_string(),
                Some(message.content.as_str()),
                now_ms,
                &cfg,
                ch_thr,
                ms_thr,
            )
        };
        let Some(v) = verdict else {
            return false;
        };

        // 1) Delete the burst: Discord bulk-delete (2..=100 recent ids per
        //    channel) with a single-delete fallback for stragglers and on any
        //    bulk-delete error (e.g. a message that slipped past the 14-day check
        //    or a transient 429).
        let mut deleted = 0u32;
        let now_ms_wall = Utc::now().timestamp_millis().max(0) as u64;
        let plan = airforce_modbot_core::plan_deletions(&v.messages_to_delete, now_ms_wall);
        for (cid, ids) in &plan.bulk {
            let Ok(c) = cid.parse::<u64>() else { continue };
            let chan = serenity::all::ChannelId::new(c);
            let mids: Vec<serenity::all::MessageId> = ids
                .iter()
                .filter_map(|m| m.parse::<u64>().ok())
                .map(serenity::all::MessageId::new)
                .collect();
            if mids.len() < 2 {
                // Parsing dropped the batch below the bulk minimum — delete singly.
                for m in &mids {
                    if chan.delete_message(&ctx.http, *m).await.is_ok() {
                        deleted += 1;
                    }
                }
                continue;
            }
            match chan.delete_messages(&ctx.http, mids.iter().copied()).await {
                Ok(()) => deleted += mids.len() as u32,
                Err(e) => {
                    eprintln!("⚠️ flood-filter: bulk-delete in channel {cid} failed ({e}); retrying individually");
                    for m in &mids {
                        if chan.delete_message(&ctx.http, *m).await.is_ok() {
                            deleted += 1;
                        }
                    }
                }
            }
        }
        for (cid, mid) in &plan.single {
            if let (Ok(c), Ok(m)) = (cid.parse::<u64>(), mid.parse::<u64>()) {
                if serenity::all::ChannelId::new(c)
                    .delete_message(&ctx.http, serenity::all::MessageId::new(m))
                    .await
                    .is_ok()
                {
                    deleted += 1;
                }
            }
        }
        // 2) record a strike (decay-aware; reuses the link strike store).
        let new_count = self
            .store
            .record_link_strike_in(
                &msg_guild,
                &author_id,
                &v.reason,
                Utc::now().timestamp(),
                cfg.decay_days,
            )
            .unwrap_or(0);
        // Persist the trip so a restart mid-raid keeps deleting this user's
        // messages for the cooldown (config-gated; default off).
        if cfg.trip_cooldown_secs > 0 {
            let _ = self
                .store
                .record_flood_trip_in(&msg_guild, &author_id, Utc::now().timestamp());
        }
        println!(
            "🌊 flood-filter: {} — removed {deleted} msg(s) from {author_id} (strike {new_count})",
            v.reason
        );

        // 3) act per config. Jail is the default for raid floods.
        let do_jail = matches!(cfg.action, FloodAction::Jail);
        if do_jail {
            if let Some(gid) = message.guild_id {
                let jailed = jail::try_jail(
                    ctx,
                    &self.store,
                    gid,
                    message.author.id,
                    &v.reason,
                    "flood-filter",
                )
                .await;
                if !jailed && !cfg.jail_role_id.is_empty() {
                    if let Ok(rid) = cfg.jail_role_id.parse::<u64>() {
                        if let Err(e) = ctx
                            .http
                            .add_member_role(
                                gid,
                                message.author.id,
                                RoleId::new(rid),
                                Some("flood-filter: trip"),
                            )
                            .await
                        {
                            eprintln!(
                                "❌ flood-filter: FAILED to add jail role {rid} to {author_id}: {e}"
                            );
                        }
                    }
                }
            }
        }
        // 4) DM notice.
        if cfg.warn_user {
            if let Ok(dm) = message.author.create_dm_channel(&ctx.http).await {
                let _ = dm
                    .say(
                        &ctx.http,
                        format!(
                            "🌊 Your messages were removed for posting too fast across \
                             channels.{}",
                            if do_jail {
                                " You have been restricted — contact a mod."
                            } else {
                                ""
                            }
                        ),
                    )
                    .await;
            }
        }
        true
    }
}
