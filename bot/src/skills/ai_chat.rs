//! Generic AI skills over the owner's api.airforce account: `/ask` (one-shot
//! chat completion) and `/models` (catalog list). Registered only when
//! `AIRFORCE_API_KEY` is set — without it these commands don't exist and the
//! bot spends nothing.

use std::sync::Arc;

use serenity::async_trait;

use super::{truncate_reply, CommandSkill, SkillCtx};
use crate::integration::BackendApi;

/// Replies stay under the tighter platform cap (Discord 2000).
const REPLY_MAX_CHARS: usize = 1900;

pub struct AskSkill {
    pub api: Arc<BackendApi>,
}

#[async_trait]
impl CommandSkill for AskSkill {
    fn name(&self) -> &str {
        "ask"
    }
    fn description(&self) -> &str {
        "ask the AI a question"
    }
    async fn handle(&self, _ctx: &SkillCtx<'_>, args: &str) -> String {
        let prompt = args.trim();
        if prompt.is_empty() {
            return format!(
                "Usage: /ask <question>  (model: {})",
                self.api.default_model()
            );
        }
        match self.api.ask(prompt).await {
            Ok(answer) => truncate_reply(&answer, REPLY_MAX_CHARS),
            Err(e) => format!("⚠️ AI request failed: {e}"),
        }
    }
}

pub struct ModelsSkill {
    pub api: Arc<BackendApi>,
}

#[async_trait]
impl CommandSkill for ModelsSkill {
    fn name(&self) -> &str {
        "models"
    }
    fn description(&self) -> &str {
        "list available AI models"
    }
    async fn handle(&self, _ctx: &SkillCtx<'_>, _args: &str) -> String {
        match self.api.models().await {
            Ok(ids) if ids.is_empty() => "No models reported by the backend.".to_string(),
            Ok(ids) => {
                let total = ids.len();
                let shown: Vec<&str> = ids.iter().take(30).map(String::as_str).collect();
                let mut out = format!("{total} models available:\n{}", shown.join("\n"));
                if total > shown.len() {
                    out.push_str(&format!("\n… and {} more", total - shown.len()));
                }
                truncate_reply(&out, REPLY_MAX_CHARS)
            }
            Err(e) => format!("⚠️ could not fetch models: {e}"),
        }
    }
}
