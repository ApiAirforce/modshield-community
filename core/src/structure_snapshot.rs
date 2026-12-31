//! Guild structure snapshots (channels + roles) for anti-nuke recovery.
//!
//! Pure shapes: the host fills them from Discord and persists JSON. Restore
//! maps deleted entities by name/parent, not by snowflake alone.

use serde::{Deserialize, Serialize};

/// Serializable channel kind (subset we recreate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapChannelKind {
    Text,
    Voice,
    Category,
    News,
    Stage,
    Forum,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleSnap {
    pub id: String,
    pub name: String,
    pub permissions: u64,
    pub color: u32,
    pub hoist: bool,
    pub mentionable: bool,
    pub position: i64,
    /// Discord managed roles (bots/boosts) — never recreate.
    #[serde(default)]
    pub managed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSnap {
    pub id: String,
    pub name: String,
    pub kind: SnapChannelKind,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub position: i64,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub nsfw: bool,
    #[serde(default)]
    pub rate_limit_per_user: Option<u32>,
    #[serde(default)]
    pub bitrate: Option<u32>,
    #[serde(default)]
    pub user_limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildStructureSnapshot {
    pub guild_id: String,
    pub taken_unix: i64,
    pub roles: Vec<RoleSnap>,
    pub channels: Vec<ChannelSnap>,
}

impl GuildStructureSnapshot {
    pub fn role_count(&self) -> usize {
        self.roles.len()
    }
    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    /// Categories first (by position), then non-categories ordered by parent then position.
    pub fn channels_restore_order(&self) -> Vec<&ChannelSnap> {
        let mut cats: Vec<&ChannelSnap> = self
            .channels
            .iter()
            .filter(|c| c.kind == SnapChannelKind::Category)
            .collect();
        cats.sort_by_key(|c| c.position);
        let mut rest: Vec<&ChannelSnap> = self
            .channels
            .iter()
            .filter(|c| c.kind != SnapChannelKind::Category)
            .collect();
        rest.sort_by(|a, b| {
            a.parent_id
                .cmp(&b.parent_id)
                .then(a.position.cmp(&b.position))
        });
        cats.into_iter().chain(rest).collect()
    }

    /// Roles lowest position first (Discord creates near bottom; host may re-order).
    pub fn roles_restore_order(&self) -> Vec<&RoleSnap> {
        let mut r: Vec<&RoleSnap> = self
            .roles
            .iter()
            .filter(|r| !r.managed && r.name != "@everyone")
            .collect();
        r.sort_by_key(|x| x.position);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_order_categories_first() {
        let snap = GuildStructureSnapshot {
            guild_id: "g".into(),
            taken_unix: 1,
            roles: vec![],
            channels: vec![
                ChannelSnap {
                    id: "2".into(),
                    name: "general".into(),
                    kind: SnapChannelKind::Text,
                    parent_id: Some("1".into()),
                    position: 0,
                    topic: None,
                    nsfw: false,
                    rate_limit_per_user: None,
                    bitrate: None,
                    user_limit: None,
                },
                ChannelSnap {
                    id: "1".into(),
                    name: "Text".into(),
                    kind: SnapChannelKind::Category,
                    parent_id: None,
                    position: 0,
                    topic: None,
                    nsfw: false,
                    rate_limit_per_user: None,
                    bitrate: None,
                    user_limit: None,
                },
            ],
        };
        let order = snap.channels_restore_order();
        assert_eq!(order[0].name, "Text");
        assert_eq!(order[1].name, "general");
    }
}
