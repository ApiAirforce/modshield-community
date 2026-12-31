import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";

import { cn } from "@/lib/utils";

function niceMax(n: number): number {
  if (n <= 0) return 1;
  const pow = 10 ** Math.floor(Math.log10(n));
  const m = n / pow;
  const nice = m <= 1 ? 1 : m <= 2 ? 2 : m <= 5 ? 5 : 10;
  return nice * pow;
}

export type ChartSeries = { values: number[]; color?: string; label?: string };

export type ZoomRange = { start: number; end: number };

function clampIdx(i: number, n: number) {
  return Math.max(0, Math.min(n - 1, i));
}

function sliceSeries(series: ChartSeries[], zoom: ZoomRange | null): ChartSeries[] {
  if (!zoom) return series;
  return series.map((s) => ({
    ...s,
    values: s.values.slice(zoom.start, zoom.end + 1),
  }));
}

function sliceLabels(labels: string[], zoom: ZoomRange | null): string[] {
  if (!zoom) return labels;
  return labels.slice(zoom.start, zoom.end + 1);
}

function formatLabel(l: string): string {
  if (!l) return "—";
  // YYYY-MM-DD → short
  if (/^\d{4}-\d{2}-\d{2}$/.test(l)) {
    return l.slice(5);
  }
  return l;
}

function formatFullLabel(l: string): string {
  if (!l) return "—";
  if (/^\d{4}-\d{2}-\d{2}$/.test(l)) {
    try {
      return new Date(l + "T12:00:00Z").toLocaleDateString(undefined, {
        weekday: "short",
        month: "short",
        day: "numeric",
        year: "numeric",
      });
    } catch {
      return l;
    }
  }
  return l;
}

/** Floating tooltip under the chart hover. */
function ChartTip({
  xPct,
  title,
  rows,
  visible,
}: {
  xPct: number;
  title: string;
  rows: { label: string; value: string; color?: string }[];
  visible: boolean;
}) {
  if (!visible) return null;
  // Keep tooltip inside container
  const left = Math.min(92, Math.max(8, xPct));
  return (
    <div
      className="pointer-events-none absolute top-2 z-10 min-w-[9rem] max-w-[14rem] rounded-lg border border-border bg-card/95 px-2.5 py-2 text-xs shadow-lg backdrop-blur-sm"
      style={{
        left: `${left}%`,
        transform: "translateX(-50%)",
      }}
    >
      <div className="mb-1.5 font-semibold text-foreground">{title}</div>
      <div className="space-y-1">
        {rows.map((r) => (
          <div key={r.label} className="flex items-center justify-between gap-3">
            <span className="inline-flex items-center gap-1.5 text-muted-foreground">
              {r.color ? (
                <span
                  className="inline-block h-1.5 w-1.5 rounded-full"
                  style={{ background: r.color }}
                />
              ) : null}
              {r.label}
            </span>
            <span className="font-medium tabular-nums text-foreground">
              {r.value}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

function ZoomChip({
  labels,
  zoom,
  onClear,
}: {
  labels: string[];
  zoom: ZoomRange | null;
  onClear: () => void;
}) {
  if (!zoom) return null;
  const a = labels[zoom.start];
  const b = labels[zoom.end];
  return (
    <div className="mb-1.5 flex flex-wrap items-center gap-2 text-[11px]">
      <span className="rounded-full border border-primary/40 bg-primary/10 px-2 py-0.5 text-primary">
        Zoom: {formatLabel(a)} → {formatLabel(b)} ({zoom.end - zoom.start + 1}d)
      </span>
      <button
        type="button"
        onClick={onClear}
        className="text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
      >
        Reset zoom
      </button>
      <span className="text-muted-foreground">
        Drag on the chart to select a range
      </span>
    </div>
  );
}

/** Multi-series area/line chart with hover tooltip + drag-to-zoom. */
export function AreaChart({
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
}) {
  const [hover, setHover] = useState<number | null>(null);
  const [zoom, setZoom] = useState<ZoomRange | null>(null);
  const drag = useRef<{ origin: number; current: number } | null>(null);
  const [draft, setDraft] = useState<ZoomRange | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);

  const viewLabels = sliceLabels(labels, zoom);
  const viewSeries = sliceSeries(series, zoom);
  const w = 640;
  const h = height;
  const pad = { t: 12, r: 12, b: 28, l: 36 };
  const iw = w - pad.l - pad.r;
  const ih = h - pad.t - pad.b;
  const all = viewSeries.flatMap((s) => s.values);
  const max = niceMax(Math.max(0, ...all, 1));
  const n = Math.max(viewLabels.length, 1);

  const xAt = useCallback(
    (i: number) => pad.l + (n <= 1 ? iw / 2 : (i / (n - 1)) * iw),
    [n, iw, pad.l],
  );
  const yAt = useCallback(
    (v: number) => pad.t + ih - (v / max) * ih,
    [pad.t, ih, max],
  );

  const pathFor = (values: number[], close: boolean) => {
    if (!values.length) return "";
    const pts = values.map(
      (v, i) => `${xAt(i).toFixed(1)},${yAt(v).toFixed(1)}`,
    );
    let d = `M ${pts[0]}` + pts.slice(1).map((p) => ` L ${p}`).join("");
    if (close) {
      d += ` L ${xAt(values.length - 1).toFixed(1)},${(pad.t + ih).toFixed(1)}`;
      d += ` L ${xAt(0).toFixed(1)},${(pad.t + ih).toFixed(1)} Z`;
    }
    return d;
  };

  const tickIdx = (() => {
    if (n <= 6) return viewLabels.map((_, i) => i);
    const step = Math.ceil(n / 5);
    const out: number[] = [];
    for (let i = 0; i < n; i += step) out.push(i);
    if (out[out.length - 1] !== n - 1) out.push(n - 1);
    return out;
  })();
  const yTicks = [0, 0.5, 1].map((t) => Math.round(max * t));

  const idxFromClientX = (clientX: number): number => {
    const el = svgRef.current;
    if (!el || n <= 1) return 0;
    const rect = el.getBoundingClientRect();
    const xSvg = ((clientX - rect.left) / rect.width) * w;
    const t = (xSvg - pad.l) / iw;
    return clampIdx(Math.round(t * (n - 1)), n);
  };

  const onPointerDown = (e: ReactPointerEvent) => {
    if (!interactive || e.button !== 0) return;
    const i = idxFromClientX(e.clientX);
    drag.current = { origin: i, current: i };
    setDraft({ start: i, end: i });
    setHover(i);
    (e.target as Element).setPointerCapture?.(e.pointerId);
  };

  const onPointerMove = (e: ReactPointerEvent) => {
    if (!interactive) return;
    const i = idxFromClientX(e.clientX);
    setHover(i);
    if (drag.current) {
      drag.current.current = i;
      const start = Math.min(drag.current.origin, i);
      const end = Math.max(drag.current.origin, i);
      setDraft({ start, end });
    }
  };

  const onPointerUp = () => {
    if (!drag.current) return;
    const start = Math.min(drag.current.origin, drag.current.current);
    const end = Math.max(drag.current.origin, drag.current.current);
    drag.current = null;
    setDraft(null);
    // Only zoom if range is at least 2 days
    if (end - start >= 1) {
      if (zoom) {
        setZoom({ start: zoom.start + start, end: zoom.start + end });
      } else {
        setZoom({ start, end });
      }
      setHover(null);
    }
  };

  const onLeave = () => {
    if (!drag.current) setHover(null);
  };

  const hoverX = hover != null ? xAt(hover) : 0;
  const tipRows =
    hover != null
      ? viewSeries.map((s) => ({
          label: s.label || "Value",
          value: String(s.values[hover] ?? 0),
          color: s.color || "var(--accent)",
        }))
      : [];

  const sel = draft;

  return (
    <div className={cn("relative w-full select-none", className)}>
      <ZoomChip
        labels={labels}
        zoom={zoom}
        onClear={() => {
          setZoom(null);
          setDraft(null);
        }}
      />
      {!zoom && interactive ? (
        <p className="mb-1 text-[10px] text-muted-foreground">
          Hover for values · drag to zoom into a date range
        </p>
      ) : null}
      <ChartTip
        visible={hover != null && !draft}
        xPct={(hoverX / w) * 100}
        title={hover != null ? formatFullLabel(viewLabels[hover] || "") : ""}
        rows={tipRows}
      />
      <svg
        ref={svgRef}
        viewBox={`0 0 ${w} ${h}`}
        className={cn(
          "h-auto w-full touch-none",
          interactive && "cursor-crosshair",
        )}
        role="img"
        aria-label={cumulative ? "Cumulative chart" : "Series chart"}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onPointerLeave={onLeave}
      >
        {yTicks.map((t, i) => (
          <g key={i}>
            <line
              x1={pad.l}
              x2={w - pad.r}
              y1={yAt(t)}
              y2={yAt(t)}
              stroke="currentColor"
              className="text-border"
              strokeWidth={1}
              strokeDasharray={i === 0 ? undefined : "3 4"}
            />
            <text
              x={pad.l - 6}
              y={yAt(t) + 3}
              textAnchor="end"
              className="fill-muted-foreground"
              fontSize={10}
            >
              {t}
            </text>
          </g>
        ))}

        {/* Brush selection highlight */}
        {sel && sel.end > sel.start ? (
          <rect
            x={xAt(sel.start)}
            y={pad.t}
            width={Math.max(2, xAt(sel.end) - xAt(sel.start))}
            height={ih}
            fill="var(--accent)"
            opacity={0.12}
          />
        ) : null}

        {viewSeries.map((s, si) => {
          const color = s.color || "var(--accent)";
          return (
            <g key={si}>
              <path d={pathFor(s.values, true)} fill={color} opacity={0.15} />
              <path
                d={pathFor(s.values, false)}
                fill="none"
                stroke={color}
                strokeWidth={2}
                strokeLinejoin="round"
                strokeLinecap="round"
              />
              {s.values.map((v, i) =>
                n <= 60 ? (
                  <circle
                    key={i}
                    cx={xAt(i)}
                    cy={yAt(v)}
                    r={
                      hover === i
                        ? 4
                        : n > 30
                          ? 1.5
                          : 2.5
                    }
                    fill={color}
                    className="transition-[r] duration-75"
                  />
                ) : null,
              )}
            </g>
          );
        })}

        {/* Crosshair */}
        {hover != null && !draft ? (
          <g>
            <line
              x1={xAt(hover)}
              x2={xAt(hover)}
              y1={pad.t}
              y2={pad.t + ih}
              stroke="currentColor"
              className="text-muted-foreground"
              strokeWidth={1}
              strokeDasharray="3 3"
              opacity={0.7}
            />
          </g>
        ) : null}

        {tickIdx.map((i) => (
          <text
            key={i}
            x={xAt(i)}
            y={h - 8}
            textAnchor="middle"
            className="fill-muted-foreground"
            fontSize={9}
          >
            {formatLabel(viewLabels[i] || "")}
          </text>
        ))}
      </svg>
      {viewSeries.some((s) => s.label) ? (
        <div className="mt-1 flex flex-wrap gap-3 px-1">
          {viewSeries.map((s, i) =>
            s.label ? (
              <span
                key={i}
                className="inline-flex items-center gap-1.5 text-xs text-muted-foreground"
              >
                <span
                  className="inline-block h-2 w-2 rounded-full"
                  style={{ background: s.color || "var(--accent)" }}
                />
                {s.label}
              </span>
            ) : null,
          )}
        </div>
      ) : null}
    </div>
  );
}

/** Vertical bar chart with hover tooltip + drag-to-zoom. */
export function BarChart({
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
}) {
  const [hover, setHover] = useState<number | null>(null);
  const [zoom, setZoom] = useState<ZoomRange | null>(null);
  const drag = useRef<{ origin: number; current: number } | null>(null);
  const [draft, setDraft] = useState<ZoomRange | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);

  const viewLabels = sliceLabels(labels, zoom);
  const viewValues = zoom
    ? values.slice(zoom.start, zoom.end + 1)
    : values;

  const w = 640;
  const h = height;
  const pad = { t: 8, r: 8, b: 28, l: 28 };
  const iw = w - pad.l - pad.r;
  const ih = h - pad.t - pad.b;
  const max = niceMax(Math.max(0, ...viewValues, 1));
  const n = Math.max(viewValues.length, 1);
  const gap = n > 40 ? 1 : n > 20 ? 2 : 4;
  const bw = Math.max(2, (iw - gap * (n - 1)) / n);

  const barX = (i: number) => pad.l + i * (bw + gap);

  const tickIdx = (() => {
    if (n <= 8) return viewLabels.map((_, i) => i);
    const step = Math.ceil(n / 5);
    const out: number[] = [];
    for (let i = 0; i < n; i += step) out.push(i);
    if (out[out.length - 1] !== n - 1) out.push(n - 1);
    return out;
  })();

  const idxFromClientX = (clientX: number): number => {
    const el = svgRef.current;
    if (!el || n <= 0) return 0;
    const rect = el.getBoundingClientRect();
    const xSvg = ((clientX - rect.left) / rect.width) * w;
    const i = Math.round((xSvg - pad.l) / (bw + gap));
    return clampIdx(i, n);
  };

  const onPointerDown = (e: ReactPointerEvent) => {
    if (!interactive || e.button !== 0) return;
    const i = idxFromClientX(e.clientX);
    drag.current = { origin: i, current: i };
    setDraft({ start: i, end: i });
    setHover(i);
    (e.target as Element).setPointerCapture?.(e.pointerId);
  };
  const onPointerMove = (e: ReactPointerEvent) => {
    if (!interactive) return;
    const i = idxFromClientX(e.clientX);
    setHover(i);
    if (drag.current) {
      drag.current.current = i;
      setDraft({
        start: Math.min(drag.current.origin, i),
        end: Math.max(drag.current.origin, i),
      });
    }
  };
  const onPointerUp = () => {
    if (!drag.current) return;
    const start = Math.min(drag.current.origin, drag.current.current);
    const end = Math.max(drag.current.origin, drag.current.current);
    drag.current = null;
    setDraft(null);
    if (end - start >= 1) {
      if (zoom) setZoom({ start: zoom.start + start, end: zoom.start + end });
      else setZoom({ start, end });
      setHover(null);
    }
  };

  const sumSel = useMemo(() => {
    if (!draft && hover == null) return null;
    if (draft && draft.end >= draft.start) {
      const slice = viewValues.slice(draft.start, draft.end + 1);
      return {
        kind: "range" as const,
        sum: slice.reduce((a, b) => a + b, 0),
        days: slice.length,
        from: viewLabels[draft.start],
        to: viewLabels[draft.end],
      };
    }
    if (hover != null) {
      return {
        kind: "point" as const,
        sum: viewValues[hover] ?? 0,
        days: 1,
        from: viewLabels[hover],
        to: viewLabels[hover],
      };
    }
    return null;
  }, [draft, hover, viewValues, viewLabels]);

  const tipX =
    hover != null ? ((barX(hover) + bw / 2) / w) * 100 : 50;

  return (
    <div className={cn("relative w-full select-none", className)}>
      <ZoomChip
        labels={labels}
        zoom={zoom}
        onClear={() => {
          setZoom(null);
          setDraft(null);
        }}
      />
      {!zoom && interactive ? (
        <p className="mb-1 text-[10px] text-muted-foreground">
          Hover for values · drag across bars to zoom
        </p>
      ) : null}
      <ChartTip
        visible={!!sumSel && !draft}
        xPct={tipX}
        title={
          sumSel?.kind === "point"
            ? formatFullLabel(sumSel.from || "")
            : sumSel
              ? `${formatLabel(sumSel.from || "")} → ${formatLabel(sumSel.to || "")}`
              : ""
        }
        rows={
          sumSel
            ? [
                {
                  label: sumSel.kind === "point" ? "Value" : "Sum",
                  value: `${sumSel.sum}${valueSuffix}`,
                  color,
                },
                ...(sumSel.kind === "range"
                  ? [
                      {
                        label: "Days",
                        value: String(sumSel.days),
                      },
                      {
                        label: "Avg / day",
                        value: (sumSel.sum / sumSel.days).toFixed(1),
                      },
                    ]
                  : []),
              ]
            : []
        }
      />
      {/* Live range summary while dragging */}
      {draft && draft.end > draft.start ? (
        <div className="absolute bottom-8 left-1/2 z-10 -translate-x-1/2 rounded-full border border-primary/40 bg-card/95 px-3 py-1 text-[11px] shadow-md">
          {formatLabel(viewLabels[draft.start] || "")} →{" "}
          {formatLabel(viewLabels[draft.end] || "")}
          {" · "}
          sum{" "}
          {viewValues
            .slice(draft.start, draft.end + 1)
            .reduce((a, b) => a + b, 0)}
        </div>
      ) : null}
      <svg
        ref={svgRef}
        viewBox={`0 0 ${w} ${h}`}
        className={cn(
          "h-auto w-full touch-none",
          interactive && "cursor-crosshair",
        )}
        role="img"
        aria-label="Bar chart"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onPointerLeave={() => {
          if (!drag.current) setHover(null);
        }}
      >
        <line
          x1={pad.l}
          x2={w - pad.r}
          y1={pad.t + ih}
          y2={pad.t + ih}
          stroke="currentColor"
          className="text-border"
          strokeWidth={1}
        />
        {draft && draft.end >= draft.start ? (
          <rect
            x={barX(draft.start)}
            y={pad.t}
            width={Math.max(
              2,
              barX(draft.end) + bw - barX(draft.start),
            )}
            height={ih}
            fill="var(--accent)"
            opacity={0.1}
          />
        ) : null}
        {viewValues.map((v, i) => {
          const bh = (v / max) * ih;
          const x = barX(i);
          const y = pad.t + ih - bh;
          const active = hover === i;
          const inDraft =
            draft && i >= draft.start && i <= draft.end;
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={bw}
              height={Math.max(bh, v > 0 ? 2 : 0)}
              fill={color}
              opacity={active || inDraft ? 1 : 0.8}
              rx={1.5}
              className="transition-opacity"
            />
          );
        })}
        {tickIdx.map((i) => (
          <text
            key={i}
            x={barX(i) + bw / 2}
            y={h - 8}
            textAnchor="middle"
            className="fill-muted-foreground"
            fontSize={9}
          >
            {formatLabel(viewLabels[i] || "")}
          </text>
        ))}
      </svg>
    </div>
  );
}

/** Horizontal share bars with hover detail. */
export function ShareBars({
  items,
  className,
}: {
  items: { label: string; value: number; color?: string }[];
  className?: string;
}) {
  const total = items.reduce((s, i) => s + i.value, 0) || 1;
  const colors = [
    "var(--accent)",
    "#3ba55d",
    "#f0b232",
    "#e2555a",
    "#9b59b6",
    "#1abc9c",
    "#e67e22",
  ];
  const [hover, setHover] = useState<string | null>(null);

  return (
    <div className={cn("space-y-2.5", className)}>
      {items.length === 0 ? (
        <p className="text-sm text-muted-foreground">No data yet.</p>
      ) : (
        items.map((it, i) => {
          const pct = (it.value / total) * 100;
          const active = hover === it.label;
          return (
            <div
              key={it.label}
              className={cn(
                "rounded-md px-1.5 py-1 transition-colors",
                active && "bg-secondary/60",
              )}
              onMouseEnter={() => setHover(it.label)}
              onMouseLeave={() => setHover(null)}
            >
              <div className="mb-1 flex justify-between text-xs">
                <span className="font-medium capitalize">{it.label}</span>
                <span className="tabular-nums text-muted-foreground">
                  {it.value} · {pct.toFixed(1)}%
                  {active ? (
                    <span className="ml-1.5 text-foreground">
                      of {total}
                    </span>
                  ) : null}
                </span>
              </div>
              <div className="h-2 overflow-hidden rounded-full bg-secondary">
                <div
                  className={cn(
                    "h-full rounded-full transition-all duration-200",
                    active && "brightness-110",
                  )}
                  style={{
                    width: `${Math.max(pct, it.value > 0 ? 2 : 0)}%`,
                    background: it.color || colors[i % colors.length],
                    transform: active ? "scaleY(1.35)" : undefined,
                    transformOrigin: "left center",
                  }}
                />
              </div>
            </div>
          );
        })
      )}
    </div>
  );
}

/** Compact sparkline for KPI cards. */
export function Sparkline({
  values,
  color = "var(--accent)",
  className,
}: {
  values: number[];
  color?: string;
  className?: string;
}) {
  if (!values.length) return null;
  const w = 80;
  const h = 28;
  const max = Math.max(...values, 1);
  const min = Math.min(...values, 0);
  const span = Math.max(max - min, 1);
  const pts = values
    .map((v, i) => {
      const x = values.length === 1 ? w / 2 : (i / (values.length - 1)) * w;
      const y = h - 2 - ((v - min) / span) * (h - 4);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <svg
      viewBox={`0 0 ${w} ${h}`}
      className={cn("h-7 w-20", className)}
      aria-hidden
    >
      <polyline
        fill="none"
        stroke={color}
        strokeWidth={1.75}
        strokeLinejoin="round"
        strokeLinecap="round"
        points={pts}
      />
    </svg>
  );
}

/** Preset + custom day window control. */
export function TimeRangeBar({
  days,
  onDaysChange,
  options = [7, 14, 30, 90],
  maxDays,
  disabled,
  rightSlot,
  className,
}: {
  days: number;
  onDaysChange: (d: number) => void;
  options?: number[];
  maxDays?: number;
  disabled?: boolean;
  rightSlot?: ReactNode;
  className?: string;
}) {
  const max = maxDays ?? Math.max(...options);
  const visible = options.filter((d) => d <= max || d === options[0]);
  const [customOpen, setCustomOpen] = useState(false);
  const [custom, setCustom] = useState(String(days));

  return (
    <div className={cn("flex flex-wrap items-center gap-2", className)}>
      <div className="inline-flex rounded-lg border border-border bg-secondary/50 p-0.5">
        {visible.map((d) => (
          <button
            key={d}
            type="button"
            disabled={disabled || d > max}
            title={d > max ? "Not available on current plan" : `${d} days`}
            onClick={() => {
              onDaysChange(d);
              setCustomOpen(false);
            }}
            className={cn(
              "rounded-md px-2.5 py-1 text-xs font-medium transition-colors disabled:opacity-40",
              days === d && !customOpen
                ? "bg-card text-foreground shadow-sm"
                : "text-muted-foreground hover:text-foreground",
            )}
          >
            {d}d
          </button>
        ))}
        <button
          type="button"
          disabled={disabled}
          onClick={() => {
            setCustomOpen(true);
            setCustom(String(days));
          }}
          className={cn(
            "rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
            customOpen || !visible.includes(days)
              ? "bg-card text-foreground shadow-sm"
              : "text-muted-foreground hover:text-foreground",
          )}
          title="Custom window"
        >
          Custom
        </button>
      </div>
      {customOpen || !visible.includes(days) ? (
        <form
          className="flex items-center gap-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            const n = Math.round(Number(custom));
            if (!Number.isFinite(n)) return;
            const clamped = Math.max(1, Math.min(max, n));
            onDaysChange(clamped);
            setCustom(String(clamped));
            setCustomOpen(false);
          }}
        >
          <input
            type="number"
            min={1}
            max={max}
            value={custom}
            onChange={(e) => setCustom(e.target.value)}
            className="h-8 w-16 rounded-md border border-input bg-background px-2 text-xs tabular-nums"
            aria-label="Custom days"
          />
          <span className="text-xs text-muted-foreground">days</span>
          <button
            type="submit"
            className="h-8 rounded-md bg-primary px-2 text-xs font-medium text-primary-foreground"
          >
            Apply
          </button>
        </form>
      ) : null}
      {rightSlot}
    </div>
  );
}

/** KPI tile with hover detail popover. */
export function KpiTile({
  label,
  value,
  hint,
  icon,
  color,
  spark,
  detail,
}: {
  label: string;
  value: number | string;
  hint?: string;
  icon?: ReactNode;
  color?: string;
  spark?: number[];
  /** Extra lines shown on hover */
  detail?: { label: string; value: string }[];
}) {
  return (
    <div className="group relative z-0 rounded-xl border border-border bg-gradient-to-br from-card to-secondary/40 p-3.5 transition-all hover:z-20 hover:border-primary/40 hover:shadow-lg">
      <div className="flex items-start justify-between gap-2">
        <div
          className="flex h-8 w-8 items-center justify-center rounded-lg bg-secondary transition-transform group-hover:scale-105"
          style={{ color: color || "var(--accent)" }}
        >
          {icon}
        </div>
        {spark && spark.length > 1 ? (
          <Sparkline values={spark} color={color || "var(--accent)"} />
        ) : null}
      </div>
      <div className="mt-3 text-2xl font-semibold tracking-tight tabular-nums">
        {value}
      </div>
      <div className="mt-0.5 flex items-baseline justify-between gap-1">
        <span className="text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
          {label}
        </span>
        {hint ? (
          <span className="text-[10px] text-muted-foreground">{hint}</span>
        ) : null}
      </div>
      {detail && detail.length ? (
        <div className="pointer-events-none absolute left-1/2 top-[calc(100%-4px)] z-30 w-[min(14rem,calc(100vw-2rem))] -translate-x-1/2 scale-95 rounded-lg border border-border bg-card p-2.5 opacity-0 shadow-xl transition-all group-hover:translate-y-1 group-hover:scale-100 group-hover:opacity-100">
          <div className="mb-1.5 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground">
            {label} details
          </div>
          <div className="space-y-1">
            {detail.map((d) => (
              <div
                key={d.label}
                className="flex justify-between gap-3 text-[11px]"
              >
                <span className="text-muted-foreground">{d.label}</span>
                <span className="font-medium tabular-nums text-foreground">
                  {d.value}
                </span>
              </div>
            ))}
          </div>
        </div>
      ) : null}
    </div>
  );
}
