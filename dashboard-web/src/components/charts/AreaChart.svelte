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
    sliceSeries,
    tickIndices,
    type ChartSeries,
    type ZoomRange,
  } from "./chart-utils";

  /** Multi-series area/line chart with hover tooltip + drag-to-zoom. */
  let {
    labels,
    series,
    height = 180,
    className,
    cumulative,
    interactive = true,
  }: {
    labels: string[];
    series: ChartSeries[];
    height?: number;
    className?: string;
    cumulative?: boolean;
    interactive?: boolean;
  } = $props();

  let hover = $state<number | null>(null);
  let zoom = $state<ZoomRange | null>(null);
  let draft = $state<ZoomRange | null>(null);
  let svgEl = $state<SVGSVGElement | null>(null);
  // Non-reactive drag bookkeeping (mirrors a ref).
  let drag: { origin: number; current: number } | null = null;

  const w = 640;
  const pad = { t: 12, r: 12, b: 28, l: 36 };
  const iw = w - pad.l - pad.r;

  const h = $derived(height);
  const ih = $derived(h - pad.t - pad.b);
  const viewLabels = $derived(sliceLabels(labels, zoom));
  const viewSeries = $derived(sliceSeries(series, zoom));
  const max = $derived(
    niceMax(Math.max(0, ...viewSeries.flatMap((s) => s.values), 1)),
  );
  const n = $derived(Math.max(viewLabels.length, 1));
  const tickIdx = $derived(tickIndices(n, viewLabels.length, 6));
  const yTicks = $derived([0, 0.5, 1].map((t) => Math.round(max * t)));

  function xAt(i: number): number {
    return pad.l + (n <= 1 ? iw / 2 : (i / (n - 1)) * iw);
  }
  function yAt(v: number): number {
    return pad.t + ih - (v / max) * ih;
  }

  function pathFor(values: number[], close: boolean): string {
    if (!values.length) return "";
    const pts = values.map((v, i) => `${xAt(i).toFixed(1)},${yAt(v).toFixed(1)}`);
    let d = `M ${pts[0]}` + pts.slice(1).map((p) => ` L ${p}`).join("");
    if (close) {
      d += ` L ${xAt(values.length - 1).toFixed(1)},${(pad.t + ih).toFixed(1)}`;
      d += ` L ${xAt(0).toFixed(1)},${(pad.t + ih).toFixed(1)} Z`;
    }
    return d;
  }

  function idxFromClientX(clientX: number): number {
    if (!svgEl || n <= 1) return 0;
    const rect = svgEl.getBoundingClientRect();
    const xSvg = ((clientX - rect.left) / rect.width) * w;
    const t = (xSvg - pad.l) / iw;
    return clampIdx(Math.round(t * (n - 1)), n);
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
    // Only zoom if range is at least 2 days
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

  const hoverX = $derived(hover != null ? xAt(hover) : 0);
  const tipRows = $derived(
    hover != null
      ? viewSeries.map((s) => ({
          label: s.label || "Value",
          value: String(s.values[hover as number] ?? 0),
          color: s.color || "var(--accent)",
        }))
      : [],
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
      Hover for values · drag to zoom into a date range
    </p>
  {/if}
  <ChartTip
    visible={hover != null && !draft}
    xPct={(hoverX / w) * 100}
    title={hover != null ? formatFullLabel(viewLabels[hover] || "") : ""}
    rows={tipRows}
  />
  <svg
    bind:this={svgEl}
    viewBox="0 0 {w} {h}"
    class={cn("h-auto w-full touch-none", interactive && "cursor-crosshair")}
    role="img"
    aria-label={cumulative ? "Cumulative chart" : "Series chart"}
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerUp}
    onpointerleave={onLeave}
  >
    {#each yTicks as t, i (i)}
      <g>
        <line
          x1={pad.l}
          x2={w - pad.r}
          y1={yAt(t)}
          y2={yAt(t)}
          stroke="currentColor"
          class="text-border"
          stroke-width={1}
          stroke-dasharray={i === 0 ? undefined : "3 4"}
        />
        <text
          x={pad.l - 6}
          y={yAt(t) + 3}
          text-anchor="end"
          class="fill-muted-foreground"
          font-size={10}
        >
          {t}
        </text>
      </g>
    {/each}

    <!-- Brush selection highlight -->
    {#if draft && draft.end > draft.start}
      <rect
        x={xAt(draft.start)}
        y={pad.t}
        width={Math.max(2, xAt(draft.end) - xAt(draft.start))}
        height={ih}
        fill="var(--accent)"
        opacity={0.12}
      />
    {/if}

    {#each viewSeries as s, si (si)}
      {const color = $derived(s.color || "var(--accent)")}
      <g>
        <path d={pathFor(s.values, true)} fill={color} opacity={0.15} />
        <path
          d={pathFor(s.values, false)}
          fill="none"
          stroke={color}
          stroke-width={2}
          stroke-linejoin="round"
          stroke-linecap="round"
        />
        {#if n <= 60}
          {#each s.values as v, i (i)}
            <circle
              cx={xAt(i)}
              cy={yAt(v)}
              r={hover === i ? 4 : n > 30 ? 1.5 : 2.5}
              fill={color}
              class="transition-[r] duration-75"
            />
          {/each}
        {/if}
      </g>
    {/each}

    <!-- Crosshair -->
    {#if hover != null && !draft}
      <g>
        <line
          x1={xAt(hover)}
          x2={xAt(hover)}
          y1={pad.t}
          y2={pad.t + ih}
          stroke="currentColor"
          class="text-muted-foreground"
          stroke-width={1}
          stroke-dasharray="3 3"
          opacity={0.7}
        />
      </g>
    {/if}

    {#each tickIdx as i (i)}
      <text
        x={xAt(i)}
        y={h - 8}
        text-anchor="middle"
        class="fill-muted-foreground"
        font-size={9}
      >
        {formatLabel(viewLabels[i] || "")}
      </text>
    {/each}
  </svg>
  {#if viewSeries.some((s) => s.label)}
    <div class="mt-1 flex flex-wrap gap-3 px-1">
      {#each viewSeries as s, i (i)}
        {#if s.label}
          <span class="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
            <span
              class="inline-block h-2 w-2 rounded-full"
              style:background={s.color || "var(--accent)"}
            ></span>
            {s.label}
          </span>
        {/if}
      {/each}
    </div>
  {/if}
</div>
