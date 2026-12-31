<script lang="ts">
  import { untrack } from "svelte";
  import { Activity, CircleCheck, TriangleAlert } from "@lucide/svelte";

  import {
    Badge,
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
  import { api } from "@/lib/api";
  import { cn } from "@/lib/utils";

  type Issue = {
    id?: string;
    severity?: string;
    title?: string;
    body?: string;
  };

  type Health = {
    score: number;
    grade: string;
    slash_ok?: boolean | null;
    cases_7d?: number;
    active_strikes?: number;
    issues?: Issue[];
    onboarding?: { percent?: number; done?: number; total?: number };
  };

  let { guildId }: { guildId: string } = $props();

  let h = $state.raw<Health | null>(null);
  let err = $state<string | null>(null);
  let seq = 0;

  async function load(id: string) {
    const mine = ++seq;
    err = null;
    const r = await api<Health>(`/api/guilds/${encodeURIComponent(id)}/health`);
    if (mine !== seq) return;
    if (!r.ok) {
      err = r.body.error || "Failed to load health";
      return;
    }
    h = r.body;
  }

  $effect(() => {
    const id = guildId;
    untrack(() => void load(id));
  });

  const gradeColor = $derived(
    h?.grade === "A" || h?.grade === "B"
      ? "text-emerald-400"
      : h?.grade === "C"
        ? "text-amber-400"
        : "text-red-400",
  );

  const ring = $derived(
    (h?.score ?? 0) >= 75
      ? "border-emerald-500/40"
      : (h?.score ?? 0) >= 50
        ? "border-amber-500/40"
        : "border-red-500/40",
  );

  const issues = $derived(h?.issues || []);
</script>

{#snippet stat(label: string, value: string, ok: boolean)}
  <div class="rounded-lg border border-border bg-secondary/30 px-3 py-2">
    <div class="text-[11px] uppercase tracking-wide text-muted-foreground">
      {label}
    </div>
    <div
      class={cn(
        "mt-0.5 font-semibold tabular-nums",
        ok ? "text-foreground" : "text-amber-400",
      )}
    >
      {value}
    </div>
  </div>
{/snippet}

{#if err}
  <p class="text-sm text-destructive">{err}</p>
{:else if !h}
  <p class="text-sm text-muted-foreground">Loading health…</p>
{:else}
  <div class="space-y-4">
    <Card class={cn("border", ring)}>
      <CardHeader class="flex flex-row items-center justify-between gap-3">
        <div>
          <CardTitle class="flex items-center gap-2">
            <Activity class="h-4 w-4 text-primary" aria-hidden="true" />
            Server health
          </CardTitle>
          <CardDescription>
            Onboarding, slash-command access, and recent moderation load.
          </CardDescription>
        </div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onclick={() => void load(guildId)}
        >
          Refresh
        </Button>
      </CardHeader>
      <CardContent class="flex flex-wrap items-center gap-6">
        <div class="text-center">
          <div class={cn("text-5xl font-bold tabular-nums", gradeColor)}>
            {h.grade}
          </div>
          <div class="text-sm text-muted-foreground">{h.score}/100</div>
        </div>
        <div class="grid grid-cols-2 gap-3 text-sm sm:grid-cols-3">
          {@render stat(
            "Setup",
            `${h.onboarding?.percent ?? 0}%`,
            (h.onboarding?.percent ?? 0) >= 70,
          )}
          {@render stat(
            "Slash cmds",
            h.slash_ok === true
              ? "OK"
              : h.slash_ok === false
                ? "Missing Access"
                : "Unknown",
            h.slash_ok !== false,
          )}
          {@render stat(
            "Cases (7d)",
            String(h.cases_7d ?? 0),
            (h.cases_7d ?? 0) < 50,
          )}
          {@render stat(
            "Strikes",
            String(h.active_strikes ?? 0),
            (h.active_strikes ?? 0) < 100,
          )}
        </div>
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle class="text-base">Issues & next steps</CardTitle>
        <CardDescription>
          {issues.length
            ? `${issues.length} item(s) to review`
            : "Looking good — no open issues."}
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-2">
        {#if issues.length === 0}
          <div class="flex items-center gap-2 text-sm text-emerald-400">
            <CircleCheck class="h-4 w-4" aria-hidden="true" />
            All checks passed for this probe.
          </div>
        {:else}
          {#each issues as it, i (i)}
            <div
              class="flex gap-2 rounded-lg border border-border bg-secondary/30 p-3"
            >
              <TriangleAlert
                aria-hidden="true"
                class={cn(
                  "mt-0.5 h-4 w-4 shrink-0",
                  it.severity === "critical"
                    ? "text-red-400"
                    : it.severity === "warn"
                      ? "text-amber-400"
                      : "text-muted-foreground",
                )}
              />
              <div class="min-w-0">
                <div
                  class="flex flex-wrap items-center gap-1.5 text-sm font-medium"
                >
                  {String(it.title || it.id || "Issue")}
                  {#if it.severity}
                    <Badge variant="default">{it.severity}</Badge>
                  {/if}
                </div>
                {#if it.body}
                  <p class="mt-0.5 text-xs text-muted-foreground">
                    {String(it.body)}
                  </p>
                {/if}
              </div>
            </div>
          {/each}
        {/if}
      </CardContent>
    </Card>
  </div>
{/if}
