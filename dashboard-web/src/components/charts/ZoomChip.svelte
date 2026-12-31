<script lang="ts">
  import { formatLabel, type ZoomRange } from "./chart-utils";

  let {
    labels,
    zoom,
    onClear,
  }: {
    labels: string[];
    zoom: ZoomRange | null;
    onClear: () => void;
  } = $props();
</script>

{#if zoom}
  <div class="mb-1.5 flex flex-wrap items-center gap-2 text-[11px]">
    <span
      class="rounded-full border border-primary/40 bg-primary/10 px-2 py-0.5 text-primary"
    >
      Zoom: {formatLabel(labels[zoom.start])} → {formatLabel(labels[zoom.end])} ({zoom.end -
        zoom.start +
        1}d)
    </span>
    <button
      type="button"
      onclick={onClear}
      class="text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
    >
      Reset zoom
    </button>
    <span class="text-muted-foreground"> Drag on the chart to select a range </span>
  </div>
{/if}
