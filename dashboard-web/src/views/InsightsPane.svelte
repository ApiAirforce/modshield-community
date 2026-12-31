<script lang="ts">
  import { untrack } from "svelte";

  import {
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
  import { api } from "@/lib/api";

  type TopItem = { user_id?: string; channel_id?: string; count?: number };
  type TopKind = "user" | "channel" | "voice" | "help";

  let { guildId }: { guildId: string } = $props();

  let days = $state(7);
  let modBody = $state.raw<Record<string, unknown> | null>(null);
  let actBody = $state.raw<Record<string, unknown> | null>(null);
  let err = $state<string | null>(null);
  let seq = 0;

  function formatVoiceHours(secs: unknown): string {
    const hrs = (Number(secs) || 0) / 3600;
    return hrs >= 10 ? `${hrs.toFixed(0)}h` : `${hrs.toFixed(1)}h`;
  }

  async function load(id: string, d: number) {
    const mine = ++seq;
    err = null;
    const gid = encodeURIComponent(id);
    const [r1, r2] = await Promise.all([
      api<Record<string, unknown>>(`/api/guilds/${gid}/insights?days=${d}`),
      api<Record<string, unknown>>(
        `/api/guilds/${gid}/community-insights?days=${d}`,
      ),
    ]);
    if (mine !== seq) return;
    if (!r1.ok) {
      err = r1.body.error || "failed to load insights";
      return;
    }
    modBody = r1.body;
    actBody = r2.ok ? r2.body : null;
    const max = Number(r1.body.insights_max_days) || 7;
    if (d > max) days = max;
  }

  $effect(() => {
    const id = guildId;
    const d = days;
    untrack(() => void load(id, d));
  });

  const i = $derived((modBody?.insights || {}) as Record<string, unknown>);
  const maxAllowed = $derived(Number(modBody?.insights_max_days) || 7);
  const premium = $derived(!!modBody?.premium);
  const byAction = $derived((i.by_action || {}) as Record<string, number>);
  const topMods = $derived(
    (i.top_moderators || []) as { mod_id?: string; cases?: number }[],
  );
  const a = $derived((actBody?.activity || {}) as Record<string, unknown>);
  const actOn = $derived(!!actBody?.enabled);
  const net = $derived((Number(a.joins) || 0) - (Number(a.leaves) || 0));
</script>

{#snippet row(label: string, value: string)}
  <div
    class="flex flex-wrap justify-between gap-2 border-t border-border py-2 text-sm first:border-0"
  >
    <span class="text-muted-foreground">{label}</span>
    <span>{value}</span>
  </div>
{/snippet}

{#snippet rowBold(label: string, value: string)}
  <div
    class="flex flex-wrap justify-between gap-2 border-t border-border py-2 text-sm first:border-0"
  >
    <span class="text-muted-foreground">{label}</span>
    <span><b>{value}</b></span>
  </div>
{/snippet}

{#snippet topList(items: TopItem[], kind: TopKind)}
  {#if items.length}
    {#each items as u, idx (idx)}
      <div
        class="flex justify-between border-t border-border py-1.5 text-sm first:border-0"
      >
        <span>
          #{idx + 1}
          <code class="text-xs">{u.user_id || u.channel_id || "?"}</code>
        </span>
        <span class="text-muted-foreground">
          {kind === "voice"
            ? formatVoiceHours(u.count)
            : `${u.count ?? 0}${kind === "help" ? " helps" : " msgs"}`}
        </span>
      </div>
    {/each}
  {:else}
    <p class="text-sm text-muted-foreground">No data yet.</p>
  {/if}
{/snippet}

{#if err}
  <p class="text-sm text-destructive">{err}</p>
{:else if !modBody}
  <p class="text-sm text-muted-foreground">Loading…</p>
{:else}
  <div class="space-y-4">
    <Card>
      <CardHeader>
        <CardTitle>
          Moderation insights · last {String(i.days || days)} days
        </CardTitle>
        <CardDescription class="flex flex-wrap items-center gap-2">
          Window:
          {#each [7, 30, 90] as d (d)}
            <Button
              type="button"
              size="sm"
              variant={d === days ? "default" : "outline"}
              disabled={d > maxAllowed}
              title={d > maxAllowed ? "Premium for longer windows" : undefined}
              onclick={() => (days = d)}
            >
              {d}d
            </Button>
          {/each}
          {!premium ? ` · Free max ${maxAllowed}d` : ""}
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-2 text-sm">
        <div
          class="flex flex-wrap justify-between gap-2 border-t border-border py-2 text-sm first:border-0"
        >
          <span class="text-muted-foreground">Cases (window)</span>
          <span>
            <b>{String(i.cases_in_window ?? 0)}</b> · total stored
            {String(i.cases_total ?? 0)}
          </span>
        </div>
        {@render row(
          "Human vs automod",
          `${i.human_cases ?? 0} human · ${i.automated_cases ?? 0} automated`,
        )}
        {@render row("Active strikes", String(i.active_strikes ?? 0))}
        {@render row("Active jails", String(i.active_jails ?? 0))}
        {@render row(
          "Premium",
          premium
            ? `Yes · AI cap ${String(modBody.ai_daily_cap)}/day`
            : `Free · AI cap ${String(modBody.ai_daily_cap)}/day`,
        )}
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>By action</CardTitle>
      </CardHeader>
      <CardContent>
        {#if Object.keys(byAction).length}
          {#each Object.entries(byAction) as [k, v] (k)}
            {@render rowBold(k, String(v))}
          {/each}
        {:else}
          <p class="text-sm text-muted-foreground">No cases in this window.</p>
        {/if}
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Top moderators</CardTitle>
      </CardHeader>
      <CardContent>
        {#if topMods.length}
          {#each topMods as m, idx (idx)}
            {@render row(m.mod_id || "?", `${m.cases ?? 0} case(s)`)}
          {/each}
        {:else}
          <p class="text-sm text-muted-foreground">No moderators.</p>
        {/if}
      </CardContent>
    </Card>

    {#if actOn}
      <Card>
        <CardHeader>
          <CardTitle>Community activity · {String(a.days || days)}d</CardTitle>
          <CardDescription>
            Messages, voice, member flow. Members: /stats · /top · /thanks
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-2 text-sm">
          {@render rowBold("Messages", String(a.messages_total ?? 0))}
          {@render rowBold("Voice", formatVoiceHours(a.voice_seconds_total))}
          <div
            class="flex flex-wrap justify-between gap-2 border-t border-border py-2 text-sm first:border-0"
          >
            <span class="text-muted-foreground">Joins / leaves</span>
            <span>
              <b>{String(a.joins ?? 0)}</b> / <b>{String(a.leaves ?? 0)}</b>
              · net {net >= 0 ? "+" : ""}{net}
            </span>
          </div>
        </CardContent>
      </Card>
      <div class="grid gap-4 md:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle class="text-base">Top messagers</CardTitle>
          </CardHeader>
          <CardContent>
            {@render topList((a.top_messagers as TopItem[]) || [], "user")}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle class="text-base">Top voice</CardTitle>
          </CardHeader>
          <CardContent>
            {@render topList((a.top_voice as TopItem[]) || [], "voice")}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle class="text-base">Top helpers</CardTitle>
          </CardHeader>
          <CardContent>
            {@render topList((a.top_helpers as TopItem[]) || [], "help")}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle class="text-base">Top channels</CardTitle>
          </CardHeader>
          <CardContent>
            {@render topList((a.top_channels as TopItem[]) || [], "channel")}
          </CardContent>
        </Card>
      </div>
    {:else}
      <Card>
        <CardHeader>
          <CardTitle>Community activity</CardTitle>
          <CardDescription>
            Off for this server. Enable <strong>Community activity</strong> under
            Settings.
          </CardDescription>
        </CardHeader>
      </Card>
    {/if}
  </div>
{/if}
