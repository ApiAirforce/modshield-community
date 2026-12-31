<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";

  let { class: className, children, ...rest }: SvelteHTMLElements["div"] = $props();
</script>
<div {...rest} class={cn("flex flex-col gap-1.5 p-5 pb-0", className)}>{@render children?.()}</div>
