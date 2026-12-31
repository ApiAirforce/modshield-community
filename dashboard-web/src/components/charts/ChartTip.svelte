<script lang="ts">
  import type { TipRow } from "./chart-utils";

  /** Floating tooltip under the chart hover. */
  let {
    xPct,
    title,
    rows,
    visible,
  }: {
    xPct: number;
    title: string;
    rows: TipRow[];
    visible: boolean;
  } = $props();

  // Keep tooltip inside container
  const left = $derived(Math.min(92, Math.max(8, xPct)));
</script>

{#if visible}
  <div
    class="pointer-events-none absolute top-2 z-10 min-w-[9rem] max-w-[14rem] rounded-lg border border-border bg-card/95 px-2.5 py-2 text-xs shadow-lg backdrop-blur-sm"
    style:left="{left}%"
    style:transform="translateX(-50%)"
    role="tooltip"
  >
    <div class="mb-1.5 font-semibold text-foreground">{title}</div>
    <div class="space-y-1">
      {#each rows as r (r.label)}
        <div class="flex items-center justify-between gap-3">
          <span class="inline-flex items-center gap-1.5 text-muted-foreground">
            {#if r.color}
              <span
                class="inline-block h-1.5 w-1.5 rounded-full"
                style:background={r.color}
              ></span>
            {/if}
            {r.label}
          </span>
          <span class="font-medium tabular-nums text-foreground">
            {r.value}
          </span>
        </div>
      {/each}
    </div>
  </div>
{/if}
