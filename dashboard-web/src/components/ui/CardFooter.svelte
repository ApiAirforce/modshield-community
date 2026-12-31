<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";

  let { class: className, children, ...rest }: SvelteHTMLElements["div"] = $props();
</script>
<div {...rest} class={cn("flex items-center p-5 pt-0", className)}>{@render children?.()}</div>
