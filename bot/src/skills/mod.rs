//! Pluggable user-facing command skills (`/ask`, `/balance`, `/link`, …) shared
//! by every transport: Discord **DMs** and the Telegram private-chat loop both
//! dispatch into the same [`SkillRegistry`]. Moderation is deliberately NOT a
//! skill — the battle-tested guild pipeline in `handler.rs` stays untouched;
//! skills are the additive assistant layer (account linking, AI chat) a
//! deployment switches on per feature. An empty registry keeps the old
//! behavior exactly: the bot ignores DMs.

pub mod account;
pub mod ai_chat;

use serenity::async_trait;

/// Per-invocation context. `platform` selects reply routing and the backend
/// notification-channel id the account skills use.
pub struct SkillCtx<'a> {
    /// `"discord"` or `"telegram"`.
    pub platform: &'a str,
    /// Platform user id (Discord snowflake / Telegram user id) as a string.
    pub user_id: &'a str,
    /// Where the reply goes (Discord channel id / Telegram chat id).
    pub chat_id: &'a str,
    pub username: Option<&'a str>,
}

impl SkillCtx<'_> {
    /// The notification-channel id the backend uses for this platform.
    pub fn backend_channel(&self) -> &'static str {
        match self.platform {
            "telegram" => "telegram",
            _ => "discord_bot",
        }
    }

    /// The address a channel identity stores for this platform: Telegram DMs are
    /// keyed by chat id, Discord bot-DMs by the user id.
    pub fn address(&self) -> &str {
        match self.platform {
            "telegram" => self.chat_id,
            _ => self.user_id,
        }
    }
}

/// One user-facing command. Implementations format their own error strings —
/// whatever `handle` returns is sent to the chat verbatim (plain text).
#[async_trait]
pub trait CommandSkill: Send + Sync {
    /// Command name without the leading slash, lowercase (e.g. `"ask"`).
    fn name(&self) -> &str;
    /// One-line description shown in `/help`.
    fn description(&self) -> &str;
    async fn handle(&self, ctx: &SkillCtx<'_>, args: &str) -> String;
}

/// Command → skill lookup + the generated help text. Built once at startup.
#[derive(Default)]
pub struct SkillRegistry {
    skills: Vec<Box<dyn CommandSkill>>,
}

impl SkillRegistry {
    pub fn register(&mut self, skill: Box<dyn CommandSkill>) {
        self.skills.push(skill);
    }

    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    pub fn names(&self) -> Vec<&str> {
        self.skills.iter().map(|s| s.name()).collect()
    }

    /// Dispatch one command. `help` is built in; `None` means "unknown command"
    /// (callers usually answer with [`Self::help_text`]).
    pub async fn dispatch(&self, command: &str, args: &str, ctx: &SkillCtx<'_>) -> Option<String> {
        let cmd = command.to_lowercase();
        if cmd == "help" || cmd == "start" {
            return Some(self.help_text());
        }
        for skill in &self.skills {
            if skill.name() == cmd {
                return Some(skill.handle(ctx, args).await);
            }
        }
        None
    }

    pub fn help_text(&self) -> String {
        let mut out = String::from("Available commands:\n");
        for s in &self.skills {
            out.push_str(&format!("/{} — {}\n", s.name(), s.description()));
        }
        out.push_str("/help — this list");
        out
    }
}

/// Parse a leading `/cmd` or `!cmd` into `(command, rest)`. `None` if the text
/// has no command prefix.
pub fn split_command(text: &str) -> Option<(String, String)> {
    let t = text.trim_start();
    let rest = t.strip_prefix('/').or_else(|| t.strip_prefix('!'))?;
    let mut parts = rest.splitn(2, char::is_whitespace);
    let cmd = parts.next()?.trim();
    if cmd.is_empty() {
        return None;
    }
    // Telegram appends "@botname" to commands in some clients — strip it.
    let cmd = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
    let args = parts.next().unwrap_or("").trim().to_string();
    Some((cmd, args))
}

/// Truncate a reply to `max` chars on a char boundary (Discord caps at 2000,
/// Telegram at 4096 — skills aim below both).
pub fn truncate_reply(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;
    #[async_trait]
    impl CommandSkill for Echo {
        fn name(&self) -> &str {
            "echo"
        }
        fn description(&self) -> &str {
            "repeat the input"
        }
        async fn handle(&self, _ctx: &SkillCtx<'_>, args: &str) -> String {
            format!("echo: {args}")
        }
    }

    fn ctx<'a>() -> SkillCtx<'a> {
        SkillCtx {
            platform: "telegram",
            user_id: "1",
            chat_id: "2",
            username: None,
        }
    }

    #[test]
    fn split_command_variants() {
        assert_eq!(
            split_command("/ask what is 2+2"),
            Some(("ask".into(), "what is 2+2".into()))
        );
        assert_eq!(split_command("!ping"), Some(("ping".into(), String::new())));
        assert_eq!(
            split_command("/Ask@MyBot hi"),
            Some(("ask".into(), "hi".into()))
        );
        assert_eq!(split_command("hello there"), None);
        assert_eq!(split_command("/"), None);
    }

    #[tokio::test]
    async fn registry_dispatch_and_help() {
        let mut r = SkillRegistry::default();
        r.register(Box::new(Echo));
        assert!(!r.is_empty());
        let out = r.dispatch("echo", "hi", &ctx()).await;
        assert_eq!(out.as_deref(), Some("echo: hi"));
        // built-in help lists the skill; unknown commands return None
        assert!(r
            .dispatch("help", "", &ctx())
            .await
            .unwrap()
            .contains("/echo — repeat the input"));
        assert!(r.dispatch("nope", "", &ctx()).await.is_none());
    }

    #[test]
    fn ctx_channel_and_address_mapping() {
        let tg = SkillCtx {
            platform: "telegram",
            user_id: "10",
            chat_id: "20",
            username: None,
        };
        assert_eq!(tg.backend_channel(), "telegram");
        assert_eq!(tg.address(), "20");
        let dc = SkillCtx {
            platform: "discord",
            user_id: "10",
            chat_id: "20",
            username: None,
        };
        assert_eq!(dc.backend_channel(), "discord_bot");
        assert_eq!(dc.address(), "10");
    }

    #[test]
    fn truncate_long_reply() {
        assert_eq!(truncate_reply("short", 10), "short");
        let long = "x".repeat(50);
        let t = truncate_reply(&long, 10);
        assert_eq!(t.chars().count(), 10);
        assert!(t.ends_with('…'));
    }
}
