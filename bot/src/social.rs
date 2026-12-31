//! Social alerts — the host side: provider adapters + the background poller.
//!
//! The [`airforce_modbot_core::SocialAlertsConfig`] core holds the per-guild
//! config; this module does the polling the core can't (it needs HTTP). Two
//! keyless providers ship today — YouTube (public RSS feed) and Reddit (public
//! JSON) — so a server can wire an alert with **no external API app**. A new
//! provider is one `match` arm in [`fetch_latest`]; nothing else changes.
//!
//! The poller runs next to the gateway (spawned from `main`), holding the store,
//! a serenity `Http` (Discord), optional Telegram bot token, and optional Slack
//! bot token. It never blocks moderation; a provider error is a silent skip.

use std::sync::Arc;
use std::time::Duration;

use serenity::all::{ChannelId, Http};

use airforce_modbot_core::social_alerts::CONFIG_BLOB_KEY;
use airforce_modbot_core::{render_alert, SocialAlertsConfig, Watch};

use crate::store::RedbStore;

/// How often to poll. YouTube/Reddit are fine at this cadence and it keeps us a
/// polite, low-volume caller.
const POLL_INTERVAL: Duration = Duration::from_secs(300);
const USER_AGENT: &str = "ModShield social-alerts (+https://modshield.xyz)";

/// One freshly-published item from a provider.
struct SocialItem {
    /// Stable external id used for dedup (video id / post id).
    id: String,
    title: String,
    url: String,
    author: String,
}

/// Spawn point: poll forever, announcing new items. Returns only if the HTTP
/// client can't be built (then social alerts are simply off for this run).
pub async fn run_poller(
    store: Arc<RedbStore>,
    http: Arc<Http>,
    tg_token: Option<String>,
    slack: Option<crate::slack::SlackRuntime>,
) {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("⚠️ social alerts: could not build HTTP client: {e} — disabled");
            return;
        }
    };
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        for (guild, json) in store.configs_with_suffix(CONFIG_BLOB_KEY) {
            let cfg: SocialAlertsConfig = match serde_json::from_str(&json) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.enabled {
                continue;
            }
            // Free-tier runtime clamp (in case config exceeded caps after downgrade).
            let premium = store.guild_has_premium(&guild, chrono::Utc::now().timestamp());
            let max_w = if premium {
                crate::billing::PREMIUM_SOCIAL_WATCHES
            } else {
                crate::billing::FREE_SOCIAL_WATCHES
            };
            for w in cfg.watches.iter().take(max_w) {
                let Some(item) = fetch_latest(&client, w).await else {
                    continue;
                };
                let key = w.key();
                let last = store.social_last_seen(&guild, &key);
                if last.as_deref() == Some(item.id.as_str()) {
                    continue; // already announced
                }
                // Record before posting so a transient post failure doesn't
                // re-announce the same item on the next tick.
                let _ = store.set_social_last_seen(&guild, &key, &item.id);
                // First-ever sighting: seed silently — don't dump the existing
                // latest item the moment an admin adds a watch.
                if last.is_none() {
                    continue;
                }
                let text =
                    render_alert(&w.message, &item.title, &item.url, &item.author, &w.source);
                post(&http, tg_token.as_deref(), slack.as_ref(), &guild, w, &text).await;
            }
        }
    }
}

async fn fetch_latest(client: &reqwest::Client, w: &Watch) -> Option<SocialItem> {
    match w.platform.to_lowercase().as_str() {
        "youtube" => fetch_youtube(client, w.source.trim()).await,
        "reddit" => fetch_reddit(client, w.source.trim().trim_start_matches("r/")).await,
        // Keyless Atom/RSS (full feed URL in `source`).
        "rss" | "atom" | "feed" => fetch_rss(client, w.source.trim()).await,
        // GitHub releases Atom: source = `owner/repo`
        "github" | "gh" => {
            let src = w.source.trim().trim_start_matches("https://github.com/");
            let feed = format!("https://github.com/{src}/releases.atom");
            fetch_rss(client, &feed).await
        }
        _ => None,
    }
}

/// Minimal Atom/RSS parser: first `<entry>` or `<item>`, id from
/// `<id>` / `<guid>` / `<link href>` / `<link>`.
async fn fetch_rss(client: &reqwest::Client, feed_url: &str) -> Option<SocialItem> {
    if !(feed_url.starts_with("https://") || feed_url.starts_with("http://")) {
        return None;
    }
    let body = client
        .get(feed_url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let entry = body
        .split("<entry")
        .nth(1)
        .or_else(|| body.split("<item").nth(1))?;
    // Drop attributes after entry/item tag open
    let entry = entry.split_once('>').map(|(_, r)| r).unwrap_or(entry);
    let id = between(entry, "<id>", "</id>")
        .or_else(|| between(entry, "<guid>", "</guid>"))
        .or_else(|| {
            // Atom link: <link href="..."
            let i = entry.find("href=\"")?;
            let rest = &entry[i + 6..];
            let end = rest.find('"')?;
            Some(&rest[..end])
        })
        .or_else(|| between(entry, "<link>", "</link>"))?
        .to_string();
    let title = decode_entities(
        between(entry, "<title>", "</title>")
            .or_else(|| between(entry, "<title type=\"html\">", "</title>"))
            .unwrap_or("Update"),
    );
    // Strip simple CDATA
    let title = title
        .trim()
        .trim_start_matches("<![CDATA[")
        .trim_end_matches("]]>")
        .to_string();
    let author = decode_entities(
        between(entry, "<name>", "</name>")
            .or_else(|| between(entry, "<dc:creator>", "</dc:creator>"))
            .or_else(|| between(entry, "<author>", "</author>"))
            .unwrap_or(""),
    );
    let url = between(entry, "<link>", "</link>")
        .map(|s| s.trim().to_string())
        .or_else(|| {
            let i = entry.find("href=\"")?;
            let rest = &entry[i + 6..];
            let end = rest.find('"')?;
            Some(rest[..end].to_string())
        })
        .unwrap_or_else(|| id.clone());
    if id.is_empty() {
        return None;
    }
    Some(SocialItem {
        id,
        title,
        url,
        author,
    })
}

/// YouTube: the public per-channel Atom feed. No API key. The first `<entry>` is
/// the newest upload.
async fn fetch_youtube(client: &reqwest::Client, channel_id: &str) -> Option<SocialItem> {
    let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={channel_id}");
    let body = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let entry = body.split("<entry>").nth(1)?;
    let vid = between(entry, "<yt:videoId>", "</yt:videoId>")?.to_string();
    let title = decode_entities(between(entry, "<title>", "</title>").unwrap_or(""));
    let author = decode_entities(between(entry, "<name>", "</name>").unwrap_or(""));
    Some(SocialItem {
        id: vid.clone(),
        title,
        url: format!("https://www.youtube.com/watch?v={vid}"),
        author,
    })
}

/// Reddit: the public `/new.json`. No API key, but a real User-Agent is required
/// or Reddit 429s.
async fn fetch_reddit(client: &reqwest::Client, subreddit: &str) -> Option<SocialItem> {
    let url = format!("https://www.reddit.com/r/{subreddit}/new.json?limit=1");
    let v: serde_json::Value = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let post = v.pointer("/data/children/0/data")?;
    let id = post.get("id")?.as_str()?.to_string();
    let title = post
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let author = post
        .get("author")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let permalink = post.get("permalink").and_then(|x| x.as_str()).unwrap_or("");
    Some(SocialItem {
        id,
        title,
        url: format!("https://www.reddit.com{permalink}"),
        author,
    })
}

/// Post an alert to Discord, Telegram, or Slack (`slack:TEAM` guild + channel `C…`).
async fn post(
    http: &Http,
    tg_token: Option<&str>,
    slack: Option<&crate::slack::SlackRuntime>,
    guild: &str,
    w: &Watch,
    text: &str,
) {
    if let Some(guild_chat) = guild.strip_prefix("tg:") {
        let chat_id = if w.channel_id.trim().is_empty() {
            guild_chat
        } else {
            w.channel_id.trim()
        };
        if let Some(token) = tg_token {
            let url = format!("https://api.telegram.org/bot{token}/sendMessage");
            let _ = reqwest::Client::new()
                .post(&url)
                .json(&serde_json::json!({ "chat_id": chat_id, "text": text }))
                .send()
                .await;
        }
    } else if guild.starts_with("slack:") {
        let ch = w.channel_id.trim();
        if !ch.is_empty() {
            if let Some(rt) = slack {
                let _ = crate::slack::post_channel_text_for_guild(rt, guild, ch, text).await;
            }
        }
    } else if let Ok(id) = w.channel_id.trim().parse::<u64>() {
        let _ = ChannelId::new(id).say(http, text).await;
    }
}

/// The substring between `a` and the next `b` after it.
fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let start = s.find(a)? + a.len();
    let rest = &s[start..];
    let end = rest.find(b)?;
    Some(&rest[..end])
}

/// Decode the handful of XML entities a feed title can carry.
fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_extracts_first_span() {
        assert_eq!(between("<a>hi</a><a>x</a>", "<a>", "</a>"), Some("hi"));
        assert_eq!(between("none", "<a>", "</a>"), None);
    }

    #[test]
    fn decode_handles_entities() {
        assert_eq!(decode_entities("Tom &amp; Jerry &lt;3"), "Tom & Jerry <3");
    }

    #[test]
    fn rss_entry_shape_parses_id_title() {
        // Unit-level: between helper used by fetch_rss
        let entry = r#"<id>tag:github.com,2008:Repository/1/v1.0</id>
<title>v1.0</title>
<link href="https://github.com/o/r/releases/tag/v1.0"/>
<author><name>bot</name></author>"#;
        assert_eq!(
            between(entry, "<id>", "</id>"),
            Some("tag:github.com,2008:Repository/1/v1.0")
        );
        assert_eq!(between(entry, "<title>", "</title>"), Some("v1.0"));
    }
}
