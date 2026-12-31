<script lang="ts">
  import type { Component } from "svelte";
  import Sparkline from "./Sparkline.svelte";

  /** KPI tile with hover detail popover. */
  let {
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
    /** Icon component (e.g. from @lucide/svelte); rendered at h-4 w-4. */
    icon?: Component<{ class?: string }>;
    color?: string;
    spark?: number[];
    /** Extra lines shown on hover */
    detail?: { label: string; value: string }[];
  } = $props();

  const Icon = $derived(icon);
</script>

<div
  class="group relative z-0 rounded-xl border border-border bg-gradient-to-br from-card to-secondary/40 p-3.5 transition-all hover:z-20 hover:border-primary/40 hover:shadow-lg"
>
  <div class="flex items-start justify-between gap-2">
    <div
      class="flex h-8 w-8 items-center justify-center rounded-lg bg-secondary transition-transform group-hover:scale-105"
      style:color={color || "var(--accent)"}
    >
      {#if Icon}
        <Icon class="h-4 w-4" />
      {/if}
    </div>
    {#if spark && spark.length > 1}
      <Sparkline values={spark} color={color || "var(--accent)"} />
    {/if}
  </div>
  <div class="mt-3 text-2xl font-semibold tracking-tight tabular-nums">
    {value}
  </div>
  <div class="mt-0.5 flex items-baseline justify-between gap-1">
    <span class="text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
      {label}
    </span>
    {#if hint}
      <span class="text-[10px] text-muted-foreground">{hint}</span>
    {/if}
  </div>
  {#if detail && detail.length}
    <div
      class="pointer-events-none absolute left-1/2 top-[calc(100%-4px)] z-30 w-full sm:w-56 -translate-x-1/2 scale-95 rounded-lg border border-border bg-card p-2.5 opacity-0 shadow-xl transition-all group-hover:translate-y-1 group-hover:scale-100 group-hover:opacity-100"
    >
      <div
        class="mb-1.5 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground"
      >
        {label} details
      </div>
      <div class="space-y-1">
        {#each detail as d (d.label)}
          <div class="flex justify-between gap-3 text-[11px]">
            <span class="text-muted-foreground">{d.label}</span>
            <span class="font-medium tabular-nums text-foreground">{d.value}</span>
          </div>
        {/each}
      </div>
    </div>
  {/if}
</div>
