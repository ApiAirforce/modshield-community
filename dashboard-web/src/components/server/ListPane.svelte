<script lang="ts" module>
  export type ListKind = "cases" | "tickets" | "strikes" | "jails";
</script>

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
    Input,
    Label,
    Textarea,
  } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { prettifyKey } from "@/lib/sections";
  import { toast } from "@/lib/toast.svelte";
  import { cn } from "@/lib/utils";

  type Row = Record<string, unknown>;

  let {
    guildId,
    kind,
    canModerate,
  }: { guildId: string; kind: ListKind; canModerate: boolean } = $props();

  let rows = $state.raw<Row[]>([]);
  let statusFilter = $state("all");
  let openId = $state<number | null>(null);
  let notes = $state("");
  let status = $state("open");
  let assignee = $state("");
  let seq = 0;

  async function load() {
    const mine = ++seq;
    const r = await api<Row[]>(
      `/api/guilds/${encodeURIComponent(guildId)}/${kind}?limit=200`,
    );
    if (mine !== seq) return;
    rows = r.ok && Array.isArray(r.body) ? r.body : [];
  }

  $effect(() => {
    void guildId;
    void kind;
    untrack(() => void load());
  });

  const cols = $derived(
    kind === "cases"
      ? ["id", "user_id", "action", "status", "reason", "created_unix"]
      : kind === "tickets"
        ? [
            "id",
            "opener_id",
            "status",
            "label",
            "priority",
            "assignee_id",
            "channel_id",
            "created_unix",
          ]
        : kind === "strikes"
          ? ["discord_user_id", "count", "last_reason", "last_strike_unix"]
          : [
              "discord_user_id",
              "reason",
              "jailed_by",
              "jailed_at_unix",
              "expires_at_unix",
            ],
  );

  const filters = $derived(
    kind === "cases"
      ? ["all", "open", "reviewing", "closed"]
      : kind === "tickets"
        ? ["all", "open", "claimed", "waiting", "closed"]
        : [],
  );

  function fmt(h: string, v: unknown) {
    if (v == null || v === "") return "—";
    if (typeof v === "number" && /unix$|_at$/.test(h)) {
      return new Date(v * 1000).toLocaleString();
    }
    return String(v);
  }

  function statusVariant(s: string) {
    return s === "closed"
      ? "default"
      : s === "reviewing" || s === "claimed"
        ? "premium"
        : s === "waiting"
          ? "moderator"
          : "warn";
  }

  const workflowKind = $derived(kind === "cases" || kind === "tickets");
  const visible = $derived(
    workflowKind && statusFilter !== "all"
      ? rows.filter((r) => String(r.status || "open") === statusFilter)
      : rows,
  );

  function openWorkflow(row: Row) {
    openId = Number(row.id);
    notes = String(row.notes || "");
    status = String(row.status || "open");
    assignee = String(row.assignee_id || "");
  }

  function closeWorkflow() {
    openId = null;
  }

  async function saveWorkflow() {
    if (openId == null) return;
    const path =
      kind === "tickets"
        ? `/api/guilds/${encodeURIComponent(guildId)}/tickets/${openId}`
        : `/api/guilds/${encodeURIComponent(guildId)}/cases/${openId}`;
    const r = await api(
      path,
      jsonMethod("PATCH", {
        status,
        notes,
        assignee_id: assignee,
      }),
    );
    if (r.ok) {
      toast(kind === "tickets" ? "Ticket updated" : "Case updated", "ok");
      openId = null;
      await load();
    } else toast(r.body.error || "failed", "err");
  }

  async function forgive(uid: string) {
    if (!confirm(`Clear link-filter strikes for ${uid}?`)) return;
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/strikes/${encodeURIComponent(uid)}`,
      { method: "DELETE" },
    );
    if (r.ok) {
      toast("Strikes cleared", "ok");
      await load();
    } else toast(r.body.error || "failed", "err");
  }

  async function unjail(uid: string) {
    if (!confirm(`Unjail user ${uid}?`)) return;
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/jails/${encodeURIComponent(uid)}/unjail`,
      jsonMethod("POST", {}),
    );
    if (r.ok) {
      toast("Unjailed", "ok");
      await load();
    } else toast(r.body.error || "failed", "err");
  }

  async function exportCasesCsv() {
    try {
      const res = await fetch(
        `/api/guilds/${encodeURIComponent(guildId)}/cases/export`,
        { credentials: "include" },
      );
      if (!res.ok) {
        toast("Export failed", "err");
        return;
      }
      const blob = await res.blob();
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `modshield-cases-${guildId}.csv`;
      a.click();
      URL.revokeObjectURL(a.href);
      toast("CSV downloaded", "ok");
    } catch {
      toast("Export failed", "err");
    }
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && openId != null) closeWorkflow();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<Card>
  <CardHeader>
    <CardTitle class="capitalize">{kind}</CardTitle>
    {#if kind === "cases"}
      <CardDescription class="flex flex-wrap items-center justify-between gap-2">
        <span>
          Workflow: open → reviewing → closed. Add staff notes without posting
          to Discord.
        </span>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onclick={() => void exportCasesCsv()}
        >
          Export CSV
        </Button>
      </CardDescription>
    {:else if kind === "tickets"}
      <CardDescription>
        Discord support tickets. Claim and set status here; conversation stays
        in the Discord channel. Closing with <code>!close</code> marks the ticket
        closed.
      </CardDescription>
    {:else if kind === "strikes"}
      <CardDescription>
        Forgive clears link-filter strikes (same as /strikes reset).
      </CardDescription>
    {:else if kind === "jails"}
      <CardDescription>
        Unjail restores snapshotted roles (same as /unjail).
      </CardDescription>
    {/if}
    {#if filters.length}
      <div class="mt-2 flex flex-wrap gap-1.5" role="group" aria-label="Status filter">
        {#each filters as s (s)}
          <button
            type="button"
            aria-pressed={statusFilter === s}
            onclick={() => (statusFilter = s)}
            class={cn(
              "rounded-full border px-2.5 py-0.5 text-xs capitalize",
              statusFilter === s
                ? "border-primary bg-primary/15 text-primary"
                : "border-border text-muted-foreground",
            )}
          >
            {s}
          </button>
        {/each}
      </div>
    {/if}
  </CardHeader>
  <CardContent class="overflow-x-auto">
    {#if visible.length === 0}
      <p class="text-sm text-muted-foreground">No {kind} recorded.</p>
    {:else}
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b border-border text-left text-muted-foreground">
            {#each cols as c (c)}
              <th class="py-2 pr-2">{prettifyKey(c)}</th>
            {/each}
            {#if canModerate || workflowKind}
              <th class="py-2"><span class="sr-only">Actions</span></th>
            {/if}
          </tr>
        </thead>
        <tbody>
          {#each visible as r, i (i)}
            {const uid = $derived(String(r.discord_user_id || r.user_id || r.opener_id || ""))}
            <tr class="border-b border-border/50">
              {#each cols as c (c)}
                <td class="py-2 pr-2 align-top">
                  {#if c === "status"}
                    <Badge variant={statusVariant(String(r.status))}>
                      {String(r.status || "open")}
                    </Badge>
                  {:else}
                    {fmt(c, r[c])}
                  {/if}
                </td>
              {/each}
              {#if workflowKind}
                <td class="py-2 text-right">
                  <Button
                    variant="outline"
                    size="sm"
                    type="button"
                    onclick={() => openWorkflow(r)}
                  >
                    {canModerate ? "Edit" : "View"}
                  </Button>
                </td>
              {/if}
              {#if canModerate && kind === "strikes" && uid}
                <td class="py-2 text-right">
                  <Button
                    variant="outline"
                    size="sm"
                    type="button"
                    onclick={() => void forgive(uid)}
                  >
                    Forgive
                  </Button>
                </td>
              {/if}
              {#if canModerate && kind === "jails" && uid}
                <td class="py-2 text-right">
                  <Button
                    variant="outline"
                    size="sm"
                    type="button"
                    onclick={() => void unjail(uid)}
                  >
                    Unjail
                  </Button>
                </td>
              {/if}
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}

    {#if openId != null && workflowKind}
      <div class="fixed inset-0 z-50 flex items-end justify-center sm:items-center sm:p-4">
        <button
          type="button"
          class="absolute inset-0 bg-black/60"
          aria-label="Close"
          onclick={closeWorkflow}
        ></button>
        <div
          class="relative w-full max-w-md rounded-t-2xl border border-border bg-card p-5 shadow-xl sm:rounded-2xl"
          role="dialog"
          aria-modal="true"
          aria-labelledby="workflow-dialog-title"
        >
          <h3 id="workflow-dialog-title" class="text-base font-semibold">
            {kind === "tickets" ? "Ticket" : "Case"} #{openId}
          </h3>
          <p class="mt-0.5 text-xs text-muted-foreground">
            Staff workflow fields — not posted to Discord.
          </p>
          <div class="mt-3 space-y-3">
            <div class="space-y-1">
              <Label for="workflow-status">Status</Label>
              <select
                id="workflow-status"
                class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
                bind:value={status}
                disabled={!canModerate}
              >
                {#if kind === "tickets"}
                  <option value="open">Open</option>
                  <option value="claimed">Claimed</option>
                  <option value="waiting">Waiting</option>
                  <option value="closed">Closed</option>
                {:else}
                  <option value="open">Open</option>
                  <option value="reviewing">Reviewing</option>
                  <option value="closed">Closed</option>
                {/if}
              </select>
            </div>
            <div class="space-y-1">
              <Label for="workflow-assignee">Assignee (optional id)</Label>
              <Input
                id="workflow-assignee"
                bind:value={assignee}
                disabled={!canModerate}
                placeholder="staff account or discord id"
              />
            </div>
            <div class="space-y-1">
              <Label for="workflow-notes">Notes</Label>
              <Textarea
                id="workflow-notes"
                bind:value={notes}
                disabled={!canModerate}
                rows={4}
                placeholder="Internal staff notes…"
              />
            </div>
          </div>
          <div class="mt-4 flex justify-end gap-2">
            <Button type="button" variant="ghost" onclick={closeWorkflow}>
              Close
            </Button>
            {#if canModerate}
              <Button type="button" onclick={() => void saveWorkflow()}>
                Save
              </Button>
            {/if}
          </div>
        </div>
      </div>
    {/if}
  </CardContent>
</Card>
