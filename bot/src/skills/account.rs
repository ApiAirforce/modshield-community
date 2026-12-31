//! Account skills over a pluggable [`AccountBackend`]: `/link` completes a
//! notification-channel deep-link verification (the backend stores this chat as
//! the user's verified Telegram/Discord notification address), `/balance` shows
//! the linked account. Registered only when a backend is configured — so a bot
//! with no product behind it simply doesn't have these commands.
//!
//! The skills are product-neutral: they speak only the trait, and word the
//! balance from the backend's [`AccountLabels`].

use std::sync::Arc;

use serenity::async_trait;

use super::{CommandSkill, SkillCtx};
use crate::integration::AccountBackend;

pub struct LinkSkill {
    pub backend: Arc<dyn AccountBackend>,
}

#[async_trait]
impl CommandSkill for LinkSkill {
    fn name(&self) -> &str {
        "link"
    }
    fn description(&self) -> &str {
        "connect your account (paste the code from the website)"
    }
    async fn handle(&self, ctx: &SkillCtx<'_>, args: &str) -> String {
        let token = args.trim();
        if token.is_empty() {
            return "To connect your account: open the website → account settings → \
                    notifications → “Connect”, then tap the link it shows (or send \
                    /link <code> here)."
                .to_string();
        }
        match self
            .backend
            .verify_link(ctx.backend_channel(), token, ctx.address(), ctx.username)
            .await
        {
            Ok(acc) => format!(
                "✅ Connected to account “{}”. Notifications you route to this channel will arrive here. \
                 Try /balance.",
                acc.username
            ),
            Err(e) => format!("❌ Could not connect: {e}. Request a fresh link from the website and try again."),
        }
    }
}

pub struct BalanceSkill {
    pub backend: Arc<dyn AccountBackend>,
}

#[async_trait]
impl CommandSkill for BalanceSkill {
    fn name(&self) -> &str {
        "balance"
    }
    fn description(&self) -> &str {
        "show your linked account's balance"
    }
    async fn handle(&self, ctx: &SkillCtx<'_>, _args: &str) -> String {
        match self
            .backend
            .account_info(ctx.backend_channel(), ctx.address())
            .await
        {
            Ok(info) => {
                let labels = self.backend.labels();
                format!(
                    "Account “{}” — plan: {}, {}: {}{:.2}",
                    info.username,
                    info.plan,
                    labels.balance_word,
                    labels.currency,
                    info.balance_cents as f64 / 100.0
                )
            }
            Err(e) => format!("❌ {e}. Use /link first to connect your account."),
        }
    }
}
