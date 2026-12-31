<script lang="ts">
  import { untrack, type Snippet } from "svelte";
  import { cn } from "@/lib/utils";

  /** Preset + custom day window control. */
  let {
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
    rightSlot?: Snippet;
    className?: string;
  } = $props();

  let customOpen = $state(false);
  let custom = $state(untrack(() => String(days)));

  const max = $derived(maxDays ?? Math.max(...options));
  const visible = $derived(options.filter((d) => d <= max || d === options[0]));
  const showCustom = $derived(customOpen || !visible.includes(days));

  function onSubmit(e: SubmitEvent) {
    e.preventDefault();
    const n = Math.round(Number(custom));
    if (!Number.isFinite(n)) return;
    const clamped = Math.max(1, Math.min(max, n));
    onDaysChange(clamped);
    custom = String(clamped);
    customOpen = false;
  }
</script>

<div class={cn("flex flex-wrap items-center gap-2", className)}>
  <div class="inline-flex rounded-lg border border-border bg-secondary/50 p-0.5">
    {#each visible as d (d)}
      <button
        type="button"
        disabled={disabled || d > max}
        title={d > max ? "Not available on current plan" : `${d} days`}
        aria-pressed={days === d && !customOpen}
        onclick={() => {
          onDaysChange(d);
          customOpen = false;
        }}
        class={cn(
          "rounded-md px-2.5 py-1 text-xs font-medium transition-colors disabled:opacity-40",
          days === d && !customOpen
            ? "bg-card text-foreground shadow-sm"
            : "text-muted-foreground hover:text-foreground",
        )}
      >
        {d}d
      </button>
    {/each}
    <button
      type="button"
      {disabled}
      aria-pressed={showCustom}
      onclick={() => {
        customOpen = true;
        custom = String(days);
      }}
      class={cn(
        "rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
        showCustom
          ? "bg-card text-foreground shadow-sm"
          : "text-muted-foreground hover:text-foreground",
      )}
      title="Custom window"
    >
      Custom
    </button>
  </div>
  {#if showCustom}
    <form class="flex items-center gap-1.5" onsubmit={onSubmit}>
      <input
        type="number"
        min={1}
        {max}
        value={custom}
        oninput={(e) => (custom = e.currentTarget.value)}
        class="h-8 w-16 rounded-md border border-input bg-background px-2 text-xs tabular-nums"
        aria-label="Custom days"
      />
      <span class="text-xs text-muted-foreground">days</span>
      <button
        type="submit"
        class="h-8 rounded-md bg-primary px-2 text-xs font-medium text-primary-foreground"
      >
        Apply
      </button>
    </form>
  {/if}
  {@render rightSlot?.()}
</div>
