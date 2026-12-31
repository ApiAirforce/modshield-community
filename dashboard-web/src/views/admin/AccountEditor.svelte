<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { Save, X } from "@lucide/svelte";

  import { Badge, Button, Input, Label, Textarea } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import type { AdminAccount } from "@/lib/types";
  import { toast } from "@/lib/toast.svelte";

  type Props = {
    account: AdminAccount;
    onClose: () => void;
    onSaved: (next: AdminAccount) => void;
  };

  let { account, onClose, onSaved }: Props = $props();

  function secsToDays(s?: number | null): string {
    if (s == null || s <= 0) return "";
    return (s / 86400).toFixed(s % 86400 === 0 ? 0 : 2);
  }

  // Initial form values are snapshotted from the account at mount (parent remounts per account).
  const init = untrack(() => {
    const op = account.operator;
    return {
      displayName: account.display_name || "",
      ttlDays: secsToDays(op?.session_ttl_secs),
      maxSess: op?.max_sessions != null ? String(op.max_sessions) : "",
      blockImp: !!op?.block_impersonation,
      notes: op?.admin_notes || "",
      tags: (op?.tags || []).join(", "),
      label: op?.admin_label || "",
      requireRelogin: !!op?.require_relogin,
    };
  });
  let displayName = $state(init.displayName);
  let ttlDays = $state<string | number | null>(init.ttlDays);
  let maxSess = $state<string | number | null>(init.maxSess);
  let blockImp = $state(init.blockImp);
  let notes = $state(init.notes);
  let tags = $state(init.tags);
  let label = $state(init.label);
  let requireRelogin = $state(init.requireRelogin);
  let killSessions = $state(false);
  let saving = $state(false);

  const effDays = $derived(secsToDays(account.effective_session_ttl_secs));

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  /** Number inputs bound via bind:value may yield number | null; normalize to string. */
  function str(v: unknown): string {
    return v == null ? "" : String(v);
  }

  async function save() {
    saving = true;
    const ttlRaw = str(ttlDays).trim();
    const maxRaw = str(maxSess).trim();
    // session_ttl_secs: empty -> clear override (send 0); value -> set days*86400
    let session_ttl_secs: number | undefined;
    if (ttlRaw === "") {
      session_ttl_secs = 0;
    } else {
      const d = Number(ttlRaw);
      if (Number.isFinite(d) && d > 0) session_ttl_secs = Math.round(d * 86400);
    }
    let max_sessions: number | undefined;
    if (maxRaw === "") {
      max_sessions = -1;
    } else {
      const m = Number(maxRaw);
      if (Number.isFinite(m) && m >= 0) max_sessions = Math.round(m);
    }

    const body: Record<string, unknown> = {
      display_name: displayName,
      block_impersonation: blockImp,
      admin_notes: notes,
      tags: tags
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean),
      admin_label: label,
      require_relogin: requireRelogin,
      kill_sessions: killSessions || requireRelogin,
    };
    if (session_ttl_secs !== undefined) body.session_ttl_secs = session_ttl_secs;
    if (max_sessions !== undefined) body.max_sessions = max_sessions;

    const r = await api<{
      operator?: AdminAccount["operator"];
      display_name?: string;
      effective_session_ttl_secs?: number;
      effective_max_sessions?: number;
      active_sessions?: number;
      killed?: number;
      error?: string;
    }>(`/api/admin/accounts/${encodeURIComponent(account.id)}`, jsonMethod("PATCH", body));
    saving = false;
    if (!r.ok) {
      toast(r.body.error || "Save failed", "err");
      return;
    }
    toast(r.body.killed ? `Saved · killed ${r.body.killed} session(s)` : "Account updated", "ok");
    onSaved({
      ...account,
      display_name: r.body.display_name || displayName,
      operator: r.body.operator || account.operator,
      effective_session_ttl_secs: r.body.effective_session_ttl_secs,
      active_sessions: r.body.active_sessions,
    });
    onClose();
  }
</script>

<div class="fixed inset-0 z-50 flex items-end justify-center sm:items-center sm:p-4">
  <button
    type="button"
    class="absolute inset-0 bg-black/60 backdrop-blur-[2px]"
    aria-label="Close"
    onclick={onClose}
  ></button>
  <div
    class="relative flex max-h-[min(92vh,720px)] w-full max-w-lg flex-col overflow-hidden rounded-t-2xl border border-border bg-card shadow-2xl sm:rounded-2xl"
  >
    <div class="flex items-start justify-between gap-2 border-b border-border px-5 py-4">
      <div class="min-w-0">
        <h2 class="truncate text-lg font-semibold">
          Customize · {account.display_name || account.id.slice(0, 8)}
        </h2>
        <p class="text-xs text-muted-foreground">
          Effective session TTL: {effDays || "—"}d · {account.active_sessions ?? 0} active session(s)
        </p>
        <div class="mt-1 flex flex-wrap gap-1">
          {#if account.is_operator}
            <Badge variant="admin">operator</Badge>
          {/if}
          {#if account.disabled}
            <Badge variant="warn">disabled</Badge>
          {/if}
          {#each account.operator?.tags || [] as t (t)}
            <Badge variant="default">{t}</Badge>
          {/each}
        </div>
      </div>
      <Button type="button" variant="ghost" size="icon" aria-label="Close" onclick={onClose}>
        <X class="h-4 w-4" />
      </Button>
    </div>

    <div class="flex-1 space-y-3 overflow-y-auto px-5 py-4">
      <div class="space-y-1.5">
        <Label for="acc-display-name">Display name</Label>
        <Input id="acc-display-name" bind:value={displayName} />
      </div>
      <div class="grid grid-cols-2 gap-3">
        <div class="space-y-1.5">
          <Label for="acc-ttl">Session TTL override (days)</Label>
          <Input
            id="acc-ttl"
            type="number"
            min={0}
            step="any"
            placeholder="global default"
            bind:value={ttlDays}
          />
          <p class="text-[10px] text-muted-foreground">
            Empty = use global. Clears override when blank.
          </p>
        </div>
        <div class="space-y-1.5">
          <Label for="acc-max-sess">Max sessions override</Label>
          <Input
            id="acc-max-sess"
            type="number"
            min={0}
            placeholder="global default"
            bind:value={maxSess}
          />
          <p class="text-[10px] text-muted-foreground">
            Empty = global. 0 = unlimited for this user.
          </p>
        </div>
      </div>
      <div class="space-y-1.5">
        <Label for="acc-label">Admin label</Label>
        <Input id="acc-label" bind:value={label} placeholder="e.g. VIP, Partner" />
      </div>
      <div class="space-y-1.5">
        <Label for="acc-tags">Tags (comma-separated)</Label>
        <Input id="acc-tags" bind:value={tags} placeholder="vip, trial, abuse" />
      </div>
      <div class="space-y-1.5">
        <Label for="acc-notes">Admin notes</Label>
        <Textarea
          id="acc-notes"
          bind:value={notes}
          rows={3}
          placeholder="Internal notes — never shown to the user"
        />
      </div>
      <label class="flex items-center gap-2 text-sm">
        <input type="checkbox" class="h-4 w-4 rounded border-border" bind:checked={blockImp} />
        Block impersonation
      </label>
      <label class="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          class="h-4 w-4 rounded border-border"
          bind:checked={requireRelogin}
        />
        Force re-login (kill sessions + flag)
      </label>
      <label class="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          class="h-4 w-4 rounded border-border"
          bind:checked={killSessions}
        />
        Kill all sessions on save
      </label>
    </div>

    <div class="flex justify-end gap-2 border-t border-border px-5 py-3">
      <Button type="button" variant="ghost" onclick={onClose}>Cancel</Button>
      <Button type="button" onclick={() => void save()} disabled={saving}>
        <Save class="h-3.5 w-3.5" />
        {saving ? "Saving…" : "Save"}
      </Button>
    </div>
  </div>
</div>
