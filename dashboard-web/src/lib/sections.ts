/** Config sections — keep labels in sync with bot/src/web/app.js SECTIONS. */

export type SectionDef = {
  key: string;
  label: string;
  desc: string;
  group: string;
};

export const SECTION_GROUPS = [
  "Branding",
  "Protection",
  "Moderation",
  "Community",
  "Channels & events",
] as const;

export const SECTIONS: SectionDef[] = [
  {
    key: "brand",
    label: "Server brand",
    desc: "Per-server bot nickname and embed chrome.",
    group: "Branding",
  },
  {
    key: "link",
    label: "Link filter",
    desc: "Whitelist links and strike repeat offenders.",
    group: "Protection",
  },
  {
    key: "threat_urls",
    label: "Threat-URL intel",
    desc: "Block phishing and lookalike links.",
    group: "Protection",
  },
  {
    key: "flood",
    label: "Flood / raid filter",
    desc: "Burst and cross-channel spam.",
    group: "Protection",
  },
  {
    key: "automod",
    label: "Content automod",
    desc: "Blocklist, caps, mentions, attachments.",
    group: "Protection",
  },
  {
    key: "raid",
    label: "Raid protection",
    desc: "Join gate and velocity lockdown.",
    group: "Protection",
  },
  {
    key: "antinuke",
    label: "Anti-nuke",
    desc: "Stop mass-delete / mass-ban by rogue admins.",
    group: "Protection",
  },
  {
    key: "jail",
    label: "Jail",
    desc: "Role-snapshot quarantine.",
    group: "Protection",
  },
  {
    key: "ai",
    label: "AI moderation",
    desc: "LLM policy per server.",
    group: "Moderation",
  },
  {
    key: "mod",
    label: "Mod-log & escalation",
    desc: "Mod-log channel and warn pipeline.",
    group: "Moderation",
  },
  {
    key: "reports",
    label: "Member reports",
    desc: "/report → staff channel.",
    group: "Moderation",
  },
  {
    key: "watchlist",
    label: "Watchlist",
    desc: "Flag users for staff alerts.",
    group: "Moderation",
  },
  {
    key: "webhooks",
    label: "Outbound webhooks",
    desc: "POST events to your HTTPS URL.",
    group: "Moderation",
  },
  {
    key: "verification",
    label: "Verification",
    desc: "Reaction gate for new members.",
    group: "Moderation",
  },
  {
    key: "appeals",
    label: "Appeals",
    desc: "Ban/jail appeals panel.",
    group: "Moderation",
  },
  {
    key: "leveling",
    label: "Leveling & XP",
    desc: "Chat XP and role rewards.",
    group: "Community",
  },
  {
    key: "community_insights",
    label: "Community activity",
    desc: "Messages, voice, joins, helpers.",
    group: "Community",
  },
  {
    key: "welcome",
    label: "Welcome & goodbye",
    desc: "Greet joiners and note leavers.",
    group: "Community",
  },
  {
    key: "reaction_roles",
    label: "Reaction roles",
    desc: "Self-assign roles by reacting.",
    group: "Community",
  },
  {
    key: "custom_commands",
    label: "Custom commands",
    desc: "!commands and keyword replies.",
    group: "Community",
  },
  {
    key: "social_alerts",
    label: "Social alerts",
    desc: "YouTube / Reddit / RSS / GitHub.",
    group: "Community",
  },
  {
    key: "scheduled_messages",
    label: "Scheduled messages",
    desc: "Recurring or one-shot posts.",
    group: "Community",
  },
  {
    key: "temp_voice",
    label: "Temp voice channels",
    desc: "Join-to-create hub.",
    group: "Channels & events",
  },
  {
    key: "giveaways",
    label: "Giveaways",
    desc: "Reaction giveaways.",
    group: "Channels & events",
  },
  {
    key: "starboard",
    label: "Starboard",
    desc: "Highlight messages that hit a threshold.",
    group: "Channels & events",
  },
  {
    key: "tickets",
    label: "Tickets",
    desc: "Private support channels from a panel. Optional role allow-list and priority rules (category / prefix / staff role by Discord role).",
    group: "Channels & events",
  },
  {
    key: "sticky",
    label: "Sticky messages",
    desc: "Keep a fixed message at the bottom.",
    group: "Channels & events",
  },
];

export function sectionsForPlatform(guildId: string): SectionDef[] {
  const isTg = guildId.startsWith("tg:");
  const isSlack = guildId.startsWith("slack:");
  if (!isTg && !isSlack) return SECTIONS;
  const host = new Set([
    "link",
    "threat_urls",
    "flood",
    "automod",
    "ai",
    "mod",
    "reports",
    "watchlist",
    "webhooks",
    "leveling",
    "community_insights",
    "welcome",
    "custom_commands",
    "social_alerts",
    "scheduled_messages",
  ]);
  return SECTIONS.filter((s) => host.has(s.key));
}

export function prettifyKey(k: string): string {
  return k.replace(/_/g, " ").replace(/\b\w/g, (c) => c.toUpperCase());
}

export const FIELD_LABELS: Record<string, string> = {
  enabled: "Enabled",
  filter_invites: "Filter Discord invites",
  allowed_invite_codes: "Allowed invite codes",
  allowed_guild_ids: "Allowed partner guild IDs",
  strike_threshold: "Strike threshold",
  decay_days: "Strike decay (days)",
  warn_user: "DM strike notice",
  jail_role_id: "Jail role ID",
  whitelist: "Domain whitelist",
  exempt_channel_ids: "Exempt channels",
  exempt_role_ids: "Exempt roles",
  bot_nickname: "Bot nickname (this server)",
  embed_color: "Embed color (hex)",
  embed_footer: "Embed footer",
  embed_icon_url: "Embed icon URL",
  support_role_id: "Support staff role",
  panel_channel_id: "Panel channel",
  panel_message: "Panel message",
  category_id: "Default category",
  name_template: "Channel name template",
  open_message: "Open message ({user}, {priority}, {label})",
  deny_message: "Deny message when role missing ({user})",
  log_channel_id: "Close log channel",
  save_transcript: "Save transcript on close",
  allowed_role_ids: "Who may open (role IDs; empty = everyone)",
  priority_rules:
    "Priority rules (JSON array: role_id, priority, category_id?, name_prefix?, support_role_id?, label?)",
};
