/**
 * Site configuration. Everything here is overridable at BUILD TIME by an env var
 * — no domain or brand is baked in, so the same tree ships under any name on any
 * host. Set them in `site/.env` (see `.env.example`) or in the deployment env.
 *
 * The fallbacks below are the current reality, not a commitment.
 */
const env = import.meta.env;

/** Read a PUBLIC_* build-time env var, falling back to a default. */
const from = (value: unknown, fallback: string): string => {
  const v = typeof value === "string" ? value.trim() : "";
  return v.length > 0 ? v : fallback;
};

export const SITE = {
  /** Product name. */
  name: from(env.PUBLIC_SITE_NAME, "ModShield"),
  tagline: from(env.PUBLIC_SITE_TAGLINE, "One moderation brain. Two platforms."),
  description: from(
    env.PUBLIC_SITE_DESCRIPTION,
    "Hosted moderation for Discord and Telegram: link filter, raid & flood protection, escape-proof jail, anti-nuke and AI moderation — one dashboard, both platforms, nothing to deploy.",
  ),
  /** Canonical origin of THIS site (no trailing slash). Drives canonical URLs, sitemap, robots. */
  domain: from(env.PUBLIC_SITE_DOMAIN, "https://modshield.xyz"),
  /** Dashboard destination for the hosted service. */
  dashboardUrl: from(env.PUBLIC_DASHBOARD_URL, "https://app.modshield.xyz"),
  /** Discord "add the bot" link — empty hides the button. */
  inviteUrl: from(env.PUBLIC_DISCORD_INVITE, ""),
  /** Telegram bot handle without the @ — empty hides the button. */
  telegramBot: from(env.PUBLIC_TELEGRAM_BOT, "modbot_af_bot"),
  /** Where support/questions go. Empty hides the contact link. */
  contactUrl: from(env.PUBLIC_CONTACT_URL, "/contact"),
  /** Base URL of the public REST API — where a customer's key calls land. */
  apiBase: from(env.PUBLIC_API_BASE, "https://app.modshield.xyz/api/v1"),
} as const;

export const NAV = [
  { href: "/#features", label: "Features" },
  { href: "/#how", label: "How it works" },
  { href: "/#platform", label: "Platform" },
  { href: "/docs", label: "API" },
  { href: "/contact", label: "Contact" },
  { href: "/#faq", label: "FAQ" },
] as const;

/**
 * The legal entity behind the service. Same company, address and jurisdiction as
 * the rest of the group — overridable by env so a rebrand or a new entity needs
 * no code change.
 */
export const LEGAL = {
  company: from(env.PUBLIC_LEGAL_COMPANY, "Deloxity, LLC"),
  addressLines: [
    from(env.PUBLIC_LEGAL_ADDRESS1, "1111B S Governors Ave STE 48433"),
    from(env.PUBLIC_LEGAL_ADDRESS2, "Dover, DE 19904"),
    from(env.PUBLIC_LEGAL_ADDRESS3, "United States"),
  ],
  jurisdiction: from(env.PUBLIC_LEGAL_JURISDICTION, "State of Delaware, United States"),
  supportEmail: from(env.PUBLIC_SUPPORT_EMAIL, "support@modshield.xyz"),
  privacyEmail: from(env.PUBLIC_PRIVACY_EMAIL, "privacy@modshield.xyz"),
  /** Where the service's data physically lives (disclosure duty under the GDPR). */
  hostingRegion: from(env.PUBLIC_HOSTING_REGION, "Germany (European Union)"),
  /** Shown as "Last updated" on the legal pages. */
  updated: from(env.PUBLIC_LEGAL_UPDATED, "12 July 2026"),
} as const;
