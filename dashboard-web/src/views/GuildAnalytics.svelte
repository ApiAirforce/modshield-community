<script lang="ts" module>
  import { GUILD_CATALOG, catalogByType } from "@/components/widgets/catalog";
  import type { WidgetInstance } from "@/components/widgets/types";

  export type GuildMetrics = {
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

  type SyncState = "idle" | "saving" | "saved" | "local" | "error";
  type RankKind = "user" | "channel" | "voice" | "help";
  type RankItem = { id?: string; count?: number };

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

  function rankLabel(count: number, kind: RankKind): string {
    return kind === "voice"
      ? fmtVoice(count)
      : `${count}${kind === "help" ? " helps" : " msgs"}`;
  }

  function signed(n: number): string {
    return `${n >= 0 ? "+" : ""}${n}`;
  }
</script>

<script lang="ts">
  import { untrack } from "svelte";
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
  } from "@lucide/svelte";

  import {
    AreaChart,
    BarChart,
    KpiTile,
    ShareBars,
    TimeRangeBar,
  } from "@/components/charts";
  import { normalizeWidgets, sizeClass, type WidgetSize } from "@/components/widgets/types";
  import WidgetChrome, { type DragProps } from "@/components/widgets/WidgetChrome.svelte";
  import WidgetPickerModal from "@/components/widgets/WidgetPickerModal.svelte";
  import { Button } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { cn } from "@/lib/utils";

  let { guildId }: { guildId: string } = $props();

  let days = $state(7);
  let metrics = $state.raw<GuildMetrics | null>(null);
  let err = $state<string | null>(null);
  let loading = $state(true);
  let widgets = $state.raw<WidgetInstance[]>(DEFAULT_LAYOUT);
  let editMode = $state(false);
  let pickerOpen = $state(false);
  let sync = $state<SyncState>("idle");
  let layoutReady = $state(false);
  let dragId = $state<string | null>(null);
  let overId = $state<string | null>(null);

  // Non-reactive bookkeeping (mirrors refs).
  let skipNextSave = true;
  let loadSeq = 0;
  let saveSeq = 0;

  // Load layout per guild.
  $effect(() => {
    const gid = guildId;
    let cancelled = false;
    layoutReady = false;
    skipNextSave = true;
    loadSeq++;
    void (async () => {
      let next = DEFAULT_LAYOUT;
      let nextDays = 7;
      let source: SyncState = "local";
      try {
        const r = await api<{
          layout?: { widgets?: unknown; days?: number };
          source?: string;
        }>(`/api/guilds/${encodeURIComponent(gid)}/widget-layout`);
        if (r.ok && r.body.source === "server") {
          const w = normalizeWidgets(r.body.layout?.widgets, KNOWN);
          if (w.length) {
            next = w;
            source = "saved";
          }
          if (r.body.layout?.days) nextDays = Number(r.body.layout.days) || 7;
        } else {
          try {
            const raw = localStorage.getItem(localKey(gid));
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
      if (cancelled) return;
      skipNextSave = true;
      widgets = next;
      days = nextDays;
      sync = source;
      layoutReady = true;
    })();
    return () => {
      cancelled = true;
    };
  });

  async function load() {
    const gid = guildId;
    const d = days;
    const seq = ++loadSeq;
    loading = true;
    err = null;
    const r = await api<GuildMetrics>(
      `/api/guilds/${encodeURIComponent(gid)}/metrics?days=${d}`,
    );
    // Ignore stale responses (guild or window changed meanwhile).
    if (seq !== loadSeq) return;
    loading = false;
    if (!r.ok) {
      err = r.body.error || "Failed to load analytics";
      return;
    }
    metrics = r.body;
    const max = Number(r.body.insights_max_days) || 7;
    if (d > max) days = max;
  }

  // Fetch metrics whenever the guild, window or layout readiness changes.
  $effect(() => {
    if (!layoutReady) return;
    void guildId;
    void days;
    untrack(() => void load());
  });

  // Persist layout (local + debounced server sync).
  $effect(() => {
    if (!layoutReady) return;
    const gid = guildId;
    const payload = { widgets, days };
    if (skipNextSave) {
      skipNextSave = false;
      return;
    }
    try {
      localStorage.setItem(localKey(gid), JSON.stringify(payload));
    } catch {
      /* storage unavailable */
    }
    sync = "saving";
    const seq = ++saveSeq;
    const timer = setTimeout(() => {
      void (async () => {
        const r = await api(
          `/api/guilds/${encodeURIComponent(gid)}/widget-layout`,
          jsonMethod("PUT", payload),
        );
        if (seq === saveSeq) sync = r.ok ? "saved" : "error";
      })();
    }, 500);
    return () => clearTimeout(timer);
  });

  const presentCounts = $derived.by(() => {
    const m: Record<string, number> = {};
    for (const w of widgets) m[w.type] = (m[w.type] || 0) + 1;
    return m;
  });

  // Render keys must be unique even if stored layouts contain duplicate ids.
  const keyed = $derived.by(() => {
    const seen = new Set<string>();
    return widgets.map((w, i) => {
      const key = seen.has(w.id) ? `${w.id}#${i}` : w.id;
      seen.add(w.id);
      return { w, key };
    });
  });

  const maxDays = $derived(metrics?.insights_max_days ?? 7);

  function addWidget(type: string) {
    const cat = BY_TYPE.get(type);
    widgets = [
      ...widgets,
      {
        id: `g-${type}-${Date.now().toString(36)}`,
        type,
        size: cat?.defaultSize || "md",
      },
    ];
  }

  function removeWidget(id: string) {
    widgets = widgets.filter((x) => x.id !== id);
  }

  function moveWidget(id: string, dir: -1 | 1) {
    const w = widgets;
    const i = w.findIndex((x) => x.id === id);
    if (i < 0) return;
    const j = i + dir;
    if (j < 0 || j >= w.length) return;
    const next = [...w];
    [next[i], next[j]] = [next[j], next[i]];
    widgets = next;
  }

  function setSize(id: string, size: WidgetSize) {
    widgets = widgets.map((x) => (x.id === id ? { ...x, size } : x));
  }

  function onDragStart(id: string, e: DragEvent) {
    dragId = id;
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", id);
    }
  }

  function onDragOver(id: string, e: DragEvent) {
    e.preventDefault();
    if (overId !== id) overId = id;
  }

  function onDrop(targetId: string, e: DragEvent) {
    e.preventDefault();
    const sourceId = dragId || e.dataTransfer?.getData("text/plain") || "";
    dragId = null;
    overId = null;
    if (!sourceId || sourceId === targetId) return;
    const w = widgets;
    const from = w.findIndex((x) => x.id === sourceId);
    const to = w.findIndex((x) => x.id === targetId);
    if (from < 0 || to < 0) return;
    const next = [...w];
    const [item] = next.splice(from, 1);
    next.splice(to, 0, item);
    widgets = next;
  }

  function dragPropsFor(id: string): DragProps | undefined {
    if (!editMode) return undefined;
    return {
      draggable: true,
      onDragStart: (e: DragEvent) => onDragStart(id, e),
      onDragEnd: () => {
        dragId = null;
        overId = null;
      },
    };
  }

  function resetLayout() {
    widgets = DEFAULT_LAYOUT;
    days = Math.min(7, maxDays);
  }

  const syncLabel = $derived(
    sync === "saving"
      ? "Saving…"
      : sync === "saved"
        ? "Synced"
        : sync === "local"
          ? "Local only"
          : sync === "error"
            ? "Sync failed"
            : "",
  );
</script>

{#snippet rankList(items: RankItem[], kind: RankKind)}
  {#if !items.length}
    <p class="text-sm text-muted-foreground">No data yet.</p>
  {:else}
    {const max = $derived(Math.max(1, ...items.map((i) => i.count || 0)))}
    <ul class="space-y-1">
      {#each items as u, idx (idx)}
        {const count = $derived(u.count || 0)}
        {const pct = $derived((count / max) * 100)}
        {const label = $derived(rankLabel(count, kind))}
        <li
          class="group rounded-md px-1.5 py-1.5 transition-colors hover:bg-secondary/70"
          title="{u.id || '?'} · {label}"
        >
          <div class="flex justify-between gap-2 text-sm">
            <span class="min-w-0 truncate">
              <span class="text-muted-foreground">#{idx + 1} </span>
              <code class="text-xs group-hover:text-primary">{u.id || "?"}</code>
            </span>
            <span
              class="shrink-0 tabular-nums text-muted-foreground group-hover:text-foreground"
            >
              {label}
            </span>
          </div>
          <div class="mt-1 h-1 overflow-hidden rounded-full bg-secondary">
            <div
              class="h-full rounded-full bg-primary/70 transition-all group-hover:bg-primary"
              style:width="{pct}%"
            ></div>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

{#snippet kpiStrip(m: GuildMetrics)}
  <div class="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-8">
    <KpiTile
      label="Cases"
      value={m.kpis.cases}
      icon={Gavel}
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
      icon={Shield}
      color="#f0b232"
      detail={[{ label: "Active strikes", value: String(m.kpis.strikes) }]}
    />
    <KpiTile
      label="Jails"
      value={m.kpis.jails}
      icon={Users}
      color="#e2555a"
      detail={[{ label: "Active jails", value: String(m.kpis.jails) }]}
    />
    <KpiTile
      label="Messages"
      value={m.kpis.messages}
      icon={MessageSquare}
      color="#1abc9c"
      spark={m.activity.messages_daily}
      detail={[
        {
          label: "Avg / day",
          value: m.days > 0 ? (m.kpis.messages / m.days).toFixed(1) : "—",
        },
        { label: "Tracking", value: m.activity.enabled ? "on" : "off" },
      ]}
    />
    <KpiTile
      label="Joins"
      value={m.kpis.joins}
      icon={UserPlus}
      color="#3ba55d"
      detail={[
        { label: "Window", value: `${m.days}d` },
        { label: "Leaves", value: String(m.kpis.leaves) },
      ]}
    />
    <KpiTile
      label="Leaves"
      value={m.kpis.leaves}
      icon={UserMinus}
      color="#e67e22"
      detail={[{ label: "Net", value: signed(m.kpis.net) }]}
    />
    <KpiTile
      label="Net"
      value={signed(m.kpis.net)}
      icon={Users}
      color={m.kpis.net >= 0 ? "#3ba55d" : "#e2555a"}
      detail={[
        { label: "Joins", value: `+${m.kpis.joins}` },
        { label: "Leaves", value: `−${m.kpis.leaves}` },
      ]}
    />
    <KpiTile
      label="Voice"
      value={`${m.kpis.voice_hours}h`}
      icon={MessageSquare}
      color="#9b59b6"
      detail={[{ label: "Seconds", value: String(m.activity.voice_seconds_total) }]}
    />
  </div>
{/snippet}

{#snippet widgetBody(type: string, m: GuildMetrics)}
  {#if type === "kpi"}
    {@render kpiStrip(m)}
  {:else if type === "cases_trend"}
    <div>
      <div class="mb-2 flex items-end justify-between">
        <div class="text-2xl font-semibold tabular-nums">
          {m.moderation.cases_in_window}
        </div>
        <div class="text-xs text-muted-foreground">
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
  {:else if type === "mod_actions"}
    <ShareBars
      items={Object.entries(m.moderation.by_action || {})
        .map(([label, value]) => ({ label, value }))
        .sort((a, b) => b.value - a.value)}
    />
  {:else if type === "top_mods"}
    {@render rankList(
      (m.moderation.top_moderators || []).map((x) => ({ id: x.mod_id, count: x.cases })),
      "user",
    )}
  {:else if type === "mod_mix"}
    <ShareBars
      items={[
        { label: "Human", value: m.moderation.human_cases, color: "var(--accent)" },
        { label: "Automated", value: m.moderation.automated_cases, color: "#f0b232" },
      ]}
    />
  {:else if type === "message_volume"}
    {#if !m.activity.enabled}
      <p class="text-sm text-muted-foreground">
        Community insights are disabled for this server. Enable them under Settings →
        Community insights.
      </p>
    {:else}
      <div>
        <div class="mb-2 text-2xl font-semibold tabular-nums">
          {m.activity.messages_total.toLocaleString()}
        </div>
        <BarChart
          labels={m.labels}
          values={m.activity.messages_daily}
          color="#1abc9c"
          height={180}
        />
      </div>
    {/if}
  {:else if type === "member_flow"}
    {#if !m.activity.enabled}
      <p class="text-sm text-muted-foreground">
        Community insights are disabled for this server.
      </p>
    {:else}
      <div>
        <div class="mb-2 flex flex-wrap gap-4 text-sm">
          <div>
            <div class="text-xs text-muted-foreground">Joins</div>
            <div class="font-semibold text-emerald-400">+{m.activity.joins}</div>
          </div>
          <div>
            <div class="text-xs text-muted-foreground">Leaves</div>
            <div class="font-semibold text-red-400">−{m.activity.leaves}</div>
          </div>
          <div>
            <div class="text-xs text-muted-foreground">Net</div>
            <div
              class={cn(
                "font-semibold",
                m.activity.net >= 0 ? "text-emerald-400" : "text-red-400",
              )}
            >
              {signed(m.activity.net)}
            </div>
          </div>
        </div>
        <AreaChart
          labels={m.labels}
          series={[
            { values: m.activity.joins_daily, color: "#3ba55d", label: "Joins" },
            { values: m.activity.leaves_daily, color: "#e2555a", label: "Leaves" },
          ]}
          height={180}
        />
      </div>
    {/if}
  {:else if type === "voice"}
    <div class="space-y-2">
      <div class="text-3xl font-semibold tabular-nums">
        {fmtVoice(m.activity.voice_seconds_total)}
      </div>
      <p class="text-xs text-muted-foreground">
        Total voice time in the last {m.days} days{!m.activity.enabled
          ? " · tracking may be off"
          : ""}.
      </p>
    </div>
  {:else if type === "top_messagers"}
    {@render rankList(
      (m.activity.top_messagers || []).map((x) => ({ id: x.user_id, count: x.count })),
      "user",
    )}
  {:else if type === "top_voice"}
    {@render rankList(
      (m.activity.top_voice || []).map((x) => ({ id: x.user_id, count: x.count })),
      "voice",
    )}
  {:else if type === "top_channels"}
    {@render rankList(
      (m.activity.top_channels || []).map((x) => ({ id: x.channel_id, count: x.count })),
      "channel",
    )}
  {:else if type === "top_helpers"}
    {@render rankList(
      (m.activity.top_helpers || []).map((x) => ({ id: x.user_id, count: x.count })),
      "help",
    )}
  {:else if type === "strikes_jails"}
    <div class="grid grid-cols-2 gap-3">
      <div class="rounded-lg border border-border bg-secondary/30 p-3">
        <div class="text-xs text-muted-foreground">Active strikes</div>
        <div class="mt-1 text-2xl font-semibold">{m.moderation.active_strikes}</div>
      </div>
      <div class="rounded-lg border border-border bg-secondary/30 p-3">
        <div class="text-xs text-muted-foreground">Active jails</div>
        <div class="mt-1 text-2xl font-semibold">{m.moderation.active_jails}</div>
      </div>
    </div>
  {:else}
    <p class="text-sm text-muted-foreground">Unknown widget: {type}</p>
  {/if}
{/snippet}

{#snippet rangeRight()}
  {#if !metrics?.premium}
    <span class="text-[11px] text-muted-foreground">
      Free max {maxDays}d · Premium unlocks longer windows
    </span>
  {/if}
  <Button
    type="button"
    variant="outline"
    size="sm"
    onclick={() => void load()}
    disabled={loading}
  >
    <RefreshCw class={cn("h-3.5 w-3.5", loading && "animate-spin")} />
    Refresh
  </Button>
  {#if syncLabel}
    <span
      class={cn(
        "inline-flex items-center gap-1 text-[11px] text-muted-foreground",
        sync === "error" && "text-destructive",
        sync === "saved" && "text-emerald-400",
      )}
      role="status"
    >
      {#if sync === "error" || sync === "local"}
        <CloudOff class="h-3 w-3" />
      {:else}
        <Cloud class="h-3 w-3" />
      {/if}
      {syncLabel}
    </span>
  {/if}
{/snippet}

<div class="space-y-4">
  <div class="flex flex-wrap items-center justify-between gap-3">
    <TimeRangeBar
      {days}
      onDaysChange={(d) => (days = d)}
      options={[7, 14, 30, 90]}
      {maxDays}
      rightSlot={rangeRight}
    />
    <div class="flex flex-wrap items-center gap-2">
      <Button
        type="button"
        variant={editMode ? "default" : "outline"}
        size="sm"
        aria-pressed={editMode}
        onclick={() => (editMode = !editMode)}
      >
        <LayoutGrid class="h-3.5 w-3.5" />
        {editMode ? "Done editing" : "Edit widgets"}
      </Button>
      {#if editMode}
        <Button type="button" size="sm" onclick={() => (pickerOpen = true)}>
          <Plus class="h-3.5 w-3.5" />
          Add widget
        </Button>
        <Button type="button" variant="ghost" size="sm" onclick={resetLayout}>
          Reset layout
        </Button>
      {/if}
    </div>
  </div>

  <p class="text-xs text-muted-foreground">
    Each widget has <strong class="text-foreground">⋯</strong> options and
    <strong class="text-foreground">×</strong> to remove.
    {#if editMode}
      Drag the grip handle to reorder · <strong class="text-foreground">Add widget</strong> opens
      the catalog.
    {:else}
      Enable Edit widgets to drag-reorder or open the catalog.
    {/if}
    Layout syncs to your account for this server.
  </p>

  {#if err}
    <p class="text-sm text-destructive" role="alert">{err}</p>
  {/if}
  {#if !metrics && loading}
    <p class="text-sm text-muted-foreground">Loading analytics…</p>
  {/if}

  {#if metrics}
    {const m = $derived(metrics)}
    <div class="grid grid-cols-12 gap-3">
      {#each keyed as { w, key } (key)}
        {const cat = $derived(BY_TYPE.get(w.type))}
        {const isOver = $derived(overId === w.id && !!dragId && dragId !== w.id)}
        {const isDragging = $derived(dragId === w.id)}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class={cn(
            sizeClass(w.size),
            "relative transition-opacity",
            isDragging && "opacity-50",
            isOver &&
              "rounded-xl ring-2 ring-primary ring-offset-2 ring-offset-background",
          )}
          ondragover={(e) => onDragOver(w.id, e)}
          ondrop={(e) => onDrop(w.id, e)}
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
            dragHandleProps={dragPropsFor(w.id)}
          >
            {@render widgetBody(w.type, m)}
          </WidgetChrome>
        </div>
      {/each}
    </div>
  {/if}

  <WidgetPickerModal
    open={pickerOpen}
    onClose={() => (pickerOpen = false)}
    catalog={GUILD_CATALOG}
    {presentCounts}
    onAdd={addWidget}
    title="Add server widget"
    subtitle="Moderation, community activity and rankings for this server."
  />
</div>
