import { useCallback, useEffect, useState } from "react";
import { Save, Shield } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { api, jsonMethod } from "@/lib/api";
import { useToast } from "@/lib/toast";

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

function daysToSecs(d: string): number {
  const n = Number(d);
  if (!Number.isFinite(n) || n <= 0) return 0;
  return Math.round(n * 86400);
}

function secsToHours(s: number): string {
  return (s / 3600).toFixed(s % 3600 === 0 ? 0 : 1);
}

function hoursToSecs(h: string): number {
  const n = Number(h);
  if (!Number.isFinite(n) || n <= 0) return 0;
  return Math.round(n * 3600);
}

export function AdminSettings() {
  const { toast } = useToast();
  const [s, setS] = useState<Settings | null>(null);
  const [ttlDays, setTtlDays] = useState("14");
  const [slideHours, setSlideHours] = useState("48");
  const [refreshHours, setRefreshHours] = useState("6");
  const [maxSess, setMaxSess] = useState("20");
  const [enforce, setEnforce] = useState(true);
  const [notes, setNotes] = useState("");
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    const r = await api<Settings>("/api/admin/settings");
    if (!r.ok) {
      toast(r.body.error || "Failed to load settings", "err");
      return;
    }
    setS(r.body);
    setTtlDays(secsToDays(r.body.session_ttl_secs));
    setSlideHours(secsToHours(r.body.session_slide_remaining_secs));
    setRefreshHours(secsToHours(r.body.session_guild_refresh_secs));
    setMaxSess(String(r.body.max_sessions_per_account));
    setEnforce(!!r.body.enforce_max_sessions);
    setNotes(r.body.notes || "");
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  async function save() {
    setSaving(true);
    const body = {
      session_ttl_secs: daysToSecs(ttlDays) || undefined,
      session_slide_remaining_secs: hoursToSecs(slideHours) || undefined,
      session_guild_refresh_secs: hoursToSecs(refreshHours) || undefined,
      max_sessions_per_account: Math.max(0, Math.round(Number(maxSess) || 0)),
      enforce_max_sessions: enforce,
      notes,
    };
    const r = await api("/api/admin/settings", jsonMethod("PUT", body));
    setSaving(false);
    if (!r.ok) {
      toast(r.body.error || "Save failed", "err");
      return;
    }
    toast("Operator settings saved", "ok");
    await load();
  }

  function resetDefaults() {
    if (!s?.defaults) return;
    setTtlDays(secsToDays(s.defaults.session_ttl_secs));
    setSlideHours(secsToHours(s.defaults.session_slide_remaining_secs));
    setRefreshHours(secsToHours(s.defaults.session_guild_refresh_secs));
    setMaxSess(String(s.defaults.max_sessions_per_account));
    setEnforce(true);
  }

  if (!s) {
    return <p className="text-sm text-muted-foreground">Loading settings…</p>;
  }

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader>
          <div className="flex items-center gap-2">
            <Shield className="h-4 w-4 text-primary" />
            <CardTitle>Session policy</CardTitle>
          </div>
          <CardDescription>
            Global defaults for every account. Per-user overrides live under
            Accounts → Customize. Survives deploys (stored in redb).
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4 sm:grid-cols-2">
          <div className="space-y-1.5">
            <Label htmlFor="ttl">Session lifetime (days)</Label>
            <Input
              id="ttl"
              type="number"
              min={0.01}
              step="any"
              value={ttlDays}
              onChange={(e) => setTtlDays(e.target.value)}
            />
            <p className="text-[11px] text-muted-foreground">
              Cookie + server session. Min{" "}
              {secsToHours(s.limits?.session_ttl_min_secs || 900)}h · max{" "}
              {secsToDays(s.limits?.session_ttl_max_secs || 31_536_000)}d.
              Current: {secsToDays(s.session_ttl_secs)}d (
              {s.session_ttl_secs.toLocaleString()}s).
            </p>
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="slide">Slide renew when under (hours left)</Label>
            <Input
              id="slide"
              type="number"
              min={0.1}
              step="any"
              value={slideHours}
              onChange={(e) => setSlideHours(e.target.value)}
            />
            <p className="text-[11px] text-muted-foreground">
              Active users get their TTL refreshed when remaining time drops
              below this threshold.
            </p>
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="refresh">Guild list refresh (hours)</Label>
            <Input
              id="refresh"
              type="number"
              min={0.1}
              step="any"
              value={refreshHours}
              onChange={(e) => setRefreshHours(e.target.value)}
            />
            <p className="text-[11px] text-muted-foreground">
              How often platform-admin Discord/Telegram guilds are rebuilt on
              /api/me.
            </p>
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="maxs">Max concurrent sessions / account</Label>
            <Input
              id="maxs"
              type="number"
              min={0}
              max={200}
              value={maxSess}
              onChange={(e) => setMaxSess(e.target.value)}
            />
            <p className="text-[11px] text-muted-foreground">
              0 = unlimited. Oldest sessions are dropped when over the cap.
            </p>
          </div>
          <label className="flex items-center gap-2 text-sm sm:col-span-2">
            <input
              type="checkbox"
              className="h-4 w-4 rounded border-border"
              checked={enforce}
              onChange={(e) => setEnforce(e.target.checked)}
            />
            Enforce max sessions on login
          </label>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Operator notes</CardTitle>
          <CardDescription>
            Internal memo for this instance (not shown to customers).
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Textarea
            value={notes}
            onChange={(e) => setNotes(e.target.value)}
            rows={4}
            placeholder="e.g. staging flags, VIP customers, known issues…"
          />
        </CardContent>
      </Card>

      <div className="flex flex-wrap gap-2">
        <Button type="button" onClick={() => void save()} disabled={saving}>
          <Save className="h-3.5 w-3.5" />
          {saving ? "Saving…" : "Save settings"}
        </Button>
        <Button type="button" variant="outline" onClick={resetDefaults}>
          Reset form to defaults
        </Button>
        <Button type="button" variant="ghost" onClick={() => void load()}>
          Reload
        </Button>
      </div>
    </div>
  );
}
