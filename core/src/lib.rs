//! `airforce-modbot-core` — platform-agnostic moderation core for **ModShield**
//! (hosted product) and internal api.airforce use.
//!
//! This crate holds the **pure, fully unit-tested logic** (anti-advertising link
//! detection, domain whitelist matching, strike-decay math, and the config
//! shapes) plus the **storage/config ports** the bot needs. It depends on NO
//! Discord library and NO concrete database — the [`ports`] traits are the seam
//! a host implements (the bundled bot backs them with an embedded `redb` store).
//!
//! Same Ports-&-Adapters core shape as used inside api.airforce; the standalone
//! bot binary is how we run the **hosted** multi-guild product.

pub mod ai_mod;
pub mod antinuke;
pub mod appeals;
pub mod automod;
pub mod brand;
pub mod bulk_delete;
pub mod cases;
pub mod community_insights;
pub mod custom_commands;
pub mod flood_filter;
pub mod giveaways;
pub mod insights;
pub mod jail;
pub mod leveling;
pub mod link_filter;
pub mod onboarding;
pub mod ports;
pub mod raid;
pub mod reaction_roles;
pub mod reports;
pub mod scheduled;
pub mod social_alerts;
pub mod starboard;
pub mod sticky;
pub mod structure_snapshot;
pub mod temp_voice;
pub mod threat_urls;
pub mod ticket_queue;
pub mod tickets;
pub mod verification;
pub mod watchlist;
pub mod webhooks;
pub mod welcome;

pub use ai_mod::{AiModConfig, AiVerdict};
pub use antinuke::{ActionTracker, AntinukeConfig, DestructiveAction};
pub use appeals::AppealsConfig;
pub use automod::{
    AutomodAction, AutomodConfig, AutomodVerdict, CompiledBlocklist, DuplicateTracker, MatchMode,
};
pub use brand::{parse_hex_color, BrandConfig, DEFAULT_EMBED_COLOR};
pub use bulk_delete::{plan_deletions, DeletionPlan};
pub use cases::{Case, CaseAction, CaseStatus, EscalationAction, ModConfig, WarnEscalation};
pub use community_insights::{
    bump_user_message_day, merge_channel_message_days, merge_user_message_days, summarize_activity,
    top_n_from_map, ActivityPrivacy, ActivitySummary, ChannelRank, CommunityInsightsConfig,
    DayCount, DayJoinCount, DayJoinLeave, DayUserMessages, HelperRoleReward, HelperScore, UserRank,
    CONFIG_BLOB_KEY as COMMUNITY_INSIGHTS_BLOB_KEY,
};
pub use custom_commands::{CustomCommand, CustomCommandsConfig};
pub use flood_filter::{
    flood_penalty_active, FloodAction, FloodFilterConfig, FloodScope, FloodTracker, FloodVerdict,
};
pub use giveaways::{eligible_entrants, pick_winners, without_previous, Giveaway, GiveawaysConfig};
pub use jail::JailConfig;
pub use leveling::{
    level_for_xp, level_progress, total_xp_for_level, xp_to_advance, LevelingConfig, RoleReward,
};
pub use link_filter::LinkFilterConfig;
pub use onboarding::{
    checklist as onboarding_checklist, score as onboarding_score, ChecklistItem, OnboardingSnapshot,
};
pub use ports::{ConfigStore, JailRecord, JailStore, LinkStrike, StrikeStore};
pub use raid::{GateAction, JoinTracker, RaidConfig};
pub use reaction_roles::{ReactionBinding, ReactionRolesConfig};
pub use reports::ReportsConfig;
pub use scheduled::{ScheduledMessage, ScheduledMessagesConfig};
pub use social_alerts::{render_alert, SocialAlertsConfig, Watch};
pub use starboard::{effective_count, StarboardConfig};
pub use sticky::{StickyConfig, StickyEntry};
pub use structure_snapshot::{ChannelSnap, GuildStructureSnapshot, RoleSnap, SnapChannelKind};
pub use temp_voice::TempVoiceConfig;
pub use threat_urls::{find_threats, ThreatReason, ThreatUrlsConfig};
pub use ticket_queue::{QueueStatus, TicketQueueConfig, TicketQueueState};
pub use tickets::{
    format_transcript, is_close_command, SupportTicket, TicketOpenPlan, TicketPriorityRule,
    TicketStatus, TicketsConfig, TranscriptLine,
};
pub use verification::VerificationConfig;
pub use watchlist::{WatchEntry, WatchlistConfig};
pub use webhooks::{
    WebhooksConfig, EVENT_ANTINUKE, EVENT_CASE, EVENT_REPORT, EVENT_THREAT, EVENT_WATCH,
};
pub use welcome::WelcomeConfig;

/// Compose a per-guild config-blob key: `"{guild_id}:{base_key}"`.
///
/// One store can then hold isolated per-feature config for *many* guilds
/// (multi-guild hosting) without changing the [`ConfigStore`] signature: the
/// single-guild path keeps using the bare `*_BLOB_KEY` (and the api.airforce
/// backend, which is single-guild, is unaffected), while a multi-guild host
/// reads/writes via the `*_for_guild` config helpers. Guild ids are snowflakes
/// (digits only), so the `:` separator can never collide with a base key.
pub fn guild_blob_key(guild_id: &str, base_key: &str) -> String {
    format!("{guild_id}:{base_key}")
}

#[cfg(test)]
mod guild_config_tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Minimal in-memory [`ConfigStore`] for exercising the per-guild config
    /// layer without a real database.
    #[derive(Default)]
    struct MapStore(Mutex<HashMap<String, String>>);
    impl ConfigStore for MapStore {
        fn get_config_blob(&self, key: &str) -> Option<String> {
            self.0.lock().unwrap().get(key).cloned()
        }
        fn set_config_blob(&self, key: &str, value_json: &str) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .insert(key.to_string(), value_json.to_string());
            Ok(())
        }
    }

    #[test]
    fn guild_blob_key_is_prefixed_and_distinct_per_guild() {
        assert_eq!(
            guild_blob_key("123", "flood_filter_config"),
            "123:flood_filter_config"
        );
        assert_ne!(
            guild_blob_key("1", "link_filter_config"),
            guild_blob_key("2", "link_filter_config"),
        );
    }

    #[test]
    fn per_guild_configs_are_isolated_and_default_when_unset() {
        let s = MapStore::default();

        // Two guilds, same feature, different settings — must not collide.
        FloodFilterConfig {
            enabled: true,
            guild_id: "111".into(),
            channel_threshold: 4,
            ..Default::default()
        }
        .save_for_guild(&s, "111")
        .unwrap();
        FloodFilterConfig {
            enabled: true,
            guild_id: "222".into(),
            channel_threshold: 9,
            ..Default::default()
        }
        .save_for_guild(&s, "222")
        .unwrap();
        assert_eq!(
            FloodFilterConfig::load_for_guild(&s, "111").channel_threshold,
            4
        );
        assert_eq!(
            FloodFilterConfig::load_for_guild(&s, "222").channel_threshold,
            9
        );
        // A guild with nothing saved gets disabled defaults, never another guild's.
        assert!(!FloodFilterConfig::load_for_guild(&s, "333").enabled);

        // The same isolation holds for the link + jail configs.
        LinkFilterConfig {
            enabled: true,
            guild_id: "111".into(),
            strike_threshold: 5,
            ..Default::default()
        }
        .save_for_guild(&s, "111")
        .unwrap();
        assert_eq!(
            LinkFilterConfig::load_for_guild(&s, "111").strike_threshold,
            5
        );
        assert_eq!(
            LinkFilterConfig::load_for_guild(&s, "222").strike_threshold,
            3
        ); // default

        JailConfig {
            enabled: true,
            guild_id: "111".into(),
            jail_role_id: "9".into(),
            default_minutes: 30,
            ..Default::default()
        }
        .save_for_guild(&s, "111")
        .unwrap();
        assert_eq!(JailConfig::load_for_guild(&s, "111").default_minutes, 30);
        assert_eq!(JailConfig::load_for_guild(&s, "222").default_minutes, 0); // default

        ModConfig {
            mod_log_channel_id: "999".into(),
            ..Default::default()
        }
        .save_for_guild(&s, "111")
        .unwrap();
        assert_eq!(
            ModConfig::load_for_guild(&s, "111").mod_log_channel_id,
            "999"
        );
        assert_eq!(ModConfig::load_for_guild(&s, "222").mod_log_channel_id, ""); // default

        ai_mod::AiModConfig {
            enabled: true,
            guild_id: "111".into(),
            model: "m".into(),
            ..Default::default()
        }
        .save_for_guild(&s, "111")
        .unwrap();
        assert_eq!(ai_mod::AiModConfig::load_for_guild(&s, "111").model, "m");
        assert_eq!(ai_mod::AiModConfig::load_for_guild(&s, "222").model, ""); // default

        // Per-guild writes never touch the legacy single-guild (bare-key) blob,
        // so the api.airforce backend's single-guild path stays untouched.
        assert!(s.get_config_blob(flood_filter::CONFIG_BLOB_KEY).is_none());
        assert!(s.get_config_blob(link_filter::CONFIG_BLOB_KEY).is_none());
        assert!(s.get_config_blob(jail::CONFIG_BLOB_KEY).is_none());
    }
}
