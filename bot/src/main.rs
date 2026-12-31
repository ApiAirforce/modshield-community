//! `airforce-modbot` — ModShield hosted moderation bot binary (Discord + Telegram + Slack).
//!
//! Loads the bootstrap config, opens the embedded store, connects to the Discord
//! gateway and runs the moderation event handler (anti-ad link filter +
//! escape-proof jail + strikes). Runtime configuration is done via slash commands.

mod ai;
mod api_actions;
mod appeals;
mod billing;
mod brand;
mod commands;
mod config;
mod dashboard;
mod giveaways;
mod handler;
mod integration;
mod invite_filter;
mod jail;
mod leads;
mod messaging;
mod panels;
mod reports;
mod scheduled;
mod security_headers;
mod skills;
mod slack;
mod social;
mod starboard_host;
mod store;
mod structure;
mod telegram;
mod telegram_mod;
mod ticket_queue;
mod tickets;
mod verification;
mod watchlist_host;
mod webhooks_out;

use std::sync::Arc;

use serenity::all::{Client, GatewayIntents};

use ai::{AiClassifier, ChatClassifier};

use config::BotConfig;
use handler::Handler;
use store::RedbStore;

#[tokio::main]
async fn main() {
    println!("airforce-modbot v{}", env!("CARGO_PKG_VERSION"));

    let cfg = match BotConfig::load("config.toml") {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "config error: {e}\n→ copy config.example.toml to config.toml and fill it in."
            );
            std::process::exit(1);
        }
    };

    let token = match cfg.resolve_token() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    let store = match RedbStore::open(&cfg.db_path) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("store error: {e}");
            std::process::exit(1);
        }
    };

    // Upgrade a legacy single-guild DB to the multi-guild (guild-scoped) key
    // scheme. Idempotent — a no-op on a fresh or already-migrated database.
    if let Err(e) = store.migrate_legacy_to_guild_keys() {
        eprintln!("⚠️ legacy → multi-guild migration failed: {e}");
    }

    // Community activity (Plan 23): compact → retain → close orphan voice.
    {
        let now = chrono::Utc::now().timestamp();
        match store.compact_activity_months(now, 45) {
            Ok(n) if n > 0 => println!("📊 activity compact: folded {n} day key(s) into months"),
            Err(e) => eprintln!("⚠️ activity compact: {e}"),
            _ => {}
        }
        match store.retain_activity(now, 100) {
            Ok(n) if n > 0 => println!("📊 activity retention: deleted {n} old key(s)"),
            Err(e) => eprintln!("⚠️ activity retention: {e}"),
            _ => {}
        }
        match store.close_orphan_voice_sessions(now, 6 * 3600) {
            Ok(n) if n > 0 => println!("📊 closed {n} orphan voice session(s)"),
            Err(e) => eprintln!("⚠️ voice session cleanup: {e}"),
            _ => {}
        }
    }

    // GUILD_MEMBERS + MESSAGE_CONTENT are privileged — enable them for this app
    // in the Discord Developer Portal (Bot → Privileged Gateway Intents).
    let intents = GatewayIntents::non_privileged()
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::MESSAGE_CONTENT;

    // AI moderation is wired only when the LLM key is present in the environment
    // (the var NAMED by [integration].api_key_env); otherwise it stays off and
    // never spends.
    let ai: Option<Arc<dyn AiClassifier>> = match ChatClassifier::from_config(&cfg.integration) {
        Some(c) => {
            println!("🤖 AI moderation available; enable per-guild with /setai");
            Some(Arc::new(c))
        }
        None => None,
    };

    let config = Arc::new(cfg);

    // Telegram bot token — used by the Telegram transport AND the dashboard
    // (Login Widget / getMe / getChatMember). Read once so both share it.
    let tg_token: Option<String> = if config.telegram.enabled {
        std::env::var(&config.telegram.token_env)
            .ok()
            .filter(|t| !t.trim().is_empty())
    } else {
        None
    };

    // Handles for the background pollers (social alerts + scheduled messages),
    // spawned after the client is built. Cloned here, before `tg_token`/`store`
    // are moved into the transports.
    let social_store = store.clone();
    let social_tg = tg_token.clone();
    let sched_store = store.clone();
    let sched_tg = tg_token.clone();
    let giveaway_store = store.clone();
    let ticket_store = store.clone();
    let appeals_store = store.clone();
    let verification_store = store.clone();
    let structure_store = store.clone();

    // Optional Slack Events API runtime (workspace moderation, keys `slack:{team}`).
    let slack_rt: Option<slack::SlackRuntime> = if config.slack.enabled {
        match config.slack.resolve_secrets() {
            Ok(secrets) => {
                let has_socket = secrets.app_token.is_some();
                let rt = slack::SlackRuntime::from_secrets(
                    secrets,
                    store.clone(),
                    config.clone(),
                    ai.clone(),
                );
                println!(
                    "💬 Slack moderation ON (HTTP /api/slack/events|commands{}; guild keys slack:TEAM_ID)",
                    if has_socket {
                        " + Socket Mode"
                    } else {
                        ""
                    }
                );
                Some(rt)
            }
            Err(e) => {
                eprintln!("⚠️ [slack] enabled but {e} — not starting Slack");
                None
            }
        }
    } else {
        None
    };
    // Full Slack runtime for pollers (per-workspace token resolve).
    let social_slack = slack_rt.clone();
    let sched_slack = slack_rt.clone();

    // Optional web dashboard — a small axum service sharing the same store. Off
    // unless [dashboard] is enabled with a base_url (Telegram login needs only
    // the bot token; Discord login is optional — see DashboardConfig::is_ready).
    // When Slack is on, its Events route is mounted on the same HTTP server.
    // Socket Mode: spawn exactly once — with dashboard (HTTP already served) OR
    // inside serve_standalone (never both).
    if config.dashboard.is_ready() {
        if let Some(ref rt) = slack_rt {
            slack::spawn_socket_mode_if_configured(rt);
        }
        let (ds_store, ds_config, ds_token, ds_tg, ds_slack) = (
            store.clone(),
            config.clone(),
            token.clone(),
            tg_token.clone(),
            slack_rt.clone(),
        );
        tokio::spawn(async move {
            dashboard::serve(ds_store, ds_config, ds_token, ds_tg, ds_slack).await
        });
    } else if config.dashboard.enabled {
        eprintln!("⚠️ [dashboard] enabled but base_url is empty — not starting it (set dashboard.base_url)");
        if let Some(rt) = slack_rt.clone() {
            let bind = config.slack.bind.clone();
            tokio::spawn(async move { slack::serve_standalone(rt, &bind).await });
        }
    } else if let Some(rt) = slack_rt.clone() {
        let bind = config.slack.bind.clone();
        tokio::spawn(async move { slack::serve_standalone(rt, &bind).await });
    }

    // ── Assistant skills ── additive; with nothing configured the registry is
    // empty and the bot behaves exactly as before (DMs ignored, no Telegram).
    let mut registry = skills::SkillRegistry::default();
    if let Some(api) = integration::BackendApi::from_env(&config.integration) {
        let api = Arc::new(api);
        registry.register(Box::new(skills::ai_chat::AskSkill { api: api.clone() }));
        registry.register(Box::new(skills::ai_chat::ModelsSkill { api }));
    }
    // /link + /balance come from a pluggable AccountBackend. The airforce preset
    // ships one; a different product implements the trait and swaps it in here.
    // With none configured, the account skills simply don't exist.
    if let Some(bridge) = integration::AirforceBridge::from_config(&config.integration) {
        let backend: Arc<dyn integration::AccountBackend> = Arc::new(bridge);
        registry.register(Box::new(skills::account::LinkSkill {
            backend: backend.clone(),
        }));
        registry.register(Box::new(skills::account::BalanceSkill { backend }));
    }
    if !registry.is_empty() {
        println!("🧩 skills: /{}", registry.names().join(" /"));
    }
    let registry = Arc::new(registry);

    // Optional Telegram transport — assistant skills over private chats + the
    // core moderation pipeline over groups, spawned next to the gateway like
    // the dashboard (same store, so per-chat config is `tg:<id>`-keyed rows).
    if config.telegram.enabled {
        match tg_token {
            Some(t) => {
                let (tg_skills, tg_store, tg_cfg, tg_ai) =
                    (registry.clone(), store.clone(), config.clone(), ai.clone());
                tokio::spawn(async move {
                    telegram::serve(t, tg_skills, tg_store, tg_cfg, tg_ai).await
                });
            }
            None => eprintln!(
                "⚠️ [telegram] enabled but ${} is not set — not starting it",
                config.telegram.token_env
            ),
        }
    }

    let handler = Handler::new(store, config, ai, registry);
    let mut client = match Client::builder(&token, intents)
        .event_handler(handler)
        .await
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("failed to build Discord client: {e}");
            std::process::exit(1);
        }
    };

    tokio::spawn(social::run_poller(
        social_store,
        client.http.clone(),
        social_tg,
        social_slack,
    ));
    tokio::spawn(scheduled::run_poller(
        sched_store,
        client.http.clone(),
        sched_tg,
        sched_slack,
    ));
    tokio::spawn(giveaways::run_poller(giveaway_store, client.http.clone()));
    tokio::spawn(tickets::run_poller(ticket_store, client.http.clone()));
    tokio::spawn(appeals::run_poller(appeals_store, client.http.clone()));
    tokio::spawn(verification::run_poller(
        verification_store,
        client.http.clone(),
    ));
    tokio::spawn(structure::run_snapshot_poller(
        structure_store,
        client.http.clone(),
    ));

    println!("airforce-modbot starting…");
    if let Err(e) = client.start().await {
        eprintln!("client error: {e}");
        std::process::exit(1);
    }
}
