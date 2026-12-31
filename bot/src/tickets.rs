//! Tickets — host side: panel post + private channel open/close.
//!
//! Panel is posted by a 60s poller (same shape as giveaways start). Opening is
//! reaction-driven (🎫 on the panel); closing is `!close` inside the ticket
//! channel. On close, when a log channel is set and `save_transcript` is on,
//! the host dumps channel history as a `.txt` attachment. Discord only.
//!
//! Open path enforces optional `allowed_role_ids` and applies `priority_rules`
//! (category / name prefix / support role / label).
//!
//! Optional queue status routing lives in `crate::ticket_queue` (hooked here
//! on open and close).

use std::sync::Arc;
use std::time::Duration;

use serenity::all::{
    ChannelId, ChannelType, CreateAttachment, CreateChannel, CreateMessage, GetMessages, GuildId,
    Http, MessageId, PermissionOverwrite, PermissionOverwriteType, Permissions, ReactionType,
    RoleId, UserId,
};

use airforce_modbot_core::tickets::{CONFIG_BLOB_KEY, OPEN_EMOJI};
use airforce_modbot_core::{format_transcript, TicketsConfig, TranscriptLine};

use crate::store::RedbStore;

const POLL_INTERVAL: Duration = Duration::from_secs(60);
/// Hard cap so a long-lived ticket cannot blow Discord's attachment limit or
/// hammer the messages API on close.
const TRANSCRIPT_MAX_MESSAGES: usize = 500;

/// Post the panel message when config is enabled and `panel_message_id` is empty.
pub async fn run_poller(store: Arc<RedbStore>, http: Arc<Http>) {
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        for (guild, json) in store.configs_with_suffix(CONFIG_BLOB_KEY) {
            if guild.starts_with("tg:") {
                continue;
            }
            let mut cfg: TicketsConfig = match serde_json::from_str(&json) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.needs_panel() {
                continue;
            }
            if post_panel(&http, &mut cfg).await {
                cfg.guild_id = guild.clone();
                let _ = cfg.save_for_guild(&*store, &guild);
            }
        }
    }
}

async fn post_panel(http: &Http, cfg: &mut TicketsConfig) -> bool {
    let Ok(chan) = cfg.panel_channel_id.trim().parse::<u64>() else {
        return false;
    };
    let msg = match ChannelId::new(chan)
        .say(http, cfg.panel_message.trim())
        .await
    {
        Ok(m) => m,
        Err(e) => {
            eprintln!("⚠️ tickets panel post failed: {e}");
            return false;
        }
    };
    let emoji = ReactionType::Unicode(OPEN_EMOJI.to_string());
    let _ = msg.react(http, emoji).await;
    cfg.panel_message_id = msg.id.get().to_string();
    true
}

/// Open a ticket channel for `opener` if they don't already have one.
///
/// `member_role_ids` are Discord role snowflakes for the opener (from the
/// reaction member or a guild member fetch). Used for allow-list + priority.
pub async fn open_ticket(
    http: &Http,
    store: &RedbStore,
    guild_id: GuildId,
    cfg: &TicketsConfig,
    opener: UserId,
    display_name: &str,
    member_role_ids: &[String],
) {
    let guild = guild_id.get().to_string();
    let mention = format!("<@{}>", opener.get());

    if !cfg.member_may_open(member_role_ids) {
        if let Ok(panel_ch) = cfg.panel_channel_id.trim().parse::<u64>() {
            let _ = ChannelId::new(panel_ch)
                .say(http, cfg.render_deny(&mention))
                .await;
        }
        return;
    }

    if let Some(existing) = store.ticket_channel_for_user(&guild, opener.get()) {
        // Point them at the existing channel instead of opening another.
        if let Ok(panel_ch) = cfg.panel_channel_id.trim().parse::<u64>() {
            let _ = ChannelId::new(panel_ch)
                .say(
                    http,
                    format!("{mention} you already have a ticket: <#{existing}>",),
                )
                .await;
        }
        return;
    }

    let plan = cfg.plan_for_member(member_role_ids);
    // Queue (optional): create directly in the Waiting for Team category when
    // configured and valid for this guild; otherwise the usual plan category.
    let queue_cat =
        crate::ticket_queue::initial_category(http, guild_id, cfg, member_role_ids).await;
    let plan_cat = plan
        .category_id
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|c| *c != 0);
    let Some(cat) = queue_cat.map(|c| c.get()).or(plan_cat) else {
        eprintln!(
            "⚠️ tickets: no valid category_id (plan={:?})",
            plan.category_id
        );
        return;
    };
    let name = cfg.channel_name_with_prefix(display_name, &plan.name_prefix);
    let bot_id = match http.get_current_user().await {
        Ok(u) => u.id,
        Err(_) => return,
    };

    let mut overwrites = vec![
        // @everyone cannot see
        PermissionOverwrite {
            allow: Permissions::empty(),
            deny: Permissions::VIEW_CHANNEL,
            kind: PermissionOverwriteType::Role(RoleId::new(guild_id.get())), // @everyone = guild id
        },
        // Opener can see + send
        PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::SEND_MESSAGES
                | Permissions::READ_MESSAGE_HISTORY
                | Permissions::ATTACH_FILES,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(opener),
        },
        // Bot full access
        PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::SEND_MESSAGES
                | Permissions::READ_MESSAGE_HISTORY
                | Permissions::MANAGE_CHANNELS
                | Permissions::MANAGE_MESSAGES
                | Permissions::ATTACH_FILES,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(bot_id),
        },
    ];
    if let Ok(rid) = plan.support_role_id.trim().parse::<u64>() {
        overwrites.push(PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::SEND_MESSAGES
                | Permissions::READ_MESSAGE_HISTORY
                | Permissions::ATTACH_FILES,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Role(RoleId::new(rid)),
        });
    }

    let mut created = guild_id
        .create_channel(http, channel_builder(&name, cat, &overwrites))
        .await;
    // The queue category can pass validation and still refuse the channel
    // (e.g. category full). Fall back to the normal placement only when Discord
    // definitively rejected the request; ambiguous failures are not retried so
    // a ticket is never created twice.
    let fallback = plan_cat.filter(|c| queue_cat.is_some() && *c != cat);
    let retry = match &created {
        Err(e) if fallback.is_some() && crate::ticket_queue::definitively_rejected(e) => {
            eprintln!(
                "⚠️ tickets: queue category refused the ticket ({e}); using the default category"
            );
            fallback
        }
        _ => None,
    };
    if let Some(fallback) = retry {
        created = guild_id
            .create_channel(http, channel_builder(&name, fallback, &overwrites))
            .await;
    }

    match created {
        Ok(ch) => {
            // Initial tracking is serialized: routing for this channel waits
            // on the lifecycle lock, so no reply is routed between the opener
            // mapping and the initial queue state.
            let tracking = crate::ticket_queue::lifecycle(ch.id.get()).await;
            let now = chrono::Utc::now().timestamp();
            if let Err(e) = store.remember_ticket(&guild, ch.id.get(), opener.get()) {
                eprintln!("⚠️ tickets remember index failed: {e}");
            }
            if let Err(e) = store.add_support_ticket(
                &guild,
                ch.id.get(),
                opener.get(),
                "default",
                plan.priority,
                &plan.label,
                now,
            ) {
                eprintln!("⚠️ tickets record failed: {e}");
            }
            crate::ticket_queue::on_opened(store, guild_id, ch.id, opener, cfg, member_role_ids);
            drop(tracking);
            let body = cfg.render_open_with_plan(&mention, Some(&plan));
            let _ = ch.id.say(http, body).await;
        }
        Err(e) => eprintln!("⚠️ tickets open failed: {e}"),
    }
}

fn channel_builder(
    name: &str,
    category: u64,
    overwrites: &[PermissionOverwrite],
) -> CreateChannel<'static> {
    CreateChannel::new(name)
        .kind(ChannelType::Text)
        .category(ChannelId::new(category))
        .permissions(overwrites.iter().cloned())
}

/// Close a ticket channel (caller already verified it's a ticket + close command).
///
/// When `cfg.log_channel_id` is set, posts a close notice; when
/// `cfg.save_transcript` is also true, attaches a plain-text history dump
/// (up to [`TRANSCRIPT_MAX_MESSAGES`] messages).
pub async fn close_ticket(
    http: &Http,
    store: &RedbStore,
    guild: &str,
    channel: ChannelId,
    closed_by: UserId,
    cfg: &TicketsConfig,
) {
    let opener = store.ticket_opener(guild, channel.get());
    crate::ticket_queue::on_closed(store, guild, channel).await;

    if let Ok(log_id) = cfg.log_channel_id.trim().parse::<u64>() {
        let who = opener
            .map(|o| format!("opener <@{o}>"))
            .unwrap_or_else(|| "unknown opener".into());
        let summary = format!(
            "🎫 Ticket <#{}> closed by <@{}> ({who})",
            channel.get(),
            closed_by.get()
        );

        let mut msg = CreateMessage::new().content(&summary);
        if cfg.save_transcript {
            match build_transcript(http, guild, channel, opener, closed_by).await {
                Ok(text) => {
                    let filename = format!("ticket-{}-transcript.txt", channel.get());
                    msg = msg.add_file(CreateAttachment::bytes(text.into_bytes(), filename));
                }
                Err(e) => {
                    eprintln!("⚠️ tickets transcript failed for #{}: {e}", channel.get());
                    msg = CreateMessage::new().content(format!(
                        "{summary}\n_(transcript could not be generated: {e})_"
                    ));
                }
            }
        }
        if let Err(e) = ChannelId::new(log_id).send_message(http, msg).await {
            eprintln!("⚠️ tickets log post failed: {e}");
        }
    }

    let _ = channel.say(http, "Closing ticket…").await;
    let _ = channel.delete(http).await;
}

/// Fetch channel history (newest→oldest pages) and format chronological text.
async fn build_transcript(
    http: &Http,
    guild: &str,
    channel: ChannelId,
    opener: Option<u64>,
    closed_by: UserId,
) -> Result<String, String> {
    let mut collected = Vec::new();
    let mut before: Option<MessageId> = None;

    while collected.len() < TRANSCRIPT_MAX_MESSAGES {
        let remaining = TRANSCRIPT_MAX_MESSAGES - collected.len();
        let limit = remaining.min(100) as u8;
        let mut builder = GetMessages::new().limit(limit);
        if let Some(b) = before {
            builder = builder.before(b);
        }
        let batch = channel
            .messages(http, builder)
            .await
            .map_err(|e| e.to_string())?;
        if batch.is_empty() {
            break;
        }
        let got = batch.len();
        before = batch.last().map(|m| m.id);
        collected.extend(batch);
        if got < limit as usize {
            break;
        }
    }

    // API returns newest first; transcript should read top→bottom chronologically.
    collected.reverse();

    let lines: Vec<TranscriptLine> = collected
        .iter()
        .map(|m| {
            let author = m
                .author
                .global_name
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| m.author.name.clone());
            let attachments = m
                .attachments
                .iter()
                .map(|a| {
                    if a.filename.is_empty() {
                        a.url.clone()
                    } else {
                        format!("{} ({})", a.filename, a.url)
                    }
                })
                .collect();
            TranscriptLine {
                timestamp: m
                    .timestamp
                    .to_rfc3339()
                    .unwrap_or_else(|| m.timestamp.unix_timestamp().to_string()),
                author,
                author_id: m.author.id.get().to_string(),
                content: m.content.clone(),
                attachments,
            }
        })
        .collect();

    let opener_s = opener
        .map(|o| format!("<@{o}> ({o})"))
        .unwrap_or_else(|| "unknown".into());
    let header = format!(
        "Ticket transcript\nGuild: {guild}\nChannel: {}\nOpener: {opener_s}\nClosed by: <@{}> ({})\nCap: {TRANSCRIPT_MAX_MESSAGES} messages\n",
        channel.get(),
        closed_by.get(),
        closed_by.get(),
    );
    Ok(format_transcript(&header, &lines))
}
