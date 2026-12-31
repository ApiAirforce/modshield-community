//! Giveaways — the host side: post, draw, re-roll.
//!
//! The [`airforce_modbot_core::GiveawaysConfig`] core holds the per-guild list
//! and the pure eligibility / winner-pick math; this poller supplies Discord
//! (embed post, 🎉 reaction, reactor list, announce). Same 60-second loop shape
//! as scheduled messages / social alerts. Discord only — Telegram guilds are
//! skipped. Lifecycle:
//!
//! 1. **Start** — giveaway with empty `message_id` → post embed, react 🎉, stamp id.
//! 2. **End** — `end_unix` reached → load reactors, drop bot, optional role filter,
//!    draw `winner_count` unique winners, announce, mark `ended`.
//! 3. **Re-roll** — `ended && reroll` → re-draw from current reactors **excluding
//!    previous winners**, clear flag.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::Rng;
use serenity::all::{
    ChannelId, CreateEmbed, CreateMessage, EditMessage, GuildId, Http, MessageId, ReactionType,
    RoleId, UserId,
};

use airforce_modbot_core::giveaways::{
    eligible_entrants, is_due, needs_post, needs_reroll, pick_winners, without_previous,
    CONFIG_BLOB_KEY, ENTRY_EMOJI,
};
use airforce_modbot_core::{Giveaway, GiveawaysConfig};

use crate::store::RedbStore;

const POLL_INTERVAL: Duration = Duration::from_secs(60);

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Spawn point: forever, post pending giveaways and draw winners that are due.
pub async fn run_poller(store: Arc<RedbStore>, http: Arc<Http>) {
    // Resolve bot user once; fall back each tick if the first call failed.
    let mut bot_id = match http.get_current_user().await {
        Ok(u) => u.id.get().to_string(),
        Err(_) => String::new(),
    };

    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        if bot_id.is_empty() {
            if let Ok(u) = http.get_current_user().await {
                bot_id = u.id.get().to_string();
            } else {
                continue;
            }
        }
        let now = now_unix();
        for (guild, json) in store.configs_with_suffix(CONFIG_BLOB_KEY) {
            // Discord-only feature.
            if guild.starts_with("tg:") {
                continue;
            }
            let mut cfg: GiveawaysConfig = match serde_json::from_str(&json) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.enabled {
                continue;
            }
            let mut dirty = false;
            for g in &mut cfg.giveaways {
                g.ensure_id();
                if needs_post(g) && post_entry(&http, g).await {
                    dirty = true;
                }
                if is_due(g, now) {
                    draw_and_announce(&http, &bot_id, &guild, g, false).await;
                    dirty = true;
                } else if needs_reroll(g) {
                    draw_and_announce(&http, &bot_id, &guild, g, true).await;
                    g.reroll = false;
                    dirty = true;
                }
            }
            if dirty {
                cfg.guild_id = guild.clone();
                let _ = cfg.save_for_guild(&*store, &guild);
            }
        }
    }
}

/// Post the giveaway embed + seed reaction. Returns true if `message_id` was set.
async fn post_entry(http: &Http, g: &mut Giveaway) -> bool {
    let Ok(chan) = g.channel_id.trim().parse::<u64>() else {
        return false;
    };
    let mut embed = CreateEmbed::new()
        .title("🎉 Giveaway")
        .description(format!(
            "**{}**\n\nReact with {} to enter!",
            g.prize.trim(),
            ENTRY_EMOJI
        ))
        .field("Winners", g.winner_count.to_string(), true)
        .field(
            "Ends",
            format!("<t:{}:R> (<t:{}:f>)", g.end_unix, g.end_unix),
            true,
        );
    if !g.required_role.trim().is_empty() {
        embed = embed.field(
            "Required role",
            format!("<@&{}>", g.required_role.trim()),
            true,
        );
    }
    let msg = match ChannelId::new(chan)
        .send_message(http, CreateMessage::new().embed(embed))
        .await
    {
        Ok(m) => m,
        Err(e) => {
            eprintln!("⚠️ giveaway post failed (channel {}): {e}", g.channel_id);
            return false;
        }
    };
    let emoji = ReactionType::Unicode(ENTRY_EMOJI.to_string());
    if let Err(e) = msg.react(http, emoji).await {
        eprintln!("⚠️ giveaway react failed (msg {}): {e}", msg.id);
        // Still keep the message — entrants can add 🎉 themselves; host will read it.
    }
    g.message_id = msg.id.get().to_string();
    true
}

/// Fetch reactors, filter, draw, announce, and stamp winners on `g`.
async fn draw_and_announce(
    http: &Http,
    bot_id: &str,
    guild: &str,
    g: &mut Giveaway,
    is_reroll: bool,
) {
    let reactors = collect_reactors(http, g).await;
    let mut eligible = eligible_entrants(reactors, bot_id);
    if !g.required_role.trim().is_empty() {
        eligible = filter_by_role(http, guild, &eligible, g.required_role.trim()).await;
    }
    // Re-roll should pick someone else — drop the previous winner set first.
    let previous = if is_reroll {
        g.winners.clone()
    } else {
        Vec::new()
    };
    if is_reroll {
        eligible = without_previous(&eligible, &previous);
    }
    let count = g.winner_count as usize;
    // Draw before any `.await` so ThreadRng (not Send) never crosses an await.
    let winners = {
        let mut rng = rand::thread_rng();
        pick_winners(&eligible, count, |n| rng.gen_range(0..n))
    };

    g.ended = true;
    g.winners = winners.clone();

    let Ok(chan) = g.channel_id.trim().parse::<u64>() else {
        return;
    };
    let body = if winners.is_empty() {
        if is_reroll {
            format!(
                "🎉 Re-roll for **{}** — no remaining entrants (previous winners excluded).",
                g.prize.trim()
            )
        } else {
            format!(
                "🎉 Giveaway for **{}** ended — no valid entries.",
                g.prize.trim()
            )
        }
    } else {
        let mentions: Vec<String> = winners.iter().map(|id| format!("<@{id}>")).collect();
        let verb = if is_reroll {
            "Re-rolled winners"
        } else {
            "Winners"
        };
        format!(
            "🎉 **{}** for **{}**: {}\nCongratulations!",
            verb,
            g.prize.trim(),
            mentions.join(", ")
        )
    };
    let _ = ChannelId::new(chan).say(http, body).await;

    // Update the original embed so the channel shows the result in-place.
    if let (Ok(mid), Ok(ch)) = (
        g.message_id.trim().parse::<u64>(),
        g.channel_id.trim().parse::<u64>(),
    ) {
        let status = if winners.is_empty() {
            if is_reroll {
                "Re-roll — no remaining entrants.".to_string()
            } else {
                "Ended — no valid entries.".to_string()
            }
        } else {
            let mentions: Vec<String> = winners.iter().map(|id| format!("<@{id}>")).collect();
            format!("Ended — winner(s): {}", mentions.join(", "))
        };
        let embed = CreateEmbed::new()
            .title("🎉 Giveaway")
            .description(format!("**{}**\n\n{}", g.prize.trim(), status))
            .field("Winners", g.winner_count.to_string(), true);
        let _ = ChannelId::new(ch)
            .edit_message(http, MessageId::new(mid), EditMessage::new().embed(embed))
            .await;
    }
}

/// All user ids that reacted with 🎉 (paginated; Discord caps at 100/page).
async fn collect_reactors(http: &Http, g: &Giveaway) -> Vec<String> {
    let Ok(chan) = g.channel_id.trim().parse::<u64>() else {
        return Vec::new();
    };
    let Ok(mid) = g.message_id.trim().parse::<u64>() else {
        return Vec::new();
    };
    let channel = ChannelId::new(chan);
    let message = MessageId::new(mid);
    let emoji = ReactionType::Unicode(ENTRY_EMOJI.to_string());
    let mut out = Vec::new();
    let mut after: Option<UserId> = None;
    // Safety cap: 50 pages × 100 = 5000 entrants.
    for _ in 0..50 {
        let page = match channel
            .reaction_users(http, message, emoji.clone(), Some(100), after)
            .await
        {
            Ok(u) => u,
            Err(e) => {
                eprintln!("⚠️ giveaway reaction_users failed (msg {mid}): {e}");
                break;
            }
        };
        if page.is_empty() {
            break;
        }
        let full_page = page.len() == 100;
        let last = page.last().map(|u| u.id);
        for u in page {
            out.push(u.id.get().to_string());
        }
        // Only page further when Discord returned a full page. Using
        // `out.len() % 100 == 0` would issue one wasted call after exactly 100
        // reactors (full first page → empty second page).
        match last {
            Some(id) if full_page => after = Some(id),
            _ => break,
        }
    }
    out
}

/// Keep only users who currently hold `role_id` in `guild`. Best-effort: a
/// failed member fetch drops that user from eligibility (safer than letting them
/// win without the role).
async fn filter_by_role(http: &Http, guild: &str, users: &[String], role_id: &str) -> Vec<String> {
    let Ok(gid) = guild.parse::<u64>() else {
        return users.to_vec();
    };
    let Ok(rid) = role_id.parse::<u64>() else {
        return Vec::new();
    };
    let guild_id = GuildId::new(gid);
    let role = RoleId::new(rid);
    let mut kept = Vec::new();
    for uid in users {
        let Ok(id) = uid.parse::<u64>() else { continue };
        match guild_id.member(http, UserId::new(id)).await {
            Ok(m) if m.roles.contains(&role) => kept.push(uid.clone()),
            _ => {}
        }
    }
    kept
}
