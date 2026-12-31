//! Apply per-guild [`BrandConfig`] on Discord (Plan 25 Phase B).
//!
//! Nickname uses `PATCH …/members/@me` (serenity `GuildId::edit_nickname`).
//! Changing another member id as self returns Missing Permissions.

use airforce_modbot_core::BrandConfig;
use serenity::all::{GuildId, Http};

use crate::store::RedbStore;

/// Apply the saved brand nickname for `guild` (no-op if brand disabled).
pub async fn apply_guild_nickname(http: &Http, store: &RedbStore, guild: &str) {
    if guild.starts_with("tg:") || guild.starts_with("slack:") {
        return;
    }
    let cfg = BrandConfig::load_for_guild(store, guild);
    let Some(nick_opt) = cfg.nick_to_apply() else {
        return;
    };
    let Ok(gid) = guild.parse::<u64>() else {
        eprintln!("⚠️ brand: invalid guild id `{guild}`");
        return;
    };
    let guild_id = GuildId::new(gid);
    match guild_id.edit_nickname(http, nick_opt).await {
        Ok(_) => {
            let shown = nick_opt.unwrap_or("(cleared)");
            println!("🏷️  brand: nick on {guild} → {shown}");
        }
        Err(e) => {
            eprintln!(
                "⚠️ brand: could not set nick on {guild}: {e} \
                 (bot needs Change Nickname; re-invite with perms including nicknames)"
            );
        }
    }
}

/// Apply nicknames for every guild currently in the gateway cache.
pub async fn apply_all_cached_nicknames(
    http: &Http,
    store: &RedbStore,
    guild_ids: impl IntoIterator<Item = GuildId>,
) {
    for gid in guild_ids {
        apply_guild_nickname(http, store, &gid.get().to_string()).await;
    }
}
