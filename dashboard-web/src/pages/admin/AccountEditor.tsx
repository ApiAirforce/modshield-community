import { useEffect, useState } from "react";
import { Save, X } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { api, jsonMethod } from "@/lib/api";
import type { AdminAccount } from "@/lib/types";
import { useToast } from "@/lib/toast";

type Props = {
  account: AdminAccount;
  onClose: () => void;
  onSaved: (next: AdminAccount) => void;
};

function secsToDays(s?: number | null): string {
  if (s == null || s <= 0) return "";
  return (s / 86400).toFixed(s % 86400 === 0 ? 0 : 2);
}

export function AccountEditor({ account, onClose, onSaved }: Props) {
  const { toast } = useToast();
  const op = account.operator;
  const [displayName, setDisplayName] = useState(account.display_name || "");
  const [ttlDays, setTtlDays] = useState(secsToDays(op?.session_ttl_secs));
  const [maxSess, setMaxSess] = useState(
    op?.max_sessions != null ? String(op.max_sessions) : "",
  );
  const [blockImp, setBlockImp] = useState(!!op?.block_impersonation);
  const [notes, setNotes] = useState(op?.admin_notes || "");
  const [tags, setTags] = useState((op?.tags || []).join(", "));
  const [label, setLabel] = useState(op?.admin_label || "");
  const [requireRelogin, setRequireRelogin] = useState(!!op?.require_relogin);
  const [killSessions, setKillSessions] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  async function save() {
    setSaving(true);
    // session_ttl_secs: empty → clear override (send 0); value → set days*86400
    let session_ttl_secs: number | undefined;
    if (ttlDays.trim() === "") {
      session_ttl_secs = 0; // clear override
    } else {
      const d = Number(ttlDays);
      if (Number.isFinite(d) && d > 0) {
        session_ttl_secs = Math.round(d * 86400);
      }
    }
    let max_sessions: number | undefined;
    if (maxSess.trim() === "") {
      max_sessions = -1; // clear
    } else {
      const m = Number(maxSess);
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
    setSaving(false);
    if (!r.ok) {
      toast(r.body.error || "Save failed", "err");
      return;
    }
    toast(
      r.body.killed
        ? `Saved · killed ${r.body.killed} session(s)`
        : "Account updated",
      "ok",
    );
    onSaved({
      ...account,
      display_name: r.body.display_name || displayName,
      operator: r.body.operator || account.operator,
      effective_session_ttl_secs: r.body.effective_session_ttl_secs,
      active_sessions: r.body.active_sessions,
    });
    onClose();
  }

  const effDays = secsToDays(account.effective_session_ttl_secs);

  return (
    <div className="fixed inset-0 z-50 flex items-end justify-center sm:items-center sm:p-4">
      <button
        type="button"
        className="absolute inset-0 bg-black/60 backdrop-blur-[2px]"
        aria-label="Close"
        onClick={onClose}
      />
      <div className="relative flex max-h-[min(92vh,720px)] w-full max-w-lg flex-col overflow-hidden rounded-t-2xl border border-border bg-card shadow-2xl sm:rounded-2xl">
        <div className="flex items-start justify-between gap-2 border-b border-border px-5 py-4">
          <div className="min-w-0">
            <h2 className="text-lg font-semibold truncate">
              Customize · {account.display_name || account.id.slice(0, 8)}
            </h2>
            <p className="text-xs text-muted-foreground">
              Effective session TTL: {effDays || "—"}d ·{" "}
              {account.active_sessions ?? 0} active session(s)
            </p>
            <div className="mt-1 flex flex-wrap gap-1">
              {account.is_operator ? (
                <Badge variant="admin">operator</Badge>
              ) : null}
              {account.disabled ? <Badge variant="warn">disabled</Badge> : null}
              {(op?.tags || []).map((t) => (
                <Badge key={t} variant="default">
                  {t}
                </Badge>
              ))}
            </div>
          </div>
          <Button type="button" variant="ghost" size="icon" onClick={onClose}>
            <X className="h-4 w-4" />
          </Button>
        </div>

        <div className="flex-1 space-y-3 overflow-y-auto px-5 py-4">
          <div className="space-y-1.5">
            <Label>Display name</Label>
            <Input
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
            />
          </div>
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label>Session TTL override (days)</Label>
              <Input
                type="number"
                min={0}
                step="any"
                placeholder="global default"
                value={ttlDays}
                onChange={(e) => setTtlDays(e.target.value)}
              />
              <p className="text-[10px] text-muted-foreground">
                Empty = use global. Clears override when blank.
              </p>
            </div>
            <div className="space-y-1.5">
              <Label>Max sessions override</Label>
              <Input
                type="number"
                min={0}
                placeholder="global default"
                value={maxSess}
                onChange={(e) => setMaxSess(e.target.value)}
              />
              <p className="text-[10px] text-muted-foreground">
                Empty = global. 0 = unlimited for this user.
              </p>
            </div>
          </div>
          <div className="space-y-1.5">
            <Label>Admin label</Label>
            <Input
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              placeholder="e.g. VIP, Partner"
            />
          </div>
          <div className="space-y-1.5">
            <Label>Tags (comma-separated)</Label>
            <Input
              value={tags}
              onChange={(e) => setTags(e.target.value)}
              placeholder="vip, trial, abuse"
            />
          </div>
          <div className="space-y-1.5">
            <Label>Admin notes</Label>
            <Textarea
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              rows={3}
              placeholder="Internal notes — never shown to the user"
            />
          </div>
          <label className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="h-4 w-4 rounded border-border"
              checked={blockImp}
              onChange={(e) => setBlockImp(e.target.checked)}
            />
            Block impersonation
          </label>
          <label className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="h-4 w-4 rounded border-border"
              checked={requireRelogin}
              onChange={(e) => setRequireRelogin(e.target.checked)}
            />
            Force re-login (kill sessions + flag)
          </label>
          <label className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="h-4 w-4 rounded border-border"
              checked={killSessions}
              onChange={(e) => setKillSessions(e.target.checked)}
            />
            Kill all sessions on save
          </label>
        </div>

        <div className="flex justify-end gap-2 border-t border-border px-5 py-3">
          <Button type="button" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" onClick={() => void save()} disabled={saving}>
            <Save className="h-3.5 w-3.5" />
            {saving ? "Saving…" : "Save"}
          </Button>
        </div>
      </div>
    </div>
  );
}
