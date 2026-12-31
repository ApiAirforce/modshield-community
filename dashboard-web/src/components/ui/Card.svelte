<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";

  let { class: className, children, ...rest }: SvelteHTMLElements["div"] = $props();
</script>
<div {...rest} class={cn("rounded-lg border border-border bg-card text-card-foreground shadow-sm", className)}>{@render children?.()}</div>
