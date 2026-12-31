<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";

  let { class: className, children, ...rest }: SvelteHTMLElements["div"] = $props();
</script>
<div {...rest} class={cn("p-5", className)}>{@render children?.()}</div>
