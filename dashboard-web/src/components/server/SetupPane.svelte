<script lang="ts">
  import { untrack } from "svelte";

  import {
    Badge,
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { navigate, route } from "@/lib/router.svelte";
  import { toast } from "@/lib/toast.svelte";
  import { cn } from "@/lib/utils";

  type OnboardItem = {
    id?: string;
    ok?: boolean;
    skipped?: boolean;
    resolved?: boolean;
    label?: string;
    hint?: string;
    settings_section?: string | null;
  };

  type OnboardData = {
    done?: number;
    resolved?: number;
    total?: number;
    percent?: number;
    fully_done?: boolean;
    complete_ack?: boolean;
    items?: OnboardItem[];
  };

  let { guildId }: { guildId: string } = $props();

  let data = $state.raw<OnboardData | null>(null);
  let seq = 0;

  async function load() {
    const mine = ++seq;
    const r = await api<OnboardData>(
      `/api/guilds/${encodeURIComponent(guildId)}/onboarding`,
    );
    if (mine !== seq) return;
    if (r.ok) data = r.body;
  }

  $effect(() => {
    void guildId;
    untrack(() => void load());
  });

  async function patch(body: Record<string, unknown>) {
    const mine = ++seq;
    const r = await api<OnboardData>(
      `/api/guilds/${encodeURIComponent(guildId)}/onboarding`,
      jsonMethod("PUT", body),
    );
    if (r.ok) {
      if (mine === seq) data = r.body;
      toast("Setup updated", "ok");
    } else toast(r.body.error || "failed", "err");
  }

  function openSettings(section: string | null | undefined) {
    navigate(`${route.pathname}?tab=settings`);
    // section deep-link via hash for settings tools
    window.location.hash = section || "";
  }

  const percent = $derived(Number(data?.percent) || 0);
  const items = $derived(data?.items || []);
  const remaining = $derived(items.filter((i) => !i.resolved));
</script>

{#if !data}
  <p class="text-muted-foreground">Loading setup…</p>
{:else}
  <div class="space-y-4">
    <Card class={cn(data.fully_done ? "border-emerald-500/40" : "border-primary/30")}>
      <CardHeader>
        <CardTitle>Setup checklist</CardTitle>
        <CardDescription>
          {data.fully_done
            ? "Setup looks complete — you can still tweak filters under Settings."
            : "Turn on core protection features. Skip optional items you don’t need."}
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-3">
        <div class="flex flex-wrap items-end justify-between gap-2">
          <div>
            <div class="text-3xl font-semibold tabular-nums">{percent}%</div>
            <div class="text-xs text-muted-foreground">
              {data.resolved ?? 0}/{data.total ?? 0} resolved · {data.done ?? 0}
              configured{data.complete_ack ? " · marked done" : ""}
            </div>
          </div>
          <div class="flex flex-wrap gap-2">
            <Button
              type="button"
              size="sm"
              variant="outline"
              onclick={() => void load()}
            >
              Refresh
            </Button>
            {#if !data.fully_done}
              <Button
                type="button"
                size="sm"
                onclick={() => void patch({ complete_ack: true })}
              >
                Mark setup done
              </Button>
            {:else if data.complete_ack}
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onclick={() => void patch({ complete_ack: false })}
              >
                Undo mark done
              </Button>
            {/if}
          </div>
        </div>
        <div
          class="h-2.5 overflow-hidden rounded-full bg-secondary"
          role="progressbar"
          aria-label="Setup progress"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
        >
          <div
            class="h-full rounded-full bg-gradient-to-r from-emerald-400 to-primary transition-all"
            style:width={`${percent}%`}
          ></div>
        </div>
        {#if remaining.length > 0}
          <p class="text-xs text-muted-foreground">
            {remaining.length} open item{remaining.length === 1 ? "" : "s"} left.
          </p>
        {:else}
          <p class="text-sm text-emerald-400">
            All checklist items are configured or skipped.
          </p>
        {/if}
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle class="text-base">Items</CardTitle>
      </CardHeader>
      <CardContent class="divide-y divide-border/60 p-0">
        {#each items as it, idx (idx)}
          <div class="flex flex-wrap items-start justify-between gap-2 px-5 py-3">
            <div class="min-w-0 flex-1">
              <div class="text-sm font-medium">
                {#if it.ok}
                  <span class="text-emerald-400">✓ </span>
                {:else if it.skipped}
                  <span class="text-muted-foreground">⊘ </span>
                {:else}
                  <span class="text-amber-400">○ </span>
                {/if}
                {it.label}
                {#if it.ok}
                  <Badge class="ml-1.5" variant="default">on</Badge>
                {:else if it.skipped}
                  <Badge class="ml-1.5" variant="default">skipped</Badge>
                {:else}
                  <Badge class="ml-1.5" variant="warn">todo</Badge>
                {/if}
              </div>
              {#if it.hint}
                <p class="mt-0.5 text-xs text-muted-foreground">{it.hint}</p>
              {/if}
            </div>
            <div class="flex shrink-0 gap-1">
              {#if it.settings_section && !it.ok}
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  onclick={() => openSettings(it.settings_section)}
                >
                  Open settings
                </Button>
              {/if}
              {#if !it.ok && !it.skipped && it.id}
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onclick={() => void patch({ skip: it.id })}
                >
                  Skip
                </Button>
              {/if}
              {#if it.skipped && it.id}
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onclick={() => void patch({ unskip: it.id })}
                >
                  Unskip
                </Button>
              {/if}
            </div>
          </div>
        {/each}
      </CardContent>
    </Card>
  </div>
{/if}
