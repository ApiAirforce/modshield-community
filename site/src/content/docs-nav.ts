/**
 * Documentation IA for ModShield — English product docs (MEE6-style sidebar).
 * API is one section among many; each feature has its own page.
 */

export type DocsNavItem = {
  /** URL path under /docs (no leading slash), "" = /docs */
  slug: string;
  title: string;
  /** Optional short label in sidebar */
  label?: string;
};

export type DocsNavGroup = {
  title: string;
  items: DocsNavItem[];
};

export const DOCS_NAV: DocsNavGroup[] = [
  {
    title: "Get started",
    items: [
      { slug: "", title: "Overview", label: "Overview" },
      { slug: "getting-started", title: "Getting started" },
      { slug: "dashboard", title: "Web dashboard" },
      { slug: "dashboard/analytics-alerts", title: "Analytics, health & alerts" },
      { slug: "dashboard/digests-templates", title: "Digests & config templates" },
      { slug: "teams", title: "Teams & roles" },
      { slug: "billing", title: "Plans & billing" },
    ],
  },
  {
    title: "Moderation",
    items: [
      { slug: "features/link-filter", title: "Link & invite filter" },
      { slug: "features/threat-urls", title: "Threat-URL intel" },
      { slug: "features/flood-filter", title: "Flood & raid filter" },
      { slug: "features/automod", title: "Content automod" },
      { slug: "features/jail", title: "Escape-proof jail" },
      { slug: "features/raid", title: "Raid protection" },
      { slug: "features/antinuke", title: "Anti-nuke" },
      { slug: "features/ai-moderation", title: "AI moderation" },
      { slug: "features/cases", title: "Mod-log & cases" },
      { slug: "features/reports", title: "Member reports" },
      { slug: "features/watchlist", title: "Watchlist" },
      { slug: "features/webhooks", title: "Outbound webhooks" },
      { slug: "features/verification", title: "Verification" },
      { slug: "features/appeals", title: "Appeals" },
    ],
  },
  {
    title: "Community",
    items: [
      { slug: "features/leveling", title: "Leveling & XP" },
      { slug: "features/community-insights", title: "Community activity" },
      { slug: "features/reaction-roles", title: "Reaction roles" },
      { slug: "features/welcome", title: "Welcome & goodbye" },
      { slug: "features/custom-commands", title: "Custom commands" },
      { slug: "features/social-alerts", title: "Social alerts" },
      { slug: "features/scheduled", title: "Scheduled messages" },
      { slug: "features/temp-voice", title: "Temp voice" },
      { slug: "features/giveaways", title: "Giveaways" },
      { slug: "features/starboard", title: "Starboard" },
      { slug: "features/tickets", title: "Tickets" },
      { slug: "features/sticky", title: "Sticky messages" },
    ],
  },
  {
    title: "Platform",
    items: [
      { slug: "platforms/discord", title: "Discord" },
      { slug: "platforms/telegram", title: "Telegram" },
      { slug: "platforms/slack", title: "Slack" },
      { slug: "api", title: "REST API" },
      { slug: "api/authentication", title: "API authentication" },
      { slug: "api/endpoints", title: "API endpoints" },
    ],
  },
];

/** Flat list for search index + static paths. */
export function allDocSlugs(): string[] {
  const out: string[] = [];
  for (const g of DOCS_NAV) {
    for (const it of g.items) {
      out.push(it.slug);
    }
  }
  return out;
}

export function docsHref(slug: string): string {
  return slug ? `/docs/${slug}` : "/docs";
}

export function findDocNav(slug: string): DocsNavItem | undefined {
  for (const g of DOCS_NAV) {
    const hit = g.items.find((i) => i.slug === slug);
    if (hit) return hit;
  }
  return undefined;
}
