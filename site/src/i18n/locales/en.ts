/**
 * Canonical English copy for the landing page + shared chrome (nav, footer).
 * Every other locale file mirrors this SHAPE exactly; only the string values are
 * translated. Keep code/product tokens (curl commands, `mb_…`, section ids) as
 * they are — they are not translated.
 */
export interface Bullet {
  /** Bold lead-in (rendered in <strong>). */
  b: string;
  /** The rest of the sentence. */
  t: string;
}

export interface Feature {
  icon: string;
  title: string;
  body: string;
}

export interface PricingPlan {
  name: string;
  /** e.g. "Free" price line — use price for the big number, period for unit. */
  price: string;
  period: string;
  blurb: string;
  features: string[];
  cta: string;
  /** Optional ribbon (e.g. "Best value", "Coming soon"). */
  badge?: string;
  /** Highlight the card (premium). */
  featured?: boolean;
  /** Extra line under the price (yearly savings callout). */
  priceNote?: string;
  /** Secondary price row (e.g. yearly option on the same card). */
  altPrice?: string;
  altPeriod?: string;
  altNote?: string;
}

/**
 * Copy for the landing illustration, product preview and a few small chrome
 * strings. Optional on `Copy` so locales can adopt it gradually; the landing
 * falls back to `WORKFLOW_EN` when a locale does not provide it.
 */
export interface Workflow {
  /** Accessible skip link in the header. */
  skip: string;
  /** Link text on feature cards. */
  learnMore: string;
  /** Short label above the illustration. */
  kicker: string;
  /** Visible caption for the illustration (also its accessible name). */
  caption: string;
  stages: {
    message: { label: string; channel: string; author: string; text: string; link: string };
    checks: { label: string; items: { k: string; v: string; bad?: boolean }[] };
    action: { label: string; items: string[] };
    record: { label: string; fields: { k: string; v: string }[] };
  };
  /** What happens on a repeat offence. */
  next: string;
  /** Accessible description of the dashboard preview. */
  previewLabel: string;
  /** Note under the dashboard preview. */
  previewNote: string;
}

export const WORKFLOW_EN: Workflow = {
  skip: "Skip to content",
  learnMore: "Learn more",
  kicker: "One link-filter hit, start to finish",
  caption: "An example of how a single advertising invite moves through ModShield on Discord.",
  stages: {
    message: {
      label: "Message lands",
      channel: "#general",
      author: "new member",
      text: "join my server",
      link: "discord.gg/…",
    },
    checks: {
      label: "Checks run",
      items: [
        { k: "Invite", v: "resolved to another server", bad: true },
        { k: "Allowlist", v: "not listed", bad: true },
        { k: "Exemptions", v: "none apply" },
      ],
    },
    action: {
      label: "Action taken",
      items: ["Message deleted", "Strike recorded", "Author notified"],
    },
    record: {
      label: "On the record",
      fields: [
        { k: "Rule", v: "Link & invite filter" },
        { k: "Action", v: "Delete + strike" },
        { k: "By", v: "ModShield (automatic)" },
        { k: "Logged", v: "Case + mod-log entry" },
      ],
    },
  },
  next: "A repeat hit escalates on the policy you set, for example to jail. Strikes decay over time.",
  previewLabel:
    "Preview of the ModShield dashboard: a server's moderation modules with on and off switches, and a list of recent cases.",
  previewNote: "Illustrative preview. Moderation modules start off until you turn them on.",
};

export interface Copy {
  /** Landing illustration + preview copy (optional; English fallback). */
  workflow?: Workflow;
  /** BCP-47 code, filled per file. */
  nav: {
    features: string;
    how: string;
    platform: string;
    pricing: string;
    api: string;
    /** Docs hub (sidebar docs). Falls back to api label if missing in older locales. */
    docs?: string;
    faq: string;
    openDashboard: string;
  };
  hero: {
    eyebrow: string;
    title1: string;
    title2: string;
    sub: string;
    ctaPrimary: string;
    ctaSecondary: string;
    ctaInvite: string;
    note: string;
  };
  features: { heading: string; sub: string; items: Feature[] };
  how: { heading: string; sub: string; steps: { title: string; body: string }[] };
  dashboard: { heading: string; lead: string; bullets: Bullet[] };
  ai: { heading: string; lead: string; bullets: Bullet[]; verdictScamText: string };
  platform: {
    heading: string;
    sub: string;
    cards: Feature[];
    ctaDocs: string;
    ctaKey: string;
    enterpriseNote: string;
  };
  pricing: {
    heading: string;
    sub: string;
    free: PricingPlan;
    premium: PricingPlan;
    note: string;
  };
  trust: { heading: string; sub: string; cards: Feature[] };
  faq: { heading: string; items: { q: string; a: string }[] };
  closer: { heading: string; sub: string; cta: string };
  footer: {
    features: string;
    pricing: string;
    terms: string;
    privacy: string;
    contact: string;
    dashboard: string;
  };
}

const copy: Copy = {
  workflow: WORKFLOW_EN,
  nav: {
    features: "Features",
    how: "How it works",
    platform: "Platform",
    pricing: "Pricing",
    api: "API",
    docs: "Docs",
    faq: "FAQ",
    openDashboard: "Open dashboard",
  },
  hero: {
    eyebrow: "Discord + Telegram",
    title1: "Stop spam and raids",
    title2: "before they spread.",
    sub: "Filter invites, limit floods and quarantine suspicious accounts. Set the rules for each community and review every action in one dashboard.",
    ctaPrimary: "Open the dashboard",
    ctaSecondary: "See how it works ↓",
    ctaInvite: "Add to Discord",
    note: "No credit card. Sign in with Discord, Telegram or an email address.",
  },
  features: {
    heading: "Everything a community actually gets attacked with",
    sub: "Eight defences, tuned per server — not a settings maze.",
    items: [
      { icon: "🔗", title: "Link & invite filter", body: "Kills advertising the moment it lands. Resolves unknown Discord invites (and vanity links) to their real server, keeps a per-server allowlist, and escalates repeat offenders with decaying strikes." },
      { icon: "🌊", title: "Flood & raid filter", body: "Catches burst spam, cross-channel spam and identical-content spam in one sliding window, then removes the whole burst in a single bulk delete instead of a hundred round-trips." },
      { icon: "🧹", title: "Content automod", body: "Blocklists (substring, whole-word or regex), caps, mention-spam, emoji-spam, zalgo and duplicate flooding — with exemptions, and regexes compiled once so a pathological pattern can't stall the bot." },
      { icon: "🔒", title: "Escape-proof jail", body: "Snapshots the member's roles, strips them, and re-applies the jail if they leave and rejoin. Timed or indefinite. On Telegram the same rules drive a supergroup restriction." },
      { icon: "🚨", title: "Raid protection", body: "A join gate on account age and avatar, plus a join-velocity lockdown that latches and screens every arrival until you lift it." },
      { icon: "🧨", title: "Anti-nuke", body: "Watches the audit log for an admin mass-deleting channels or mass-banning, strips their roles and alerts you. Owner and trusted admins are exempt — and it fails closed, never on a guess." },
      { icon: "🤖", title: "AI moderation", body: "Context-aware moderation that reads what a rule can't: sarcasm, coded harassment, a scam dressed as a friendly DM. Per-server model and policy." },
      { icon: "📋", title: "Mod-log & cases", body: "Every action becomes a numbered case with a mod-log entry. Warns auto-escalate to timeout, jail or ban on the policy you set." },
    ],
  },
  how: {
    heading: "Live in minutes",
    sub: "Three steps. No server, no database, no deployment.",
    steps: [
      { title: "Add the bot", body: "Invite it to your Discord server, or add it to your Telegram group as an admin. That's the only setup step there is." },
      { title: "Open the dashboard", body: "Sign in with Discord, Telegram or an email address. Every server you administer shows up — both platforms, one list." },
      { title: "Tune it once", body: "Flip on the filters you want and set the thresholds. Nothing to deploy, nothing to restart — changes take effect immediately." },
    ],
  },
  dashboard: {
    heading: "One dashboard. Your whole team.",
    lead: "Group your servers into a team and give your moderators exactly the access they should have — without handing anyone the keys.",
    bullets: [
      { b: "Roles that mean something:", t: "owner runs the team, admin edits settings, viewer is genuinely read-only." },
      { b: "Invite by link or email", t: "— single-use, expiring, pinned to an address if you want." },
      { b: "Platform admins are never locked out", t: "— grouping a server doesn't seize it." },
      { b: "Discord and Telegram side by side", t: "in the same server picker." },
    ],
  },
  ai: {
    heading: "The filter that reads between the lines.",
    lead: "Keyword lists catch yesterday's spam. AI moderation judges the message in context — against a policy you write, per server.",
    bullets: [
      { b: "Your rules, your words", t: "— the policy is a plain-English prompt you control." },
      { b: "Conservative by design", t: "— borderline or benign messages are left alone." },
      { b: "Fails open", t: "— if the model is slow or down, the message goes through. It never punishes on a guess." },
      { b: "Bounded", t: "— a hard daily cap per server, plus pre-filters so trivial messages never reach it." },
    ],
    verdictScamText: "“dm me for a free nitro gift 🎁 link in bio”",
  },
  platform: {
    heading: "Not just a bot — a platform",
    sub: "Drive it from your own systems, or build your product on top of it.",
    cards: [
      { icon: "🔌", title: "A real REST API", body: "Mint a scoped key in the dashboard and read your mod-log, list your servers or push a config change from your own code — the same actions the dashboard takes, over HTTP. Read-only or read-write, revocable in one click." },
      { icon: "🧩", title: "Your data, in the dashboard", body: "Surface your product's own data — support tickets, billing, anything — right inside the operator panel. The bot fetches it server-side from an endpoint you name, or embeds your page. No secret ever reaches the browser." },
      { icon: "⚙️", title: "Bring your own backend", body: "Point the moderation engine at your own model or account system. The AI classifier, the /link and /balance skills — all sit behind a clean contract, so the bot stays product-neutral and your logic docks on. Enterprise / white-label." },
    ],
    ctaDocs: "Read the API docs",
    ctaKey: "Create a key",
    enterpriseNote: "Enterprise / white-label.",
  },
  pricing: {
    heading: "Simple pricing",
    sub: "Start free. Upgrade when you want more headroom — less than a coffee a month.",
    free: {
      name: "Free",
      price: "$0",
      period: "forever",
      blurb: "Everything you need to moderate Discord and Telegram. No card required.",
      features: [
        "Link, flood, raid & content automod",
        "Jail, anti-nuke, mod-log & cases",
        "Web dashboard + teams",
        "Discord and Telegram, one account",
        "Community features (leveling, tickets, giveaways, …)",
      ],
      cta: "Open the dashboard",
    },
    premium: {
      name: "Premium",
      price: "$2.99",
      period: "/ month",
      altPrice: "$29.99",
      altPeriod: "/ year",
      altNote: "Best value · about $2.50 / month",
      blurb: "For communities that want more AI budget, higher limits and priority support.",
      features: [
        "Everything in Free",
        "Higher AI moderation budget",
        "Higher rate & storage limits",
        "Priority support",
        "Early access to new premium features",
      ],
      cta: "Upgrade in dashboard",
      badge: "Best value yearly",
      featured: true,
      priceNote: "or $29.99 billed yearly",
    },
    note: "Free forever for core moderation. Premium checkout runs through DeloPay from the dashboard (Account → Billing). $2.99/mo or $29.99/yr USD.",
  },
  trust: {
    heading: "Built to not get you in trouble",
    sub: "A moderation bot that misfires is worse than none. This one is designed around that.",
    cards: [
      { icon: "🕊️", title: "Wrong-way failures are safe", body: "Every uncertain path fails in the harmless direction: a slow AI lets the message through, and an unverifiable admin lookup takes no action at all rather than strip a real admin's roles." },
      { icon: "↩️", title: "Reversible by design", body: "The jail snapshots a member's roles and gives them back on release. Strikes decay. Nothing the bot does is a one-way door." },
      { icon: "🔎", title: "Everything is on the record", body: "Numbered cases and a mod-log entry for every action — who, what, why, when. No silent deletions you find out about from an angry member." },
    ],
  },
  faq: {
    heading: "Questions",
    items: [
      { q: "Does it really run on Discord and Telegram?", a: "Yes — and not as two bots bolted together. The moderation engine is platform-agnostic; Discord and Telegram are two front doors onto the same rules, the same settings and the same history. A filter you tune once behaves the same on both." },
      { q: "How long does setup take?", a: "Minutes. Invite the bot, open the dashboard, turn on the filters you want. There is nothing to install, no server to rent and no database to run — we host all of it." },
      { q: "How much does it cost?", a: "Core moderation is free. Premium costs $2.99 per month or $29.99 per year and includes higher limits." },
      { q: "Will the AI moderation flag my regular members?", a: "It is deliberately conservative: borderline and benign messages are left alone, and you write the policy it judges against, per server. If the model is slow or unreachable the bot fails open — it allows the message rather than punish someone on a guess." },
      { q: "Can my moderators help without me handing over the keys?", a: "That is what teams are for. Invite them with a role: admins can change settings, viewers can only look. Ownership transfers explicitly, and a server's own platform admins are never locked out." },
      { q: "What if the bot gets something wrong?", a: "Every action is a numbered case in the mod-log, so you can see exactly what happened and why. Jails restore the member's original roles when you lift them, and strikes decay over time instead of following someone forever." },
    ],
  },
  closer: {
    heading: "Put it to work on your server.",
    sub: "Sign in, add the bot, turn on what you need. It takes minutes.",
    cta: "Open the dashboard",
  },
  footer: {
    features: "Features",
    pricing: "Pricing",
    terms: "Terms",
    privacy: "Privacy",
    contact: "Contact",
    dashboard: "Dashboard",
  },
};

export default copy;
