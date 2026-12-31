<script lang="ts">
  import {
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
  import { api } from "@/lib/api";

  type AuditEntry = {
    unix?: number;
    actor_label?: string;
    actor_id?: string;
    source?: string;
    action?: string;
    section?: string;
  };

  let { guildId }: { guildId: string } = $props();

  let entries = $state.raw<AuditEntry[]>([]);

  $effect(() => {
    const id = guildId;
    let cancelled = false;
    void (async () => {
      const r = await api<{ entries?: AuditEntry[] }>(
        `/api/guilds/${encodeURIComponent(id)}/config/audit?limit=80`,
      );
      if (!cancelled && r.ok) entries = r.body.entries || [];
    })();
    return () => {
      cancelled = true;
    };
  });
</script>

<Card>
  <CardHeader>
    <CardTitle>Config audit</CardTitle>
    <CardDescription>Who changed which settings.</CardDescription>
  </CardHeader>
  <CardContent class="overflow-x-auto">
    {#if entries.length === 0}
      <p class="text-sm text-muted-foreground">No changes recorded yet.</p>
    {:else}
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b border-border text-left text-muted-foreground">
            <th class="py-2 pr-2">When</th>
            <th class="py-2 pr-2">Who</th>
            <th class="py-2 pr-2">Source</th>
            <th class="py-2 pr-2">Action</th>
            <th class="py-2">Section</th>
          </tr>
        </thead>
        <tbody>
          {#each entries as e, i (i)}
            <tr class="border-b border-border/50">
              <td class="py-2 pr-2">
                {e.unix ? new Date(e.unix * 1000).toLocaleString() : "?"}
              </td>
              <td class="py-2 pr-2">{e.actor_label || e.actor_id || "?"}</td>
              <td class="py-2 pr-2"><code class="text-xs">{e.source}</code></td>
              <td class="py-2 pr-2"><code class="text-xs">{e.action}</code></td>
              <td class="py-2"><code class="text-xs">{e.section}</code></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </CardContent>
</Card>
