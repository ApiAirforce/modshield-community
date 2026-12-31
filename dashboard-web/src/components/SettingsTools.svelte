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
  import { api, jsonMethod } from "@/lib/api";
  import { toast } from "@/lib/toast.svelte";
  import type { ServerEntry } from "@/lib/types";

  type Props = {
    guildId: string;
    serverName: string;
    otherServers: ServerEntry[];
    isDiscord: boolean;
    onConfigChanged: () => void;
  };

  type Template = {
    id: string;
    name: string;
    description?: string;
    sections?: string[];
    created_unix?: number;
  };

  let { guildId, serverName, otherServers, isDiscord, onConfigChanged }: Props =
    $props();

  let cloneFrom = $state("");
  let snapStatus = $state("Loading snapshot status…");
  let busy = $state(false);
  let templates = $state.raw<Template[]>([]);
  let tplName = $state("");
  let applyTpl = $state("");

  let tplSeq = 0;
  let snapSeq = 0;

  async function loadTemplates() {
    const mine = ++tplSeq;
    const r = await api<{ templates?: Template[] }>("/api/templates");
    if (mine !== tplSeq) return;
    if (r.ok) templates = r.body.templates || [];
  }

  async function refreshSnap() {
    if (!isDiscord) return;
    const id = guildId;
    const mine = ++snapSeq;
    const r = await api<{
      exists?: boolean;
      roles?: number;
      channels?: number;
      taken_unix?: number;
    }>(`/api/guilds/${encodeURIComponent(id)}/structure-snapshot`);
    if (mine !== snapSeq) return;
    if (!r.ok) {
      snapStatus = "Could not load snapshot status.";
      return;
    }
    if (!r.body.exists) {
      snapStatus =
        "No snapshot stored yet. Take one now or enable auto_snapshot on Anti-nuke.";
      return;
    }
    const when = r.body.taken_unix
      ? new Date(r.body.taken_unix * 1000).toLocaleString()
      : "?";
    snapStatus = `Last snapshot: ${r.body.roles} roles, ${r.body.channels} channels — ${when}`;
  }

  $effect(() => {
    // Re-run when the target server or platform changes.
    void guildId;
    void isDiscord;
    untrack(() => {
      void refreshSnap();
      void loadTemplates();
    });
  });

  function download(blob: Blob, filename: string) {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = filename;
    a.click();
    URL.revokeObjectURL(a.href);
  }

  async function exportConfig() {
    const r = await api(`/api/guilds/${encodeURIComponent(guildId)}/config/export`);
    if (!r.ok) {
      toast(r.body.error || "export failed", "err");
      return;
    }
    const blob = new Blob([JSON.stringify(r.body, null, 2)], {
      type: "application/json",
    });
    download(blob, `modshield-${guildId}-config.json`);
    toast("Export downloaded", "ok");
  }

  async function importConfig(file: File | null) {
    if (!file) return;
    if (
      !confirm(
        "Import will overwrite matching config sections for this server. Continue?",
      )
    )
      return;
    busy = true;
    try {
      const text = await file.text();
      let body: unknown;
      try {
        body = JSON.parse(text);
      } catch {
        toast("Invalid JSON file", "err");
        return;
      }
      const r = await api<{ applied?: unknown }>(
        `/api/guilds/${encodeURIComponent(guildId)}/config/import`,
        jsonMethod("POST", body),
      );
      if (r.ok) {
        const n = Array.isArray(r.body.applied) ? r.body.applied.length : "ok";
        toast(`Imported ${n} section(s)`, "ok");
        onConfigChanged();
      } else toast(r.body.error || "import failed", "err");
    } finally {
      busy = false;
    }
  }

  async function cloneConfig() {
    if (!cloneFrom) {
      toast("Pick a source server", "err");
      return;
    }
    const src = otherServers.find((s) => s.id === cloneFrom);
    const srcName = src?.name || cloneFrom;
    if (
      !confirm(
        `Clone config from “${srcName}” onto “${serverName}”? Channel/role IDs will need remapping.`,
      )
    )
      return;
    busy = true;
    try {
      const r = await api<{ applied?: unknown[]; errors?: unknown[] }>(
        `/api/guilds/${encodeURIComponent(guildId)}/config/clone`,
        jsonMethod("POST", { from: cloneFrom }),
      );
      if (r.ok) {
        const n = (r.body.applied || []).length;
        const errCount = (r.body.errors || []).length;
        toast(
          `Cloned ${n} section(s)${errCount ? `, ${errCount} error(s)` : ""}`,
          errCount ? "err" : "ok",
        );
        onConfigChanged();
      } else toast(r.body.error || "clone failed", "err");
    } finally {
      busy = false;
    }
  }

  async function takeSnapshot() {
    busy = true;
    try {
      const r = await api<{ roles?: number; channels?: number }>(
        `/api/guilds/${encodeURIComponent(guildId)}/structure-snapshot`,
        jsonMethod("POST", {}),
      );
      if (r.ok) {
        toast(
          `Snapshot saved (${r.body.roles} roles, ${r.body.channels} channels)`,
          "ok",
        );
        await refreshSnap();
      } else toast(r.body.error || "snapshot failed", "err");
    } finally {
      busy = false;
    }
  }

  async function restoreSnapshot() {
    if (
      !confirm(
        "Restore missing roles/channels from the last snapshot? This only recreates missing names.",
      )
    )
      return;
    busy = true;
    try {
      const r = await api(
        `/api/guilds/${encodeURIComponent(guildId)}/structure-snapshot/restore`,
        jsonMethod("POST", {}),
      );
      if (r.ok) {
        toast("Restore finished", "ok");
        await refreshSnap();
      } else toast(r.body.error || "restore failed", "err");
    } finally {
      busy = false;
    }
  }

  function onFile(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    const f = input.files?.[0] || null;
    void importConfig(f);
    input.value = "";
  }

  async function saveTemplate() {
    const name = tplName.trim() || `Template ${new Date().toLocaleDateString()}`;
    busy = true;
    try {
      const r = await api(
        "/api/templates",
        jsonMethod("POST", {
          name,
          from_guild: guildId,
          description: `Saved from ${serverName}`,
        }),
      );
      if (r.ok) {
        toast("Template saved", "ok");
        tplName = "";
        await loadTemplates();
      } else toast(r.body.error || "save failed", "err");
    } finally {
      busy = false;
    }
  }

  async function applyTemplate() {
    if (!applyTpl) {
      toast("Pick a template", "err");
      return;
    }
    if (
      !confirm(
        `Apply this template onto “${serverName}”? Matching sections will be overwritten.`,
      )
    )
      return;
    busy = true;
    try {
      const r = await api(
        `/api/templates/${encodeURIComponent(applyTpl)}/apply`,
        jsonMethod("POST", { guild: guildId }),
      );
      if (r.ok) {
        toast("Template applied", "ok");
        onConfigChanged();
      } else toast(r.body.error || "apply failed", "err");
    } finally {
      busy = false;
    }
  }

  async function deleteTemplate(id: string) {
    if (!confirm("Delete this template?")) return;
    const r = await api(`/api/templates/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
    if (r.ok) {
      toast("Template deleted", "ok");
      await loadTemplates();
    } else toast(r.body.error || "delete failed", "err");
  }
</script>

<div class="space-y-4">
  <Card>
    <CardHeader>
      <CardTitle>Config templates</CardTitle>
      <CardDescription>
        Save this server’s settings as a named template and re-apply them on
        other servers you manage (channel/role IDs still need remapping).
      </CardDescription>
    </CardHeader>
    <CardContent class="space-y-3">
      <div class="flex flex-wrap items-center gap-2">
        <input
          class="flex h-9 max-w-xs rounded-md border border-input bg-background px-3 text-sm"
          placeholder="Template name"
          aria-label="Template name"
          bind:value={tplName}
        />
        <Button
          type="button"
          size="sm"
          disabled={busy}
          onclick={() => void saveTemplate()}
        >
          Save current as template
        </Button>
      </div>
      {#if templates.length}
        <div class="space-y-2">
          <div class="flex flex-wrap items-center gap-2">
            <select
              class="flex h-9 max-w-xs rounded-md border border-input bg-background px-2 text-sm"
              aria-label="Template to apply"
              bind:value={applyTpl}
            >
              <option value="">Apply template…</option>
              {#each templates as t, idx (idx)}
                <option value={t.id}>
                  {t.name}{t.sections?.length
                    ? ` (${t.sections.length} sections)`
                    : ""}
                </option>
              {/each}
            </select>
            <Button
              type="button"
              size="sm"
              variant="secondary"
              disabled={busy || !applyTpl}
              onclick={() => void applyTemplate()}
            >
              Apply to this server
            </Button>
          </div>
          <ul class="space-y-1 text-xs text-muted-foreground">
            {#each templates as t, idx (idx)}
              <li
                class="flex items-center justify-between gap-2 rounded border border-border/60 px-2 py-1.5"
              >
                <span>
                  <strong class="text-foreground">{t.name}</strong>{t.created_unix
                    ? ` · ${new Date(t.created_unix * 1000).toLocaleDateString()}`
                    : ""}
                </span>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onclick={() => void deleteTemplate(t.id)}
                >
                  Delete
                </Button>
              </li>
            {/each}
          </ul>
        </div>
      {:else}
        <p class="text-xs text-muted-foreground">
          No templates yet — save one from a fully configured server.
        </p>
      {/if}
    </CardContent>
  </Card>

  <Card>
    <CardHeader>
      <CardTitle>Config backup &amp; clone</CardTitle>
      <CardDescription>
        Export/import JSON, or clone settings from another server you can
        access. Channel and role IDs are server-specific — re-set them on the
        target after clone.
      </CardDescription>
    </CardHeader>
    <CardContent class="flex flex-col gap-3">
      <div class="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          size="sm"
          disabled={busy}
          onclick={() => void exportConfig()}
        >
          Download export
        </Button>
        <label class="inline-flex cursor-pointer">
          <span
            class="inline-flex h-8 items-center rounded-md border border-input bg-secondary px-3 text-xs font-medium hover:bg-secondary/80"
          >
            Import JSON…
          </span>
          <input
            type="file"
            accept="application/json,.json"
            class="hidden"
            onchange={onFile}
          />
        </label>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-sm text-muted-foreground" id="clone-from-label"
          >Clone from</span
        >
        <select
          class="h-9 min-w-[12rem] rounded-md border border-input bg-background px-2 text-sm"
          aria-labelledby="clone-from-label"
          bind:value={cloneFrom}
          disabled={!otherServers.length || busy}
        >
          <option value="">
            {otherServers.length ? "Select source server…" : "No other servers"}
          </option>
          {#each otherServers as s, idx (idx)}
            <option value={s.id}>
              {s.name}{s.teamName ? ` (${s.teamName})` : ""}
            </option>
          {/each}
        </select>
        <Button
          type="button"
          size="sm"
          disabled={!otherServers.length || busy}
          onclick={() => void cloneConfig()}
        >
          Clone config
        </Button>
      </div>
    </CardContent>
  </Card>

  {#if isDiscord}
    <Card>
      <CardHeader>
        <CardTitle>Structure recovery</CardTitle>
        <CardDescription>
          Snapshot roles and channels for anti-nuke recovery. Enable
          <code class="text-xs">auto_snapshot</code> under Anti-nuke for automatic
          refreshes (~every 6h). Restore only recreates <em>missing</em>
          roles/channels (by name).
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-3">
        <p class="text-sm text-muted-foreground">{snapStatus}</p>
        <div class="flex flex-wrap gap-2">
          <Button
            type="button"
            size="sm"
            disabled={busy}
            onclick={() => void takeSnapshot()}
          >
            Take snapshot now
          </Button>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={busy}
            onclick={() => void restoreSnapshot()}
          >
            Restore missing roles/channels
          </Button>
        </div>
      </CardContent>
    </Card>
  {/if}
</div>
