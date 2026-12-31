export type ChartSeries = { values: number[]; color?: string; label?: string };

export type ZoomRange = { start: number; end: number };

export type TipRow = { label: string; value: string; color?: string };

export function niceMax(n: number): number {
  if (n <= 0) return 1;
  const pow = 10 ** Math.floor(Math.log10(n));
  const m = n / pow;
  const nice = m <= 1 ? 1 : m <= 2 ? 2 : m <= 5 ? 5 : 10;
  return nice * pow;
}

export function clampIdx(i: number, n: number): number {
  return Math.max(0, Math.min(n - 1, i));
}

export function sliceSeries(
  series: ChartSeries[],
  zoom: ZoomRange | null,
): ChartSeries[] {
  if (!zoom) return series;
  return series.map((s) => ({
    ...s,
    values: s.values.slice(zoom.start, zoom.end + 1),
  }));
}

export function sliceLabels(labels: string[], zoom: ZoomRange | null): string[] {
  if (!zoom) return labels;
  return labels.slice(zoom.start, zoom.end + 1);
}

export function formatLabel(l: string | undefined): string {
  if (!l) return "—";
  // YYYY-MM-DD → short
  if (/^\d{4}-\d{2}-\d{2}$/.test(l)) {
    return l.slice(5);
  }
  return l;
}

export function formatFullLabel(l: string | undefined): string {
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

/** Evenly spaced tick indices, always including the last index. */
export function tickIndices(
  n: number,
  labelCount: number,
  threshold: number,
): number[] {
  if (n <= threshold) return Array.from({ length: labelCount }, (_, i) => i);
  const step = Math.ceil(n / 5);
  const out: number[] = [];
  for (let i = 0; i < n; i += step) out.push(i);
  if (out[out.length - 1] !== n - 1) out.push(n - 1);
  return out;
}
