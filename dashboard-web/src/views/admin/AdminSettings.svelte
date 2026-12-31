<script lang="ts">
  import { onMount } from "svelte";
  import { Save, Shield } from "@lucide/svelte";

  import {
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
    Input,
    Label,
    Textarea,
  } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { toast } from "@/lib/toast.svelte";

  type Settings = {
    session_ttl_secs: number;
    session_slide_remaining_secs: number;
    session_guild_refresh_secs: number;
    max_sessions_per_account: number;
    enforce_max_sessions: boolean;
    notes: string;
    limits?: { session_ttl_min_secs: number; session_ttl_max_secs: number };
    defaults?: {
      session_ttl_secs: number;
      session_slide_remaining_secs: number;
      session_guild_refresh_secs: number;
      max_sessions_per_account: number;
    };
  };

  function secsToDays(s: number): string {
    return (s / 86400).toFixed(s % 86400 === 0 ? 0 : 2);
  }

  function daysToSecs(d: unknown): number {
    const n = Number(d);
    if (!Number.isFinite(n) || n <= 0) return 0;
    return Math.round(n * 86400);
  }

  function secsToHours(s: number): string {
    return (s / 3600).toFixed(s % 3600 === 0 ? 0 : 1);
  }

  function hoursToSecs(h: unknown): number {
    const n = Number(h);
    if (!Number.isFinite(n) || n <= 0) return 0;
    return Math.round(n * 3600);
  }

  // Number inputs bound via bind:value may hold number | null.
  let s = $state<Settings | null>(null);
  let ttlDays = $state<string | number | null>("14");
  let slideHours = $state<string | number | null>("48");
  let refreshHours = $state<string | number | null>("6");
  let maxSess = $state<string | number | null>("20");
  let enforce = $state(true);
  let notes = $state("");
  let saving = $state(false);
  let loadSeq = 0;

  async function load() {
    const seq = ++loadSeq;
    const r = await api<Settings>("/api/admin/settings");
    if (seq !== loadSeq) return;
    if (!r.ok) {
      toast(r.body.error || "Failed to load settings", "err");
      return;
    }
    s = r.body;
    ttlDays = secsToDays(r.body.session_ttl_secs);
    slideHours = secsToHours(r.body.session_slide_remaining_secs);
    refreshHours = secsToHours(r.body.session_guild_refresh_secs);
    maxSess = String(r.body.max_sessions_per_account);
    enforce = !!r.body.enforce_max_sessions;
    notes = r.body.notes || "";
  }

  onMount(() => {
    void load();
    return () => {
      loadSeq++;
    };
  });

  async function save() {
    saving = true;
    const body = {
      session_ttl_secs: daysToSecs(ttlDays) || undefined,
      session_slide_remaining_secs: hoursToSecs(slideHours) || undefined,
      session_guild_refresh_secs: hoursToSecs(refreshHours) || undefined,
      max_sessions_per_account: Math.max(0, Math.round(Number(maxSess) || 0)),
      enforce_max_sessions: enforce,
      notes,
    };
    const r = await api("/api/admin/settings", jsonMethod("PUT", body));
    saving = false;
    if (!r.ok) {
      toast(r.body.error || "Save failed", "err");
      return;
    }
    toast("Operator settings saved", "ok");
    await load();
  }

  function resetDefaults() {
    if (!s?.defaults) return;
    ttlDays = secsToDays(s.defaults.session_ttl_secs);
    slideHours = secsToHours(s.defaults.session_slide_remaining_secs);
    refreshHours = secsToHours(s.defaults.session_guild_refresh_secs);
    maxSess = String(s.defaults.max_sessions_per_account);
    enforce = true;
  }
</script>

{#if !s}
  <p class="text-sm text-muted-foreground">Loading settings…</p>
{:else}
  <div class="space-y-4">
    <Card>
      <CardHeader>
        <div class="flex items-center gap-2">
          <Shield class="h-4 w-4 text-primary" />
          <CardTitle>Session policy</CardTitle>
        </div>
        <CardDescription>
          Global defaults for every account. Per-user overrides live under Accounts → Customize.
          Survives deploys (stored in redb).
        </CardDescription>
      </CardHeader>
      <CardContent class="grid gap-4 sm:grid-cols-2">
        <div class="space-y-1.5">
          <Label for="ttl">Session lifetime (days)</Label>
          <Input id="ttl" type="number" min={0.01} step="any" bind:value={ttlDays} />
          <p class="text-[11px] text-muted-foreground">
            Cookie + server session. Min {secsToHours(s.limits?.session_ttl_min_secs || 900)}h ·
            max {secsToDays(s.limits?.session_ttl_max_secs || 31_536_000)}d. Current: {secsToDays(
              s.session_ttl_secs,
            )}d ({s.session_ttl_secs.toLocaleString()}s).
          </p>
        </div>
        <div class="space-y-1.5">
          <Label for="slide">Slide renew when under (hours left)</Label>
          <Input id="slide" type="number" min={0.1} step="any" bind:value={slideHours} />
          <p class="text-[11px] text-muted-foreground">
            Active users get their TTL refreshed when remaining time drops below this threshold.
          </p>
        </div>
        <div class="space-y-1.5">
          <Label for="refresh">Guild list refresh (hours)</Label>
          <Input id="refresh" type="number" min={0.1} step="any" bind:value={refreshHours} />
          <p class="text-[11px] text-muted-foreground">
            How often platform-admin Discord/Telegram guilds are rebuilt on /api/me.
          </p>
        </div>
        <div class="space-y-1.5">
          <Label for="maxs">Max concurrent sessions / account</Label>
          <Input id="maxs" type="number" min={0} max={200} bind:value={maxSess} />
          <p class="text-[11px] text-muted-foreground">
            0 = unlimited. Oldest sessions are dropped when over the cap.
          </p>
        </div>
        <label class="flex items-center gap-2 text-sm sm:col-span-2">
          <input type="checkbox" class="h-4 w-4 rounded border-border" bind:checked={enforce} />
          Enforce max sessions on login
        </label>
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Operator notes</CardTitle>
        <CardDescription>Internal memo for this instance (not shown to customers).</CardDescription>
      </CardHeader>
      <CardContent>
        <Textarea
          bind:value={notes}
          rows={4}
          aria-label="Operator notes"
          placeholder="e.g. staging flags, VIP customers, known issues…"
        />
      </CardContent>
    </Card>

    <div class="flex flex-wrap gap-2">
      <Button type="button" onclick={() => void save()} disabled={saving}>
        <Save class="h-3.5 w-3.5" />
        {saving ? "Saving…" : "Save settings"}
      </Button>
      <Button type="button" variant="outline" onclick={resetDefaults}>
        Reset form to defaults
      </Button>
      <Button type="button" variant="ghost" onclick={() => void load()}>Reload</Button>
    </div>
  </div>
{/if}
