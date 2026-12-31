//! Starboard — host side: count stars, post/update board embeds.
//!
//! Invoked from the reaction handler. Pure threshold/emoji logic lives in
//! `airforce_modbot_core::starboard`; this module talks to Discord + the store.

use serenity::all::{
    ChannelId, Context, CreateEmbed, CreateMessage, EditMessage, Message, MessageId, Reaction,
    ReactionType, UserId,
};

use airforce_modbot_core::starboard::effective_count;
use airforce_modbot_core::StarboardConfig;

use crate::store::RedbStore;

/// Handle a reaction add/remove that might affect the starboard.
pub async fn on_reaction(ctx: &Context, store: &RedbStore, reaction: &Reaction, emoji_key: &str) {
    let Some(guild_id) = reaction.guild_id else {
        return;
    };
    let guild = guild_id.get().to_string();
    let cfg = StarboardConfig::load_for_guild(store, &guild);
    if !cfg.matches_emoji(emoji_key) {
        return;
    }
    let Ok(board_ch) = cfg.channel_id.trim().parse::<u64>() else {
        return;
    };
    // Don't starboard messages that already live in the starboard channel.
    if reaction.channel_id.get() == board_ch {
        return;
    }

    let msg = match reaction.message(&ctx.http).await {
        Ok(m) => m,
        Err(_) => return,
    };
    // Never starboard bots' own posts (optional cleanliness).
    if msg.author.bot {
        return;
    }

    let (raw, author_starred) = count_stars(ctx, &msg, &cfg.emoji, msg.author.id).await;
    let count = effective_count(raw, author_starred, cfg.allow_self_star);
    let source_id = msg.id.get().to_string();
    let existing = store.starboard_post(&guild, &source_id);

    if cfg.qualifies(count) {
        let embed = board_embed(&msg, count, &cfg.emoji);
        if let Some(board_id) = existing {
            if let Ok(mid) = board_id.parse::<u64>() {
                let _ = ChannelId::new(board_ch)
                    .edit_message(
                        &ctx.http,
                        MessageId::new(mid),
                        EditMessage::new()
                            .content(format!("{} **{}**", cfg.emoji, count))
                            .embed(embed),
                    )
                    .await;
            }
        } else {
            match ChannelId::new(board_ch)
                .send_message(
                    &ctx.http,
                    CreateMessage::new()
                        .content(format!(
                            "{} **{}** | <#{}>",
                            cfg.emoji,
                            count,
                            msg.channel_id.get()
                        ))
                        .embed(embed),
                )
                .await
            {
                Ok(posted) => {
                    let _ =
                        store.set_starboard_post(&guild, &source_id, &posted.id.get().to_string());
                }
                Err(e) => eprintln!("⚠️ starboard post failed: {e}"),
            }
        }
    } else if let Some(board_id) = existing {
        // Dropped below threshold → remove the board post.
        if let Ok(mid) = board_id.parse::<u64>() {
            let _ = ChannelId::new(board_ch)
                .delete_message(&ctx.http, MessageId::new(mid))
                .await;
            let _ = store.clear_starboard_post(&guild, &source_id);
        }
    }
}

async fn count_stars(ctx: &Context, msg: &Message, emoji: &str, author: UserId) -> (u32, bool) {
    let reaction_type = if emoji.chars().all(|c| c.is_ascii_digit()) {
        // Custom emoji stored as id string.
        match emoji.parse::<u64>() {
            Ok(id) => ReactionType::Custom {
                animated: false,
                id: serenity::all::EmojiId::new(id),
                name: None,
            },
            Err(_) => ReactionType::Unicode(emoji.to_string()),
        }
    } else {
        ReactionType::Unicode(emoji.to_string())
    };

    let mut total: u32 = 0;
    let mut author_starred = false;
    let mut after: Option<UserId> = None;
    for _ in 0..20 {
        let page = match msg
            .channel_id
            .reaction_users(&ctx.http, msg.id, reaction_type.clone(), Some(100), after)
            .await
        {
            Ok(u) => u,
            Err(_) => break,
        };
        if page.is_empty() {
            break;
        }
        let full = page.len() == 100;
        let last = page.last().map(|u| u.id);
        for u in &page {
            if u.bot {
                continue; // bot's own reaction (if any) doesn't count
            }
            total = total.saturating_add(1);
            if u.id == author {
                author_starred = true;
            }
        }
        match last {
            Some(id) if full => after = Some(id),
            _ => break,
        }
    }
    (total, author_starred)
}

fn board_embed(msg: &Message, count: u32, emoji: &str) -> CreateEmbed {
    let jump = format!(
        "https://discord.com/channels/{}/{}/{}",
        msg.guild_id.map(|g| g.get()).unwrap_or(0),
        msg.channel_id.get(),
        msg.id.get()
    );
    let mut e = CreateEmbed::new()
        .author(
            serenity::all::CreateEmbedAuthor::new(&msg.author.name).icon_url(
                msg.author
                    .avatar_url()
                    .unwrap_or_else(|| msg.author.default_avatar_url()),
            ),
        )
        .description(if msg.content.is_empty() {
            format!("*[attachment / embed]*\n\n[Jump to message]({jump})")
        } else {
            format!(
                "{}\n\n[Jump to message]({jump})",
                msg.content.chars().take(1800).collect::<String>()
            )
        })
        .footer(serenity::all::CreateEmbedFooter::new(format!(
            "{emoji} {count} · {}",
            msg.id.get()
        )));
    if let Some(att) = msg.attachments.iter().find(|a| {
        a.content_type
            .as_deref()
            .is_some_and(|t| t.starts_with("image/"))
    }) {
        e = e.image(att.url.clone());
    }
    e
}
