//! Appeals host — panel post + private channel open (ticket-shaped).

use std::sync::Arc;
use std::time::Duration;

use serenity::all::{
    ChannelId, ChannelType, CreateChannel, GuildId, Http, PermissionOverwrite,
    PermissionOverwriteType, Permissions, ReactionType, RoleId, UserId,
};

use airforce_modbot_core::appeals::{CONFIG_BLOB_KEY, OPEN_EMOJI};
use airforce_modbot_core::{AppealsConfig, CaseAction};

use crate::store::RedbStore;

const POLL_INTERVAL: Duration = Duration::from_secs(60);

pub async fn run_poller(store: Arc<RedbStore>, http: Arc<Http>) {
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        for (guild, json) in store.configs_with_suffix(CONFIG_BLOB_KEY) {
            if guild.starts_with("tg:") {
                continue;
            }
            let mut cfg: AppealsConfig = match serde_json::from_str(&json) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.enabled
                || cfg.panel_channel_id.trim().is_empty()
                || !cfg.panel_message_id.trim().is_empty()
            {
                continue;
            }
            if post_panel(&http, &mut cfg).await {
                cfg.guild_id = guild.clone();
                let _ = cfg.save_for_guild(&*store, &guild);
            }
        }
    }
}

async fn post_panel(http: &Http, cfg: &mut AppealsConfig) -> bool {
    let Ok(chan) = cfg.panel_channel_id.trim().parse::<u64>() else {
        return false;
    };
    let msg = match ChannelId::new(chan).say(http, cfg.panel_text.trim()).await {
        Ok(m) => m,
        Err(e) => {
            eprintln!("⚠️ appeals panel post failed: {e}");
            return false;
        }
    };
    let _ = msg
        .react(http, ReactionType::Unicode(OPEN_EMOJI.to_string()))
        .await;
    cfg.panel_message_id = msg.id.get().to_string();
    true
}

pub async fn open_appeal(
    http: &Http,
    store: &RedbStore,
    guild_id: GuildId,
    cfg: &AppealsConfig,
    opener: UserId,
    display_name: &str,
) {
    let guild = guild_id.get().to_string();
    if let Some(existing) = store.ticket_channel_for_user(&guild, opener.get()) {
        if let Ok(panel_ch) = cfg.panel_channel_id.trim().parse::<u64>() {
            let _ = ChannelId::new(panel_ch)
                .say(
                    http,
                    format!(
                        "<@{}> you already have an open channel: <#{}>",
                        opener.get(),
                        existing
                    ),
                )
                .await;
        }
        return;
    }

    let Ok(cat) = cfg.category_id.trim().parse::<u64>() else {
        return;
    };
    let name = cfg.render_name(display_name);
    let bot_id = match http.get_current_user().await {
        Ok(u) => u.id,
        Err(_) => return,
    };

    let mut overwrites = vec![
        PermissionOverwrite {
            allow: Permissions::empty(),
            deny: Permissions::VIEW_CHANNEL,
            kind: PermissionOverwriteType::Role(RoleId::new(guild_id.get())),
        },
        PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::SEND_MESSAGES
                | Permissions::READ_MESSAGE_HISTORY
                | Permissions::ATTACH_FILES,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(opener),
        },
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
    if let Ok(rid) = cfg.support_role_id.trim().parse::<u64>() {
        overwrites.push(PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::SEND_MESSAGES
                | Permissions::READ_MESSAGE_HISTORY
                | Permissions::ATTACH_FILES,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Role(RoleId::new(rid)),
        });
    }

    let builder = CreateChannel::new(name)
        .kind(ChannelType::Text)
        .category(ChannelId::new(cat))
        .permissions(overwrites);

    match guild_id.create_channel(http, builder).await {
        Ok(ch) => {
            let _ = store.remember_ticket(&guild, ch.id.get(), opener.get());
            let mention = format!("<@{}>", opener.get());
            let _ = ch.id.say(http, cfg.render_open(&mention)).await;
            // Case log for staff audit trail.
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let reason = format!("appeal opened → channel {}", ch.id.get());
            if let Ok(case_id) = store.add_case(
                &guild,
                &opener.get().to_string(),
                "appeals",
                CaseAction::Note,
                &reason,
                now,
                None,
            ) {
                let _ = ch
                    .id
                    .say(
                        http,
                        format!("Case **#{case_id}** recorded for this appeal."),
                    )
                    .await;
            }
            if let Ok(log_id) = cfg.log_channel_id.trim().parse::<u64>() {
                let _ = ChannelId::new(log_id)
                    .say(
                        http,
                        format!("📝 Appeal opened by {mention} → <#{}>", ch.id.get()),
                    )
                    .await;
            }
        }
        Err(e) => eprintln!("⚠️ appeals open failed: {e}"),
    }
}
