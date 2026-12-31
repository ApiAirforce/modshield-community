<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";

  let { class: className, children, ...rest }: SvelteHTMLElements["h2"] = $props();
</script>
<h2 {...rest} class={cn("text-base font-semibold leading-none tracking-tight", className)}>{@render children?.()}</h2>
