<script lang="ts">
  import type { SvelteHTMLElements } from "svelte/elements";
  import { cn } from "@/lib/utils";
  import type { VariantProps } from "class-variance-authority";
  import { buttonVariants } from "./variants";

  let { class: className, variant, size, children, ...rest }: SvelteHTMLElements["button"] & VariantProps<typeof buttonVariants> = $props();
</script>
<button {...rest} class={cn(buttonVariants({ variant, size }), className)}>{@render children?.()}</button>
