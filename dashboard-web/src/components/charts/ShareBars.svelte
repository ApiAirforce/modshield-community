<script lang="ts">
  import { cn } from "@/lib/utils";

  /** Horizontal share bars with hover detail. */
  let {
    items,
    className,
  }: {
    items: { label: string; value: number; color?: string }[];
    className?: string;
  } = $props();

  const colors = [
    "var(--accent)",
    "#3ba55d",
    "#f0b232",
    "#e2555a",
    "#9b59b6",
    "#1abc9c",
    "#e67e22",
  ];

  let hover = $state<string | null>(null);

  const total = $derived(items.reduce((s, i) => s + i.value, 0) || 1);
</script>

<div class={cn("space-y-2.5", className)}>
  {#if items.length === 0}
    <p class="text-sm text-muted-foreground">No data yet.</p>
  {:else}
    {#each items as it, i (it.label)}
      {const pct = $derived((it.value / total) * 100)}
      {const active = $derived(hover === it.label)}
      <div
        class={cn("rounded-md px-1.5 py-1 transition-colors", active && "bg-secondary/60")}
        role="group"
        aria-label="{it.label}: {it.value} ({pct.toFixed(1)}%)"
        onmouseenter={() => (hover = it.label)}
        onmouseleave={() => (hover = null)}
      >
        <div class="mb-1 flex justify-between text-xs">
          <span class="font-medium capitalize">{it.label}</span>
          <span class="tabular-nums text-muted-foreground">
            {it.value} · {pct.toFixed(1)}%
            {#if active}
              <span class="ml-1.5 text-foreground">of {total}</span>
            {/if}
          </span>
        </div>
        <div class="h-2 overflow-hidden rounded-full bg-secondary">
          <div
            class={cn(
              "h-full rounded-full transition-all duration-200",
              active && "brightness-110",
            )}
            style:width="{Math.max(pct, it.value > 0 ? 2 : 0)}%"
            style:background={it.color || colors[i % colors.length]}
            style:transform={active ? "scaleY(1.35)" : undefined}
            style:transform-origin="left center"
          ></div>
        </div>
      </div>
    {/each}
  {/if}
</div>
