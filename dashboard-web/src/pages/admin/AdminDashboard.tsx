import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type ReactNode,
} from "react";
import {
  Cloud,
  CloudOff,
  GripVertical,
  LayoutGrid,
  MessageSquare,
  Plus,
  RefreshCw,
  Users,
  Server,
  Building2,
  Mail,
  Shield,
  Ban,
  Crown,
} from "lucide-react";

import {
  AreaChart,
  BarChart,
  KpiTile,
  ShareBars,
  TimeRangeBar,
} from "@/components/charts";
import { OPERATOR_CATALOG, catalogByType } from "@/components/widgets/catalog";
import {
  normalizeWidgets,
  sizeClass,
  type WidgetInstance,
  type WidgetSize,
} from "@/components/widgets/types";
import { WidgetChrome } from "@/components/widgets/WidgetChrome";
import { WidgetPickerModal } from "@/components/widgets/WidgetPickerModal";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
} from "@/components/ui/card";
import { api, jsonMethod } from "@/lib/api";
import { cn } from "@/lib/utils";

// ── Types ────────────────────────────────────────────────────────────────────

type SeriesBlock = {
  total: number;
  daily_new: number[];
  cumulative: number[];
  new_7d: number;
  new_30d: number;
  growth_7d_pct?: number | null;
  open?: number;
};

type Metrics = {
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

const KNOWN_TYPES = new Set(OPERATOR_CATALOG.map((c) => c.type));
const BY_TYPE = catalogByType(OPERATOR_CATALOG);

const DEFAULT_LAYOUT: WidgetInstance[] = [
  { id: "w-kpi", type: "kpi", size: "full" },
  { id: "w-acc", type: "account_growth", size: "lg" },
  { id: "w-sign", type: "signups_daily", size: "md" },
  { id: "w-msg", type: "message_volume", size: "lg" },
  { id: "w-flow", type: "member_flow", size: "md" },
  { id: "w-ts", type: "teams_servers", size: "lg" },
  { id: "w-prem", type: "premium", size: "md" },
  { id: "w-growth", type: "growth_rates", size: "md" },
  { id: "w-top", type: "top_servers", size: "md" },
  { id: "w-leads", type: "leads_trend", size: "md" },
  { id: "w-prov", type: "providers", size: "sm" },
  { id: "w-plat", type: "platforms", size: "sm" },
  { id: "w-lstat", type: "lead_status", size: "sm" },
  { id: "w-racc", type: "recent_accounts", size: "md" },
];

const LOCAL_KEY = "modshield_admin_widgets_v2";

function fmtUnix(u?: number): string {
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

function catalogOf(t: string) {
  return BY_TYPE.get(t) || OPERATOR_CATALOG[0];
}

function parseLayoutWidgets(raw: unknown): WidgetInstance[] {
  return normalizeWidgets(raw, KNOWN_TYPES);
}

function fmtPct(v?: number | null): string {
  if (v == null || Number.isNaN(v)) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(0)}%`;
}

function fmtMoney(cents: number): string {
  return new Intl.NumberFormat(undefined, {
    style: "currency",
    currency: "EUR",
    maximumFractionDigits: 0,
  }).format(cents / 100);
}

function fmtVoice(secs: number): string {
  const h = secs / 3600;
  return h >= 10 ? `${h.toFixed(0)}h` : `${h.toFixed(1)}h`;
}

// ── Widget bodies ────────────────────────────────────────────────────────────

function KpiStrip({ m }: { m: Metrics }) {
  return (
    <div className="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-8">
      <KpiTile
        label="Accounts"
        value={m.kpis.accounts}
        hint={`+${m.accounts.new_7d} / 7d`}
        icon={<Users className="h-4 w-4" />}
        spark={m.accounts.cumulative}
        color="var(--accent)"
        detail={[
          { label: "New (7d)", value: `+${m.accounts.new_7d}` },
          { label: "New (30d)", value: `+${m.accounts.new_30d}` },
          {
            label: "WoW",
            value: fmtPct(m.accounts.growth_7d_pct),
          },
        ]}
      />
      <KpiTile
        label="Operators"
        value={m.kpis.operators}
        icon={<Shield className="h-4 w-4" />}
        color="#9b59b6"
        detail={[{ label: "Configured owners", value: String(m.kpis.operators) }]}
      />
      <KpiTile
        label="Disabled"
        value={m.kpis.disabled_accounts}
        icon={<Ban className="h-4 w-4" />}
        color="#e2555a"
        detail={[
          {
            label: "Share",
            value:
              m.kpis.accounts > 0
                ? `${((m.kpis.disabled_accounts / m.kpis.accounts) * 100).toFixed(0)}%`
                : "—",
          },
        ]}
      />
      <KpiTile
        label="Teams"
        value={m.kpis.teams}
        hint={`+${m.teams.new_7d} / 7d`}
        icon={<Building2 className="h-4 w-4" />}
        spark={m.teams.cumulative}
        color="#3ba55d"
        detail={[
          { label: "New (7d)", value: `+${m.teams.new_7d}` },
          { label: "New (30d)", value: `+${m.teams.new_30d}` },
        ]}
      />
      <KpiTile
        label="Servers"
        value={m.kpis.servers}
        hint={`+${m.servers.new_7d} / 7d`}
        icon={<Server className="h-4 w-4" />}
        spark={m.servers.cumulative}
        color="#f0b232"
        detail={[
          { label: "New (7d)", value: `+${m.servers.new_7d}` },
          { label: "WoW", value: fmtPct(m.servers.growth_7d_pct) },
        ]}
      />
      <KpiTile
        label="Messages"
        value={m.kpis.messages_total ?? m.activity?.messages_total ?? 0}
        hint={`${m.days}d window`}
        icon={<MessageSquare className="h-4 w-4" />}
        spark={m.activity?.messages_daily}
        color="#1abc9c"
        detail={[
          {
            label: "Guilds scanned",
            value: `${m.activity?.guilds_scanned ?? 0}/${m.activity?.guilds_total ?? 0}`,
          },
          {
            label: "Voice",
            value: m.activity
              ? `${(m.activity.voice_seconds_total / 3600).toFixed(1)}h`
              : "—",
          },
        ]}
      />
      <KpiTile
        label="Premium"
        value={m.kpis.premium_active ?? m.premium?.active ?? 0}
        icon={<Crown className="h-4 w-4" />}
        color="#f1c40f"
        detail={[
          {
            label: "Est. MRR",
            value: fmtMoney(m.premium?.mrr_cents ?? 0),
          },
          {
            label: "Past due",
            value: String(m.premium?.past_due ?? 0),
          },
        ]}
      />
      <KpiTile
        label="Leads"
        value={m.kpis.leads}
        hint={`${m.kpis.open_leads ?? m.leads.open ?? 0} open`}
        icon={<Mail className="h-4 w-4" />}
        spark={m.leads.cumulative}
        color="#e67e22"
        detail={[
          { label: "Open", value: String(m.kpis.open_leads ?? m.leads.open ?? 0) },
          { label: "New (7d)", value: `+${m.leads.new_7d}` },
          { label: "WoW", value: fmtPct(m.leads.growth_7d_pct) },
        ]}
      />
    </div>
  );
}

function renderWidgetBody(type: string, m: Metrics): ReactNode {
  switch (type) {
    case "kpi":
      return <KpiStrip m={m} />;
    case "account_growth":
      return (
        <div>
          <div className="mb-2 flex flex-wrap items-end justify-between gap-2">
            <div>
              <div className="text-2xl font-semibold tabular-nums">
                {m.accounts.total}
              </div>
              <div className="text-xs text-muted-foreground">
                +{m.accounts.new_30d} last 30d · +{m.accounts.new_7d} last 7d
                {m.accounts.growth_7d_pct != null
                  ? ` · WoW ${fmtPct(m.accounts.growth_7d_pct)}`
                  : ""}
              </div>
            </div>
          </div>
          <AreaChart
            labels={m.labels}
            series={[
              {
                values: m.accounts.cumulative,
                color: "var(--accent)",
                label: "Accounts",
              },
            ]}
            cumulative
            height={190}
          />
        </div>
      );
    case "signups_daily":
      return (
        <div>
          <div className="mb-2 text-xs text-muted-foreground">
            New accounts per day · {m.days}d window
          </div>
          <BarChart
            labels={m.labels}
            values={m.accounts.daily_new}
            color="var(--accent)"
            height={180}
          />
        </div>
      );
    case "teams_servers":
      return (
        <AreaChart
          labels={m.labels}
          series={[
            {
              values: m.teams.cumulative,
              color: "#3ba55d",
              label: "Teams",
            },
            {
              values: m.servers.cumulative,
              color: "#f0b232",
              label: "Servers",
            },
          ]}
          cumulative
          height={200}
        />
      );
    case "leads_trend":
      return (
        <div>
          <div className="mb-2 flex items-end justify-between">
            <div className="text-2xl font-semibold tabular-nums">
              {m.leads.total}
            </div>
            <div className="text-xs text-muted-foreground">
              +{m.leads.new_7d} / 7d · {m.leads.open ?? 0} open
            </div>
          </div>
          <AreaChart
            labels={m.labels}
            series={[
              {
                values: m.leads.cumulative,
                color: "#e67e22",
                label: "Leads",
              },
            ]}
            height={170}
          />
        </div>
      );
    case "message_volume": {
      const act = m.activity;
      if (!act) {
        return (
          <p className="text-sm text-muted-foreground">No activity data yet.</p>
        );
      }
      return (
        <div>
          <div className="mb-2 flex flex-wrap items-end justify-between gap-2">
            <div>
              <div className="text-2xl font-semibold tabular-nums">
                {act.messages_total.toLocaleString()}
              </div>
              <div className="text-xs text-muted-foreground">
                messages · {act.guilds_scanned}/{act.guilds_total} servers
                {act.voice_seconds_total > 0
                  ? ` · voice ${fmtVoice(act.voice_seconds_total)}`
                  : ""}
              </div>
            </div>
          </div>
          <BarChart
            labels={m.labels}
            values={act.messages_daily}
            color="#1abc9c"
            height={180}
          />
        </div>
      );
    }
    case "member_flow": {
      const act = m.activity;
      if (!act) {
        return (
          <p className="text-sm text-muted-foreground">No activity data yet.</p>
        );
      }
      // charts need non-negative — show joins/leaves as series; net as separate bars clamped
      const netAbs = act.net_daily.map((n) => Math.max(0, n));
      return (
        <div>
          <div className="mb-2 flex flex-wrap gap-4 text-sm">
            <div>
              <div className="text-xs text-muted-foreground">Joins</div>
              <div className="font-semibold tabular-nums text-emerald-400">
                +{act.joins_total}
              </div>
            </div>
            <div>
              <div className="text-xs text-muted-foreground">Leaves</div>
              <div className="font-semibold tabular-nums text-red-400">
                −{act.leaves_total}
              </div>
            </div>
            <div>
              <div className="text-xs text-muted-foreground">Net</div>
              <div
                className={cn(
                  "font-semibold tabular-nums",
                  act.net_total >= 0 ? "text-emerald-400" : "text-red-400",
                )}
              >
                {act.net_total >= 0 ? "+" : ""}
                {act.net_total}
              </div>
            </div>
          </div>
          <AreaChart
            labels={m.labels}
            series={[
              {
                values: act.joins_daily,
                color: "#3ba55d",
                label: "Joins",
              },
              {
                values: act.leaves_daily,
                color: "#e2555a",
                label: "Leaves",
              },
              {
                values: netAbs,
                color: "var(--accent)",
                label: "Net (positive)",
              },
            ]}
            height={180}
          />
        </div>
      );
    }
    case "top_servers": {
      const list = m.top_servers || [];
      const max = Math.max(1, ...list.map((s) => s.messages));
      return (
        <ul className="space-y-2.5">
          {list.length === 0 ? (
            <li className="text-sm text-muted-foreground">No server activity.</li>
          ) : (
            list.map((s, i) => (
              <li
                key={s.guild}
                className="group rounded-md px-1.5 py-1.5 transition-colors hover:bg-secondary/60"
                title={`${s.name || s.guild} · ${s.messages.toLocaleString()} messages · joins ${s.joins ?? 0} · leaves ${s.leaves ?? 0}`}
              >
                <div className="mb-1 flex items-center justify-between gap-2 text-sm">
                  <span className="min-w-0 truncate font-medium">
                    <span className="mr-1.5 text-muted-foreground">#{i + 1}</span>
                    {s.name || s.guild}
                    {s.platform ? (
                      <span className="ml-1.5 text-[10px] capitalize text-muted-foreground">
                        {s.platform}
                      </span>
                    ) : null}
                  </span>
                  <span className="shrink-0 tabular-nums text-xs text-muted-foreground">
                    {s.messages.toLocaleString()} msgs
                  </span>
                </div>
                <div className="h-1.5 overflow-hidden rounded-full bg-secondary">
                  <div
                    className="h-full rounded-full bg-primary/80 transition-all group-hover:bg-primary"
                    style={{ width: `${(s.messages / max) * 100}%` }}
                  />
                </div>
                <div className="mt-1 max-h-0 overflow-hidden text-[10px] text-muted-foreground opacity-0 transition-all group-hover:max-h-6 group-hover:opacity-100">
                  +{s.joins ?? 0} joins · −{s.leaves ?? 0} leaves
                </div>
              </li>
            ))
          )}
        </ul>
      );
    }
    case "premium": {
      const p = m.premium;
      if (!p) {
        return (
          <p className="text-sm text-muted-foreground">No billing data.</p>
        );
      }
      return (
        <div className="space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <div className="rounded-lg border border-border bg-secondary/30 p-3">
              <div className="text-xs text-muted-foreground">Active Premium</div>
              <div className="mt-1 text-2xl font-semibold tabular-nums">
                {p.active}
              </div>
            </div>
            <div className="rounded-lg border border-border bg-secondary/30 p-3">
              <div className="text-xs text-muted-foreground">Est. MRR</div>
              <div className="mt-1 text-2xl font-semibold tabular-nums">
                {fmtMoney(p.mrr_cents)}
              </div>
            </div>
          </div>
          <ShareBars
            items={[
              { label: "active", value: p.active, color: "#f1c40f" },
              { label: "past due", value: p.past_due, color: "#e67e22" },
              { label: "canceled", value: p.canceled, color: "#969ba3" },
            ].filter((x) => x.value > 0)}
          />
          {!p.billing_enabled ? (
            <p className="text-xs text-muted-foreground">
              DeloPay billing is off on this instance.
            </p>
          ) : null}
        </div>
      );
    }
    case "growth_rates": {
      const rows = [
        {
          label: "Accounts",
          new7: m.accounts.new_7d,
          pct: m.accounts.growth_7d_pct,
          icon: <Users className="h-3.5 w-3.5" />,
        },
        {
          label: "Servers",
          new7: m.servers.new_7d,
          pct: m.servers.growth_7d_pct,
          icon: <Server className="h-3.5 w-3.5" />,
        },
        {
          label: "Leads",
          new7: m.leads.new_7d,
          pct: m.leads.growth_7d_pct,
          icon: <Mail className="h-3.5 w-3.5" />,
        },
        {
          label: "Teams",
          new7: m.teams.new_7d,
          pct: null,
          icon: <Building2 className="h-3.5 w-3.5" />,
        },
      ];
      return (
        <ul className="divide-y divide-border/60">
          {rows.map((r) => (
            <li
              key={r.label}
              className="flex items-center justify-between gap-2 py-2.5 text-sm"
            >
              <span className="inline-flex items-center gap-2 font-medium">
                <span className="text-muted-foreground">{r.icon}</span>
                {r.label}
              </span>
              <span className="flex items-center gap-3 tabular-nums">
                <span className="text-muted-foreground">+{r.new7} / 7d</span>
                <span
                  className={cn(
                    "min-w-[3.5rem] text-right text-xs font-semibold",
                    (r.pct ?? 0) > 0
                      ? "text-emerald-400"
                      : (r.pct ?? 0) < 0
                        ? "text-red-400"
                        : "text-muted-foreground",
                  )}
                >
                  {fmtPct(r.pct)}
                </span>
              </span>
            </li>
          ))}
          <li className="pt-2 text-[11px] text-muted-foreground">
            WoW % needs a ≥14d window (use 30d or 90d).
          </li>
        </ul>
      );
    }
    case "health": {
      const h = m.health;
      if (!h) return null;
      const rows: { label: string; ok: boolean; detail: string }[] = [
        {
          label: "Email",
          ok: h.email_enabled,
          detail: h.email_enabled ? "SMTP on" : "off",
        },
        {
          label: "Billing",
          ok: h.billing_enabled,
          detail: h.billing_enabled ? "DeloPay on" : "off",
        },
        {
          label: "Sessions",
          ok: h.active_sessions > 0,
          detail: `${h.active_sessions} active`,
        },
        {
          label: "Operators",
          ok: h.operators > 0,
          detail: String(h.operators),
        },
        {
          label: "Open leads",
          ok: true,
          detail: String(h.open_leads),
        },
        {
          label: "Disabled accts",
          ok: h.disabled_accounts === 0,
          detail: String(h.disabled_accounts),
        },
      ];
      return (
        <ul className="space-y-2">
          {rows.map((r) => (
            <li
              key={r.label}
              className="flex items-center justify-between text-sm"
            >
              <span className="inline-flex items-center gap-2">
                <span
                  className={cn(
                    "h-2 w-2 rounded-full",
                    r.ok ? "bg-emerald-500" : "bg-amber-500",
                  )}
                />
                {r.label}
              </span>
              <span className="text-xs text-muted-foreground">{r.detail}</span>
            </li>
          ))}
        </ul>
      );
    }
    case "providers": {
      const items = Object.entries(m.by_provider)
        .map(([label, value]) => ({ label, value }))
        .sort((a, b) => b.value - a.value);
      return <ShareBars items={items} />;
    }
    case "platforms": {
      const items = Object.entries(m.by_platform)
        .map(([label, value]) => ({ label, value }))
        .sort((a, b) => b.value - a.value);
      return <ShareBars items={items} />;
    }
    case "lead_status": {
      const items = Object.entries(m.by_lead_status)
        .map(([label, value]) => ({ label, value }))
        .sort((a, b) => b.value - a.value);
      return <ShareBars items={items} />;
    }
    case "recent_accounts":
      return (
        <ul className="divide-y divide-border/60">
          {m.recent_accounts.length === 0 ? (
            <li className="py-3 text-sm text-muted-foreground">No accounts.</li>
          ) : (
            m.recent_accounts.map((a) => (
              <li
                key={a.id}
                className="flex items-center justify-between gap-2 py-2 text-sm"
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">
                    {a.display_name || a.id.slice(0, 8)}
                    {a.disabled ? (
                      <Badge className="ml-1.5" variant="warn">
                        disabled
                      </Badge>
                    ) : null}
                  </div>
                  <div className="truncate text-xs text-muted-foreground">
                    {a.email ||
                      (a.providers || []).join(", ") ||
                      a.id.slice(0, 12)}
                  </div>
                </div>
                <span className="shrink-0 text-xs text-muted-foreground">
                  {fmtUnix(a.created_unix)}
                </span>
              </li>
            ))
          )}
        </ul>
      );
    case "recent_leads":
      return (
        <ul className="divide-y divide-border/60">
          {m.recent_leads.length === 0 ? (
            <li className="py-3 text-sm text-muted-foreground">No leads.</li>
          ) : (
            m.recent_leads.map((l) => (
              <li
                key={l.id}
                className="flex items-center justify-between gap-2 py-2 text-sm"
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">
                    {l.company || l.contact_name || l.id.slice(0, 8)}
                  </div>
                  <div className="text-xs capitalize text-muted-foreground">
                    {l.status || "—"}
                  </div>
                </div>
                <span className="shrink-0 text-xs text-muted-foreground">
                  {fmtUnix(l.created_unix)}
                </span>
              </li>
            ))
          )}
        </ul>
      );
  }
}

// ── Main ─────────────────────────────────────────────────────────────────────

type SyncState = "idle" | "saving" | "saved" | "local" | "error";

export function AdminDashboard() {
  const [days, setDays] = useState(30);
  const [metrics, setMetrics] = useState<Metrics | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [widgets, setWidgets] = useState<WidgetInstance[]>(DEFAULT_LAYOUT);
  const [editMode, setEditMode] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [sync, setSync] = useState<SyncState>("idle");
  const [layoutReady, setLayoutReady] = useState(false);
  const [dragId, setDragId] = useState<string | null>(null);
  const [overId, setOverId] = useState<string | null>(null);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const skipNextSave = useRef(true);

  // Load layout: server first, else localStorage, else default.
  useEffect(() => {
    void (async () => {
      let next = DEFAULT_LAYOUT;
      let nextDays = 30;
      let source: SyncState = "local";
      try {
        const r = await api<{
          layout?: { widgets?: unknown; days?: number };
          source?: string;
        }>("/api/admin/dashboard-layout");
        if (r.ok) {
          const w = parseLayoutWidgets(r.body.layout?.widgets);
          if (w.length && r.body.source === "server") {
            next = w;
            source = "saved";
          } else {
            // fall back to local
            try {
              const raw = localStorage.getItem(LOCAL_KEY);
              if (raw) {
                const p = JSON.parse(raw) as {
                  widgets?: unknown;
                  days?: number;
                };
                const lw = parseLayoutWidgets(p.widgets);
                if (lw.length) next = lw;
                if (p.days) nextDays = p.days;
              }
            } catch {
              /* ignore */
            }
            source = "local";
          }
          if (r.body.layout?.days && r.body.source === "server") {
            nextDays = Number(r.body.layout.days) || 30;
          }
        }
      } catch {
        try {
          const raw = localStorage.getItem(LOCAL_KEY);
          if (raw) {
            const p = JSON.parse(raw) as { widgets?: unknown; days?: number };
            const lw = parseLayoutWidgets(p.widgets);
            if (lw.length) next = lw;
            if (p.days) nextDays = p.days;
          }
        } catch {
          /* ignore */
        }
      }
      skipNextSave.current = true;
      setWidgets(next);
      setDays(nextDays);
      setSync(source);
      setLayoutReady(true);
    })();
  }, []);

  const load = useCallback(async () => {
    setLoading(true);
    setErr(null);
    const r = await api<Metrics>(`/api/admin/metrics?days=${days}`);
    setLoading(false);
    if (!r.ok) {
      setErr(
        (r.body as { error?: string }).error || "Failed to load metrics",
      );
      return;
    }
    setMetrics(r.body);
  }, [days]);

  useEffect(() => {
    if (!layoutReady) return;
    void load();
  }, [load, layoutReady]);

  // Debounced persist: localStorage + server.
  useEffect(() => {
    if (!layoutReady) return;
    if (skipNextSave.current) {
      skipNextSave.current = false;
      return;
    }
    const payload = { widgets, days };
    localStorage.setItem(LOCAL_KEY, JSON.stringify(payload));
    if (saveTimer.current) clearTimeout(saveTimer.current);
    setSync("saving");
    saveTimer.current = setTimeout(() => {
      void (async () => {
        const r = await api(
          "/api/admin/dashboard-layout",
          jsonMethod("PUT", payload),
        );
        if (r.ok) setSync("saved");
        else setSync("error");
      })();
    }, 500);
    return () => {
      if (saveTimer.current) clearTimeout(saveTimer.current);
    };
  }, [widgets, days, layoutReady]);

  const presentCounts = useMemo(() => {
    const m: Record<string, number> = {};
    for (const w of widgets) m[w.type] = (m[w.type] || 0) + 1;
    return m;
  }, [widgets]);

  function addWidget(type: string) {
    const cat = catalogOf(type);
    setWidgets((w) => [
      ...w,
      {
        id: `w-${type}-${Date.now().toString(36)}`,
        type,
        size: cat.defaultSize,
      },
    ]);
  }

  function removeWidget(id: string) {
    setWidgets((w) => w.filter((x) => x.id !== id));
  }

  function moveWidget(id: string, dir: -1 | 1) {
    setWidgets((w) => {
      const i = w.findIndex((x) => x.id === id);
      if (i < 0) return w;
      const j = i + dir;
      if (j < 0 || j >= w.length) return w;
      const next = [...w];
      [next[i], next[j]] = [next[j], next[i]];
      return next;
    });
  }

  function setSize(id: string, size: WidgetSize) {
    setWidgets((w) => w.map((x) => (x.id === id ? { ...x, size } : x)));
  }

  function resetLayout() {
    setWidgets(DEFAULT_LAYOUT);
    setDays(30);
  }

  function onDragStart(id: string, e: DragEvent) {
    setDragId(id);
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", id);
  }

  function onDragOver(id: string, e: DragEvent) {
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    if (overId !== id) setOverId(id);
  }

  function onDrop(targetId: string, e: DragEvent) {
    e.preventDefault();
    const sourceId = dragId || e.dataTransfer.getData("text/plain");
    setDragId(null);
    setOverId(null);
    if (!sourceId || sourceId === targetId) return;
    setWidgets((w) => {
      const from = w.findIndex((x) => x.id === sourceId);
      const to = w.findIndex((x) => x.id === targetId);
      if (from < 0 || to < 0) return w;
      const next = [...w];
      const [item] = next.splice(from, 1);
      next.splice(to, 0, item);
      return next;
    });
  }

  function onDragEnd() {
    setDragId(null);
    setOverId(null);
  }

  const syncLabel =
    sync === "saving"
      ? "Saving…"
      : sync === "saved"
        ? "Synced"
        : sync === "local"
          ? "Local only"
          : sync === "error"
            ? "Sync failed"
            : "";

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <TimeRangeBar
          days={days}
          onDaysChange={setDays}
          options={[7, 14, 30, 90, 180]}
          maxDays={180}
          rightSlot={
            <>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void load()}
                disabled={loading}
              >
                <RefreshCw
                  className={cn("h-3.5 w-3.5", loading && "animate-spin")}
                />
                Refresh
              </Button>
              {syncLabel ? (
                <span
                  className={cn(
                    "inline-flex items-center gap-1 text-[11px] text-muted-foreground",
                    sync === "error" && "text-destructive",
                    sync === "saved" && "text-emerald-400",
                  )}
                  title="Widget layout is stored on your account and mirrored in this browser"
                >
                  {sync === "error" || sync === "local" ? (
                    <CloudOff className="h-3 w-3" />
                  ) : (
                    <Cloud className="h-3 w-3" />
                  )}
                  {syncLabel}
                </span>
              ) : null}
            </>
          }
        />
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant={editMode ? "default" : "outline"}
            size="sm"
            onClick={() => {
              setEditMode((v) => !v);
              setPickerOpen(false);
            }}
          >
            <LayoutGrid className="h-3.5 w-3.5" />
            {editMode ? "Done editing" : "Edit widgets"}
          </Button>
          {editMode ? (
            <>
              <Button
                type="button"
                size="sm"
                onClick={() => setPickerOpen(true)}
              >
                <Plus className="h-3.5 w-3.5" />
                Add widget
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={resetLayout}
              >
                Reset layout
              </Button>
            </>
          ) : null}
        </div>
      </div>

      <p className="text-xs text-muted-foreground">
        Each widget has <strong className="text-foreground">⋯</strong> options
        and <strong className="text-foreground">×</strong> to remove.{" "}
        {editMode ? (
          <>
            Drag the <GripVertical className="inline h-3 w-3" /> handle to
            reorder ·{" "}
            <strong className="text-foreground">Add widget</strong> opens the
            catalog.
          </>
        ) : (
          <>Turn on Edit widgets to drag-reorder or add from the catalog.</>
        )}{" "}
        Layout syncs to your operator account.
      </p>

      {err ? <p className="text-sm text-destructive">{err}</p> : null}

      {!metrics && loading ? (
        <p className="text-sm text-muted-foreground">Loading analytics…</p>
      ) : null}

      {metrics ? (
        <div className="grid grid-cols-12 gap-3">
          {widgets.map((w) => {
            const cat = catalogOf(w.type);
            const isOver = overId === w.id && dragId && dragId !== w.id;
            const isDragging = dragId === w.id;

            const wrap = (inner: ReactNode) => (
              <div
                key={w.id}
                className={cn(
                  sizeClass(w.size),
                  "relative transition-opacity",
                  isDragging && "opacity-50",
                  isOver && "ring-2 ring-primary ring-offset-2 ring-offset-background rounded-xl",
                )}
                onDragOver={(e) => onDragOver(w.id, e)}
                onDrop={(e) => onDrop(w.id, e)}
              >
                {inner}
              </div>
            );

            const drag =
              editMode
                ? {
                    draggable: true as const,
                    onDragStart: (e: DragEvent) => onDragStart(w.id, e),
                    onDragEnd,
                  }
                : undefined;

            if (w.type === "kpi") {
              return wrap(
                <WidgetChrome
                  title={cat.title}
                  description={cat.description}
                  bare
                  size={w.size}
                  onRemove={() => removeWidget(w.id)}
                  onMoveUp={() => moveWidget(w.id, -1)}
                  onMoveDown={() => moveWidget(w.id, 1)}
                  onSize={(s) => setSize(w.id, s)}
                  dragHandleProps={drag}
                >
                  {renderWidgetBody(w.type, metrics)}
                </WidgetChrome>,
              );
            }

            return wrap(
              <WidgetChrome
                title={cat.title}
                description={cat.description}
                size={w.size}
                onRemove={() => removeWidget(w.id)}
                onMoveUp={() => moveWidget(w.id, -1)}
                onMoveDown={() => moveWidget(w.id, 1)}
                onSize={(s) => setSize(w.id, s)}
                dragHandleProps={drag}
              >
                {renderWidgetBody(w.type, metrics)}
              </WidgetChrome>,
            );
          })}
        </div>
      ) : null}

      {editMode && metrics && widgets.length === 0 ? (
        <Card>
          <CardContent className="flex flex-col items-center gap-3 py-10 text-center">
            <LayoutGrid className="h-8 w-8 text-muted-foreground" />
            <p className="text-sm text-muted-foreground">
              No widgets on this board. Add some from the catalog.
            </p>
            <Button type="button" size="sm" onClick={() => setPickerOpen(true)}>
              <Plus className="h-3.5 w-3.5" />
              Add widget
            </Button>
          </CardContent>
        </Card>
      ) : null}

      <WidgetPickerModal
        open={pickerOpen}
        onClose={() => setPickerOpen(false)}
        catalog={OPERATOR_CATALOG}
        presentCounts={presentCounts}
        onAdd={addWidget}
        title="Add operator widget"
        subtitle="Instance-wide analytics: growth, community, billing and pipeline."
      />
    </div>
  );
}
