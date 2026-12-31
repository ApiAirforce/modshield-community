import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type ReactNode,
} from "react";
// DragEvent used by onDragStart handlers
import {
  Cloud,
  CloudOff,
  Gavel,
  LayoutGrid,
  MessageSquare,
  Plus,
  RefreshCw,
  Shield,
  UserMinus,
  UserPlus,
  Users,
} from "lucide-react";

import {
  AreaChart,
  BarChart,
  KpiTile,
  ShareBars,
  TimeRangeBar,
} from "@/components/charts";
import { GUILD_CATALOG, catalogByType } from "@/components/widgets/catalog";
import {
  normalizeWidgets,
  sizeClass,
  type WidgetInstance,
  type WidgetSize,
} from "@/components/widgets/types";
import { WidgetChrome } from "@/components/widgets/WidgetChrome";
import { WidgetPickerModal } from "@/components/widgets/WidgetPickerModal";
import { Button } from "@/components/ui/button";
import { api, jsonMethod } from "@/lib/api";
import { cn } from "@/lib/utils";

type GuildMetrics = {
  days: number;
  labels: string[];
  premium?: boolean;
  insights_max_days?: number;
  moderation: {
    cases_total: number;
    cases_in_window: number;
    human_cases: number;
    automated_cases: number;
    active_strikes: number;
    active_jails: number;
    by_action: Record<string, number>;
    top_moderators: { mod_id?: string; cases?: number }[];
    cases_daily: number[];
  };
  activity: {
    enabled: boolean;
    messages_total: number;
    voice_seconds_total: number;
    joins: number;
    leaves: number;
    net: number;
    messages_daily: number[];
    joins_daily: number[];
    leaves_daily: number[];
    net_daily: number[];
    top_messagers: { user_id?: string; count?: number }[];
    top_voice: { user_id?: string; count?: number }[];
    top_helpers: { user_id?: string; count?: number }[];
    top_channels: { channel_id?: string; count?: number }[];
  };
  kpis: {
    cases: number;
    strikes: number;
    jails: number;
    messages: number;
    joins: number;
    leaves: number;
    net: number;
    voice_hours: number;
  };
};

const KNOWN = new Set(GUILD_CATALOG.map((c) => c.type));
const BY_TYPE = catalogByType(GUILD_CATALOG);

const DEFAULT_LAYOUT: WidgetInstance[] = [
  { id: "g-kpi", type: "kpi", size: "full" },
  { id: "g-cases", type: "cases_trend", size: "lg" },
  { id: "g-msg", type: "message_volume", size: "md" },
  { id: "g-flow", type: "member_flow", size: "lg" },
  { id: "g-act", type: "mod_actions", size: "md" },
  { id: "g-mods", type: "top_mods", size: "md" },
  { id: "g-chat", type: "top_messagers", size: "md" },
  { id: "g-ch", type: "top_channels", size: "md" },
];

function localKey(guildId: string) {
  return `modshield_guild_widgets_v1:${guildId}`;
}

function fmtVoice(secs: number): string {
  const h = secs / 3600;
  return h >= 10 ? `${h.toFixed(0)}h` : `${h.toFixed(1)}h`;
}

function RankList({
  items,
  kind,
}: {
  items: { id?: string; count?: number }[];
  kind: "user" | "channel" | "voice" | "help";
}) {
  if (!items.length) {
    return <p className="text-sm text-muted-foreground">No data yet.</p>;
  }
  const max = Math.max(1, ...items.map((i) => i.count || 0));
  return (
    <ul className="space-y-1">
      {items.map((u, idx) => {
        const count = u.count || 0;
        const pct = (count / max) * 100;
        const label =
          kind === "voice"
            ? fmtVoice(count)
            : `${count}${kind === "help" ? " helps" : " msgs"}`;
        return (
          <li
            key={idx}
            className="group rounded-md px-1.5 py-1.5 transition-colors hover:bg-secondary/70"
            title={`${u.id || "?"} · ${label}`}
          >
            <div className="flex justify-between gap-2 text-sm">
              <span className="min-w-0 truncate">
                <span className="text-muted-foreground">#{idx + 1} </span>
                <code className="text-xs group-hover:text-primary">
                  {u.id || "?"}
                </code>
              </span>
              <span className="shrink-0 tabular-nums text-muted-foreground group-hover:text-foreground">
                {label}
              </span>
            </div>
            <div className="mt-1 h-1 overflow-hidden rounded-full bg-secondary">
              <div
                className="h-full rounded-full bg-primary/70 transition-all group-hover:bg-primary"
                style={{ width: `${pct}%` }}
              />
            </div>
          </li>
        );
      })}
    </ul>
  );
}

function KpiStrip({ m }: { m: GuildMetrics }) {
  return (
    <div className="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-8">
      <KpiTile
        label="Cases"
        value={m.kpis.cases}
        icon={<Gavel className="h-4 w-4" />}
        color="var(--accent)"
        spark={m.moderation.cases_daily}
        detail={[
          { label: "In window", value: String(m.moderation.cases_in_window) },
          { label: "Total stored", value: String(m.moderation.cases_total) },
          {
            label: "Human / auto",
            value: `${m.moderation.human_cases} / ${m.moderation.automated_cases}`,
          },
        ]}
      />
      <KpiTile
        label="Strikes"
        value={m.kpis.strikes}
        icon={<Shield className="h-4 w-4" />}
        color="#f0b232"
        detail={[{ label: "Active strikes", value: String(m.kpis.strikes) }]}
      />
      <KpiTile
        label="Jails"
        value={m.kpis.jails}
        icon={<Users className="h-4 w-4" />}
        color="#e2555a"
        detail={[{ label: "Active jails", value: String(m.kpis.jails) }]}
      />
      <KpiTile
        label="Messages"
        value={m.kpis.messages}
        icon={<MessageSquare className="h-4 w-4" />}
        color="#1abc9c"
        spark={m.activity.messages_daily}
        detail={[
          {
            label: "Avg / day",
            value:
              m.days > 0
                ? (m.kpis.messages / m.days).toFixed(1)
                : "—",
          },
          {
            label: "Tracking",
            value: m.activity.enabled ? "on" : "off",
          },
        ]}
      />
      <KpiTile
        label="Joins"
        value={m.kpis.joins}
        icon={<UserPlus className="h-4 w-4" />}
        color="#3ba55d"
        detail={[
          { label: "Window", value: `${m.days}d` },
          { label: "Leaves", value: String(m.kpis.leaves) },
        ]}
      />
      <KpiTile
        label="Leaves"
        value={m.kpis.leaves}
        icon={<UserMinus className="h-4 w-4" />}
        color="#e67e22"
        detail={[{ label: "Net", value: `${m.kpis.net >= 0 ? "+" : ""}${m.kpis.net}` }]}
      />
      <KpiTile
        label="Net"
        value={`${m.kpis.net >= 0 ? "+" : ""}${m.kpis.net}`}
        icon={<Users className="h-4 w-4" />}
        color={m.kpis.net >= 0 ? "#3ba55d" : "#e2555a"}
        detail={[
          { label: "Joins", value: `+${m.kpis.joins}` },
          { label: "Leaves", value: `−${m.kpis.leaves}` },
        ]}
      />
      <KpiTile
        label="Voice"
        value={`${m.kpis.voice_hours}h`}
        icon={<MessageSquare className="h-4 w-4" />}
        color="#9b59b6"
        detail={[
          {
            label: "Seconds",
            value: String(m.activity.voice_seconds_total),
          },
        ]}
      />
    </div>
  );
}

function renderBody(type: string, m: GuildMetrics): ReactNode {
  switch (type) {
    case "kpi":
      return <KpiStrip m={m} />;
    case "cases_trend":
      return (
        <div>
          <div className="mb-2 flex items-end justify-between">
            <div className="text-2xl font-semibold tabular-nums">
              {m.moderation.cases_in_window}
            </div>
            <div className="text-xs text-muted-foreground">
              of {m.moderation.cases_total} stored
            </div>
          </div>
          <BarChart
            labels={m.labels}
            values={m.moderation.cases_daily}
            color="var(--accent)"
            height={180}
          />
        </div>
      );
    case "mod_actions": {
      const items = Object.entries(m.moderation.by_action || {})
        .map(([label, value]) => ({ label, value }))
        .sort((a, b) => b.value - a.value);
      return <ShareBars items={items} />;
    }
    case "top_mods":
      return (
        <RankList
          items={(m.moderation.top_moderators || []).map((x) => ({
            id: x.mod_id,
            count: x.cases,
          }))}
          kind="user"
        />
      );
    case "mod_mix":
      return (
        <ShareBars
          items={[
            {
              label: "Human",
              value: m.moderation.human_cases,
              color: "var(--accent)",
            },
            {
              label: "Automated",
              value: m.moderation.automated_cases,
              color: "#f0b232",
            },
          ]}
        />
      );
    case "message_volume":
      if (!m.activity.enabled) {
        return (
          <p className="text-sm text-muted-foreground">
            Community insights are disabled for this server. Enable them under
            Settings → Community insights.
          </p>
        );
      }
      return (
        <div>
          <div className="mb-2 text-2xl font-semibold tabular-nums">
            {m.activity.messages_total.toLocaleString()}
          </div>
          <BarChart
            labels={m.labels}
            values={m.activity.messages_daily}
            color="#1abc9c"
            height={180}
          />
        </div>
      );
    case "member_flow":
      if (!m.activity.enabled) {
        return (
          <p className="text-sm text-muted-foreground">
            Community insights are disabled for this server.
          </p>
        );
      }
      return (
        <div>
          <div className="mb-2 flex flex-wrap gap-4 text-sm">
            <div>
              <div className="text-xs text-muted-foreground">Joins</div>
              <div className="font-semibold text-emerald-400">
                +{m.activity.joins}
              </div>
            </div>
            <div>
              <div className="text-xs text-muted-foreground">Leaves</div>
              <div className="font-semibold text-red-400">
                −{m.activity.leaves}
              </div>
            </div>
            <div>
              <div className="text-xs text-muted-foreground">Net</div>
              <div
                className={cn(
                  "font-semibold",
                  m.activity.net >= 0 ? "text-emerald-400" : "text-red-400",
                )}
              >
                {m.activity.net >= 0 ? "+" : ""}
                {m.activity.net}
              </div>
            </div>
          </div>
          <AreaChart
            labels={m.labels}
            series={[
              {
                values: m.activity.joins_daily,
                color: "#3ba55d",
                label: "Joins",
              },
              {
                values: m.activity.leaves_daily,
                color: "#e2555a",
                label: "Leaves",
              },
            ]}
            height={180}
          />
        </div>
      );
    case "voice":
      return (
        <div className="space-y-2">
          <div className="text-3xl font-semibold tabular-nums">
            {fmtVoice(m.activity.voice_seconds_total)}
          </div>
          <p className="text-xs text-muted-foreground">
            Total voice time in the last {m.days} days
            {!m.activity.enabled ? " · tracking may be off" : ""}.
          </p>
        </div>
      );
    case "top_messagers":
      return (
        <RankList
          items={(m.activity.top_messagers || []).map((x) => ({
            id: x.user_id,
            count: x.count,
          }))}
          kind="user"
        />
      );
    case "top_voice":
      return (
        <RankList
          items={(m.activity.top_voice || []).map((x) => ({
            id: x.user_id,
            count: x.count,
          }))}
          kind="voice"
        />
      );
    case "top_channels":
      return (
        <RankList
          items={(m.activity.top_channels || []).map((x) => ({
            id: x.channel_id,
            count: x.count,
          }))}
          kind="channel"
        />
      );
    case "top_helpers":
      return (
        <RankList
          items={(m.activity.top_helpers || []).map((x) => ({
            id: x.user_id,
            count: x.count,
          }))}
          kind="help"
        />
      );
    case "strikes_jails":
      return (
        <div className="grid grid-cols-2 gap-3">
          <div className="rounded-lg border border-border bg-secondary/30 p-3">
            <div className="text-xs text-muted-foreground">Active strikes</div>
            <div className="mt-1 text-2xl font-semibold">
              {m.moderation.active_strikes}
            </div>
          </div>
          <div className="rounded-lg border border-border bg-secondary/30 p-3">
            <div className="text-xs text-muted-foreground">Active jails</div>
            <div className="mt-1 text-2xl font-semibold">
              {m.moderation.active_jails}
            </div>
          </div>
        </div>
      );
    default:
      return (
        <p className="text-sm text-muted-foreground">Unknown widget: {type}</p>
      );
  }
}

type SyncState = "idle" | "saving" | "saved" | "local" | "error";

export function GuildAnalytics({ guildId }: { guildId: string }) {
  const [days, setDays] = useState(7);
  const [metrics, setMetrics] = useState<GuildMetrics | null>(null);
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

  // Load layout per guild
  useEffect(() => {
    setLayoutReady(false);
    skipNextSave.current = true;
    void (async () => {
      let next = DEFAULT_LAYOUT;
      let nextDays = 7;
      let source: SyncState = "local";
      try {
        const r = await api<{
          layout?: { widgets?: unknown; days?: number };
          source?: string;
        }>(`/api/guilds/${encodeURIComponent(guildId)}/widget-layout`);
        if (r.ok && r.body.source === "server") {
          const w = normalizeWidgets(r.body.layout?.widgets, KNOWN);
          if (w.length) {
            next = w;
            source = "saved";
          }
          if (r.body.layout?.days) nextDays = Number(r.body.layout.days) || 7;
        } else {
          try {
            const raw = localStorage.getItem(localKey(guildId));
            if (raw) {
              const p = JSON.parse(raw) as { widgets?: unknown; days?: number };
              const lw = normalizeWidgets(p.widgets, KNOWN);
              if (lw.length) next = lw;
              if (p.days) nextDays = p.days;
            }
          } catch {
            /* ignore */
          }
        }
      } catch {
        /* ignore */
      }
      skipNextSave.current = true;
      setWidgets(next);
      setDays(nextDays);
      setSync(source);
      setLayoutReady(true);
    })();
  }, [guildId]);

  const load = useCallback(async () => {
    setLoading(true);
    setErr(null);
    const r = await api<GuildMetrics>(
      `/api/guilds/${encodeURIComponent(guildId)}/metrics?days=${days}`,
    );
    setLoading(false);
    if (!r.ok) {
      setErr(r.body.error || "Failed to load analytics");
      return;
    }
    setMetrics(r.body);
    const max = Number(r.body.insights_max_days) || 7;
    if (days > max) setDays(max);
  }, [guildId, days]);

  useEffect(() => {
    if (!layoutReady) return;
    void load();
  }, [load, layoutReady]);

  useEffect(() => {
    if (!layoutReady) return;
    if (skipNextSave.current) {
      skipNextSave.current = false;
      return;
    }
    const payload = { widgets, days };
    localStorage.setItem(localKey(guildId), JSON.stringify(payload));
    if (saveTimer.current) clearTimeout(saveTimer.current);
    setSync("saving");
    saveTimer.current = setTimeout(() => {
      void (async () => {
        const r = await api(
          `/api/guilds/${encodeURIComponent(guildId)}/widget-layout`,
          jsonMethod("PUT", payload),
        );
        setSync(r.ok ? "saved" : "error");
      })();
    }, 500);
    return () => {
      if (saveTimer.current) clearTimeout(saveTimer.current);
    };
  }, [widgets, days, layoutReady, guildId]);

  const presentCounts = useMemo(() => {
    const m: Record<string, number> = {};
    for (const w of widgets) m[w.type] = (m[w.type] || 0) + 1;
    return m;
  }, [widgets]);

  const maxDays = metrics?.insights_max_days ?? 7;

  function addWidget(type: string) {
    const cat = BY_TYPE.get(type);
    setWidgets((w) => [
      ...w,
      {
        id: `g-${type}-${Date.now().toString(36)}`,
        type,
        size: cat?.defaultSize || "md",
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

  function onDragStart(id: string, e: DragEvent) {
    setDragId(id);
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", id);
  }
  function onDragOver(id: string, e: DragEvent) {
    e.preventDefault();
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
          options={[7, 14, 30, 90]}
          maxDays={maxDays}
          rightSlot={
            <>
              {!metrics?.premium ? (
                <span className="text-[11px] text-muted-foreground">
                  Free max {maxDays}d · Premium unlocks longer windows
                </span>
              ) : null}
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
            onClick={() => setEditMode((v) => !v)}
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
                onClick={() => {
                  setWidgets(DEFAULT_LAYOUT);
                  setDays(Math.min(7, maxDays));
                }}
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
            Drag the grip handle to reorder ·{" "}
            <strong className="text-foreground">Add widget</strong> opens the
            catalog.
          </>
        ) : (
          <>Enable Edit widgets to drag-reorder or open the catalog.</>
        )}{" "}
        Layout syncs to your account for this server.
      </p>

      {err ? <p className="text-sm text-destructive">{err}</p> : null}
      {!metrics && loading ? (
        <p className="text-sm text-muted-foreground">Loading analytics…</p>
      ) : null}

      {metrics ? (
        <div className="grid grid-cols-12 gap-3">
          {widgets.map((w) => {
            const cat = BY_TYPE.get(w.type);
            const isOver = overId === w.id && dragId && dragId !== w.id;
            const isDragging = dragId === w.id;
            const body = renderBody(w.type, metrics);
            const drag = editMode
              ? {
                  draggable: true as const,
                  onDragStart: (e: React.DragEvent) => onDragStart(w.id, e),
                  onDragEnd: () => {
                    setDragId(null);
                    setOverId(null);
                  },
                }
              : undefined;

            return (
              <div
                key={w.id}
                className={cn(
                  sizeClass(w.size),
                  "relative transition-opacity",
                  isDragging && "opacity-50",
                  isOver &&
                    "rounded-xl ring-2 ring-primary ring-offset-2 ring-offset-background",
                )}
                onDragOver={(e) => onDragOver(w.id, e)}
                onDrop={(e) => onDrop(w.id, e)}
              >
                <WidgetChrome
                  title={cat?.title || w.type}
                  description={cat?.description}
                  bare={w.type === "kpi"}
                  size={w.size}
                  onRemove={() => removeWidget(w.id)}
                  onMoveUp={() => moveWidget(w.id, -1)}
                  onMoveDown={() => moveWidget(w.id, 1)}
                  onSize={(s) => setSize(w.id, s)}
                  dragHandleProps={drag}
                >
                  {body}
                </WidgetChrome>
              </div>
            );
          })}
        </div>
      ) : null}

      <WidgetPickerModal
        open={pickerOpen}
        onClose={() => setPickerOpen(false)}
        catalog={GUILD_CATALOG}
        presentCounts={presentCounts}
        onAdd={addWidget}
        title="Add server widget"
        subtitle="Moderation, community activity and rankings for this server."
      />
    </div>
  );
}
