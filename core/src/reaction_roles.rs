//! Reaction roles — the pure, platform-agnostic core.
//!
//! Self-assignable roles: an admin binds an emoji on a specific message to a
//! role; a member who reacts gets the role, and removing the reaction removes it.
//! Discord-only (Telegram has neither reactions nor roles). Like every plugin it
//! is a per-guild config blob with the same `enabled`/`load`/`save`/`validate`
//! shape, **off by default**, and it only ever grants/removes the roles an admin
//! configured — nothing else.
//!
//! This module owns only the config + the lookup; receiving reaction events and
//! calling Discord to add/remove the role is the host's job.

use serde::{Deserialize, Serialize};

use crate::ports::ConfigStore;

/// Config-blob key for reaction roles.
pub const CONFIG_BLOB_KEY: &str = "reaction_roles_config";

/// One emoji-on-a-message → role binding.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReactionBinding {
    /// The message the reaction must be on.
    pub message_id: String,
    /// The reaction key: a Unicode emoji (e.g. `✅`) or a custom emoji id.
    pub emoji: String,
    /// The role granted while the reaction is present.
    pub role_id: String,
}

/// Per-guild reaction-role settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReactionRolesConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    #[serde(default)]
    pub bindings: Vec<ReactionBinding>,
}

impl Default for ReactionRolesConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            bindings: Vec::new(),
        }
    }
}

impl ReactionRolesConfig {
    pub fn load_for_guild(store: &impl ConfigStore, guild_id: &str) -> Self {
        let mut cfg: Self = store
            .get_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        cfg.guild_id = guild_id.to_string();
        cfg
    }

    pub fn save_for_guild(&self, store: &impl ConfigStore, guild_id: &str) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        store.set_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY), &json)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.enabled && self.guild_id.trim().is_empty() {
            return Err("guild_id is required when reaction roles are enabled".into());
        }
        if self.bindings.len() > 500 {
            return Err("bindings capped at 500 entries".into());
        }
        for b in &self.bindings {
            if b.message_id.trim().is_empty()
                || b.emoji.trim().is_empty()
                || b.role_id.trim().is_empty()
            {
                return Err("each binding needs a message id, an emoji and a role id".into());
            }
        }
        Ok(())
    }

    /// The role bound to `emoji` on `message_id`, if any. `None` when the plugin
    /// is disabled or nothing matches — so a stray reaction is a cheap no-op.
    pub fn role_for(&self, message_id: &str, emoji: &str) -> Option<&str> {
        if !self.enabled {
            return None;
        }
        self.bindings
            .iter()
            .find(|b| b.message_id == message_id && b.emoji == emoji)
            .map(|b| b.role_id.as_str())
    }

    /// Whether any binding targets `message_id` (cheap pre-check before parsing an
    /// emoji key on a hot reaction event).
    pub fn watches_message(&self, message_id: &str) -> bool {
        self.enabled && self.bindings.iter().any(|b| b.message_id == message_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> ReactionRolesConfig {
        ReactionRolesConfig {
            enabled: true,
            guild_id: "g".into(),
            bindings: vec![
                ReactionBinding {
                    message_id: "m1".into(),
                    emoji: "✅".into(),
                    role_id: "r_verified".into(),
                },
                ReactionBinding {
                    message_id: "m1".into(),
                    emoji: "🔔".into(),
                    role_id: "r_pings".into(),
                },
                ReactionBinding {
                    message_id: "m2".into(),
                    emoji: "123456".into(),
                    role_id: "r_custom".into(),
                },
            ],
        }
    }

    #[test]
    fn lookup_matches_message_and_emoji() {
        let c = cfg();
        assert_eq!(c.role_for("m1", "✅"), Some("r_verified"));
        assert_eq!(c.role_for("m1", "🔔"), Some("r_pings"));
        assert_eq!(c.role_for("m2", "123456"), Some("r_custom"));
        // wrong message / wrong emoji / unknown => none
        assert_eq!(c.role_for("m2", "✅"), None);
        assert_eq!(c.role_for("m1", "❌"), None);
        assert_eq!(c.role_for("mX", "✅"), None);
    }

    #[test]
    fn disabled_matches_nothing() {
        let mut c = cfg();
        c.enabled = false;
        assert_eq!(c.role_for("m1", "✅"), None);
        assert!(!c.watches_message("m1"));
    }

    #[test]
    fn watches_message_precheck() {
        let c = cfg();
        assert!(c.watches_message("m1"));
        assert!(c.watches_message("m2"));
        assert!(!c.watches_message("m3"));
    }

    #[test]
    fn validate_rejects_incomplete_bindings() {
        assert!(cfg().validate().is_ok());
        let bad = ReactionRolesConfig {
            enabled: true,
            guild_id: "g".into(),
            bindings: vec![ReactionBinding {
                message_id: "m".into(),
                emoji: String::new(),
                role_id: "r".into(),
            }],
        };
        assert!(bad.validate().is_err());
        let no_guild = ReactionRolesConfig {
            enabled: true,
            guild_id: String::new(),
            bindings: vec![],
        };
        assert!(no_guild.validate().is_err());
    }
}
