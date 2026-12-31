<script lang="ts">
  import { ArrowUpRight, ChevronRight, Plus, Server, Ticket, Users } from "@lucide/svelte";
  import { Badge, Card, CardContent, CardHeader, CardTitle, buttonVariants, roleBadgeVariant } from "@/components/ui";
  import { auth } from "@/lib/auth.svelte";
  import { flattenServers, type GuildCard } from "@/lib/types";
  let query = $state("");
  const me = $derived(auth.me);
  const servers = $derived(me ? flattenServers(me) : []);
  const needle = $derived(query.trim().toLowerCase());
  const invite = $derived(auth.pub.discord_invite);
  function filter(servers: GuildCard[], team = "") {
    return servers.filter(s => [s.name, s.id, s.platform, team].join(" ").toLowerCase().includes(needle));
  }
</script>

{#snippet rows(items: GuildCard[])}
  <ul class="divide-y divide-border">
    {#each items as g (g.id)}
      {const href = $derived("/servers/" + encodeURIComponent(g.id))}
      <li class="flex items-center gap-2 py-1">
        <a class="group flex min-w-0 flex-1 items-center gap-3 rounded-lg py-3 hover:text-primary" {href}>
          <span class="grid size-10 shrink-0 place-items-center rounded-lg border bg-secondary"><Server class="size-4" /></span>
          <span class="min-w-0">
            <span class="block truncate text-sm font-semibold">{g.name || g.id}</span>
            <span class="block truncate text-xs capitalize text-muted-foreground">{g.platform || "Discord"}</span>
          </span>
        </a>
        <a class={buttonVariants({ variant: "ghost", size: "sm" })} href={href + "?tab=tickets"} aria-label={"Tickets for " + g.name}>
          <Ticket /><span class="hidden sm:inline">Tickets</span>
        </a>
        <a class={buttonVariants({ variant: "outline", size: "sm" })} {href} aria-label={"Open " + g.name}>
          Open <ChevronRight class="hidden sm:block" />
        </a>
      </li>
    {/each}
  </ul>
{/snippet}

{#if me}
  <div class="mx-auto max-w-6xl">
    <div class="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 class="text-2xl font-semibold tracking-tight">Servers</h1>
        <p class="mt-1 text-sm text-muted-foreground">Manage moderation, support tickets and server settings.</p>
      </div>
      {#if invite}
        <a class={buttonVariants()} href={invite} target="_blank" rel="noopener noreferrer"><Plus /> Invite to Discord</a>
      {/if}
    </div>
    <div class="grid items-start gap-5 lg:grid-cols-[minmax(0,1fr)_17rem]">
      <div class="min-w-0 space-y-4">
        {#if servers.length > 1}
          <input class="h-10 w-full rounded-md border bg-card px-3 text-sm focus-visible:outline-primary" type="search" aria-label="Filter servers" placeholder="Filter by server, team or platform" bind:value={query} />
        {/if}
        {#each me.teams as team (team.id)}
          {const matched = $derived(filter(team.guilds, team.name))}
          {#if matched.length || (!team.guilds.length && team.name.toLowerCase().includes(needle))}
            <Card>
              <CardHeader>
                <div class="flex flex-wrap items-center gap-2">
                  <CardTitle class="max-w-full truncate">{team.name}</CardTitle>
                  <Badge variant={roleBadgeVariant(team.role)}>{team.role}</Badge>
                  <a class="ml-auto inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" href={"/teams/" + encodeURIComponent(team.id)}>Team settings <ArrowUpRight class="size-3" /></a>
                </div>
              </CardHeader>
              <CardContent class="pt-3 pb-2">
                {#if matched.length}{@render rows(matched)}{:else}<p class="pb-3 text-sm text-muted-foreground">Add a server in Team settings to share access with members.</p>{/if}
              </CardContent>
            </Card>
          {/if}
        {/each}
        {#if filter(me.unclaimed ?? []).length}
          <Card>
            <CardHeader><CardTitle>Servers you administer</CardTitle></CardHeader>
            <CardContent class="pt-3 pb-2">{@render rows(filter(me.unclaimed))}</CardContent>
          </Card>
        {/if}
        {#if !servers.length}
          <Card><CardContent class="space-y-3">
            <h2 class="font-semibold">No servers yet</h2>
            <p class="text-sm text-muted-foreground">Add the bot to a Discord server you manage, link your Telegram account or accept a team invitation.</p>
            <a href="/account" class={buttonVariants({variant:"outline"})}>Link a platform</a>
          </CardContent></Card>
        {:else if needle && !servers.some(g => filter([g], g.teamName ?? "").length)}
          <p role="status" class="rounded-lg border p-5 text-sm text-muted-foreground">No servers match your search.</p>
        {/if}
      </div>
      <aside class="space-y-5">
        <Card>
          <CardHeader><CardTitle class="flex items-center gap-2"><Users class="size-4" /> Team access</CardTitle></CardHeader>
          <CardContent class="space-y-3 text-sm text-muted-foreground">
            <p>Share servers, invite moderators and manage team API keys.</p>
            <a class={buttonVariants({variant:"outline",class:"w-full text-foreground"})} href="/teams">Manage teams</a>
          </CardContent>
        </Card>
        <a class="block px-1 text-sm text-muted-foreground hover:text-foreground" href="/account">Appearance, billing and connections →</a>
        {#if me.user.is_operator}<a class="block px-1 text-sm text-muted-foreground hover:text-foreground" href="/admin">Operator console →</a>{/if}
      </aside>
    </div>
  </div>
{/if}
