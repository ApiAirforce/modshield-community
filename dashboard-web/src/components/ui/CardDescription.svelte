<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";

  let { class: className, children, ...rest }: SvelteHTMLElements["p"] = $props();
</script>
<p {...rest} class={cn("text-sm text-muted-foreground", className)}>{@render children?.()}</p>
