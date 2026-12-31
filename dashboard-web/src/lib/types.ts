/** API shapes used by the React shell. Expand as pages are ported. */

export type ProviderLink = {
  provider: string;
  user_id: string;
  username?: string | null;
};

export type TeamSummary = {
  id: string;
  name: string;
  role: string;
  guilds: GuildCard[];
};

export type GuildCard = {
  id: string;
  name: string;
  icon?: string | null;
  platform?: string;
};

export type Impersonation = {
  actor_id: string;
  actor_name: string;
  via: string;
  target_id: string;
  target_name: string;
};

export type BillingStatus = {
  plan?: string;
  status?: string;
  premium?: boolean;
  current_period_end_unix?: number | null;
  cancel_at_period_end?: boolean;
  prices?: {
    premium_monthly_cents?: number;
    premium_yearly_cents?: number;
  };
};

export type MeResponse = {
  user: {
    id: string;
    name: string;
    email?: string | null;
    email_verified?: boolean;
    has_password?: boolean;
    providers: ProviderLink[];
    account_type: string;
    is_operator: boolean;
    /** Server-synced UI theme (same shape as localStorage modshield_ui_theme). */
    ui_theme?: {
      mode?: string;
      presetId?: string;
      colors?: Record<string, string>;
      colorScheme?: string;
    } | null;
  };
  teams: TeamSummary[];
  unclaimed: GuildCard[];
  email_enabled?: boolean;
  billing?: BillingStatus;
  billing_enabled?: boolean;
  impersonation?: Impersonation | null;
};

export type PubConfig = {
  telegram_bot_username?: string | null;
  discord?: boolean;
  google?: boolean;
  github?: boolean;
  apple?: boolean;
  email?: boolean;
  discord_invite?: string | null;
};

export type TeamListItem = {
  id: string;
  name: string;
  description?: string;
  role: string;
  server_count: number;
  member_count: number;
};

export type TeamMember = {
  account_id: string;
  display_name: string;
  role: string;
  added_unix?: number;
  is_you?: boolean;
};

export type TeamDetail = {
  id: string;
  name: string;
  description?: string;
  role: string;
  owner_account_id: string;
  members: TeamMember[];
  guilds: GuildCard[];
};

export type TeamInvite = {
  token: string;
  role: string;
  email?: string | null;
  created_unix?: number;
  expires_unix?: number;
};

export type ApiKeyRow = {
  id: string;
  label: string;
  scopes?: string[];
  write?: boolean;
  created_unix?: number;
  last_used_unix?: number | null;
};

export type AccountOperatorPrefs = {
  session_ttl_secs?: number | null;
  max_sessions?: number | null;
  block_impersonation?: boolean;
  admin_notes?: string;
  tags?: string[];
  admin_label?: string | null;
  require_relogin?: boolean;
};

export type AdminAccount = {
  id: string;
  display_name: string;
  email?: string | null;
  providers: string[];
  disabled: boolean;
  is_operator: boolean;
  premium?: boolean;
  created_unix?: number;
  teams: { id: string; name: string; role: string }[];
  active_sessions?: number;
  effective_session_ttl_secs?: number;
  operator?: AccountOperatorPrefs;
};

/** Flat server entry for the home picker. */
export type ServerEntry = GuildCard & {
  teamId: string | null;
  teamName: string | null;
  role: string | null;
  writable: boolean;
  canModerate: boolean;
};

export function flattenServers(me: MeResponse): ServerEntry[] {
  const list: ServerEntry[] = [];
  for (const t of me.teams) {
    for (const g of t.guilds) {
      const writable = t.role === "owner" || t.role === "admin";
      list.push({
        ...g,
        teamId: t.id,
        teamName: t.name,
        role: t.role,
        writable,
        canModerate: writable || t.role === "moderator",
      });
    }
  }
  for (const g of me.unclaimed || []) {
    list.push({
      ...g,
      teamId: null,
      teamName: null,
      role: null,
      writable: true,
      canModerate: true,
    });
  }
  return list;
}
