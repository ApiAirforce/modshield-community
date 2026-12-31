<script lang="ts" module>
  import type { PubConfig } from "@/lib/types";

  type Mode = "login" | "link";

  const DEFS: {
    key: keyof PubConfig;
    loginHref: string;
    linkHref: string;
    loginLabel: string;
    linkLabel: string;
    className: string;
  }[] = [
    {
      key: "discord",
      loginHref: "/api/login",
      linkHref: "/api/link/discord",
      loginLabel: "Continue with Discord",
      linkLabel: "Link Discord",
      className: "bg-[#5865f2] text-white hover:bg-[#4752c4] border-transparent",
    },
    {
      key: "google",
      loginHref: "/api/oauth/google/login",
      linkHref: "/api/link/google",
      loginLabel: "Continue with Google",
      linkLabel: "Link Google",
      className: "bg-white text-zinc-800 hover:bg-zinc-100 border-zinc-300",
    },
    {
      key: "github",
      loginHref: "/api/oauth/github/login",
      linkHref: "/api/link/github",
      loginLabel: "Continue with GitHub",
      linkLabel: "Link GitHub",
      className: "bg-zinc-900 text-white hover:bg-zinc-800 border-zinc-700",
    },
    {
      key: "apple",
      loginHref: "/api/oauth/apple/login",
      linkHref: "/api/link/apple",
      loginLabel: "Continue with Apple",
      linkLabel: "Link Apple",
      className: "bg-black text-white hover:bg-zinc-900 border-zinc-800",
    },
  ];
</script>

<script lang="ts">
  import { buttonVariants } from "@/components/ui";
  import { cn } from "@/lib/utils";

  let { pub, mode = "login" }: { pub: PubConfig; mode?: Mode } = $props();

  const items = $derived(DEFS.filter((d) => !!pub[d.key]));
</script>

{#if items.length}
  <div class="flex w-full flex-col gap-2.5">
    {#each items as d (d.key)}
      <!-- Full-page navigation to the backend OAuth flow (not a SPA route). -->
      <a
        href={mode === "link" ? d.linkHref : d.loginHref}
        rel="external"
        onclick={(e) => e.stopPropagation()}
        class={cn(
          buttonVariants({ variant: "outline" }),
          "w-full font-semibold",
          d.className,
        )}
      >
        {mode === "link" ? d.linkLabel : d.loginLabel}
      </a>
    {/each}
  </div>
{/if}
