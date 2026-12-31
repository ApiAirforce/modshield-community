<script lang="ts">
  import ServerHealth from "@/components/ServerHealth.svelte";
  import AuditPane from "@/components/server/AuditPane.svelte";
  import ListPane from "@/components/server/ListPane.svelte";
  import SettingsPane from "@/components/server/SettingsPane.svelte";
  import SetupPane from "@/components/server/SetupPane.svelte";

  import { auth } from "@/lib/auth.svelte";
  import { navigate, route } from "@/lib/router.svelte";
  import { flattenServers } from "@/lib/types";
  import { cn } from "@/lib/utils";

  const TABS = [
    "settings",
    "setup",
    "health",
    "analytics",
    "audit",
    "cases",
    "tickets",
    "strikes",
    "jails",
  ] as const;

  type Tab = (typeof TABS)[number];

  let { guildId }: { guildId: string } = $props();

  const id = $derived(guildId);

  // Legacy ?tab=insights → analytics
  const tab = $derived.by(() => {
    const raw = route.params.get("tab");
    if (raw === "insights") return "analytics";
    return TABS.find(t => t === raw) ?? "settings";
  });

  const server = $derived(
    auth.me ? flattenServers(auth.me).find((s) => s.id === id) : undefined,
  );

  function setTab(t: Tab) {
    navigate(t === "settings" ? route.pathname : `${route.pathname}?tab=${t}`);
  }
</script>

{#if auth.me}
  {#if !server}
    <div class="space-y-2">
      <a href="/" class="text-sm text-muted-foreground hover:underline">← Servers</a>
      <p class="text-destructive">Server not found or no access.</p>
    </div>
  {:else}
    <div class="space-y-4">
      <div class="flex flex-wrap items-start justify-between gap-2">
        <div>
          <a href="/" class="text-sm text-muted-foreground hover:underline">
            ← Servers
          </a>
          <h1 class="mt-1 text-xl font-semibold">{server.name}</h1>
          {#if server.teamName}
            <p class="text-sm text-muted-foreground">
              via {server.teamName}{server.role ? ` · ${server.role}` : ""}
            </p>
          {:else}
            <p class="text-sm text-muted-foreground">Unclaimed / platform admin</p>
          {/if}
        </div>
      </div>

      {#if !server.writable}
        <div
          class="rounded-lg border border-border bg-secondary/50 px-4 py-2.5 text-sm text-muted-foreground"
        >
          {server.canModerate
            ? "🛡️ Moderator — settings read-only; you can act on strikes/jails."
            : "👁️ Read-only access via your team."}
        </div>
      {/if}

      <nav class="flex flex-wrap gap-1.5" aria-label="Server sections">
        {#each TABS as t (t)}
          <button
            type="button"
            aria-current={tab === t ? "page" : undefined}
            onclick={() => setTab(t)}
            class={cn(
              "rounded-md border px-3 py-1.5 text-sm capitalize",
              tab === t
                ? "border-primary bg-card text-foreground"
                : "border-border bg-secondary text-muted-foreground hover:text-foreground",
            )}
          >
            {t}
          </button>
        {/each}
      </nav>

      {#if tab === "settings"}
        {#key id}
          <SettingsPane guildId={id} serverName={server.name} canWrite={server.writable} />
        {/key}
      {:else if tab === "setup"}
        <SetupPane guildId={id} />
      {:else if tab === "health"}
        <ServerHealth guildId={id} />
      {:else if tab === "audit"}
        <AuditPane guildId={id} />
      {:else if tab === "analytics"}
        {#await import("./GuildAnalytics.svelte")}
          <p role="status">Loading analytics…</p>
        {:then view}
          <view.default guildId={id} />
        {:catch}
          <p role="alert">Could not load analytics. Please reload and try again.</p>
        {/await}
      {:else if tab === "cases" || tab === "tickets" || tab === "strikes" || tab === "jails"}
        {#key tab}
          <ListPane
            guildId={id}
            kind={tab}
            canModerate={!!(server.canModerate || server.writable)}
          />
        {/key}
      {/if}
    </div>
  {/if}
{/if}
