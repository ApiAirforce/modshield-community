//! Capture / restore guild structure snapshots (anti-nuke recovery).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serenity::all::{
    ChannelId, ChannelType, CreateChannel, EditRole, GuildId, Http, Permissions, RoleId,
};

use airforce_modbot_core::{
    AntinukeConfig, ChannelSnap, ConfigStore, GuildStructureSnapshot, RoleSnap, SnapChannelKind,
};

use crate::billing;
use crate::store::RedbStore;

const SNAP_KEY_PREFIX: &str = "structure_snapshot:";
const POLL_INTERVAL: Duration = Duration::from_secs(6 * 3600);

fn snap_key(guild_id: &str) -> String {
    format!("{SNAP_KEY_PREFIX}{guild_id}")
}

impl RedbStore {
    pub fn get_structure_snapshot(&self, guild_id: &str) -> Option<GuildStructureSnapshot> {
        self.get_config_blob(&snap_key(guild_id))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn put_structure_snapshot(&self, snap: &GuildStructureSnapshot) -> Result<(), String> {
        let json = serde_json::to_string(snap).map_err(|e| e.to_string())?;
        self.set_config_blob(&snap_key(&snap.guild_id), &json)
    }
}

fn map_kind(t: ChannelType) -> SnapChannelKind {
    match t {
        ChannelType::Text => SnapChannelKind::Text,
        ChannelType::Voice => SnapChannelKind::Voice,
        ChannelType::Category => SnapChannelKind::Category,
        ChannelType::News => SnapChannelKind::News,
        ChannelType::Stage => SnapChannelKind::Stage,
        ChannelType::Forum => SnapChannelKind::Forum,
        _ => SnapChannelKind::Other,
    }
}

fn create_kind(k: SnapChannelKind) -> Option<ChannelType> {
    match k {
        SnapChannelKind::Text => Some(ChannelType::Text),
        SnapChannelKind::Voice => Some(ChannelType::Voice),
        SnapChannelKind::Category => Some(ChannelType::Category),
        SnapChannelKind::News => Some(ChannelType::News),
        SnapChannelKind::Stage => Some(ChannelType::Stage),
        SnapChannelKind::Forum => Some(ChannelType::Forum),
        SnapChannelKind::Other => None,
    }
}

/// Capture current roles + channels from Discord.
pub async fn capture_snapshot(
    http: &Http,
    guild_id: GuildId,
) -> Result<GuildStructureSnapshot, String> {
    let guild = guild_id
        .to_partial_guild(http)
        .await
        .map_err(|e| format!("guild fetch: {e}"))?;
    let roles_map = guild_id
        .roles(http)
        .await
        .map_err(|e| format!("roles: {e}"))?;
    let mut roles: Vec<RoleSnap> = roles_map
        .values()
        .map(|r| RoleSnap {
            id: r.id.get().to_string(),
            name: r.name.clone(),
            permissions: r.permissions.bits(),
            color: r.colour.0,
            hoist: r.hoist,
            mentionable: r.mentionable,
            position: r.position as i64,
            managed: r.managed,
        })
        .collect();
    roles.sort_by_key(|r| r.position);

    let channels_map = guild_id
        .channels(http)
        .await
        .map_err(|e| format!("channels: {e}"))?;
    let mut channels: Vec<ChannelSnap> = channels_map
        .values()
        .map(|c| ChannelSnap {
            id: c.id.get().to_string(),
            name: c.name.clone(),
            kind: map_kind(c.kind),
            parent_id: c.parent_id.map(|p| p.get().to_string()),
            position: c.position as i64,
            topic: c.topic.clone(),
            nsfw: c.nsfw,
            rate_limit_per_user: c.rate_limit_per_user.map(|u| u as u32),
            bitrate: c.bitrate,
            user_limit: c.user_limit,
        })
        .collect();
    channels.sort_by_key(|c| c.position);

    let _ = guild; // ownership used via guild_id
    Ok(GuildStructureSnapshot {
        guild_id: guild_id.get().to_string(),
        taken_unix: billing::now_unix(),
        roles,
        channels,
    })
}

/// Recreate missing roles/channels from a snapshot (best-effort).
pub async fn restore_snapshot(
    http: &Http,
    guild_id: GuildId,
    snap: &GuildStructureSnapshot,
) -> Result<serde_json::Value, String> {
    let existing_roles = guild_id.roles(http).await.map_err(|e| e.to_string())?;
    let mut role_id_map: HashMap<String, RoleId> = HashMap::new();
    for r in existing_roles.values() {
        role_id_map.insert(r.id.get().to_string(), r.id);
        // also index by name for recreation matching
        role_id_map.insert(format!("name:{}", r.name.to_lowercase()), r.id);
    }

    let mut roles_created = 0u32;
    for rs in snap.roles_restore_order() {
        if existing_roles.contains_key(&RoleId::new(rs.id.parse().unwrap_or(0))) {
            continue;
        }
        if role_id_map.contains_key(&format!("name:{}", rs.name.to_lowercase())) {
            continue;
        }
        let edit = EditRole::new()
            .name(&rs.name)
            .colour(rs.color)
            .hoist(rs.hoist)
            .mentionable(rs.mentionable)
            .permissions(Permissions::from_bits_truncate(rs.permissions));
        match guild_id.create_role(http, edit).await {
            Ok(role) => {
                roles_created += 1;
                role_id_map.insert(rs.id.clone(), role.id);
                role_id_map.insert(format!("name:{}", role.name.to_lowercase()), role.id);
            }
            Err(e) => eprintln!("⚠️ structure restore role `{}`: {e}", rs.name),
        }
    }

    let existing_channels = guild_id.channels(http).await.map_err(|e| e.to_string())?;
    let mut chan_id_map: HashMap<String, ChannelId> = HashMap::new();
    for c in existing_channels.values() {
        chan_id_map.insert(c.id.get().to_string(), c.id);
        chan_id_map.insert(format!("name:{}", c.name.to_lowercase()), c.id);
    }

    let mut channels_created = 0u32;
    for cs in snap.channels_restore_order() {
        if existing_channels.contains_key(&ChannelId::new(cs.id.parse().unwrap_or(0))) {
            continue;
        }
        if chan_id_map.contains_key(&format!("name:{}", cs.name.to_lowercase())) {
            continue;
        }
        let Some(kind) = create_kind(cs.kind) else {
            continue;
        };
        let mut builder = CreateChannel::new(&cs.name)
            .kind(kind)
            .position(cs.position as u16);
        if let Some(ref pid) = cs.parent_id {
            if let Some(parent) = chan_id_map
                .get(pid)
                .or_else(|| {
                    // parent may have been recreated under name:
                    snap.channels
                        .iter()
                        .find(|c| c.id == *pid)
                        .and_then(|p| chan_id_map.get(&format!("name:{}", p.name.to_lowercase())))
                })
                .copied()
            {
                builder = builder.category(parent);
            }
        }
        if let Some(ref topic) = cs.topic {
            if matches!(cs.kind, SnapChannelKind::Text | SnapChannelKind::News) {
                builder = builder.topic(topic);
            }
        }
        if cs.nsfw {
            builder = builder.nsfw(true);
        }
        if let Some(rl) = cs.rate_limit_per_user {
            builder = builder.rate_limit_per_user(rl.min(u16::MAX as u32) as u16);
        }
        if let Some(br) = cs.bitrate {
            builder = builder.bitrate(br);
        }
        if let Some(ul) = cs.user_limit {
            builder = builder.user_limit(ul);
        }

        match guild_id.create_channel(http, builder).await {
            Ok(ch) => {
                channels_created += 1;
                chan_id_map.insert(cs.id.clone(), ch.id);
                chan_id_map.insert(format!("name:{}", ch.name.to_lowercase()), ch.id);
            }
            Err(e) => eprintln!("⚠️ structure restore channel `{}`: {e}", cs.name),
        }
    }

    Ok(serde_json::json!({
        "roles_created": roles_created,
        "channels_created": channels_created,
        "snapshot_unix": snap.taken_unix,
        "snapshot_roles": snap.role_count(),
        "snapshot_channels": snap.channel_count(),
    }))
}

async fn snapshot_enabled_guilds(store: &RedbStore, http: &Http) {
    for (guild, json) in store.configs_with_suffix(airforce_modbot_core::antinuke::CONFIG_BLOB_KEY)
    {
        if guild.starts_with("tg:") {
            continue;
        }
        let cfg: AntinukeConfig = match serde_json::from_str(&json) {
            Ok(c) => c,
            Err(_) => continue,
        };
        if !cfg.enabled || !cfg.auto_snapshot {
            continue;
        }
        let Ok(gid) = guild.parse::<u64>() else {
            continue;
        };
        match capture_snapshot(http, GuildId::new(gid)).await {
            Ok(snap) => {
                if let Err(e) = store.put_structure_snapshot(&snap) {
                    eprintln!("⚠️ structure snapshot store {guild}: {e}");
                } else {
                    println!(
                        "💾 structure snapshot guild={guild} roles={} channels={}",
                        snap.role_count(),
                        snap.channel_count()
                    );
                }
            }
            Err(e) => eprintln!("⚠️ structure snapshot capture {guild}: {e}"),
        }
    }
}

/// Background: when anti-nuke is enabled + auto_snapshot, refresh structure snapshot.
/// First pass ~90s after start (gateway up), then every `POLL_INTERVAL`.
pub async fn run_snapshot_poller(store: Arc<RedbStore>, http: Arc<Http>) {
    tokio::time::sleep(Duration::from_secs(90)).await;
    loop {
        snapshot_enabled_guilds(&store, &http).await;
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}
