/**
 * Marketing feature pages (English product copy).
 * Docs stay under /docs/features/* for setup and configuration details.
 */

export type FeatureCategory = "moderation" | "community";

export type FeaturePage = {
  /** URL segment under /features/ */
  slug: string;
  icon: string;
  title: string;
  /** Meta + social description */
  description: string;
  /** Hero lead under the title */
  lead: string;
  /** Short proof chips under the hero */
  highlights: string[];
  /** Benefit blocks (why it matters) */
  benefits: { title: string; body: string }[];
  /** Narrative steps: how the feature behaves in practice */
  howItWorks: { title: string; body: string }[];
  /** Concrete situations communities face */
  scenarios: { title: string; body: string }[];
  /** What you can tune (high level — deep detail stays in docs) */
  youControl: string[];
  /** Platform coverage blurb */
  platforms: string;
  /** Short FAQ */
  faq: { q: string; a: string }[];
  /** Related feature slugs for cross-links */
  pairsWith: string[];
  /** Matching docs slug under /docs/ */
  docsSlug: string;
  /** Defaults to moderation when omitted (core defences). */
  category?: FeatureCategory;
};

export const FEATURE_CATEGORY_LABEL: Record<FeatureCategory, string> = {
  moderation: "Moderation",
  community: "Community",
};

export function featureCategory(f: FeaturePage): FeatureCategory {
  return f.category ?? "moderation";
}

/** Per-page accent + structure so product pages do not all feel identical. */
export type FeatureTheme =
  | "violet"
  | "cyan"
  | "emerald"
  | "amber"
  | "rose"
  | "sky"
  | "orange"
  | "indigo"
  | "teal"
  | "fuchsia";

export type FeatureLayout = "split" | "split-flip" | "stack" | "spotlight";
export type FeatureMock = "dashboard" | "stream" | "hub";

export type FeatureVisual = {
  theme: FeatureTheme;
  layout: FeatureLayout;
  mock: FeatureMock;
};

const FEATURE_VISUAL: Record<string, FeatureVisual> = {
  "link-filter": { theme: "violet", layout: "split", mock: "stream" },
  "threat-urls": { theme: "rose", layout: "split-flip", mock: "stream" },
  "flood-filter": { theme: "cyan", layout: "split-flip", mock: "stream" },
  reports: { theme: "amber", layout: "split", mock: "dashboard" },
  watchlist: { theme: "sky", layout: "split-flip", mock: "dashboard" },
  webhooks: { theme: "indigo", layout: "stack", mock: "stream" },
  automod: { theme: "indigo", layout: "split", mock: "dashboard" },
  jail: { theme: "amber", layout: "spotlight", mock: "dashboard" },
  raid: { theme: "rose", layout: "split-flip", mock: "stream" },
  antinuke: { theme: "orange", layout: "stack", mock: "stream" },
  "ai-moderation": { theme: "fuchsia", layout: "spotlight", mock: "dashboard" },
  cases: { theme: "sky", layout: "split", mock: "dashboard" },
  verification: { theme: "emerald", layout: "split", mock: "hub" },
  appeals: { theme: "rose", layout: "stack", mock: "dashboard" },
  leveling: { theme: "emerald", layout: "stack", mock: "hub" },
  "reaction-roles": { theme: "teal", layout: "split", mock: "hub" },
  welcome: { theme: "sky", layout: "split-flip", mock: "hub" },
  "custom-commands": { theme: "indigo", layout: "split", mock: "dashboard" },
  "social-alerts": { theme: "orange", layout: "stack", mock: "stream" },
  scheduled: { theme: "amber", layout: "split-flip", mock: "dashboard" },
  "temp-voice": { theme: "cyan", layout: "spotlight", mock: "hub" },
  giveaways: { theme: "fuchsia", layout: "stack", mock: "hub" },
  starboard: { theme: "amber", layout: "split", mock: "stream" },
  tickets: { theme: "teal", layout: "split-flip", mock: "dashboard" },
  sticky: { theme: "indigo", layout: "split-flip", mock: "stream" },
};

export function featureVisual(f: FeaturePage): FeatureVisual {
  if (FEATURE_VISUAL[f.slug]) return FEATURE_VISUAL[f.slug];
  return featureCategory(f) === "community"
    ? { theme: "teal", layout: "stack", mock: "hub" }
    : { theme: "violet", layout: "split", mock: "dashboard" };
}

export const FEATURE_PAGES: FeaturePage[] = [
  {
    slug: "link-filter",
    icon: "🔗",
    title: "Link & invite filter",
    description:
      "Stop advertising and foreign Discord invites the moment they land — with real invite resolution, allowlists, and decaying strikes.",
    lead: "Advertising and raid invites die in the channel they appear in. ModShield resolves Discord invites to the real guild, follows common vanity shorteners when it can, and escalates repeat offenders without you babysitting chat.",
    highlights: [
      "Discord and Telegram",
      "Invite → real guild resolution",
      "Strike → jail pipeline",
      "Off until you enable it",
    ],
    benefits: [
      {
        title: "Real guild resolution",
        body: "Unknown invites are resolved to their target server — not just matched as a string — so raiders cannot hide behind wrappers, multi-hop vanity links, or “harmless looking” short URLs.",
      },
      {
        title: "Your allowlist, your rules",
        body: "Whitelist apex domains or wildcards like *.cdn.example.com. Exempt trusted roles, channels, or specific (user, channel) pairs when partners need to post links staff should ignore.",
      },
      {
        title: "Escalation that cools down",
        body: "Strikes decay on a window you set. First hits can delete or warn; repeats can jail — without a permanent rap sheet for a one-off mistake.",
      },
      {
        title: "Same brain on both platforms",
        body: "Allowlist policy is shared conceptually across Discord and Telegram; enforcement matches what each platform can do (delete, restrict, strike).",
      },
    ],
    howItWorks: [
      {
        title: "1. A message lands",
        body: "ModShield inspects links and Discord invites before the channel fills with copy-paste ads. Invites are followed to their real destination guild when the platform allows resolution.",
      },
      {
        title: "2. Allowlist decides",
        body: "Whitelisted domains pass. Everything else is treated as unwanted advertising unless an exemption (role, channel, or pair) applies.",
      },
      {
        title: "3. Action + memory",
        body: "The message can be deleted, the author DMed, and a strike recorded. Repeat hits escalate according to your policy — including jail — and strikes can decay so clean members are not stuck forever.",
      },
    ],
    scenarios: [
      {
        title: "Competing server spam",
        body: "Someone drops dsc.gg / discord.gg invites for a rival community. Resolution hits the real guild ID so rebranded vanity links still trip the filter.",
      },
      {
        title: "Phishing and “free nitro”",
        body: "Short links and lookalike domains fail the allowlist. Staff domains stay whitelisted; everything else is removed in one pass.",
      },
      {
        title: "Partner promo channels",
        body: "A #partners channel or partner role is exempt so legitimate campaigns post freely without turning the filter off server-wide.",
      },
    ],
    youControl: [
      "Enable / disable per server",
      "Domain allowlist and wildcards",
      "Strike thresholds and decay window",
      "Delete, warn, DM, jail actions",
      "Role, channel, and pair exemptions",
    ],
    platforms:
      "Discord and Telegram. Invite resolution and vanity following are Discord-oriented; Telegram uses the same allowlist mindset with platform-native deletes and restrictions.",
    faq: [
      {
        q: "Will it delete every link?",
        a: "No. Only non-whitelisted links (and invites, depending on settings). Your allowlist and exemptions define what is allowed.",
      },
      {
        q: "What about vanity invite shorteners?",
        a: "Common vanity hosts are followed when possible so the filter judges the real destination, not just the short URL string.",
      },
      {
        q: "Where do I configure it?",
        a: "Dashboard → Link filter, or slash /whitelist and /setfilter. Full steps live in the setup guide.",
      },
    ],
    pairsWith: ["flood-filter", "jail", "cases", "automod", "threat-urls"],
    docsSlug: "features/link-filter",
  },
  {
    slug: "threat-urls",
    icon: "☠️",
    title: "Threat-URL intel",
    description:
      "Catch phishing and Discord/Steam lookalike links with a built-in list, admin blocklist, and brand-abuse heuristics — even when your link whitelist is lenient.",
    lead: "Scammers do not need an invite — they need a fake nitro or steam URL that looks almost real. Threat-URL intel deletes those the moment they land.",
    highlights: [
      "Built-in bad hosts",
      "Discord / Steam lookalikes",
      "Admin extra blocklist",
      "Strikes + cases",
    ],
    benefits: [
      {
        title: "Independent of the allowlist",
        body: "Link filter answers “is this domain approved?”. Threat intel answers “is this domain dangerous?” — enable either or both.",
      },
      {
        title: "Lookalike heuristics",
        body: "Hosts that impersonate Discord or Steam without being official are treated as threats, not just an exact string match on yesterday’s scam list.",
      },
      {
        title: "Staff visibility",
        body: "Optional Case notes and strike counting feed the same escalation path as ads — jail after repeats if you want.",
      },
      {
        title: "Escape hatch",
        body: "Allowlist a host that was a false positive without turning the whole system off.",
      },
    ],
    howItWorks: [
      {
        title: "1. Extract links",
        body: "Every human message is scanned for link hosts the same way the link filter does.",
      },
      {
        title: "2. Classify",
        body: "Built-in blocklist, your extras, then Discord/Steam lookalike rules (if enabled).",
      },
      {
        title: "3. Remove and escalate",
        body: "Message deleted, optional DM, Case, and strikes toward jail at your threshold.",
      },
    ],
    scenarios: [
      {
        title: "Fake nitro paste",
        body: "A user posts discord-nitro.gift — deleted even if “.gift” domains are not on your mind.",
      },
      {
        title: "Steam gift phishing",
        body: "Lookalike steamcommunity hosts trip without you hand-maintaining every typo domain.",
      },
      {
        title: "Partner false positive",
        body: "A rare host that looks suspicious but is yours goes on the allowlist once.",
      },
    ],
    youControl: [
      "Enable / disable",
      "extra_blocklist and allowlist",
      "Discord / Steam lookalike toggles",
      "Strike threshold and decay",
      "Channel and role exemptions",
    ],
    platforms: "Discord. Off by default.",
    faq: [
      {
        q: "Does this replace the link filter?",
        a: "No. Use both: whitelist for “only these domains”, threat intel for “never these scams”.",
      },
      {
        q: "Is the built-in list complete?",
        a: "No list is. Lookalikes catch many variants; extra_blocklist covers what you still see.",
      },
    ],
    pairsWith: ["link-filter", "automod", "jail", "cases"],
    docsSlug: "features/threat-urls",
  },
  {
    slug: "reports",
    icon: "🚩",
    title: "Member reports",
    description:
      "Members flag problem users with /report — staff get a clean channel embed and an optional case note.",
    lead: "Not every incident needs a public callout. Reports give members a private path to staff without filling #general with drama.",
    highlights: [
      "/report for everyone",
      "Staff channel embed",
      "Optional case note",
      "Per-reporter cooldown",
    ],
    benefits: [
      {
        title: "Low friction for members",
        body: "One slash command with a user and a reason — no hunting for the right staff DM.",
      },
      {
        title: "Structured for staff",
        body: "Embed includes reported, reporter, channel, and reason so triage is one glance.",
      },
      {
        title: "Audit trail",
        body: "Optional Case notes keep reports next to warns and bans in the same history.",
      },
      {
        title: "Anti-spam",
        body: "Cooldownools and minimum reason length reduce drive-by report abuse.",
      },
    ],
    howItWorks: [
      {
        title: "1. Member runs /report",
        body: "They pick a user and write what happened (minimum length configurable).",
      },
      {
        title: "2. Staff channel receives",
        body: "An embed lands in your configured staff channel without pinging everyone.",
      },
      {
        title: "3. Optional case",
        body: "If log_case is on, a note is stored on the reported user for later context.",
      },
    ],
    scenarios: [
      {
        title: "Harassment in DMs mentioned in chat",
        body: "A member reports without re-posting the content in public.",
      },
      {
        title: "Scam attempt",
        body: "Staff see the report next to any threat-URL or automod hits on the same user.",
      },
      {
        title: "False report spam",
        body: "Cooldownold stops one person flooding the staff channel.",
      },
    ],
    youControl: [
      "staff_channel_id",
      "min_reason_chars",
      "cooldown_secs",
      "log_case / ephemeral_ack",
    ],
    platforms: "Discord slash command. Off by default.",
    faq: [
      {
        q: "Can anyone use /report?",
        a: "Yes when the feature is enabled — it is not limited to Manage Server.",
      },
      {
        q: "Does it ban anyone?",
        a: "No. It only notifies staff (and optionally logs a case). Staff decide the action.",
      },
    ],
    pairsWith: ["cases", "appeals", "jail", "threat-urls"],
    docsSlug: "features/reports",
  },
  {
    slug: "watchlist",
    icon: "👀",
    title: "Watchlist",
    description:
      "Flag users so staff get a quiet alert when they join or speak — without a public callout.",
    lead: "Some people need eyes, not a ban yet. The watchlist keeps staff informed with cool-downs so alerts stay useful.",
    highlights: [
      "/watch for staff",
      "Join + message alerts",
      "5-minute cooldown",
      "Webhook event support",
    ],
    benefits: [
      {
        title: "Low drama",
        body: "Alerts go to a staff channel — members never see the flag.",
      },
      {
        title: "Context preserved",
        body: "Each entry stores a reason so the next mod on shift knows why the person is watched.",
      },
      {
        title: "Not spam",
        body: "Per-user cooldowns stop a chatty watched user from flooding the staff channel.",
      },
      {
        title: "Automation-ready",
        body: "Outbound webhooks can receive the same watch events as the channel alert.",
      },
    ],
    howItWorks: [
      {
        title: "1. Staff add a user",
        body: "/watch add or the dashboard watchlist form — optional reason.",
      },
      {
        title: "2. They join or speak",
        body: "If enabled, ModShield posts a short alert with the stored reason.",
      },
      {
        title: "3. Staff decide",
        body: "No automatic ban — the list is signal, not punishment.",
      },
    ],
    scenarios: [
      {
        title: "Repeat rule-bender",
        body: "Not worth a jail yet, but every mod should notice when they reappear.",
      },
      {
        title: "Raid scout",
        body: "An account that poked the server once is watched on rejoin.",
      },
    ],
    youControl: [
      "alert_channel_id",
      "alert_on_join / alert_on_message",
      "entries list",
    ],
    platforms: "Discord. Off by default.",
    faq: [
      {
        q: "Can members see the watchlist?",
        a: "No. Only staff with dashboard or Manage Server slash access manage it.",
      },
    ],
    pairsWith: ["reports", "cases", "webhooks", "raid"],
    docsSlug: "features/watchlist",
  },
  {
    slug: "webhooks",
    icon: "📡",
    title: "Outbound webhooks",
    description:
      "POST JSON moderation events to n8n, Zapier, Discord, or your own backend — with optional HMAC signatures.",
    lead: "ModShield does not lock your audit trail inside the bot. Point a URL and receive cases, anti-nuke trips, reports, threats, and watch alerts.",
    highlights: [
      "case · antinuke · report · threat · watch",
      "Optional HMAC secret",
      "Async fire-and-forget",
      "Filter by event list",
    ],
    benefits: [
      {
        title: "Your stack, your rules",
        body: "Forward events into tickets, paging, or SIEM without polling the API.",
      },
      {
        title: "Signed payloads",
        body: "Optional shared secret produces X-ModShield-Signature for verification.",
      },
      {
        title: "Selective",
        body: "Empty events list = all; or whitelist only the event names you care about.",
      },
      {
        title: "Safe defaults",
        body: "Off until you set a URL. Failures log server-side and never block moderation.",
      },
    ],
    howItWorks: [
      {
        title: "1. Enable + URL",
        body: "Dashboard → Outbound webhooks. HTTPS recommended.",
      },
      {
        title: "2. Something fires",
        body: "A case is written, a report lands, anti-nuke trips, …",
      },
      {
        title: "3. JSON POST",
        body: "Body includes event, guild_id, ts, and a data object for that event.",
      },
    ],
    scenarios: [
      {
        title: "Page on-call",
        body: "Anti-nuke events open a PagerDuty / Slack bridge.",
      },
      {
        title: "Mirror cases",
        body: "Every ban/warn streams into an internal audit warehouse.",
      },
    ],
    youControl: ["url", "secret", "events filter"],
    platforms: "Any HTTPS receiver. Works with Discord webhook URLs if your bridge accepts raw JSON.",
    faq: [
      {
        q: "Does it send Discord embeds?",
        a: "It sends JSON. Use a small adapter if you need Discord-native embeds.",
      },
    ],
    pairsWith: ["cases", "antinuke", "reports", "watchlist"],
    docsSlug: "features/webhooks",
  },
  {
    slug: "flood-filter",
    icon: "🌊",
    title: "Flood & raid filter",
    description:
      "Catch burst spam, cross-channel spam, and identical-content spam in one sliding window — then clear the burst in a single bulk delete.",
    lead: "Raid spam is not one message — it is a burst. ModShield watches channel spread, message rate, and identical content together, then removes the whole burst instead of fighting message-by-message.",
    highlights: [
      "Sliding window per user",
      "Burst / spread / duplicate signals",
      "Bulk cleanup when possible",
      "Trip memory across restarts",
    ],
    benefits: [
      {
        title: "One window, three signals",
        body: "Trip on how wide the spam spreads, how fast it lands, or whether the same content is pasted everywhere — classic floods and coordinated paste raids in one policy.",
      },
      {
        title: "Bulk cleanup",
        body: "Where the platform allows it, the burst is cleared in one bulk delete instead of a hundred round-trips that lose the race to the next paste.",
      },
      {
        title: "Memory across restarts",
        body: "Optional trip memory means a bot restart does not forgive an active raider mid-attack.",
      },
      {
        title: "Scoped to what hurts",
        body: "Watch all messages, attachments, or links only — so image dumps and link storms can be treated differently from normal chat.",
      },
    ],
    howItWorks: [
      {
        title: "1. Watch the window",
        body: "Each user is scored inside a sliding time window: message count, how many channels they hit, and optional identical-content repeats.",
      },
      {
        title: "2. Trip the policy",
        body: "When a threshold trips, ModShield treats the recent burst as one incident — not eight separate “oops” events.",
      },
      {
        title: "3. Clean and escalate",
        body: "Bulk delete where possible, then apply your shared strike / jail / timeout policy so flood handling matches the rest of moderation.",
      },
    ],
    scenarios: [
      {
        title: "Emoji / sticker storms",
        body: "A user fills five channels in ten seconds. Spread + rate trip together even if no single message looks “bad”.",
      },
      {
        title: "Copy-paste raid",
        body: "Identical scam text lands across channels. Identical-content mode collapses the pattern into one cleanup.",
      },
      {
        title: "Attachment dump",
        body: "Scope to attachments so image floods are caught without punishing normal conversation pace.",
      },
    ],
    youControl: [
      "Rate, spread, and duplicate thresholds",
      "Window length",
      "Message scope (all / attachments / links)",
      "Action on trip (delete, strike, jail…)",
      "Exemptions and trip memory",
    ],
    platforms:
      "Discord and Telegram. Bulk delete quality depends on platform APIs; the scoring model is shared.",
    faq: [
      {
        q: "Will fast typers get punished?",
        a: "Thresholds are yours. Set them for raid scale, exempt staff/bots, and tune until normal chat stays quiet.",
      },
      {
        q: "Does it replace raid join protection?",
        a: "No. Flood filter is message-side. Pair it with Raid protection for join waves at the door.",
      },
    ],
    pairsWith: ["raid", "link-filter", "jail", "cases"],
    docsSlug: "features/flood-filter",
  },
  {
    slug: "automod",
    icon: "🧹",
    title: "Content automod",
    description:
      "Blocklists, caps, mentions, emoji spam, zalgo, and duplicates — with exemptions and regex compiled once so pathological patterns cannot stall the bot.",
    lead: "Classic automod, built for production. Every rule maps into the same strike and case pipeline as the rest of ModShield — not a separate half-finished system.",
    highlights: [
      "Substring / word / regex lists",
      "Caps, mentions, emoji, zalgo",
      "Shared cases & actions",
      "Safe regex compilation",
    ],
    benefits: [
      {
        title: "Blocklists that scale",
        body: "Substring, whole-word, or regex. Patterns are compiled once and size-limited so a bad expression cannot freeze message handling for the whole server.",
      },
      {
        title: "More than keywords",
        body: "Caps ratio, mention spam, emoji spam, zalgo, and duplicate flooding cover the noisy cases keyword lists miss.",
      },
      {
        title: "One action model",
        body: "Delete, warn, timeout, or jail — with the same exemptions and cases you already trust on other filters.",
      },
      {
        title: "Staff-friendly exemptions",
        body: "Keep automod strict in public channels while mods, bots, and ticket channels stay productive.",
      },
    ],
    howItWorks: [
      {
        title: "1. Rules you enable",
        body: "Each automod rule is optional. Turn on only the signals your community actually needs.",
      },
      {
        title: "2. Match and classify",
        body: "Messages are checked against blocklists and behavioural rules. Regexes are precompiled for predictable performance.",
      },
      {
        title: "3. Act through the shared pipeline",
        body: "Hits become the same deletes, strikes, cases, and jails as link filter or human /warn — one audit trail.",
      },
    ],
    scenarios: [
      {
        title: "Slur / scam word lists",
        body: "Whole-word mode reduces false positives on substrings while still catching clear abuse terms.",
      },
      {
        title: "Mention raids",
        body: "Mention-spam rules stop @everyone-style harassment without disabling mentions for everyone permanently.",
      },
      {
        title: "Decorative zalgo names/text",
        body: "Zalgo detection keeps channels readable when attackers paste combining-character walls.",
      },
    ],
    youControl: [
      "Which rule types are on",
      "Blocklist entries and match mode",
      "Per-rule action severity",
      "Role and channel exemptions",
      "Duplicate / caps / emoji thresholds",
    ],
    platforms: "Discord and Telegram for core text rules; some Discord-only signals depend on platform features.",
    faq: [
      {
        q: "Is this Discord AutoMod?",
        a: "No. It is ModShield’s own engine, shared with Telegram and wired into cases, strikes, and jail.",
      },
      {
        q: "Can regex take the bot down?",
        a: "Patterns are compiled once and size-limited. Pathological lists are rejected rather than run unbounded.",
      },
    ],
    pairsWith: ["link-filter", "cases", "jail", "ai-moderation"],
    docsSlug: "features/automod",
  },
  {
    slug: "jail",
    icon: "🔒",
    title: "Escape-proof jail",
    description:
      "Snapshot roles, strip them, restore on release — and re-apply the jail if they leave and rejoin.",
    lead: "A timeout they can wait out is not a jail. ModShield snapshots roles, applies the jail role, and re-applies it if the member leaves and comes back — timed or indefinite.",
    highlights: [
      "Role snapshot + restore",
      "Survives leave/rejoin",
      "Timed or indefinite",
      "Filter + mod escalation target",
    ],
    benefits: [
      {
        title: "Survives leave/rejoin",
        body: "Jail state is remembered. Leaving to clear roles does not clear the sentence — a classic timeout exploit is gone.",
      },
      {
        title: "Clean restore",
        body: "On release, previous roles come back from what was stored — not a guess about what they “should” have had.",
      },
      {
        title: "Both platforms",
        body: "On Telegram, the same policy drives a supergroup restriction so Discord and TG feel consistent for your team.",
      },
      {
        title: "One escalation target",
        body: "Link filter, flood, automod, and human mods can all send someone to the same jail instead of inventing five half-measures.",
      },
    ],
    howItWorks: [
      {
        title: "1. Jail is applied",
        body: "ModShield stores the member’s roles, removes them, and assigns your jail role (or applies a Telegram restriction).",
      },
      {
        title: "2. Escape attempts fail",
        body: "If they leave and rejoin, the jail is re-applied from stored state until the sentence ends or staff release them.",
      },
      {
        title: "3. Release restores",
        body: "Timed jails expire automatically. Manual release restores the snapshot so people return to a known permission set.",
      },
    ],
    scenarios: [
      {
        title: "Repeat advertisers",
        body: "Link filter escalates to jail after N strikes — they can read rules in a muted state without posting ads.",
      },
      {
        title: "Heated argument cool-down",
        body: "Staff jail for an hour instead of a permanent ban when the goal is de-escalation, not exile.",
      },
      {
        title: "Cross-platform consistency",
        body: "The same “this person is restricted” concept applies in Telegram groups with ban-users permission.",
      },
    ],
    youControl: [
      "Jail role (and optional channel)",
      "Default durations",
      "Which filters may escalate to jail",
      "Who can jail/unjail as staff",
    ],
    platforms:
      "Discord (role snapshot) and Telegram (supergroup restrictions). Bot needs permission to manage roles / restrict members.",
    faq: [
      {
        q: "Is jail the same as timeout?",
        a: "No. Timeout is temporary platform mute. Jail is role-based (or TG restriction) with leave/rejoin persistence.",
      },
      {
        q: "What if they had a boost role?",
        a: "Snapshot/restore aims to put back what was taken; edge cases are covered in the setup guide.",
      },
    ],
    pairsWith: ["link-filter", "flood-filter", "cases", "automod"],
    docsSlug: "features/jail",
  },
  {
    slug: "raid",
    icon: "🚨",
    title: "Raid protection",
    description:
      "Join gate on account age and avatar, plus join-velocity lockdown that latches until you lift it.",
    lead: "When a wave of new accounts hits the door, you need a gate — and a latch. ModShield screens joiners and can lock the front door the moment velocity spikes.",
    highlights: [
      "Account age gate",
      "Avatar requirements",
      "Latching velocity lockdown",
      "Operator-controlled lift",
    ],
    benefits: [
      {
        title: "Join gate",
        body: "Kick, ban, or quarantine accounts that are too new or have no avatar — thresholds you set per server, not a one-size global guess.",
      },
      {
        title: "Velocity lockdown",
        body: "When joins exceed your rate, lockdown latches and screens every arrival until a human lifts it — raids do not “time out” into free entry.",
      },
      {
        title: "Operator control",
        body: "You decide the bar for “suspicious” and when the server is ready to open again. The bot enforces; staff command the all-clear.",
      },
      {
        title: "Pairs with flood defence",
        body: "Join protection stops the door. Flood filter cleans the people who already got inside with message storms.",
      },
    ],
    howItWorks: [
      {
        title: "1. Someone joins",
        body: "Account age and avatar rules run immediately. Accounts that fail the gate never settle into the member list as trusted chatters.",
      },
      {
        title: "2. Velocity is watched",
        body: "If joins per minute spike, lockdown engages and stays engaged until lifted — not a brief blip attackers wait out.",
      },
      {
        title: "3. Staff clear the flag",
        body: "When the wave ends, you lift lockdown from the dashboard or commands and normal joins resume under your gate rules.",
      },
    ],
    scenarios: [
      {
        title: "Token / bot account waves",
        body: "Brand-new accounts with default avatars fail the gate while legitimate users with history pass.",
      },
      {
        title: "Coordinated raid hour",
        body: "Velocity lockdown freezes the door so mods can clean channels without a firehose of new IDs.",
      },
      {
        title: "Event launches",
        body: "Temporarily relax age rules for a big launch day, then tighten again — without rewriting your whole stack.",
      },
    ],
    youControl: [
      "Minimum account age",
      "Avatar required or not",
      "Gate action (kick / ban / quarantine)",
      "Join velocity threshold",
      "Lockdown lift process",
    ],
    platforms: "Primarily Discord join lifecycle; combine with flood filter for in-chat raids on both platforms.",
    faq: [
      {
        q: "Will real new users get kicked?",
        a: "Set age low enough for your community, or use quarantine instead of ban. Exemptions and tuning are part of setup.",
      },
      {
        q: "Does lockdown ban everyone?",
        a: "Lockdown screens arrivals by your policy until you lift it — it is a latch, not an automatic mass ban of existing members.",
      },
    ],
    pairsWith: ["flood-filter", "jail", "cases", "antinuke"],
    docsSlug: "features/raid",
  },
  {
    slug: "antinuke",
    icon: "🧨",
    title: "Anti-nuke",
    description:
      "Stop a rogue or compromised admin from mass-deleting channels or mass-banning — fail closed, never on a guess.",
    lead: "One compromised admin can empty a server in minutes. Anti-nuke watches the audit log, strips roles when thresholds trip, and alerts you — without false-firing on real owner work.",
    highlights: [
      "Audit-log driven",
      "Mass delete / mass ban trips",
      "Role strip + alert",
      "Structure snapshot recovery",
    ],
    benefits: [
      {
        title: "Audit-log aware",
        body: "Mass channel/role deletes and mass bans are tied to real moderation events — not vibes from a single missing channel.",
      },
      {
        title: "Fail closed on uncertainty",
        body: "Better to miss a borderline case than strip a real admin on a guess. Dry-run mode lets you observe before you enforce.",
      },
      {
        title: "Trusted exemptions",
        body: "Owner and trusted actors stay exempt so legitimate rebuilds, migrations, and cleanups are not treated as attacks.",
      },
      {
        title: "Recover the shell",
        body: "Optional structure snapshots capture roles and channels so you can recreate what a nuke deleted — not just stop the actor.",
      },
    ],
    howItWorks: [
      {
        title: "1. Watch the audit log",
        body: "Destructive admin actions are counted per actor over a short window.",
      },
      {
        title: "2. Threshold trips",
        body: "Non-trusted actors who exceed mass-delete or mass-ban limits are treated as a nuke attempt.",
      },
      {
        title: "3. Contain, alert, recover",
        body: "Roles can be stripped and operators alerted. If a pre-nuke structure snapshot exists, restore missing roles and channels from the dashboard.",
      },
    ],
    scenarios: [
      {
        title: "Stolen admin token",
        body: "A script starts deleting channels. Anti-nuke strips the actor mid-run and pings staff; restore brings categories back from the last snapshot.",
      },
      {
        title: "Rogue co-owner drama",
        body: "A trusted-list mistake still needs dry-run first — then enforce once thresholds match your risk tolerance.",
      },
      {
        title: "Planned rebuild",
        body: "Owner/trusted exempts and temporary disable (if you choose) keep real migrations safe.",
      },
    ],
    youControl: [
      "Mass-delete / mass-ban thresholds",
      "Trusted actor list",
      "Dry-run vs enforce",
      "Alert destination",
      "auto_snapshot structure recovery",
    ],
    platforms: "Discord audit-log defence. Pair with strong role hygiene and 2FA on admin accounts.",
    faq: [
      {
        q: "Can it demote the real owner?",
        a: "Owner and configured trusted actors are exempt. Still keep owner accounts locked down.",
      },
      {
        q: "Should I start in dry-run?",
        a: "Yes for most servers — watch trips for a while, then flip enforce when thresholds look right.",
      },
      {
        q: "Does restore put everything back perfectly?",
        a: "It recreates missing roles and channels by name (categories first). Permission overwrites, exact positions, and renames may still need a human pass.",
      },
    ],
    pairsWith: ["cases", "raid", "jail", "ai-moderation"],
    docsSlug: "features/antinuke",
  },
  {
    slug: "ai-moderation",
    icon: "🤖",
    title: "AI moderation",
    description:
      "Context-aware classification when keyword rules are not enough — conservative, fails open, budget-bounded.",
    lead: "Rules catch patterns. AI judges the message you cannot list: sarcasm, coded harassment, a scam dressed as a friendly DM — against a policy you write per server.",
    highlights: [
      "Per-server policy prompt",
      "Fails open if unsure/down",
      "Daily call budget",
      "Free + Premium ceilings",
    ],
    benefits: [
      {
        title: "Your policy, plain English",
        body: "The judge prompt is yours. Set the tone for each community instead of shipping one global blacklist that never fits.",
      },
      {
        title: "Conservative by design",
        body: "Borderline and benign traffic is left alone. If the model is slow, down, or over budget, ModShield fails open — it never punishes on a guess.",
      },
      {
        title: "Bounded cost",
        body: "Pre-filters skip short noise. A hard daily cap per server keeps spend predictable; Premium raises the ceiling when volume needs it.",
      },
      {
        title: "Sits on top of rules",
        body: "AI is the layer for context. Link filter, automod, and flood still handle the cheap, obvious cases first.",
      },
    ],
    howItWorks: [
      {
        title: "1. Pre-filter",
        body: "Trivial or too-short messages never reach the model. Obvious rule hits should already be handled by cheaper filters.",
      },
      {
        title: "2. Policy judge",
        body: "Eligible messages are classified against your per-server policy prompt with conservative thresholds.",
      },
      {
        title: "3. Act or pass",
        body: "Clear violations can delete/warn/strike like any other filter. Uncertainty or outage → pass (fail open).",
      },
    ],
    scenarios: [
      {
        title: "Friendly-looking scams",
        body: "“Hey can you help me verify my wallet” passes keyword lists but fails a scam-aware policy.",
      },
      {
        title: "Coded harassment",
        body: "Dogwhistles and pile-ons that never use banned words still violate a clear community policy.",
      },
      {
        title: "Multilingual communities",
        body: "Policy can describe intent in English while messages arrive in several languages the model can still judge.",
      },
    ],
    youControl: [
      "Enable / disable AI judge",
      "Policy prompt text",
      "Strictness / thresholds",
      "Actions on violation",
      "Daily budget awareness (Free vs Premium)",
    ],
    platforms:
      "Discord and Telegram message paths where the bot can moderate. Budget and model availability apply per server.",
    faq: [
      {
        q: "Does AI ban people automatically by default?",
        a: "You choose actions. The default philosophy is conservative; many servers start with delete/warn only.",
      },
      {
        q: "What if the model is down?",
        a: "Fail open: messages go through rather than random punishments.",
      },
      {
        q: "Is Premium required?",
        a: "Core AI may run on Free with a lower daily cap; Premium raises headroom. See billing docs.",
      },
    ],
    pairsWith: ["automod", "link-filter", "cases", "jail"],
    docsSlug: "features/ai-moderation",
  },
  {
    slug: "cases",
    icon: "📋",
    title: "Mod-log & cases",
    description:
      "Every action becomes a numbered case with a public mod-log entry — including automated filter hits and warn escalations.",
    lead: "Moderation without a paper trail is chaos. ModShield turns bans, kicks, timeouts, warns, notes, and automod hits into numbered cases your team can audit.",
    highlights: [
      "Numbered cases",
      "Human + automod unified",
      "Warn escalation policies",
      "Dashboard + API readable",
    ],
    benefits: [
      {
        title: "One case number",
        body: "Humans and filters write into the same system — “who did what” is not buried in random channel history or conflicting bot logs.",
      },
      {
        title: "Escalation you configure",
        body: "Warns can auto-escalate to timeout, jail, or ban on the policy you set — consistent for every moderator, not tribal knowledge.",
      },
      {
        title: "Public or staff mod-log",
        body: "Optional channel posts keep the community or a staff-only log informed without screenshot archaeology.",
      },
      {
        title: "Automation-ready",
        body: "The same cases surface in the dashboard and via the REST API for your own tools and audits.",
      },
    ],
    howItWorks: [
      {
        title: "1. Something happens",
        body: "A mod runs /ban, a filter deletes a scam link, or a warn threshold trips — each path can open or update a case.",
      },
      {
        title: "2. Case is numbered",
        body: "The incident gets an ID, actor, target, reason, and source (human vs automation) your team can search later.",
      },
      {
        title: "3. Log and escalate",
        body: "Optional mod-log channel posts fire; warn policies can promote to stronger actions automatically.",
      },
    ],
    scenarios: [
      {
        title: "Staff handoff",
        body: "Night mod warns twice; morning lead sees the case trail and escalates without guessing history.",
      },
      {
        title: "Automod transparency",
        body: "Filter hits appear as cases so members (or staff) see that enforcement was systematic, not personal.",
      },
      {
        title: "External audit",
        body: "Pull cases from the API into your own compliance or support tooling.",
      },
    ],
    youControl: [
      "Mod-log channel",
      "Warn escalation ladder",
      "Which actions create cases",
      "Notes vs public reasons",
      "API access via team keys",
    ],
    platforms:
      "Discord slash suite is richest; cases still record automated and dashboard actions relevant to Telegram moderation paths.",
    faq: [
      {
        q: "Do filter hits create cases?",
        a: "Automated actions participate in the same pipeline so your log is complete — exact coverage is documented in the setup guide.",
      },
      {
        q: "Can I browse cases without Discord?",
        a: "Yes — dashboard lists and the REST API expose recent cases for claimed servers.",
      },
    ],
    pairsWith: ["link-filter", "automod", "jail", "ai-moderation", "appeals"],
    docsSlug: "features/cases",
  },
  {
    slug: "verification",
    icon: "✅",
    title: "Verification",
    description:
      "Reaction gate for new members — unlock the server with ✅ and an optional unverified role until they pass.",
    lead: "Keep the lobby locked until someone proves they can click. ModShield posts a panel, grants the verified role on reaction, and can strip an unverified role automatically.",
    highlights: ["Panel auto-post", "Verified role", "Optional unverified role", "Discord only"],
    benefits: [
      {
        title: "Simple for members",
        body: "One reaction — no captcha third parties, no extra bot for a single button.",
      },
      {
        title: "Fits raid + welcome",
        body: "Pair with join gates and welcome messages so the full door experience is one product.",
      },
      {
        title: "Ops-friendly",
        body: "Set channel_id and roles in the dashboard; the panel posts itself when message_id is empty.",
      },
    ],
    howItWorks: [
      {
        title: "1. Panel is ready",
        body: "Bot posts panel text (or you point at an existing message) and attaches the verify emoji.",
      },
      {
        title: "2. Member joins",
        body: "Optional unverified role is applied so public channels stay locked until verify.",
      },
      {
        title: "3. They react",
        body: "Verified role is granted; unverified role is removed. Optional strip_on_unreact reverses on reaction remove.",
      },
    ],
    scenarios: [
      { title: "Raid-hardened doors", body: "Age gate + verification before they can see #general." },
      { title: "Rules acknowledgement", body: "Panel text states the rules; reaction = agreement." },
    ],
    youControl: [
      "channel_id / message_id",
      "emoji",
      "verified_role_id",
      "unverified_role_id",
      "strip_on_unreact",
    ],
    platforms: "Discord only. Off by default.",
    faq: [
      {
        q: "Do I need a message id?",
        a: "Not if you set channel_id — the bot posts the panel and fills message_id for you.",
      },
    ],
    pairsWith: ["raid", "welcome", "jail"],
    docsSlug: "features/verification",
  },
  {
    slug: "appeals",
    icon: "📝",
    title: "Appeals",
    description:
      "Ban and jail appeals via a 📝 panel — private channel, staff review, case note for audit.",
    lead: "Give punished members a structured path back. One reaction opens a private appeal channel; ModShield records a case note so the appeal is never only a lost DM.",
    highlights: ["Panel auto-post", "Private channel", "Case note", "!close"],
    benefits: [
      {
        title: "Fair process",
        body: "Appeals live in the server with staff roles — not buried in personal DMs.",
      },
      {
        title: "Audit trail",
        body: "Each open creates a numbered case note so history is searchable next to bans and jails.",
      },
      {
        title: "Same ops model as tickets",
        body: "Category, support role, log channel, close command — familiar if you already run tickets.",
      },
    ],
    howItWorks: [
      {
        title: "1. Panel",
        body: "Bot posts the appeals panel (or you set panel_message_id) with 📝.",
      },
      {
        title: "2. Open",
        body: "Reaction opens a private channel; case note is written; optional log channel is notified.",
      },
      {
        title: "3. Close",
        body: "Staff or member types !close when the review ends.",
      },
    ],
    scenarios: [
      { title: "False positive bans", body: "Member explains; staff unban or uphold with a paper trail." },
      { title: "Jail cool-downs", body: "Timed jail ends; appeal channel documents the agreement." },
    ],
    youControl: ["category_id", "panel_channel_id", "support_role_id", "log_channel_id", "panel text"],
    platforms: "Discord only. Off by default.",
    faq: [
      {
        q: "Is this the same as tickets?",
        a: "Same channel shape and !close; separate config and emoji so support and appeals do not mix.",
      },
    ],
    pairsWith: ["cases", "jail", "tickets"],
    docsSlug: "features/appeals",
  },

  // ── Community (lighter pages; still full structure) ─────────────────────
  {
    slug: "leveling",
    icon: "📈",
    title: "Leveling & XP",
    category: "community",
    description:
      "Reward chat with levels and role rewards on Discord and Telegram — cooldown-aware XP without a second bot.",
    lead: "Keep members active with a leveling system that lives next to your moderation stack. Same dashboard, same team roles — not another bot fighting for permissions.",
    highlights: ["XP for messages", "Level-up messages", "Role rewards", "Discord + Telegram"],
    benefits: [
      {
        title: "One less bot",
        body: "Leveling sits beside jail and filters. Fewer integrations, one audit story for who can change what.",
      },
      {
        title: "Cooldown you control",
        body: "Cooldown, role rewards, and whether level-ups are announced — quiet grind or loud celebration.",
      },
      {
        title: "Cross-platform feel",
        body: "Discord and Telegram communities can share the same XP concept without two different products.",
      },
    ],
    howItWorks: [
      {
        title: "1. Members chat",
        body: "Messages award XP with a cooldown so spam does not invent levels out of thin air.",
      },
      {
        title: "2. Levels unlock",
        body: "Crossing a level can announce in channel and/or grant roles you mapped in the dashboard.",
      },
      {
        title: "3. Rewards stack or replace",
        body: "Configure whether role rewards stack or only the latest tier is kept — match how your community thinks about ranks.",
      },
    ],
    scenarios: [
      {
        title: "Active hangout servers",
        body: "Soft competition and visible progress without turning moderation off.",
      },
      {
        title: "Role ladders",
        body: "Auto-grant “Regular”, “Veteran”, or color roles at level gates.",
      },
    ],
    youControl: ["On/off per server", "XP cooldown", "Level-up messages", "Role reward map", "Stack vs single reward"],
    platforms: "Discord and Telegram. Off by default until you enable it.",
    faq: [
      {
        q: "Does spam farm XP?",
        a: "Cooldown limits how often a message counts. Pair with flood filter if someone still tries to game chat.",
      },
      {
        q: "Is it on by default?",
        a: "No. Community plugins start off so new servers only run what they opt into.",
      },
    ],
    pairsWith: ["welcome", "reaction-roles", "cases"],
    docsSlug: "features/leveling",
  },
  {
    slug: "community-insights",
    icon: "📊",
    title: "Community activity",
    category: "community",
    description:
      "See who is active, how the member base grows, and voice hours — daily aggregates, no message archive.",
    lead: "MEE6 shows levels. ModShield can show real activity: top messagers, voice time, and join/leave flow for the window your plan allows — with per-member privacy opt-out.",
    highlights: [
      "Message & voice leaderboards",
      "Join / leave growth",
      "Privacy opt-out",
      "Dashboard Insights panel",
      "Off by default",
    ],
    benefits: [
      {
        title: "Real behaviour, not just XP",
        body: "Daily counts answer “who talked this week?” and “how much voice?” without replacing leveling.",
      },
      {
        title: "Privacy-aware",
        body: "Members can opt out of message or voice counting. We never store message content for analytics.",
      },
      {
        title: "Staff-friendly Insights",
        body: "Same Insights tab as moderation cases — community cards appear when you enable the plugin.",
      },
    ],
    howItWorks: [
      {
        title: "1. Turn it on",
        body: "Settings → Community activity. Choose whether to track messages, voice, and joins.",
      },
      {
        title: "2. Counts accumulate",
        body: "Surviving chat messages and voice sessions become daily totals — no message content saved.",
      },
      {
        title: "3. Read Insights",
        body: "Staff open Insights for growth and top users; members use /stats and /top. Anyone can /privacy opt-out.",
      },
    ],
    scenarios: [
      {
        title: "Who is actually active?",
        body: "Recruit event helpers or staff by looking at top messagers and voice hours, not only XP rank.",
      },
      {
        title: "Is the server growing?",
        body: "Join vs leave in the Insights window shows whether marketing or raids are moving the needle.",
      },
    ],
    youControl: [
      "On/off per server",
      "Track messages / voice / joins",
      "Ignore channels and roles",
      "Member-count channel rename",
      "Public /stats commands",
    ],
    platforms: "Discord (message + voice + joins). Off by default.",
    faq: [
      {
        q: "Is this the same as leveling?",
        a: "No. Leveling awards XP with a cooldown. Community activity counts messages and voice time for stats and growth charts.",
      },
      {
        q: "Do you store chat content?",
        a: "No. Only daily totals and optional privacy flags.",
      },
    ],
    pairsWith: ["leveling", "welcome", "cases"],
    docsSlug: "features/community-insights",
  },
  {
    slug: "reaction-roles",
    icon: "🎭",
    title: "Reaction roles",
    category: "community",
    description: "Self-assign roles by reacting to a message — classic onboarding without a custom bot.",
    lead: "Let members pick colors, interests, or access roles with a reaction. One panel message, many roles — configured from the dashboard.",
    highlights: ["Emoji → role binds", "Self-serve onboarding", "Discord", "Off by default"],
    benefits: [
      {
        title: "Self-serve identity",
        body: "Members claim the roles they need without opening a ticket for every color or ping group.",
      },
      {
        title: "Less staff busywork",
        body: "Onboarding panels scale better than manual role menus when the server grows.",
      },
      {
        title: "Fits ModShield access",
        body: "Staff who already manage filters can own reaction panels without a second admin bot.",
      },
    ],
    howItWorks: [
      {
        title: "1. Publish a panel",
        body: "A message becomes the source of truth — each emoji maps to a role.",
      },
      {
        title: "2. Members react",
        body: "Adding a reaction grants the role; removing it can drop the role depending on your setup.",
      },
      {
        title: "3. Staff update maps",
        body: "Change binds when interests shift without rewriting a custom script.",
      },
    ],
    scenarios: [
      { title: "Pronoun / color roles", body: "Low-drama identity roles with no ticket queue." },
      { title: "Interest pings", body: "Opt-in roles for events, games, or announcement categories." },
    ],
    youControl: ["Panel message", "Emoji → role map", "Add/remove behaviour", "Which roles are claimable"],
    platforms: "Discord only. Off by default.",
    faq: [
      {
        q: "Telegram support?",
        a: "Reaction roles are Discord-oriented. Use custom commands or welcome flows for TG-style onboarding where it fits.",
      },
    ],
    pairsWith: ["welcome", "leveling", "tickets"],
    docsSlug: "features/reaction-roles",
  },
  {
    slug: "welcome",
    icon: "👋",
    title: "Welcome & goodbye",
    category: "community",
    description: "Greet joiners, note leavers, and auto-roles with simple templates on Discord and Telegram.",
    lead: "First impressions are channel messages. Welcome templates, optional auto-roles, and goodbye notes keep the door human without a separate greeter bot.",
    highlights: ["Join / leave messages", "{user} & {server} templates", "Auto-roles", "Discord + Telegram"],
    benefits: [
      {
        title: "Onboarding that matches your voice",
        body: "Write the greeting once. Placeholders keep it personal without staff copy-paste.",
      },
      {
        title: "Auto-role starters",
        body: "Grant a base member role on join so permissions are correct before the first message.",
      },
      {
        title: "Leave visibility",
        body: "Optional goodbye notes help staff notice silent exits or raid fallout.",
      },
    ],
    howItWorks: [
      {
        title: "1. Someone joins or leaves",
        body: "ModShield fires your template into the channel you chose.",
      },
      {
        title: "2. Placeholders expand",
        body: "{user}, {server}, and related tokens render at send time.",
      },
      {
        title: "3. Auto-roles apply",
        body: "Configured join roles are added when the bot has permission — same team that owns moderation.",
      },
    ],
    scenarios: [
      { title: "Public community door", body: "Rules link + hello in #welcome for every joiner." },
      { title: "Staff alerts on leave", body: "Quiet leave log for support servers tracking churn." },
    ],
    youControl: ["Welcome channel & text", "Goodbye on/off", "Template placeholders", "Auto-roles on join"],
    platforms: "Discord and Telegram. Off by default.",
    faq: [
      {
        q: "Can I disable leave messages?",
        a: "Yes. Each piece is optional — welcome only, goodbye only, or both.",
      },
    ],
    pairsWith: ["reaction-roles", "raid", "leveling"],
    docsSlug: "features/welcome",
  },
  {
    slug: "custom-commands",
    icon: "⌨️",
    title: "Custom commands",
    category: "community",
    description: "Your own !commands and keyword auto-responses with placeholders — Discord and Telegram.",
    lead: "Ship FAQ answers and staff macros without deploying a second bot. Prefix commands and keyword triggers share the ModShield dashboard.",
    highlights: ["Prefix commands", "Keyword triggers", "Placeholders", "Discord + Telegram"],
    benefits: [
      {
        title: "FAQ on demand",
        body: "Rules, links, and “how do I verify?” answers live in one place staff can edit.",
      },
      {
        title: "Keyword auto-replies",
        body: "Catch repeated questions even when members forget the command name.",
      },
      {
        title: "Same ops model",
        body: "Team roles that edit filters can edit commands — no shadow admin list.",
      },
    ],
    howItWorks: [
      {
        title: "1. Define a trigger",
        body: "A prefix command or keyword pattern maps to a response template.",
      },
      {
        title: "2. Member hits it",
        body: "ModShield replies with placeholders filled for user and server context.",
      },
      {
        title: "3. Staff iterate",
        body: "Update text when policy changes without redeploying anything.",
      },
    ],
    scenarios: [
      { title: "Support macros", body: "!apply, !roles, !events — consistent answers every time." },
      { title: "Keyword redirects", body: "Mentions of “nitro” auto-point to the scam policy channel." },
    ],
    youControl: ["Triggers and responses", "Prefix vs keyword", "Placeholders", "Where commands are allowed"],
    platforms: "Discord and Telegram. Off by default.",
    faq: [
      {
        q: "Does this replace slash commands?",
        a: "No. Slash stays for ModShield moderation. Custom commands cover your community’s own macros.",
      },
    ],
    pairsWith: ["tickets", "welcome", "social-alerts"],
    docsSlug: "features/custom-commands",
  },
  {
    slug: "social-alerts",
    icon: "📣",
    title: "Social alerts",
    category: "community",
    description: "Announce new YouTube uploads and Reddit posts — no platform API key required.",
    lead: "Cross-post creator drops into Discord or Telegram without wiring Google or Reddit developer consoles. Watch channels and subreddits, post with templates.",
    highlights: ["YouTube watches", "Reddit watches", "Templates", "No API key required"],
    benefits: [
      {
        title: "Creator workflow",
        body: "New uploads land where the community already lives — without a third-party relay bot.",
      },
      {
        title: "Simple ops",
        body: "No API key maze for common public feeds. Point, template, done.",
      },
      {
        title: "Both platforms",
        body: "Same alert idea for Discord announcement channels and Telegram groups.",
      },
    ],
    howItWorks: [
      {
        title: "1. Add a watch",
        body: "YouTube channel or subreddit targets are polled for new public items.",
      },
      {
        title: "2. Item appears",
        body: "ModShield formats your template and posts to the destination channel.",
      },
      {
        title: "3. Community engages",
        body: "Discussion stays in your server instead of scattered social tabs.",
      },
    ],
    scenarios: [
      { title: "YouTuber community", body: "Every upload hits #videos automatically." },
      { title: "Subreddit mirror", body: "Top posts of a game sub land in #reddit for discussion." },
    ],
    youControl: ["Watch list", "Destination channel", "Message template", "On/off per watch"],
    platforms: "Discord and Telegram. Off by default. Public feed availability can vary by source.",
    faq: [
      {
        q: "Really no API key?",
        a: "For the supported public watch paths, yes — see the setup guide for limits and behaviour.",
      },
    ],
    pairsWith: ["scheduled", "custom-commands", "welcome"],
    docsSlug: "features/social-alerts",
  },
  {
    slug: "scheduled",
    icon: "⏰",
    title: "Scheduled messages",
    category: "community",
    description: "Recurring announcements or one-shot timers — rules reminders, event pings, weekly posts.",
    lead: "Say the same useful thing on a cadence without a human alarm clock. Recurring intervals or a single once_at_unix fire.",
    highlights: ["Recurring posts", "One-shot timers", "Announcement channels", "Discord + Telegram"],
    benefits: [
      {
        title: "Reliable cadence",
        body: "Weekly rules, raid reminders, or event countdowns fire even when staff forget.",
      },
      {
        title: "One-shot events",
        body: "Schedule a single announcement for launch night without leaving a recurring job behind.",
      },
      {
        title: "Same dashboard",
        body: "Scheduling lives with the rest of ModShield ops — not a separate cron product.",
      },
    ],
    howItWorks: [
      {
        title: "1. Create a job",
        body: "Pick channel, text, and either an interval or a one-shot timestamp.",
      },
      {
        title: "2. Timer fires",
        body: "ModShield posts when due. Recurring jobs reschedule; one-shots complete.",
      },
      {
        title: "3. Edit or cancel",
        body: "Update copy or kill a job when the campaign ends.",
      },
    ],
    scenarios: [
      { title: "Weekly rules bump", body: "Sunday reminder in #info without staff macros." },
      { title: "Launch countdown", body: "One-shot post at unlock time for a game or product drop." },
    ],
    youControl: ["Channel", "Message body", "Interval vs once_at_unix", "Enable / cancel"],
    platforms: "Discord and Telegram. Off by default.",
    faq: [
      {
        q: "Timezone handling?",
        a: "One-shots use unix time — set from the dashboard with care. Details are in the setup guide.",
      },
    ],
    pairsWith: ["social-alerts", "custom-commands", "giveaways"],
    docsSlug: "features/scheduled",
  },
  {
    slug: "temp-voice",
    icon: "🎙️",
    title: "Temp voice",
    category: "community",
    description: "Join-to-create voice channels with owner controls — name, limit, lock, unlock.",
    lead: "Hub channel in, private VC out. Owners manage their room with simple commands while empty channels clean themselves up.",
    highlights: ["Join-to-create", "Owner controls", "!vc name / limit / lock", "Discord"],
    benefits: [
      {
        title: "Rooms on demand",
        body: "No more pre-creating twenty empty VCs. People spawn what they need.",
      },
      {
        title: "Owner power, not staff tickets",
        body: "Rename, user limit, lock, unlock — the creator handles the room.",
      },
      {
        title: "Less channel clutter",
        body: "Temp channels go away when done instead of littering the sidebar forever.",
      },
    ],
    howItWorks: [
      {
        title: "1. Join the hub",
        body: "Member enters the configured hub voice channel.",
      },
      {
        title: "2. Room is created",
        body: "A personal VC is spawned and they are moved in as owner.",
      },
      {
        title: "3. Owner commands",
        body: "!vc name, !vc limit, !vc lock, !vc unlock control the room while it lives.",
      },
    ],
    scenarios: [
      { title: "Study / game nights", body: "Friends grab a room without asking mods to open channels." },
      { title: "Support calls", body: "Private VCs for 1:1 help that disappear after." },
    ],
    youControl: ["Hub channel", "Category for temps", "Default limits", "Command permissions"],
    platforms: "Discord only.",
    faq: [
      {
        q: "Telegram voice?",
        a: "Temp voice is Discord voice-channel based. Telegram has no equivalent hub model here.",
      },
    ],
    pairsWith: ["tickets", "welcome", "reaction-roles"],
    docsSlug: "features/temp-voice",
  },
  {
    slug: "giveaways",
    icon: "🎉",
    title: "Giveaways",
    category: "community",
    description: "Reaction-entry giveaways with fair draws and re-roll — started from the dashboard.",
    lead: "Prize, channel, winners, end time — members enter with a reaction. Re-roll excludes prior winners when someone is ineligible.",
    highlights: ["Dashboard start", "Reaction entry", "Multi-winner", "Re-roll support"],
    benefits: [
      {
        title: "Fair draws",
        body: "Winners are picked cleanly from entrants — no spreadsheet raffle.",
      },
      {
        title: "Operator-friendly",
        body: "Launch from the dashboard with clear prize and timing fields.",
      },
      {
        title: "Re-roll when needed",
        body: "If a winner cannot accept, re-roll without including them again.",
      },
    ],
    howItWorks: [
      {
        title: "1. Staff schedule",
        body: "Prize, channel, winner count, and end time are set in the dashboard.",
      },
      {
        title: "2. Members react",
        body: "Entry is a reaction on the giveaway message.",
      },
      {
        title: "3. Draw / re-roll",
        body: "At end time winners are announced; staff can re-roll if required.",
      },
    ],
    scenarios: [
      { title: "Partner drops", body: "Key giveaways for launches with a clear public entry message." },
      { title: "Community love", body: "Small nitro or role prizes for engagement events." },
    ],
    youControl: ["Prize text", "Channel", "Winner count", "End time", "Re-roll"],
    platforms: "Discord only.",
    faq: [
      {
        q: "Telegram giveaways?",
        a: "Not in this module — Discord reaction entry is the supported path.",
      },
    ],
    pairsWith: ["scheduled", "leveling", "starboard"],
    docsSlug: "features/giveaways",
  },
  {
    slug: "starboard",
    icon: "⭐",
    title: "Starboard",
    category: "community",
    description: "Repost messages that hit an emoji threshold — community highlights without manual pinning spam.",
    lead: "When enough people react, the message earns a board post. Threshold and emoji are yours; the board updates if stars fall away.",
    highlights: ["Emoji threshold", "Highlight channel", "Live updates", "Discord"],
    benefits: [
      {
        title: "Community curation",
        body: "The best jokes, guides, and art surface without staff picking favourites alone.",
      },
      {
        title: "Configurable bar",
        body: "Tight threshold for huge servers, looser for small ones.",
      },
      {
        title: "Keeps up with reactions",
        body: "Board posts can update or drop when the count falls under threshold.",
      },
    ],
    howItWorks: [
      {
        title: "1. Reactions accumulate",
        body: "Members add your configured emoji on a message.",
      },
      {
        title: "2. Threshold crosses",
        body: "ModShield posts (or updates) an entry in the starboard channel.",
      },
      {
        title: "3. Counts change",
        body: "If stars drop below threshold, the board entry can update or disappear per rules.",
      },
    ],
    scenarios: [
      { title: "Meme halls", body: "Peak chat moments live in #starboard overnight." },
      { title: "Helpful answers", body: "Good support replies get permanent visibility." },
    ],
    youControl: ["Emoji", "Threshold", "Starboard channel", "Update / drop behaviour"],
    platforms: "Discord only.",
    faq: [
      {
        q: "Any emoji?",
        a: "Yes — pick the emoji your community already uses for “this is good”.",
      },
    ],
    pairsWith: ["leveling", "giveaways", "custom-commands"],
    docsSlug: "features/starboard",
  },
  {
    slug: "tickets",
    icon: "🎫",
    title: "Tickets",
    category: "community",
    description:
      "Support tickets from a panel reaction — private channels, role gates, priority by Discord role, optional transcripts.",
    lead: "Members open a private ticket channel from a panel. Optionally restrict who may open, route VIPs by role, then !close with optional transcripts.",
    highlights: [
      "Panel reaction open",
      "Role allow-list",
      "Priority rules",
      "Private channels",
      "Opt-in queue routing",
      "!close + transcripts",
    ],
    benefits: [
      {
        title: "Structured support",
        body: "No more DMs vanishing into staff personal inboxes — tickets are server channels with roles.",
      },
      {
        title: "Role-aware routing",
        body: "Allow only certain Discord roles to open, and map roles to priority prefixes, categories, or staff roles.",
      },
      {
        title: "Clear lifecycle",
        body: "Open → help → close. Transcripts keep a record when you enable them.",
      },
    ],
    howItWorks: [
      {
        title: "1. Panel reaction",
        body: "Member reacts on the ticket panel (e.g. 🎫). Optional allow-list checks Discord roles first.",
      },
      {
        title: "2. Priority plan",
        body: "Matching priority rules pick category, channel name prefix, support role, and label (highest priority wins).",
      },
      {
        title: "Optional: queue routing",
        body: "Turn it on to sort tickets by who should answer next: Waiting for Team, Waiting for User, or Waiting for Owner. Each status can have its own category. Owner decisions are set only by authorized staff.",
      },
      {
        title: "3. Close + transcript",
        body: "!close archives the flow. With transcripts on, a text history (up to 500 messages) can post to a log channel.",
      },
    ],
    scenarios: [
      { title: "Ban appeals", body: "Private channel per appellant with staff-only visibility." },
      {
        title: "VIP / partner support",
        body: "Higher roles open into a VIP category with a vip- channel prefix and a dedicated staff role.",
      },
    ],
    youControl: [
      "Panel message & emoji",
      "Who may open (role allow-list)",
      "Priority rules by Discord role",
      "Category for tickets",
      "Support role",
      "Log channel",
      "Transcripts on/off",
      "Queue routing categories and escalation roles (opt-in)",
    ],
    platforms: "Discord-oriented ticket channels. Off by default.",
    faq: [
      {
        q: "How long are transcripts?",
        a: "Plain-text history up to 500 messages when transcripts are enabled — see the setup guide.",
      },
      {
        q: "Can only Premium members open tickets?",
        a: "Yes — set allowed_role_ids to the Discord roles that may open. Empty list means anyone.",
      },
    ],
    pairsWith: ["cases", "custom-commands", "welcome", "appeals"],
    docsSlug: "features/tickets",
  },
  {
    slug: "sticky",
    icon: "📌",
    title: "Sticky messages",
    category: "community",
    description:
      "Keep rules or info at the bottom of a channel — the bot re-posts after every human message.",
    lead: "Pins get buried. Stickies stay at the end of the conversation: after each human message, ModShield removes the previous sticky bot post and re-sends your content.",
    highlights: ["Per-channel content", "Auto re-post", "No manual pin spam", "Discord only"],
    benefits: [
      {
        title: "Always visible",
        body: "Rules, shop links, or event info stay at the bottom without staff reposting all day.",
      },
      {
        title: "Simple JSON config",
        body: "entries: [{ channel_id, content }] — last_message_id is maintained by the bot.",
      },
      {
        title: "Scoped",
        body: "Only channels you list; bot messages do not retrigger the loop.",
      },
    ],
    howItWorks: [
      {
        title: "1. Configure entries",
        body: "Enable sticky and list channel_id + content (max 2000 chars, up to 50 channels).",
      },
      {
        title: "2. Human speaks",
        body: "After a non-bot message in that channel, the previous sticky message is deleted.",
      },
      {
        title: "3. Re-post",
        body: "Content is posted again and last_message_id is saved for the next cycle.",
      },
    ],
    scenarios: [
      { title: "Rules channel that is also chatty", body: "Sticky keeps the rules under the latest chat." },
      { title: "Support macros", body: "Sticky points to tickets / FAQ without a second bot." },
    ],
    youControl: ["enabled", "entries[].channel_id", "entries[].content", "last_message_id (auto)"],
    platforms: "Discord only. Off by default.",
    faq: [
      {
        q: "Will this spam the channel?",
        a: "One sticky message per listed channel, replaced on each human post — not a flood of duplicates.",
      },
    ],
    pairsWith: ["custom-commands", "welcome", "tickets"],
    docsSlug: "features/sticky",
  },
];

const bySlug = new Map(FEATURE_PAGES.map((f) => [f.slug, f]));

export function getFeaturePage(slug: string): FeaturePage | undefined {
  return bySlug.get(slug);
}

export function allFeatureSlugs(): string[] {
  return FEATURE_PAGES.map((f) => f.slug);
}

export function featuresByCategory(category: FeatureCategory): FeaturePage[] {
  return FEATURE_PAGES.filter((f) => featureCategory(f) === category);
}

export function featureHref(slug: string): string {
  return `/features/${slug}`;
}

export function featureDocsHref(docsSlug: string): string {
  return docsSlug ? `/docs/${docsSlug}` : "/docs";
}
