<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";
  import type { VariantProps } from "class-variance-authority";
  import { badgeVariants } from "./variants";

  let { class: className, variant, children, ...rest }: SvelteHTMLElements["span"] & VariantProps<typeof badgeVariants> = $props();
</script>
<span {...rest} class={cn(badgeVariants({ variant }), className)}>{@render children?.()}</span>
