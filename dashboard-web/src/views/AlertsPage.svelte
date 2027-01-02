<script lang="ts" module>
  type Alert = {
    id: string;
    created_unix: number;
    scope: string;
    severity: string;
    kind: string;
    title: string;
    body?: string;
    href?: string;
    read?: boolean;
    can_acknowledge?: boolean;
    can_retry_check?: boolean;
  };

  function fmtWhen(u: number): string {
    try {
      return new Date(u * 1000).toLocaleString();
    } catch {
      return "—";
    }
  }

  function sevVariant(s: string): "default" | "warn" | "admin" | "premium" {
    if (s === "critical") return "warn";
    if (s === "warn") return "premium";
    return "default";
  }
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import { Bell, CheckCheck } from "@lucide/svelte";

  import {
    Badge,
    Button,
    buttonVariants,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
  import { api } from "@/lib/api";
  import { cn } from "@/lib/utils";

  let alerts = $state<Alert[]>([]);
  let loading = $state(true);
  let canMarkAll = $state(false);
  let guilds = $state<string[]>([]);
  let guild = $state("");
  let cursors = $state<string[]>([]);
  let nextCursor = $state("");
  let verificationPending = $state(false);
  let verificationStart = $state<number | undefined>(undefined);
  let incomplete = $state(false);
  const pageSize = 100;
  // cursor_version selects the new cursors, ticket_alerts includes protected ticket warnings.
  const optIn = { cursor_version: "2", ticket_alerts: "1" };
  let err = $state<string | null>(null);
  let seq = 0;
  // Whether the last loaded list had the version marker, which also confirms the server filter.
  let listMarked = $state(false);
  // Only suggest the server filter while it is offered and no server is chosen.
  const canPickServer = $derived(guilds.length > 0 && !guild);
  const pendingText = $derived(
    !listMarked
      ? "This server version cannot confirm ticket access. Refresh to try again."
      : canPickServer
        ? "Some Discord access checks are pending. Select a server to check it separately."
        : "Discord access could not be verified. Refresh to try again.",
  );

  // Drops the chosen server and the page navigation, then loads the plain overview.
  async function loadOverview(partial: boolean): Promise<void> {
    alerts = [];
    guilds = [];
    guild = "";
    cursors = [];
    nextCursor = "";
    verificationPending = false;
    await load([], "", false, partial);
  }

  async function load(history: string[] = cursors, server = guild, keepOrder = false, partial = false) {
    const my = ++seq;
    loading = true;
    err = null;
    incomplete = partial;
    const params = new URLSearchParams({ limit: String(pageSize), ...optIn });
    if (keepOrder && verificationStart !== undefined) params.set("start", String(verificationStart));
    if (server) params.set("guild", server);
    const after = history.length ? history[history.length - 1] : "";
    if (after) params.set("after", after);
    const r = await api<{
      alerts?: Alert[];
      can_mark_all?: boolean;
      scopes?: string[];
      next_cursor?: string | null;
      verification_pending?: boolean;
      verification_version?: number;
      page_reset?: boolean;
      verification_start?: number;
    }>("/api/alerts?" + params.toString());
    if (my !== seq) return;
    loading = false;
    // The select already shows the chosen server, so keep it after an error too.
    guild = server;
    // An older server rejects the v2 cursor of a tab that was already open. The overview request
    // has no cursor, so this happens only once. Every other error is shown below.
    if (r.status === 400 && r.body.error === "invalid alert cursor" && after.startsWith("v2:")) {
      await loadOverview(partial);
      return;
    }
    // An answer without a list is a failed load, not an empty inbox.
    if (!r.ok || !Array.isArray(r.body.alerts)) {
      alerts = [];
      canMarkAll = false;
      nextCursor = "";
      verificationPending = false;
      cursors = [];
      err = r.body.error || "Failed to load alerts";
      return;
    }
    const marked = r.body.verification_version === 1;
    // Older servers may ignore the filter or a cursor of the current server, so this answer can
    // be the wrong list. Load the plain overview instead, which never gets here a second time.
    if (!marked && (server || (listMarked && history.length && !r.body.page_reset))) {
      await loadOverview(partial);
      return;
    }
    // A marked answer names every server of the session, also one whose check is still open. If the
    // chosen one is missing, access to it is lost. The overview chooses no server, so this can't
    // repeat.
    if (marked && server && r.body.scopes && !r.body.scopes.includes("guild:" + server)) {
      await loadOverview(partial);
      return;
    }
    listMarked = marked;
    verificationStart = r.body.verification_start;
    cursors = r.body.page_reset ? [] : history;
    guilds = marked
      ? [...new Set((r.body.scopes ?? []).filter(s => s.startsWith("guild:")).map(s => s.slice(6)))]
      : [];
    nextCursor = r.body.next_cursor ?? "";
    // Older servers omit the flag or send false for unfinished checks too. Only the version
    // marker makes an explicit false reliable.
    verificationPending = !marked || r.body.verification_pending !== false;
    alerts = r.body.alerts;
    canMarkAll = !guild && (r.body.can_mark_all ?? (alerts.length >= pageSize || alerts.some(canMark)));
  }

  onMount(() => {
    void load();
    return () => {
      seq++;
    };
  });

  async function acknowledge(alert?: Alert) {
    if (loading) return;
    const my = ++seq;
    loading = true;
    err = null;
    const params = new URLSearchParams(optIn);
    // With ack_scope the API confirms an alert of a guild only for its exact scope, whatever its
    // kind. Tabs opened before this flag existed send neither for ordinary alerts.
    if (alert) params.set("ack_scope", "1");
    // Personal and operator alerts need no scope.
    if (alert?.scope.startsWith("guild:")) params.set("scope", alert.scope);
    if (!alert && verificationStart !== undefined) params.set("start", String(verificationStart));
    const path = alert
      ? `/api/alerts/${encodeURIComponent(alert.id)}/read`
      : "/api/alerts/read-all";
    const result = await api<{ incomplete?: boolean }>(path + "?" + params.toString(), { method: "POST" });
    if (my !== seq) return;
    if (!result.ok) {
      loading = false;
      err = result.body.error || "Could not mark alerts as read";
      return;
    }
    // A bulk update may skip protected alerts. Reload the server's view.
    await load(cursors, guild, true, result.body.incomplete === true);
  }

  function canMark(a: Alert): boolean {
    return !a.read && (a.can_acknowledge ?? a.kind !== "ticket_category_unconfirmed");
  }

</script>

<div class="space-y-4">
  <div class="flex flex-wrap items-start justify-between gap-3">
    <div>
      <h1 class="text-xl font-semibold">Alerts</h1>
      <p class="text-sm text-muted-foreground">
        Leads, bot health, and server issues that need attention.
      </p>
    </div>
    <div class="flex gap-2">
      <Button
        type="button"
        variant="outline"
        size="sm"
        onclick={() => void load([])}
        disabled={loading}
      >
        Refresh
      </Button>
      <Button
        type="button"
        size="sm"
        variant="secondary"
        disabled={loading || !canMarkAll}
        onclick={() => void acknowledge()}
      >
        <CheckCheck class="h-3.5 w-3.5" />
        Mark all read
      </Button>
    </div>
  </div>

  {#if guilds.length || guild}
    <label class="flex flex-wrap items-center gap-2 text-sm">
      Server
      <select class="min-w-0 max-w-full rounded-md border bg-background px-2 py-1.5"
        value={guild} disabled={loading}
        onchange={(event) => void load([], event.currentTarget.value)}>
        <option value="">All servers</option>
        {#each guilds as id}
          <option value={id}>{id}</option>
        {/each}
      </select>
    </label>
  {/if}
  {#if incomplete}
    <p class="text-sm text-muted-foreground" role="status">
      Some servers could not be verified. Alerts there may still be unread. {canPickServer ? "Refresh to retry or select a server." : "Refresh to retry."}
    </p>
  {/if}
  {#if verificationPending}
    <p class="text-sm text-muted-foreground" role="status">
      {pendingText}
    </p>
  {/if}

  {#if err}
    <p class="text-sm text-destructive" role="alert">{err}</p>
  {/if}

  {#if loading && !alerts.length}
    <p class="text-sm text-muted-foreground">Loading…</p>
  {/if}

  {#if !loading && !err && !verificationPending && !incomplete && !cursors.length && alerts.length === 0}
    <Card>
      <CardContent class="flex flex-col items-center gap-2 py-12 text-center">
        <Bell class="h-8 w-8 text-muted-foreground/50" />
        <p class="text-sm font-medium">No alerts yet</p>
        <p class="max-w-sm text-xs text-muted-foreground">
          New enterprise leads, Missing Access slash-command failures, and low
          server health will show up here.
        </p>
      </CardContent>
    </Card>
  {/if}

  <ul class="space-y-2">
    {#each alerts as a (a.id)}
      <li>
        <Card
          class={cn(
            "transition-colors",
            !a.read && "border-primary/40 bg-primary/5",
          )}
        >
          <CardHeader
            class="flex flex-col items-stretch justify-between gap-3 space-y-0 pb-2 md:flex-row md:items-start"
          >
            <div class="min-w-0 [overflow-wrap:anywhere]">
              <div class="mb-1 flex flex-wrap items-center gap-1.5">
                <Badge variant={sevVariant(a.severity)}>{a.severity}</Badge>
                <Badge variant="default" class="max-w-full whitespace-normal [overflow-wrap:anywhere]">{a.kind}</Badge>
                {#if !a.read}
                  <Badge variant="admin">unread</Badge>
                {/if}
              </div>
              <CardTitle class="text-base">{a.title}</CardTitle>
              {#if a.body}
                <CardDescription class="mt-1">{a.body}</CardDescription>
              {/if}
              <p class="mt-1.5 text-[11px] text-muted-foreground">
                {fmtWhen(a.created_unix)} · {a.scope}
              </p>
            </div>
            <div class="flex min-w-0 flex-col gap-1 md:max-w-[45%] md:shrink-0">
              {#if a.href}
                <a
                  href={a.href.startsWith("/") ? a.href : `/${a.href}`}
                  class={buttonVariants({ size: "sm", variant: "outline" })}
                >
                  Open
                </a>
              {/if}
              {#if canMark(a) || (!a.read && a.can_retry_check)}
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  class="h-auto min-h-8 whitespace-normal py-1.5 text-center [overflow-wrap:anywhere]"
                  disabled={loading}
                  onclick={() => void acknowledge(a)}
                >
                  {a.can_retry_check ? "Verify access and mark read" : "Mark read"}
                </Button>
              {/if}
            </div>
          </CardHeader>
        </Card>
      </li>
    {/each}
  </ul>
  {#if cursors.length || nextCursor}
    <nav aria-label="Alert pages" class="flex flex-wrap items-center justify-between gap-2">
      <Button type="button" size="sm" variant="outline" disabled={loading || !cursors.length}
        onclick={() => void load(cursors.slice(0, -1), guild, true)}>Newer alerts</Button>
      <span class="text-xs text-muted-foreground" aria-live="polite">Page {cursors.length + 1}</span>
      <Button type="button" size="sm" variant="outline" disabled={loading || !nextCursor}
        onclick={() => void load([...cursors, nextCursor])}>Older alerts</Button>
    </nav>
  {/if}
</div>
