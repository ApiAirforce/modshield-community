<script lang="ts">
  import { cn } from "@/lib/utils";

  /** Compact sparkline for KPI cards. */
  let {
    values,
    color = "var(--accent)",
    className,
  }: {
    values: number[];
    color?: string;
    className?: string;
  } = $props();

  const w = 80;
  const h = 28;

  const pts = $derived.by(() => {
    if (!values.length) return "";
    const max = Math.max(...values, 1);
    const min = Math.min(...values, 0);
    const span = Math.max(max - min, 1);
    return values
      .map((v, i) => {
        const x = values.length === 1 ? w / 2 : (i / (values.length - 1)) * w;
        const y = h - 2 - ((v - min) / span) * (h - 4);
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  });
</script>

{#if values.length}
  <svg viewBox="0 0 {w} {h}" class={cn("h-7 w-20", className)} aria-hidden="true">
    <polyline
      fill="none"
      stroke={color}
      stroke-width={1.75}
      stroke-linejoin="round"
      stroke-linecap="round"
      points={pts}
    />
  </svg>
{/if}
