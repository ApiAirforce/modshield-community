//! Threat-URL intel — pure host scoring for phishing / malware links.
//!
//! Complements the link filter: even if a domain is not on a whitelist check
//! (or link filter is off), known-bad hosts and Discord/Steam brand abuse still
//! get caught. Built-in blocklist + lookalike heuristics + admin extras.
//! Off by default.

use serde::{Deserialize, Serialize};

use crate::link_filter::{extract_link_hosts, host_is_whitelisted, normalize_host};
use crate::ports::ConfigStore;

pub const CONFIG_BLOB_KEY: &str = "threat_urls_config";

/// Curated high-signal phishing / scam hosts (suffix-matched like whitelist).
/// Not exhaustive — lookalike heuristics catch many variants.
const BUILTIN_BLOCKLIST: &[&str] = &[
    // Discord brand abuse (discord.gift is legitimate; hyphenated fakes are not)
    "discord-nitro.com",
    "discord-nitro.gift",
    "discordnitro.gift",
    "discord-app.com",
    "discordapp.gift",
    "discordgift.site",
    "discordgifts.com",
    "discord-give.com",
    "discordgiveaway.com",
    "free-nitro.com",
    "nitro-discord.com",
    "discordsteam.com",
    "steamdiscord.com",
    "discordc.gift",
    "dlscord.com",
    "dlscord.gift",
    "discrod.com",
    "discrod.gift",
    "dicsord.com",
    "discorcl.com",
    "discorde.com",
    "discordd.gift",
    "discordn.com",
    "discorl.com",
    // Steam gift phishing
    "steamcommunlty.com",
    "steamcomnunity.com",
    "steamcomminity.com",
    "steamcommunitty.com",
    "steamcommunity.ru",
    "steamcommunitiy.com",
    "steancommunity.com",
    "steamcommmunity.com",
    "steamcommunity.com.ru",
    // Crypto / wallet drains (common paste bait)
    "airdrop-claim.com",
    "claim-airdrop.com",
    "walletconnect-dapp.com",
];

/// Hosts that are never treated as Discord lookalikes.
const OFFICIAL_DISCORD: &[&str] = &[
    "discord.com",
    "discord.gg",
    "discordapp.com",
    "discordapp.net",
    "discord.media",
    "discordcdn.com",
    "discord.co",
    "dis.gd",
    "discord.new",
    "discord.gift",
    "discord.gifts",
    "discord.statuspage.io",
    "discordactivities.com",
    "discordsays.com",
];

const OFFICIAL_STEAM: &[&str] = &[
    "steampowered.com",
    "steamcommunity.com",
    "steamstatic.com",
    "steamserver.net",
    "valvesoftware.com",
    "steamgames.com",
];

/// Per-guild threat URL settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThreatUrlsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub guild_id: String,
    /// Extra blocked hosts (same matching rules as link-filter whitelist).
    #[serde(default)]
    pub extra_blocklist: Vec<String>,
    /// Never treat these hosts as threats (false-positive escape hatch).
    #[serde(default)]
    pub allowlist: Vec<String>,
    /// Catch non-official hosts that impersonate Discord (default on).
    #[serde(default = "d_true")]
    pub discord_lookalike: bool,
    /// Catch non-official hosts that impersonate Steam (default on).
    #[serde(default = "d_true")]
    pub steam_lookalike: bool,
    /// DM the author when a threat link is removed.
    #[serde(default = "d_true")]
    pub warn_user: bool,
    /// Write a Case note for staff audit trail.
    #[serde(default = "d_true")]
    pub log_case: bool,
    /// Count toward link strikes (shared strike store with link filter).
    #[serde(default = "d_true")]
    pub count_strike: bool,
    /// Jail when strike count reaches this (only if count_strike). Default 2.
    #[serde(default = "d_threshold")]
    pub strike_threshold: u32,
    /// Strike decay days (0 = never). Shared with link-filter decay when counting.
    #[serde(default)]
    pub decay_days: u32,
    /// Channels exempt from threat checks.
    #[serde(default)]
    pub exempt_channel_ids: Vec<String>,
    /// Roles exempt from threat checks.
    #[serde(default)]
    pub exempt_role_ids: Vec<String>,
}

fn d_true() -> bool {
    true
}
fn d_threshold() -> u32 {
    2
}

impl Default for ThreatUrlsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild_id: String::new(),
            extra_blocklist: Vec::new(),
            allowlist: Vec::new(),
            discord_lookalike: true,
            steam_lookalike: true,
            warn_user: true,
            log_case: true,
            count_strike: true,
            strike_threshold: d_threshold(),
            decay_days: 0,
            exempt_channel_ids: Vec::new(),
            exempt_role_ids: Vec::new(),
        }
    }
}

impl ThreatUrlsConfig {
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
            return Err("guild_id is required when threat URL intel is enabled".into());
        }
        if !(1..=20).contains(&self.strike_threshold) {
            return Err("strike_threshold must be between 1 and 20".into());
        }
        if self.decay_days > 3650 {
            return Err("decay_days must be 0 (never) .. 3650".into());
        }
        if self.extra_blocklist.len() > 2000 {
            return Err("extra_blocklist capped at 2000 entries".into());
        }
        if self.allowlist.len() > 1000 {
            return Err("allowlist capped at 1000 entries".into());
        }
        Ok(())
    }
}

/// True when `host` is on the admin allowlist.
pub fn is_allowlisted(host: &str, allowlist: &[String]) -> bool {
    host_is_whitelisted(host, allowlist)
}

/// True when host is covered by a list of pattern entries.
fn matches_list(host: &str, entries: &[&str]) -> bool {
    let owned: Vec<String> = entries.iter().map(|s| (*s).to_string()).collect();
    host_is_whitelisted(host, &owned)
}

fn matches_string_list(host: &str, entries: &[String]) -> bool {
    host_is_whitelisted(host, entries)
}

/// Discord brand abuse: host mentions Discord-like tokens but is not official.
pub fn is_discord_lookalike(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if matches_list(&h, OFFICIAL_DISCORD) {
        return false;
    }
    let compact = h.replace(['-', '_'], "");
    let needles = [
        "discord",
        "discrod",
        "dlscord",
        "dicsord",
        "discorcl",
        "discorde",
        "dizcord",
        "diiscord",
        "d1scord",
        "disc0rd",
        "discorclapp",
        "discordapp",
        "discordnitro",
        "freenitro",
    ];
    needles.iter().any(|n| compact.contains(n))
}

/// Steam brand abuse.
pub fn is_steam_lookalike(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if matches_list(&h, OFFICIAL_STEAM) {
        return false;
    }
    let compact = h.replace(['-', '_'], "");
    let needles = [
        "steamcommunity",
        "steampowered",
        "steamcommunit",
        "steamnitro",
        "steamgift",
        "steamcommunlty",
        "steancommunity",
        "steamcomminity",
    ];
    needles.iter().any(|n| compact.contains(n))
}

/// Why a host is considered a threat (for audit strings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreatReason {
    Builtin,
    ExtraBlocklist,
    DiscordLookalike,
    SteamLookalike,
}

impl ThreatReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "known-bad host",
            Self::ExtraBlocklist => "blocked host",
            Self::DiscordLookalike => "Discord lookalike",
            Self::SteamLookalike => "Steam lookalike",
        }
    }
}

/// Classify a single host. `None` = clean.
pub fn classify_host(host: &str, cfg: &ThreatUrlsConfig) -> Option<ThreatReason> {
    let h = normalize_host(host);
    if h.is_empty() {
        return None;
    }
    if is_allowlisted(&h, &cfg.allowlist) {
        return None;
    }
    if matches_string_list(&h, &cfg.extra_blocklist) {
        return Some(ThreatReason::ExtraBlocklist);
    }
    if matches_list(&h, BUILTIN_BLOCKLIST) {
        return Some(ThreatReason::Builtin);
    }
    if cfg.discord_lookalike && is_discord_lookalike(&h) {
        return Some(ThreatReason::DiscordLookalike);
    }
    if cfg.steam_lookalike && is_steam_lookalike(&h) {
        return Some(ThreatReason::SteamLookalike);
    }
    None
}

/// Threat hosts found in free text, with reasons (deduped by host).
pub fn find_threats(text: &str, cfg: &ThreatUrlsConfig) -> Vec<(String, ThreatReason)> {
    if !cfg.enabled {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for host in extract_link_hosts(text) {
        if !seen.insert(host.clone()) {
            continue;
        }
        if let Some(reason) = classify_host(&host, cfg) {
            out.push((host, reason));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_on() -> ThreatUrlsConfig {
        ThreatUrlsConfig {
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn official_discord_clean() {
        let c = cfg_on();
        assert!(classify_host("discord.com", &c).is_none());
        assert!(classify_host("cdn.discordapp.com", &c).is_none());
        assert!(classify_host("discord.gift", &c).is_none());
        assert!(classify_host("discord.gg", &c).is_none());
    }

    #[test]
    fn official_steam_clean() {
        let c = cfg_on();
        assert!(classify_host("steamcommunity.com", &c).is_none());
        assert!(classify_host("store.steampowered.com", &c).is_none());
    }

    #[test]
    fn discord_lookalike_trips() {
        let c = cfg_on();
        assert_eq!(
            classify_host("discord-nitro.gift", &c),
            Some(ThreatReason::Builtin)
        );
        assert_eq!(
            classify_host("free-nitro-discord.xyz", &c),
            Some(ThreatReason::DiscordLookalike)
        );
        assert_eq!(
            classify_host("dlscord.com", &c),
            Some(ThreatReason::Builtin)
        );
    }

    #[test]
    fn allowlist_overrides() {
        let mut c = cfg_on();
        c.allowlist = vec!["dlscord.com".into()];
        assert!(classify_host("dlscord.com", &c).is_none());
    }

    #[test]
    fn extra_blocklist() {
        let mut c = cfg_on();
        c.extra_blocklist = vec!["evil.example".into()];
        assert_eq!(
            classify_host("evil.example", &c),
            Some(ThreatReason::ExtraBlocklist)
        );
        assert_eq!(
            classify_host("sub.evil.example", &c),
            Some(ThreatReason::ExtraBlocklist)
        );
    }

    #[test]
    fn find_in_message() {
        let c = cfg_on();
        let hits = find_threats("check https://dlscord.com/nitro free!", &c);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "dlscord.com");
    }

    #[test]
    fn disabled_finds_nothing() {
        let c = ThreatUrlsConfig::default();
        assert!(find_threats("https://dlscord.com", &c).is_empty());
    }

    #[test]
    fn validate_bounds() {
        let mut c = cfg_on();
        c.guild_id = "1".into();
        c.strike_threshold = 0;
        assert!(c.validate().is_err());
        c.strike_threshold = 2;
        assert!(c.validate().is_ok());
    }
}
