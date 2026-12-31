/** Operator analytics payload from GET /api/admin/metrics and formatting helpers. */

export type SeriesBlock = {
  total: number;
  daily_new: number[];
  cumulative: number[];
  new_7d: number;
  new_30d: number;
  growth_7d_pct?: number | null;
  open?: number;
};

export type Metrics = {
  days: number;
  labels: string[];
  accounts: SeriesBlock;
  teams: SeriesBlock;
  servers: SeriesBlock;
  leads: SeriesBlock;
  activity?: {
    messages_total: number;
    joins_total: number;
    leaves_total: number;
    net_total: number;
    voice_seconds_total: number;
    messages_daily: number[];
    joins_daily: number[];
    leaves_daily: number[];
    net_daily: number[];
    guilds_scanned: number;
    guilds_total: number;
  };
  premium?: {
    active: number;
    canceled: number;
    past_due: number;
    mrr_cents: number;
    billing_enabled: boolean;
  };
  top_servers?: {
    guild: string;
    name?: string;
    platform?: string;
    messages: number;
    joins?: number;
    leaves?: number;
  }[];
  kpis: {
    accounts: number;
    operators: number;
    disabled_accounts: number;
    teams: number;
    servers: number;
    active_sessions: number;
    leads: number;
    premium_active?: number;
    open_leads?: number;
    messages_total?: number;
  };
  by_provider: Record<string, number>;
  by_platform: Record<string, number>;
  by_lead_status: Record<string, number>;
  recent_accounts: {
    id: string;
    display_name?: string;
    email?: string | null;
    created_unix?: number;
    disabled?: boolean;
    providers?: string[];
  }[];
  recent_leads: {
    id: string;
    company?: string;
    contact_name?: string;
    status?: string;
    created_unix?: number;
  }[];
  email_enabled?: boolean;
  health?: {
    email_enabled: boolean;
    billing_enabled: boolean;
    active_sessions: number;
    disabled_accounts: number;
    open_leads: number;
    operators: number;
  };
};

export function fmtUnix(u?: number): string {
  if (!u) return "—";
  try {
    return new Date(u * 1000).toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      year: "numeric",
    });
  } catch {
    return "—";
  }
}

export function fmtPct(v?: number | null): string {
  if (v == null || Number.isNaN(v)) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(0)}%`;
}

export function fmtMoney(cents: number): string {
  return new Intl.NumberFormat(undefined, {
    style: "currency",
    currency: "EUR",
    maximumFractionDigits: 0,
  }).format(cents / 100);
}

export function fmtVoice(secs: number): string {
  const h = secs / 3600;
  return h >= 10 ? `${h.toFixed(0)}h` : `${h.toFixed(1)}h`;
}

export function shareItems(rec: Record<string, number>): { label: string; value: number }[] {
  return Object.entries(rec || {})
    .map(([label, value]) => ({ label, value }))
    .sort((a, b) => b.value - a.value);
}
