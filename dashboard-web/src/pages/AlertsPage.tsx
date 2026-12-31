import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Bell, CheckCheck } from "lucide-react";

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
};

function fmtWhen(u: number): string {
  try {
    return new Date(u * 1000).toLocaleString();
  } catch {
    return "—";
  }
}

function sevVariant(
  s: string,
): "default" | "warn" | "admin" | "premium" {
  if (s === "critical") return "warn";
  if (s === "warn") return "premium";
  return "default";
}

export function AlertsPage() {
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setErr(null);
    const r = await api<{ alerts?: Alert[] }>("/api/alerts?limit=100");
    setLoading(false);
    if (!r.ok) {
      setErr(r.body.error || "Failed to load alerts");
      return;
    }
    setAlerts(r.body.alerts || []);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  async function markRead(id: string) {
    await api(`/api/alerts/${encodeURIComponent(id)}/read`, {
      method: "POST",
    });
    setAlerts((list) =>
      list.map((a) => (a.id === id ? { ...a, read: true } : a)),
    );
  }

  async function markAll() {
    await api("/api/alerts/read-all", { method: "POST" });
    setAlerts((list) => list.map((a) => ({ ...a, read: true })));
  }

  const unread = alerts.filter((a) => !a.read).length;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold">Alerts</h1>
          <p className="text-sm text-muted-foreground">
            Leads, bot health, and server issues that need attention.
          </p>
        </div>
        <div className="flex gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void load()}
            disabled={loading}
          >
            Refresh
          </Button>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={!unread}
            onClick={() => void markAll()}
          >
            <CheckCheck className="h-3.5 w-3.5" />
            Mark all read
          </Button>
        </div>
      </div>

      {err ? <p className="text-sm text-destructive">{err}</p> : null}

      {loading && !alerts.length ? (
        <p className="text-sm text-muted-foreground">Loading…</p>
      ) : null}

      {!loading && alerts.length === 0 ? (
        <Card>
          <CardContent className="flex flex-col items-center gap-2 py-12 text-center">
            <Bell className="h-8 w-8 text-muted-foreground/50" />
            <p className="text-sm font-medium">No alerts yet</p>
            <p className="max-w-sm text-xs text-muted-foreground">
              New enterprise leads, Missing Access slash-command failures, and
              low server health will show up here.
            </p>
          </CardContent>
        </Card>
      ) : null}

      <ul className="space-y-2">
        {alerts.map((a) => (
          <li key={a.id}>
            <Card
              className={cn(
                "transition-colors",
                !a.read && "border-primary/40 bg-primary/5",
              )}
            >
              <CardHeader className="flex flex-row items-start justify-between gap-2 space-y-0 pb-2">
                <div className="min-w-0">
                  <div className="mb-1 flex flex-wrap items-center gap-1.5">
                    <Badge variant={sevVariant(a.severity)}>{a.severity}</Badge>
                    <Badge variant="default">{a.kind}</Badge>
                    {!a.read ? (
                      <Badge variant="admin">unread</Badge>
                    ) : null}
                  </div>
                  <CardTitle className="text-base">{a.title}</CardTitle>
                  {a.body ? (
                    <CardDescription className="mt-1">{a.body}</CardDescription>
                  ) : null}
                  <p className="mt-1.5 text-[11px] text-muted-foreground">
                    {fmtWhen(a.created_unix)} · {a.scope}
                  </p>
                </div>
                <div className="flex shrink-0 flex-col gap-1">
                  {a.href ? (
                    <Button asChild size="sm" variant="outline">
                      <Link to={a.href.startsWith("/") ? a.href : `/${a.href}`}>
                        Open
                      </Link>
                    </Button>
                  ) : null}
                  {!a.read ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      onClick={() => void markRead(a.id)}
                    >
                      Mark read
                    </Button>
                  ) : null}
                </div>
              </CardHeader>
            </Card>
          </li>
        ))}
      </ul>
    </div>
  );
}
