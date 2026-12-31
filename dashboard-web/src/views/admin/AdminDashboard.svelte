<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { Cloud, CloudOff, GripVertical, LayoutGrid, Plus, RefreshCw } from "@lucide/svelte";

  import { TimeRangeBar } from "@/components/charts";
  import { OPERATOR_CATALOG, catalogByType } from "@/components/widgets/catalog";
  import {
    normalizeWidgets,
    sizeClass,
    type WidgetInstance,
    type WidgetSize,
  } from "@/components/widgets/types";
  import WidgetChrome from "@/components/widgets/WidgetChrome.svelte";
  import WidgetPickerModal from "@/components/widgets/WidgetPickerModal.svelte";
  import { Button, Card, CardContent } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { cn } from "@/lib/utils";
  import AdminWidgetBody from "@/views/admin/AdminWidgetBody.svelte";
  import type { Metrics } from "@/views/admin/adminMetrics";

  type SyncState = "idle" | "saving" | "saved" | "local" | "error";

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

  function catalogOf(t: string) {
    return BY_TYPE.get(t) || OPERATOR_CATALOG[0];
  }

  function parseLayoutWidgets(raw: unknown): WidgetInstance[] {
    return normalizeWidgets(raw, KNOWN_TYPES);
  }

  function readLocal(): { widgets: WidgetInstance[]; days?: number } | null {
    try {
      const raw = localStorage.getItem(LOCAL_KEY);
      if (!raw) return null;
      const p = JSON.parse(raw) as { widgets?: unknown; days?: number };
      return { widgets: parseLayoutWidgets(p.widgets), days: p.days };
    } catch {
      return null;
    }
  }

  let days = $state(30);
  let metrics = $state<Metrics | null>(null);
  let err = $state<string | null>(null);
  let loading = $state(true);
  let widgets = $state<WidgetInstance[]>(DEFAULT_LAYOUT.map((w) => ({ ...w })));
  let editMode = $state(false);
  let pickerOpen = $state(false);
  let sync = $state<SyncState>("idle");
  let layoutReady = $state(false);
  let dragId = $state<string | null>(null);
  let overId = $state<string | null>(null);

  let destroyed = false;
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  let metricsSeq = 0;

  // Load layout: server first, else localStorage, else default.
  onMount(() => {
    void (async () => {
      let next = DEFAULT_LAYOUT.map((w) => ({ ...w }));
      let nextDays = 30;
      let source: SyncState = "local";
      const r = await api<{
        layout?: { widgets?: unknown; days?: number };
        source?: string;
      }>("/api/admin/dashboard-layout");
      if (destroyed) return;
      if (r.ok) {
        const w = parseLayoutWidgets(r.body.layout?.widgets);
        if (w.length && r.body.source === "server") {
          next = w;
          source = "saved";
        } else {
          const local = readLocal();
          if (local) {
            if (local.widgets.length) next = local.widgets;
            if (local.days) nextDays = local.days;
          }
          source = "local";
        }
        if (r.body.layout?.days && r.body.source === "server") {
          nextDays = Number(r.body.layout.days) || 30;
        }
      }
      widgets = next;
      days = nextDays;
      sync = source;
      layoutReady = true;
    })();
  });

  onDestroy(() => {
    destroyed = true;
    metricsSeq++;
    if (saveTimer) clearTimeout(saveTimer);
  });

  async function load(d: number) {
    const seq = ++metricsSeq;
    loading = true;
    err = null;
    const r = await api<Metrics>(`/api/admin/metrics?days=${d}`);
    if (seq !== metricsSeq) return;
    loading = false;
    if (!r.ok) {
      err = (r.body as { error?: string }).error || "Failed to load metrics";
      return;
    }
    metrics = r.body;
  }

  // Fetch metrics whenever the window changes (after layout is resolved).
  $effect(() => {
    const d = days;
    if (!layoutReady) return;
    void load(d);
  });

  /** Debounced persist: localStorage mirror + server. Called after user edits only. */
  function persist() {
    if (!layoutReady) return;
    const payload = { widgets: $state.snapshot(widgets), days };
    try {
      localStorage.setItem(LOCAL_KEY, JSON.stringify(payload));
    } catch {
      /* storage unavailable */
    }
    if (saveTimer) clearTimeout(saveTimer);
    sync = "saving";
    saveTimer = setTimeout(() => {
      saveTimer = null;
      void (async () => {
        const r = await api("/api/admin/dashboard-layout", jsonMethod("PUT", payload));
        if (destroyed) return;
        sync = r.ok ? "saved" : "error";
      })();
    }, 500);
  }

  function setWidgets(next: WidgetInstance[]) {
    widgets = next;
    persist();
  }

  function setDays(d: number) {
    if (d === days) return;
    days = d;
    persist();
  }

  const presentCounts = $derived.by(() => {
    const m: Record<string, number> = {};
    for (const w of widgets) m[w.type] = (m[w.type] || 0) + 1;
    return m;
  });

  function addWidget(type: string) {
    const cat = catalogOf(type);
    setWidgets([
      ...widgets,
      { id: `w-${type}-${Date.now().toString(36)}`, type, size: cat.defaultSize },
    ]);
  }

  function removeWidget(id: string) {
    setWidgets(widgets.filter((x) => x.id !== id));
  }

  function moveWidget(id: string, dir: -1 | 1) {
    const i = widgets.findIndex((x) => x.id === id);
    if (i < 0) return;
    const j = i + dir;
    if (j < 0 || j >= widgets.length) return;
    const next = [...widgets];
    [next[i], next[j]] = [next[j], next[i]];
    setWidgets(next);
  }

  function setSize(id: string, size: WidgetSize) {
    setWidgets(widgets.map((x) => (x.id === id ? { ...x, size } : x)));
  }

  function resetLayout() {
    widgets = DEFAULT_LAYOUT.map((w) => ({ ...w }));
    days = 30;
    persist();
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
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    if (overId !== id) overId = id;
  }

  function onDrop(targetId: string, e: DragEvent) {
    e.preventDefault();
    const sourceId = dragId || e.dataTransfer?.getData("text/plain") || "";
    dragId = null;
    overId = null;
    if (!sourceId || sourceId === targetId) return;
    const from = widgets.findIndex((x) => x.id === sourceId);
    const to = widgets.findIndex((x) => x.id === targetId);
    if (from < 0 || to < 0) return;
    const next = [...widgets];
    const [item] = next.splice(from, 1);
    next.splice(to, 0, item);
    setWidgets(next);
  }

  function onDragEnd() {
    dragId = null;
    overId = null;
  }

  function dragPropsFor(id: string) {
    return editMode
      ? {
          draggable: true as const,
          onDragStart: (e: DragEvent) => onDragStart(id, e),
          onDragEnd,
        }
      : undefined;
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

{#snippet rightSlot()}
  <Button
    type="button"
    variant="outline"
    size="sm"
    onclick={() => void load(days)}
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
      title="Widget layout is stored on your account and mirrored in this browser"
      aria-live="polite"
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
      onDaysChange={setDays}
      options={[7, 14, 30, 90, 180]}
      maxDays={180}
      {rightSlot}
    />
    <div class="flex flex-wrap items-center gap-2">
      <Button
        type="button"
        variant={editMode ? "default" : "outline"}
        size="sm"
        aria-pressed={editMode}
        onclick={() => {
          editMode = !editMode;
          pickerOpen = false;
        }}
      >
        <LayoutGrid class="h-3.5 w-3.5" />
        {editMode ? "Done editing" : "Edit widgets"}
      </Button>
      {#if editMode}
        <Button type="button" size="sm" onclick={() => (pickerOpen = true)}>
          <Plus class="h-3.5 w-3.5" />
          Add widget
        </Button>
        <Button type="button" variant="ghost" size="sm" onclick={resetLayout}>Reset layout</Button>
      {/if}
    </div>
  </div>

  <p class="text-xs text-muted-foreground">
    Each widget has <strong class="text-foreground">⋯</strong> options and
    <strong class="text-foreground">×</strong> to remove.
    {#if editMode}
      Drag the <GripVertical class="inline h-3 w-3" /> handle to reorder ·
      <strong class="text-foreground">Add widget</strong> opens the catalog.
    {:else}
      Turn on Edit widgets to drag-reorder or add from the catalog.
    {/if}
    Layout syncs to your operator account.
  </p>

  {#if err}
    <p class="text-sm text-destructive" role="alert">{err}</p>
  {/if}

  {#if !metrics && loading}
    <p class="text-sm text-muted-foreground">Loading analytics…</p>
  {/if}

  {#if metrics}
    {const m = $derived(metrics)}
    <div class="grid grid-cols-12 gap-3" role="list">
      {#each widgets as w (w.id)}
        {const cat = $derived(catalogOf(w.type))}
        {const isOver = $derived(overId === w.id && !!dragId && dragId !== w.id)}
        {const isDragging = $derived(dragId === w.id)}
        <div
          role="listitem"
          class={cn(
            sizeClass(w.size),
            "relative transition-opacity",
            isDragging && "opacity-50",
            isOver && "rounded-xl ring-2 ring-primary ring-offset-2 ring-offset-background",
          )}
          ondragover={(e) => onDragOver(w.id, e)}
          ondrop={(e) => onDrop(w.id, e)}
        >
          <WidgetChrome
            title={cat.title}
            description={cat.description}
            bare={w.type === "kpi"}
            size={w.size}
            onRemove={() => removeWidget(w.id)}
            onMoveUp={() => moveWidget(w.id, -1)}
            onMoveDown={() => moveWidget(w.id, 1)}
            onSize={(s: WidgetSize) => setSize(w.id, s)}
            dragHandleProps={dragPropsFor(w.id)}
          >
            <AdminWidgetBody type={w.type} {m} />
          </WidgetChrome>
        </div>
      {/each}
    </div>
  {/if}

  {#if editMode && metrics && widgets.length === 0}
    <Card>
      <CardContent class="flex flex-col items-center gap-3 py-10 text-center">
        <LayoutGrid class="h-8 w-8 text-muted-foreground" />
        <p class="text-sm text-muted-foreground">
          No widgets on this board. Add some from the catalog.
        </p>
        <Button type="button" size="sm" onclick={() => (pickerOpen = true)}>
          <Plus class="h-3.5 w-3.5" />
          Add widget
        </Button>
      </CardContent>
    </Card>
  {/if}

  <WidgetPickerModal
    open={pickerOpen}
    onClose={() => (pickerOpen = false)}
    catalog={OPERATOR_CATALOG}
    {presentCounts}
    onAdd={addWidget}
    title="Add operator widget"
    subtitle="Instance-wide analytics: growth, community, billing and pipeline."
  />
</div>
