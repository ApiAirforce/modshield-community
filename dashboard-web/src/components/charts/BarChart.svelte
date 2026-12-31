<script lang="ts">
  import { cn } from "@/lib/utils";
  import ChartTip from "./ChartTip.svelte";
  import ZoomChip from "./ZoomChip.svelte";
  import {
    clampIdx,
    formatFullLabel,
    formatLabel,
    niceMax,
    sliceLabels,
    tickIndices,
    type TipRow,
    type ZoomRange,
  } from "./chart-utils";

  /** Vertical bar chart with hover tooltip + drag-to-zoom. */
  let {
    labels,
    values,
    color = "var(--accent)",
    height = 160,
    className,
    interactive = true,
    valueSuffix = "",
  }: {
    labels: string[];
    values: number[];
    color?: string;
    height?: number;
    className?: string;
    interactive?: boolean;
    valueSuffix?: string;
  } = $props();

  let hover = $state<number | null>(null);
  let zoom = $state<ZoomRange | null>(null);
  let draft = $state<ZoomRange | null>(null);
  let svgEl = $state<SVGSVGElement | null>(null);
  // Non-reactive drag bookkeeping (mirrors a ref).
  let drag: { origin: number; current: number } | null = null;

  const w = 640;
  const pad = { t: 8, r: 8, b: 28, l: 28 };
  const iw = w - pad.l - pad.r;

  const h = $derived(height);
  const ih = $derived(h - pad.t - pad.b);
  const viewLabels = $derived(sliceLabels(labels, zoom));
  const viewValues = $derived(
    zoom ? values.slice(zoom.start, zoom.end + 1) : values,
  );
  const max = $derived(niceMax(Math.max(0, ...viewValues, 1)));
  const n = $derived(Math.max(viewValues.length, 1));
  const gap = $derived(n > 40 ? 1 : n > 20 ? 2 : 4);
  const bw = $derived(Math.max(2, (iw - gap * (n - 1)) / n));
  const tickIdx = $derived(tickIndices(n, viewLabels.length, 8));

  function barX(i: number): number {
    return pad.l + i * (bw + gap);
  }

  function idxFromClientX(clientX: number): number {
    if (!svgEl || n <= 0) return 0;
    const rect = svgEl.getBoundingClientRect();
    const xSvg = ((clientX - rect.left) / rect.width) * w;
    const i = Math.round((xSvg - pad.l) / (bw + gap));
    return clampIdx(i, n);
  }

  function onPointerDown(e: PointerEvent) {
    if (!interactive || e.button !== 0) return;
    const i = idxFromClientX(e.clientX);
    drag = { origin: i, current: i };
    draft = { start: i, end: i };
    hover = i;
    (e.target as Element).setPointerCapture?.(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (!interactive) return;
    const i = idxFromClientX(e.clientX);
    hover = i;
    if (drag) {
      drag.current = i;
      draft = {
        start: Math.min(drag.origin, i),
        end: Math.max(drag.origin, i),
      };
    }
  }

  function onPointerUp() {
    if (!drag) return;
    const start = Math.min(drag.origin, drag.current);
    const end = Math.max(drag.origin, drag.current);
    drag = null;
    draft = null;
    if (end - start >= 1) {
      zoom = zoom
        ? { start: zoom.start + start, end: zoom.start + end }
        : { start, end };
      hover = null;
    }
  }

  function onLeave() {
    if (!drag) hover = null;
  }

  type SumSel = {
    kind: "range" | "point";
    sum: number;
    days: number;
    from: string | undefined;
    to: string | undefined;
  };

  const sumSel = $derived.by((): SumSel | null => {
    if (!draft && hover == null) return null;
    if (draft && draft.end >= draft.start) {
      const slice = viewValues.slice(draft.start, draft.end + 1);
      return {
        kind: "range",
        sum: slice.reduce((a, b) => a + b, 0),
        days: slice.length,
        from: viewLabels[draft.start],
        to: viewLabels[draft.end],
      };
    }
    if (hover != null) {
      return {
        kind: "point",
        sum: viewValues[hover] ?? 0,
        days: 1,
        from: viewLabels[hover],
        to: viewLabels[hover],
      };
    }
    return null;
  });

  const tipX = $derived(hover != null ? ((barX(hover) + bw / 2) / w) * 100 : 50);

  const tipTitle = $derived(
    sumSel?.kind === "point"
      ? formatFullLabel(sumSel.from || "")
      : sumSel
        ? `${formatLabel(sumSel.from || "")} → ${formatLabel(sumSel.to || "")}`
        : "",
  );

  const tipRows = $derived.by((): TipRow[] => {
    if (!sumSel) return [];
    const rows: TipRow[] = [
      {
        label: sumSel.kind === "point" ? "Value" : "Sum",
        value: `${sumSel.sum}${valueSuffix}`,
        color,
      },
    ];
    if (sumSel.kind === "range") {
      rows.push(
        { label: "Days", value: String(sumSel.days) },
        { label: "Avg / day", value: (sumSel.sum / sumSel.days).toFixed(1) },
      );
    }
    return rows;
  });

  const draftSum = $derived(
    draft
      ? viewValues.slice(draft.start, draft.end + 1).reduce((a, b) => a + b, 0)
      : 0,
  );
</script>

<div class={cn("relative w-full select-none", className)}>
  <ZoomChip
    {labels}
    {zoom}
    onClear={() => {
      zoom = null;
      draft = null;
    }}
  />
  {#if !zoom && interactive}
    <p class="mb-1 text-[10px] text-muted-foreground">
      Hover for values · drag across bars to zoom
    </p>
  {/if}
  <ChartTip visible={!!sumSel && !draft} xPct={tipX} title={tipTitle} rows={tipRows} />
  <!-- Live range summary while dragging -->
  {#if draft && draft.end > draft.start}
    <div
      class="absolute bottom-8 left-1/2 z-10 -translate-x-1/2 rounded-full border border-primary/40 bg-card/95 px-3 py-1 text-[11px] shadow-md"
      aria-live="polite"
    >
      {formatLabel(viewLabels[draft.start] || "")} → {formatLabel(
        viewLabels[draft.end] || "",
      )} · sum {draftSum}
    </div>
  {/if}
  <svg
    bind:this={svgEl}
    viewBox="0 0 {w} {h}"
    class={cn("h-auto w-full touch-none", interactive && "cursor-crosshair")}
    role="img"
    aria-label="Bar chart"
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerUp}
    onpointerleave={onLeave}
  >
    <line
      x1={pad.l}
      x2={w - pad.r}
      y1={pad.t + ih}
      y2={pad.t + ih}
      stroke="currentColor"
      class="text-border"
      stroke-width={1}
    />
    {#if draft && draft.end >= draft.start}
      <rect
        x={barX(draft.start)}
        y={pad.t}
        width={Math.max(2, barX(draft.end) + bw - barX(draft.start))}
        height={ih}
        fill="var(--accent)"
        opacity={0.1}
      />
    {/if}
    {#each viewValues as v, i (i)}
      {const bh = $derived((v / max) * ih)}
      {const active = $derived(hover === i)}
      {const inDraft = $derived(draft != null && i >= draft.start && i <= draft.end)}
      <rect
        x={barX(i)}
        y={pad.t + ih - bh}
        width={bw}
        height={Math.max(bh, v > 0 ? 2 : 0)}
        fill={color}
        opacity={active || inDraft ? 1 : 0.8}
        rx={1.5}
        class="transition-opacity"
      />
    {/each}
    {#each tickIdx as i (i)}
      <text
        x={barX(i) + bw / 2}
        y={h - 8}
        text-anchor="middle"
        class="fill-muted-foreground"
        font-size={9}
      >
        {formatLabel(viewLabels[i] || "")}
      </text>
    {/each}
  </svg>
</div>
