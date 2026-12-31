<script lang="ts">
  import { Building2, Inbox, Server, Settings2, Shield, Users } from "@lucide/svelte";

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
  import { auth } from "@/lib/auth.svelte";
  import { navigate } from "@/lib/router.svelte";
  import { toast } from "@/lib/toast.svelte";
  import type { AdminAccount } from "@/lib/types";
  import { cn } from "@/lib/utils";
  import AccountEditor from "@/views/admin/AccountEditor.svelte";
  import AdminDashboard from "@/views/admin/AdminDashboard.svelte";
  import AdminSettings from "@/views/admin/AdminSettings.svelte";
  import AdminLeads from "@/views/AdminLeads.svelte";

  type Tab = "overview" | "leads" | "accounts" | "teams" | "servers" | "settings";

  type AdminTeam = {
    id: string;
    name: string;
    owner_name?: string;
    members: number;
    servers: number;
    created_unix?: number;
  };

  type AdminServer = {
    guild: string;
    name?: string;
    platform?: string;
    team_name?: string;
    claimed_unix?: number;
  };

  const TABS: { id: Tab; label: string; icon: typeof Shield }[] = [
    { id: "overview", label: "Overview", icon: Shield },
    { id: "leads", label: "Leads", icon: Inbox },
    { id: "accounts", label: "Accounts", icon: Users },
    { id: "teams", label: "Teams", icon: Building2 },
    { id: "servers", label: "Servers", icon: Server },
    { id: "settings", label: "Settings", icon: Settings2 },
  ];

  let tab = $state<Tab>("overview");
  let accounts = $state<AdminAccount[]>([]);
  let teams = $state<AdminTeam[]>([]);
  let servers = $state<AdminServer[]>([]);
  let editAccount = $state<AdminAccount | null>(null);

  const isOperator = $derived(!!auth.me?.user.is_operator);

  let loadSeq = 0;

  async function loadTab(t: Tab) {
    const seq = ++loadSeq;
    if (t === "accounts") {
      const r = await api<AdminAccount[]>("/api/admin/accounts");
      if (seq === loadSeq && r.ok && Array.isArray(r.body)) accounts = r.body;
    } else if (t === "teams") {
      const r = await api<AdminTeam[]>("/api/admin/teams");
      if (seq === loadSeq && r.ok && Array.isArray(r.body)) teams = r.body;
    } else if (t === "servers") {
      const r = await api<AdminServer[]>("/api/admin/servers");
      if (seq === loadSeq && r.ok && Array.isArray(r.body)) servers = r.body;
    }
  }

  // Reload tab data on tab change or when the session (me) changes.
  $effect(() => {
    const t = tab;
    const me = auth.me;
    if (!me?.user.is_operator) return;
    void loadTab(t);
  });

  function fmtTtl(a: AdminAccount): string {
    const s = a.effective_session_ttl_secs;
    return s ? `${(s / 86400).toFixed(s % 86400 === 0 ? 0 : 1)}d` : "—";
  }

  function canImpersonate(a: AdminAccount): boolean {
    const me = auth.me;
    if (!me) return false;
    return (
      !a.is_operator &&
      !a.disabled &&
      !a.operator?.block_impersonation &&
      a.id !== me.user.id &&
      !me.impersonation
    );
  }

  async function impersonate(id: string, name: string) {
    if (!confirm(`Impersonate ${name}?`)) return;
    const r = await api<{ target_name?: string }>(
      `/api/admin/accounts/${encodeURIComponent(id)}/impersonate`,
      { method: "POST" },
    );
    if (!r.ok) {
      toast(r.body.error || "failed", "err");
      return;
    }
    toast(`Viewing as ${r.body.target_name || name}`, "ok");
    await auth.refresh();
    navigate("/");
  }

  async function killSessions(a: AdminAccount) {
    const r = await api<{ killed?: number }>(
      `/api/admin/accounts/${encodeURIComponent(a.id)}/kill-sessions`,
      { method: "POST" },
    );
    if (r.ok) toast(`Killed ${r.body.killed} session(s)`, "ok");
    else toast(r.body.error || "failed", "err");
  }

  async function toggleDisabled(a: AdminAccount) {
    const next = !a.disabled;
    const r = await api(
      `/api/admin/accounts/${encodeURIComponent(a.id)}/disabled`,
      jsonMethod("PUT", { disabled: next }),
    );
    if (r.ok) {
      accounts = accounts.map((x) => (x.id === a.id ? { ...x, disabled: next } : x));
    } else toast(r.body.error || "failed", "err");
  }

  async function deleteTeam(t: AdminTeam) {
    if (!confirm("Force-delete this team?")) return;
    const r = await api(`/api/admin/teams/${encodeURIComponent(t.id)}`, { method: "DELETE" });
    if (r.ok) {
      await auth.refresh();
      teams = teams.filter((x) => x.id !== t.id);
    } else toast(r.body.error || "failed", "err");
  }

  function onAccountSaved(next: AdminAccount) {
    accounts = accounts.map((x) => (x.id === next.id ? { ...x, ...next } : x));
  }
</script>

{#if !isOperator}
  <Card class="max-w-lg">
    <CardHeader>
      <CardTitle>Operator access required</CardTitle>
      <CardDescription>
        This area is only available to instance operators (<code class="text-xs">owner_ids</code>
        in config).
      </CardDescription>
    </CardHeader>
  </Card>
{:else}
  <div class="space-y-5">
    <!-- Header -->
    <div
      class="relative overflow-hidden rounded-2xl border border-border bg-gradient-to-br from-primary/15 via-card to-card px-5 py-5 sm:px-6"
    >
      <div
        class="pointer-events-none absolute -right-8 -top-10 h-40 w-40 rounded-full bg-primary/20 blur-3xl"
      ></div>
      <div class="relative flex flex-wrap items-start justify-between gap-3">
        <div>
          <div
            class="mb-1.5 inline-flex items-center gap-1.5 rounded-full border border-primary/30 bg-primary/10 px-2.5 py-0.5 text-[11px] font-semibold uppercase tracking-wide text-primary"
          >
            <Shield class="h-3 w-3" />
            Operator
          </div>
          <h1 class="text-2xl font-semibold tracking-tight">Instance control</h1>
          <p class="mt-1 max-w-xl text-sm text-muted-foreground">
            Analytics widgets, leads inbox, accounts, teams and servers across the whole hosted
            instance.
          </p>
        </div>
      </div>

      <!-- Tabs -->
      <div
        class="relative mt-5 flex flex-wrap gap-1 rounded-xl border border-border/80 bg-background/50 p-1 backdrop-blur"
        role="tablist"
        aria-label="Admin sections"
      >
        {#each TABS as t (t.id)}
          {const Icon = $derived(t.icon)}
          <button
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            onclick={() => (tab = t.id)}
            class={cn(
              "inline-flex items-center gap-1.5 rounded-lg px-3 py-2 text-sm font-medium transition-colors",
              tab === t.id
                ? "bg-card text-foreground shadow-sm ring-1 ring-border"
                : "text-muted-foreground hover:bg-secondary/80 hover:text-foreground",
            )}
          >
            <Icon class="h-3.5 w-3.5" />
            {t.label}
          </button>
        {/each}
      </div>
    </div>

    {#if tab === "overview"}
      <AdminDashboard />
    {:else if tab === "leads"}
      <AdminLeads />
    {:else if tab === "settings"}
      <AdminSettings />
    {:else if tab === "accounts"}
      <Card>
        <CardHeader>
          <CardTitle>Accounts</CardTitle>
          <CardDescription>
            Customize session TTL, tags and notes per user. Impersonate, kill sessions, or disable
            access.
          </CardDescription>
        </CardHeader>
        <CardContent class="overflow-x-auto p-0">
          <table class="w-full text-sm">
            <thead>
              <tr
                class="border-y border-border bg-secondary/40 text-left text-xs uppercase tracking-wide text-muted-foreground"
              >
                <th class="px-5 py-2.5 font-medium">Account</th>
                <th class="px-3 py-2.5 font-medium">Session</th>
                <th class="px-3 py-2.5 font-medium">Teams</th>
                <th class="px-5 py-2.5 text-right font-medium">Actions</th>
              </tr>
            </thead>
            <tbody>
              {#if accounts.length === 0}
                <tr>
                  <td colspan={4} class="px-5 py-8 text-center text-muted-foreground">
                    No accounts loaded.
                  </td>
                </tr>
              {:else}
                {#each accounts as a (a.id)}
                  <tr class="border-b border-border/50 last:border-0 hover:bg-secondary/20">
                    <td class="px-5 py-3">
                      <div class="font-medium">
                        {a.display_name || a.id}
                        {#if a.operator?.admin_label}
                          <Badge class="ml-1.5" variant="premium">{a.operator.admin_label}</Badge>
                        {/if}
                        {#if a.is_operator}
                          <Badge class="ml-1.5" variant="admin">operator</Badge>
                        {/if}
                        {#if a.disabled}
                          <Badge class="ml-1.5" variant="warn">disabled</Badge>
                        {/if}
                        {#if a.operator?.block_impersonation}
                          <Badge class="ml-1.5" variant="default">no-impersonate</Badge>
                        {/if}
                      </div>
                      {#if a.email}
                        <div class="text-xs text-muted-foreground">{a.email}</div>
                      {/if}
                      {#if (a.operator?.tags || []).length}
                        <div class="mt-0.5 flex flex-wrap gap-1">
                          {#each a.operator?.tags || [] as tg (tg)}
                            <span class="rounded bg-secondary px-1 text-[10px] text-muted-foreground"
                              >{tg}</span
                            >
                          {/each}
                        </div>
                      {/if}
                    </td>
                    <td class="px-3 py-3 text-xs tabular-nums text-muted-foreground">
                      <div>
                        {fmtTtl(a)} TTL{#if a.operator?.session_ttl_secs}<span class="text-primary">
                            · override</span
                          >{/if}
                      </div>
                      <div>{a.active_sessions ?? 0} sessions</div>
                    </td>
                    <td class="max-w-[14rem] px-3 py-3 text-xs text-muted-foreground">
                      {a.teams.map((t) => `${t.name} (${t.role})`).join(", ") || "—"}
                    </td>
                    <td class="space-x-1 px-5 py-3 text-right">
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onclick={() => (editAccount = a)}
                      >
                        Customize
                      </Button>
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onclick={() => void killSessions(a)}
                      >
                        Kill sessions
                      </Button>
                      {#if !a.is_operator}
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onclick={() => void toggleDisabled(a)}
                        >
                          {a.disabled ? "Enable" : "Disable"}
                        </Button>
                      {/if}
                      {#if canImpersonate(a)}
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onclick={() => void impersonate(a.id, a.display_name || a.id)}
                        >
                          Impersonate
                        </Button>
                      {/if}
                    </td>
                  </tr>
                {/each}
              {/if}
            </tbody>
          </table>
        </CardContent>
      </Card>
    {:else if tab === "teams"}
      <Card>
        <CardHeader>
          <CardTitle>Teams</CardTitle>
          <CardDescription>Instance-wide team list. Force-delete is irreversible.</CardDescription>
        </CardHeader>
        <CardContent class="overflow-x-auto p-0">
          <table class="w-full text-sm">
            <thead>
              <tr
                class="border-y border-border bg-secondary/40 text-left text-xs uppercase tracking-wide text-muted-foreground"
              >
                <th class="px-5 py-2.5 font-medium">Team</th>
                <th class="px-3 py-2.5 font-medium">Owner</th>
                <th class="px-3 py-2.5 font-medium">Members</th>
                <th class="px-3 py-2.5 font-medium">Servers</th>
                <th class="px-5 py-2.5"><span class="sr-only">Actions</span></th>
              </tr>
            </thead>
            <tbody>
              {#each teams as t (t.id)}
                <tr class="border-b border-border/50 last:border-0 hover:bg-secondary/20">
                  <td class="px-5 py-3 font-medium">{t.name}</td>
                  <td class="px-3 py-3 text-muted-foreground">{t.owner_name}</td>
                  <td class="px-3 py-3 tabular-nums">{t.members}</td>
                  <td class="px-3 py-3 tabular-nums">{t.servers}</td>
                  <td class="px-5 py-3 text-right">
                    <Button
                      variant="outline"
                      size="sm"
                      type="button"
                      onclick={() => void deleteTeam(t)}
                    >
                      Delete
                    </Button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </CardContent>
      </Card>
    {:else if tab === "servers"}
      <Card>
        <CardHeader>
          <CardTitle>Servers</CardTitle>
          <CardDescription>Every claimed guild / chat on this instance.</CardDescription>
        </CardHeader>
        <CardContent class="overflow-x-auto p-0">
          <table class="w-full text-sm">
            <thead>
              <tr
                class="border-y border-border bg-secondary/40 text-left text-xs uppercase tracking-wide text-muted-foreground"
              >
                <th class="px-5 py-2.5 font-medium">Server</th>
                <th class="px-3 py-2.5 font-medium">Platform</th>
                <th class="px-5 py-2.5 font-medium">Team</th>
              </tr>
            </thead>
            <tbody>
              {#each servers as s (s.guild)}
                <tr class="border-b border-border/50 last:border-0 hover:bg-secondary/20">
                  <td class="px-5 py-3 font-medium">{s.name || s.guild}</td>
                  <td class="px-3 py-3 capitalize text-muted-foreground">{s.platform || "—"}</td>
                  <td class="px-5 py-3">{s.team_name || "—"}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </CardContent>
      </Card>
    {/if}

    {#if editAccount}
      {#key editAccount.id}
        <AccountEditor
          account={editAccount}
          onClose={() => (editAccount = null)}
          onSaved={onAccountSaved}
        />
      {/key}
    {/if}
  </div>
{/if}
