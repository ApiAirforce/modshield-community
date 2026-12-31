//! Custom commands / auto-responder — the pure, platform-agnostic core.
//!
//! Admins define their own triggers: a **command** (`!rules` → posts the rules)
//! or a **keyword** auto-response (a message containing "discord.gg/ours" → a
//! reply). Same per-guild config-blob shape as every plugin, **off by default**,
//! and it only ever *posts a reply* — it never deletes or moderates. Works on
//! Discord and Telegram: the host feeds each message's text through
//! [`CustomCommandsConfig::match_message`] and posts what comes back.

use serde::{Deserialize, Serialize};

/// Config-blob key for custom commands.
pub const CONFIG_BLOB_KEY: &str = "custom_commands_config";

/// One admin-defined trigger → response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomCommand {
    /// For a command: the word after the prefix (`rules` → `!rules`). For a
    /// keyword: the substring to look for anywhere in the message.
    pub trigger: String,
    /// What the bot posts. Supports `{user}` and `{server}` placeholders.
    pub response: String,
    /// `true` = keyword (substring, anywhere); `false` = command (prefix + exact
    /// first word). Defaults to command.
    #[serde(default)]
    pub keyword: bool,
}

/// Per-guild custom-command settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomCommandsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// The prefix for command-type triggers. Default `!`.
    #[serde(default = "d_prefix")]
    pub prefix: String,
    #[serde(default)]
    pub commands: Vec<CustomCommand>,
}

fn d_prefix() -> String {
    "!".to_string()
}

impl Default for CustomCommandsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            prefix: d_prefix(),
            commands: Vec::new(),
        }
    }
}

impl CustomCommandsConfig {
    pub fn load_for_guild(store: &impl crate::ports::ConfigStore, guild_id: &str) -> Self {
        let mut cfg: Self = store
            .get_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        cfg.guild_id = guild_id.to_string();
        cfg
    }

    pub fn save_for_guild(
        &self,
        store: &impl crate::ports::ConfigStore,
        guild_id: &str,
    ) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        store.set_config_blob(&crate::guild_blob_key(guild_id, CONFIG_BLOB_KEY), &json)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.enabled && self.guild_id.trim().is_empty() {
            return Err("guild_id is required when custom commands are enabled".into());
        }
        if self.prefix.is_empty() || self.prefix.chars().count() > 5 {
            return Err("prefix must be 1..5 characters".into());
        }
        if self.commands.len() > 200 {
            return Err("commands capped at 200 entries".into());
        }
        for c in &self.commands {
            if c.trigger.trim().is_empty() {
                return Err("a custom command is missing its trigger".into());
            }
            if c.response.trim().is_empty() {
                return Err(format!("command `{}` has an empty response", c.trigger));
            }
            if c.response.chars().count() > 2000 {
                return Err(format!(
                    "command `{}` response too long (max 2000 chars)",
                    c.trigger
                ));
            }
        }
        Ok(())
    }

    /// The response for the first command matching `text`, or `None`. Commands
    /// (prefix + exact first word, case-insensitive) are matched before keywords
    /// (case-insensitive substring), so a keyword can't shadow a real command.
    /// Placeholders are NOT filled here — the host does that (it knows the
    /// user/server).
    pub fn match_message(&self, text: &str) -> Option<&str> {
        if !self.enabled {
            return None;
        }
        let lower = text.to_lowercase();
        // Pass 1: command-type triggers.
        for c in self.commands.iter().filter(|c| !c.keyword) {
            let full = format!("{}{}", self.prefix, c.trigger).to_lowercase();
            if lower == full || lower.starts_with(&format!("{full} ")) {
                return Some(&c.response);
            }
        }
        // Pass 2: keyword-type triggers.
        for c in self.commands.iter().filter(|c| c.keyword) {
            let t = c.trigger.to_lowercase();
            if !t.is_empty() && lower.contains(&t) {
                return Some(&c.response);
            }
        }
        None
    }

    /// Fill a response template with the member reference and server name.
    pub fn render(response: &str, user_ref: &str, server: &str) -> String {
        response
            .replace("{user}", user_ref)
            .replace("{server}", server)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> CustomCommandsConfig {
        CustomCommandsConfig {
            enabled: true,
            guild_id: "g".into(),
            prefix: "!".into(),
            commands: vec![
                CustomCommand {
                    trigger: "rules".into(),
                    response: "Be nice.".into(),
                    keyword: false,
                },
                CustomCommand {
                    trigger: "hello".into(),
                    response: "Hi {user}!".into(),
                    keyword: false,
                },
                CustomCommand {
                    trigger: "free nitro".into(),
                    response: "That's a scam.".into(),
                    keyword: true,
                },
            ],
        }
    }

    #[test]
    fn command_matches_prefix_and_word() {
        let c = cfg();
        assert_eq!(c.match_message("!rules"), Some("Be nice."));
        assert_eq!(c.match_message("!RULES"), Some("Be nice.")); // case-insensitive
        assert_eq!(c.match_message("!hello there"), Some("Hi {user}!")); // args after
                                                                         // not a command: no prefix, or trigger is only a substring of a word
        assert_eq!(c.match_message("rules"), None);
        assert_eq!(c.match_message("!rulesengine"), None);
    }

    #[test]
    fn keyword_matches_substring_anywhere() {
        let c = cfg();
        assert_eq!(
            c.match_message("hey get your FREE NITRO here"),
            Some("That's a scam.")
        );
        assert_eq!(c.match_message("nothing to see"), None);
    }

    #[test]
    fn commands_take_precedence_over_keywords() {
        let mut c = cfg();
        // add a keyword that also appears in the !rules response trigger word
        c.commands.push(CustomCommand {
            trigger: "rules".into(),
            response: "KEYWORD".into(),
            keyword: true,
        });
        // "!rules" still hits the command, not the keyword
        assert_eq!(c.match_message("!rules"), Some("Be nice."));
        // a bare "the rules are" hits the keyword
        assert_eq!(c.match_message("what are the rules here"), Some("KEYWORD"));
    }

    #[test]
    fn disabled_and_validate() {
        let mut c = cfg();
        c.enabled = false;
        assert_eq!(c.match_message("!rules"), None);
        assert!(cfg().validate().is_ok());
        let empty_resp = CustomCommandsConfig {
            enabled: true,
            guild_id: "g".into(),
            prefix: "!".into(),
            commands: vec![CustomCommand {
                trigger: "x".into(),
                response: " ".into(),
                keyword: false,
            }],
        };
        assert!(empty_resp.validate().is_err());
    }

    #[test]
    fn render_fills_placeholders() {
        assert_eq!(
            CustomCommandsConfig::render("Hi {user} on {server}", "@a", "S"),
            "Hi @a on S"
        );
    }
}
