import { useCallback, useEffect, useState } from "react";
import { Activity, AlertTriangle, CheckCircle2 } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { api } from "@/lib/api";
import { cn } from "@/lib/utils";

type Issue = {
  id?: string;
  severity?: string;
  title?: string;
  body?: string;
};

type Health = {
  score: number;
  grade: string;
  slash_ok?: boolean | null;
  cases_7d?: number;
  active_strikes?: number;
  issues?: Issue[];
  onboarding?: { percent?: number; done?: number; total?: number };
};

export function ServerHealth({ guildId }: { guildId: string }) {
  const [h, setH] = useState<Health | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const load = useCallback(async () => {
    setErr(null);
    const r = await api<Health>(
      `/api/guilds/${encodeURIComponent(guildId)}/health`,
    );
    if (!r.ok) {
      setErr(r.body.error || "Failed to load health");
      return;
    }
    setH(r.body);
  }, [guildId]);

  useEffect(() => {
    void load();
  }, [load]);

  if (err) return <p className="text-sm text-destructive">{err}</p>;
  if (!h) return <p className="text-sm text-muted-foreground">Loading health…</p>;

  const gradeColor =
    h.grade === "A" || h.grade === "B"
      ? "text-emerald-400"
      : h.grade === "C"
        ? "text-amber-400"
        : "text-red-400";

  const ring =
    h.score >= 75
      ? "border-emerald-500/40"
      : h.score >= 50
        ? "border-amber-500/40"
        : "border-red-500/40";

  return (
    <div className="space-y-4">
      <Card className={cn("border", ring)}>
        <CardHeader className="flex flex-row items-center justify-between gap-3">
          <div>
            <CardTitle className="flex items-center gap-2">
              <Activity className="h-4 w-4 text-primary" />
              Server health
            </CardTitle>
            <CardDescription>
              Onboarding, slash-command access, and recent moderation load.
            </CardDescription>
          </div>
          <Button type="button" variant="outline" size="sm" onClick={() => void load()}>
            Refresh
          </Button>
        </CardHeader>
        <CardContent className="flex flex-wrap items-center gap-6">
          <div className="text-center">
            <div className={cn("text-5xl font-bold tabular-nums", gradeColor)}>
              {h.grade}
            </div>
            <div className="text-sm text-muted-foreground">{h.score}/100</div>
          </div>
          <div className="grid grid-cols-2 gap-3 text-sm sm:grid-cols-3">
            <Stat
              label="Setup"
              value={`${h.onboarding?.percent ?? 0}%`}
              ok={(h.onboarding?.percent ?? 0) >= 70}
            />
            <Stat
              label="Slash cmds"
              value={
                h.slash_ok === true
                  ? "OK"
                  : h.slash_ok === false
                    ? "Missing Access"
                    : "Unknown"
              }
              ok={h.slash_ok !== false}
            />
            <Stat
              label="Cases (7d)"
              value={String(h.cases_7d ?? 0)}
              ok={(h.cases_7d ?? 0) < 50}
            />
            <Stat
              label="Strikes"
              value={String(h.active_strikes ?? 0)}
              ok={(h.active_strikes ?? 0) < 100}
            />
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle className="text-base">Issues & next steps</CardTitle>
          <CardDescription>
            {(h.issues || []).length
              ? `${h.issues!.length} item(s) to review`
              : "Looking good — no open issues."}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-2">
          {(h.issues || []).length === 0 ? (
            <div className="flex items-center gap-2 text-sm text-emerald-400">
              <CheckCircle2 className="h-4 w-4" />
              All checks passed for this probe.
            </div>
          ) : (
            (h.issues || []).map((it, i) => (
              <div
                key={i}
                className="flex gap-2 rounded-lg border border-border bg-secondary/30 p-3"
              >
                <AlertTriangle
                  className={cn(
                    "mt-0.5 h-4 w-4 shrink-0",
                    it.severity === "critical"
                      ? "text-red-400"
                      : it.severity === "warn"
                        ? "text-amber-400"
                        : "text-muted-foreground",
                  )}
                />
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5 text-sm font-medium">
                    {String(it.title || it.id || "Issue")}
                    {it.severity ? (
                      <Badge variant="default">{it.severity}</Badge>
                    ) : null}
                  </div>
                  {it.body ? (
                    <p className="mt-0.5 text-xs text-muted-foreground">
                      {String(it.body)}
                    </p>
                  ) : null}
                </div>
              </div>
            ))
          )}
        </CardContent>
      </Card>
    </div>
  );
}

function Stat({
  label,
  value,
  ok,
}: {
  label: string;
  value: string;
  ok: boolean;
}) {
  return (
    <div className="rounded-lg border border-border bg-secondary/30 px-3 py-2">
      <div className="text-[11px] uppercase tracking-wide text-muted-foreground">
        {label}
      </div>
      <div
        className={cn(
          "mt-0.5 font-semibold tabular-nums",
          ok ? "text-foreground" : "text-amber-400",
        )}
      >
        {value}
      </div>
    </div>
  );
}
