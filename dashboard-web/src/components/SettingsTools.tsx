import { useCallback, useEffect, useState, type ChangeEvent } from "react";

import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { api, jsonMethod } from "@/lib/api";
import { useToast } from "@/lib/toast";
import type { ServerEntry } from "@/lib/types";

type Props = {
  guildId: string;
  serverName: string;
  otherServers: ServerEntry[];
  isDiscord: boolean;
  onConfigChanged: () => void;
};

export function SettingsTools({
  guildId,
  serverName,
  otherServers,
  isDiscord,
  onConfigChanged,
}: Props) {
  const { toast } = useToast();
  const [cloneFrom, setCloneFrom] = useState("");
  const [snapStatus, setSnapStatus] = useState("Loading snapshot status…");
  const [busy, setBusy] = useState(false);
  const [templates, setTemplates] = useState<
    {
      id: string;
      name: string;
      description?: string;
      sections?: string[];
      created_unix?: number;
    }[]
  >([]);
  const [tplName, setTplName] = useState("");
  const [applyTpl, setApplyTpl] = useState("");

  const loadTemplates = useCallback(async () => {
    const r = await api<{ templates?: typeof templates }>("/api/templates");
    if (r.ok) setTemplates(r.body.templates || []);
  }, []);

  const refreshSnap = useCallback(async () => {
    if (!isDiscord) return;
    const r = await api<{
      exists?: boolean;
      roles?: number;
      channels?: number;
      taken_unix?: number;
    }>(`/api/guilds/${encodeURIComponent(guildId)}/structure-snapshot`);
    if (!r.ok) {
      setSnapStatus("Could not load snapshot status.");
      return;
    }
    if (!r.body.exists) {
      setSnapStatus(
        "No snapshot stored yet. Take one now or enable auto_snapshot on Anti-nuke.",
      );
      return;
    }
    const when = r.body.taken_unix
      ? new Date(r.body.taken_unix * 1000).toLocaleString()
      : "?";
    setSnapStatus(
      `Last snapshot: ${r.body.roles} roles, ${r.body.channels} channels — ${when}`,
    );
  }, [guildId, isDiscord]);

  useEffect(() => {
    void refreshSnap();
    void loadTemplates();
  }, [refreshSnap, loadTemplates]);

  async function exportConfig() {
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/config/export`,
    );
    if (!r.ok) {
      toast(r.body.error || "export failed", "err");
      return;
    }
    const blob = new Blob([JSON.stringify(r.body, null, 2)], {
      type: "application/json",
    });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = `modshield-${guildId}-config.json`;
    a.click();
    URL.revokeObjectURL(a.href);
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
    setBusy(true);
    try {
      const text = await file.text();
      let body: unknown;
      try {
        body = JSON.parse(text);
      } catch {
        toast("Invalid JSON file", "err");
        return;
      }
      const r = await api(
        `/api/guilds/${encodeURIComponent(guildId)}/config/import`,
        jsonMethod("POST", body),
      );
      if (r.ok) {
        const n = Array.isArray(r.body.applied)
          ? r.body.applied.length
          : "ok";
        toast(`Imported ${n} section(s)`, "ok");
        onConfigChanged();
      } else toast(r.body.error || "import failed", "err");
    } finally {
      setBusy(false);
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
    setBusy(true);
    try {
      const r = await api<{ applied?: unknown[]; errors?: unknown[] }>(
        `/api/guilds/${encodeURIComponent(guildId)}/config/clone`,
        jsonMethod("POST", { from: cloneFrom }),
      );
      if (r.ok) {
        const n = (r.body.applied || []).length;
        const err = (r.body.errors || []).length;
        toast(
          `Cloned ${n} section(s)${err ? `, ${err} error(s)` : ""}`,
          err ? "err" : "ok",
        );
        onConfigChanged();
      } else toast(r.body.error || "clone failed", "err");
    } finally {
      setBusy(false);
    }
  }

  async function takeSnapshot() {
    setBusy(true);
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
      setBusy(false);
    }
  }

  async function restoreSnapshot() {
    if (
      !confirm(
        "Restore missing roles/channels from the last snapshot? This only recreates missing names.",
      )
    )
      return;
    setBusy(true);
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
      setBusy(false);
    }
  }

  function onFile(e: ChangeEvent<HTMLInputElement>) {
    const f = e.target.files?.[0] || null;
    void importConfig(f);
    e.target.value = "";
  }

  async function saveTemplate() {
    const name = tplName.trim() || `Template ${new Date().toLocaleDateString()}`;
    setBusy(true);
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
        setTplName("");
        await loadTemplates();
      } else toast(r.body.error || "save failed", "err");
    } finally {
      setBusy(false);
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
    setBusy(true);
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
      setBusy(false);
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

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle>Config templates</CardTitle>
          <CardDescription>
            Save this server’s settings as a named template and re-apply them on
            other servers you manage (channel/role IDs still need remapping).
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <input
              className="flex h-9 max-w-xs rounded-md border border-input bg-background px-3 text-sm"
              placeholder="Template name"
              value={tplName}
              onChange={(e) => setTplName(e.target.value)}
            />
            <Button
              type="button"
              size="sm"
              disabled={busy}
              onClick={() => void saveTemplate()}
            >
              Save current as template
            </Button>
          </div>
          {templates.length ? (
            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-2">
                <select
                  className="flex h-9 max-w-xs rounded-md border border-input bg-background px-2 text-sm"
                  value={applyTpl}
                  onChange={(e) => setApplyTpl(e.target.value)}
                >
                  <option value="">Apply template…</option>
                  {templates.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.name}
                      {t.sections?.length ? ` (${t.sections.length} sections)` : ""}
                    </option>
                  ))}
                </select>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={busy || !applyTpl}
                  onClick={() => void applyTemplate()}
                >
                  Apply to this server
                </Button>
              </div>
              <ul className="space-y-1 text-xs text-muted-foreground">
                {templates.map((t) => (
                  <li
                    key={t.id}
                    className="flex items-center justify-between gap-2 rounded border border-border/60 px-2 py-1.5"
                  >
                    <span>
                      <strong className="text-foreground">{t.name}</strong>
                      {t.created_unix
                        ? ` · ${new Date(t.created_unix * 1000).toLocaleDateString()}`
                        : ""}
                    </span>
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      onClick={() => void deleteTemplate(t.id)}
                    >
                      Delete
                    </Button>
                  </li>
                ))}
              </ul>
            </div>
          ) : (
            <p className="text-xs text-muted-foreground">
              No templates yet — save one from a fully configured server.
            </p>
          )}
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
        <CardContent className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="sm"
              disabled={busy}
              onClick={() => void exportConfig()}
            >
              Download export
            </Button>
            <label className="inline-flex cursor-pointer">
              <span className="inline-flex h-8 items-center rounded-md border border-input bg-secondary px-3 text-xs font-medium hover:bg-secondary/80">
                Import JSON…
              </span>
              <input
                type="file"
                accept="application/json,.json"
                className="hidden"
                onChange={onFile}
              />
            </label>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-sm text-muted-foreground">Clone from</span>
            <select
              className="h-9 min-w-[12rem] rounded-md border border-input bg-background px-2 text-sm"
              value={cloneFrom}
              disabled={!otherServers.length || busy}
              onChange={(e) => setCloneFrom(e.target.value)}
            >
              <option value="">
                {otherServers.length
                  ? "Select source server…"
                  : "No other servers"}
              </option>
              {otherServers.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                  {s.teamName ? ` (${s.teamName})` : ""}
                </option>
              ))}
            </select>
            <Button
              type="button"
              size="sm"
              disabled={!otherServers.length || busy}
              onClick={() => void cloneConfig()}
            >
              Clone config
            </Button>
          </div>
        </CardContent>
      </Card>

      {isDiscord ? (
        <Card>
          <CardHeader>
            <CardTitle>Structure recovery</CardTitle>
            <CardDescription>
              Snapshot roles and channels for anti-nuke recovery. Enable{" "}
              <code className="text-xs">auto_snapshot</code> under Anti-nuke for
              automatic refreshes (~every 6h). Restore only recreates{" "}
              <em>missing</em> roles/channels (by name).
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <p className="text-sm text-muted-foreground">{snapStatus}</p>
            <div className="flex flex-wrap gap-2">
              <Button
                type="button"
                size="sm"
                disabled={busy}
                onClick={() => void takeSnapshot()}
              >
                Take snapshot now
              </Button>
              <Button
                type="button"
                size="sm"
                variant="secondary"
                disabled={busy}
                onClick={() => void restoreSnapshot()}
              >
                Restore missing roles/channels
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}
