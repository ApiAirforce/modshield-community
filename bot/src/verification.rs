//! Verification panel auto-post poller (same shape as tickets/appeals).

use std::sync::Arc;
use std::time::Duration;

use serenity::all::{ChannelId, Http, ReactionType};

use airforce_modbot_core::verification::CONFIG_BLOB_KEY;
use airforce_modbot_core::VerificationConfig;

use crate::store::RedbStore;

const POLL_INTERVAL: Duration = Duration::from_secs(60);

pub async fn run_poller(store: Arc<RedbStore>, http: Arc<Http>) {
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        for (guild, json) in store.configs_with_suffix(CONFIG_BLOB_KEY) {
            if guild.starts_with("tg:") {
                continue;
            }
            let mut cfg: VerificationConfig = match serde_json::from_str(&json) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.needs_panel() {
                continue;
            }
            if post_panel(&http, &mut cfg).await {
                cfg.guild_id = guild.clone();
                let _ = cfg.save_for_guild(&*store, &guild);
                println!("✅ verification: posted panel for guild {guild}");
            }
        }
    }
}

async fn post_panel(http: &Http, cfg: &mut VerificationConfig) -> bool {
    let Ok(chan) = cfg.channel_id.trim().parse::<u64>() else {
        return false;
    };
    let msg = match ChannelId::new(chan).say(http, cfg.panel_text.trim()).await {
        Ok(m) => m,
        Err(e) => {
            eprintln!("⚠️ verification panel post failed: {e}");
            return false;
        }
    };
    let emoji = if cfg.emoji.chars().all(|c| c.is_ascii_digit()) {
        // Custom emoji id — host would need name; fall back to unicode ✅
        ReactionType::Unicode("✅".into())
    } else {
        ReactionType::Unicode(cfg.emoji.clone())
    };
    let _ = msg.react(http, emoji).await;
    cfg.message_id = msg.id.get().to_string();
    true
}
