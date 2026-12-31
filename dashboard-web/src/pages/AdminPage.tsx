import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  Building2,
  Inbox,
  Server,
  Settings2,
  Shield,
  Users,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { api, jsonMethod } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";
import type { AdminAccount } from "@/lib/types";
import { cn } from "@/lib/utils";
import { AccountEditor } from "@/pages/admin/AccountEditor";
import { AdminDashboard } from "@/pages/admin/AdminDashboard";
import { AdminSettings } from "@/pages/admin/AdminSettings";
import { AdminLeads } from "@/pages/AdminLeads";

type Tab =
  | "overview"
  | "leads"
  | "accounts"
  | "teams"
  | "servers"
  | "settings";

const TABS: {
  id: Tab;
  label: string;
  icon: typeof Shield;
}[] = [
  { id: "overview", label: "Overview", icon: Shield },
  { id: "leads", label: "Leads", icon: Inbox },
  { id: "accounts", label: "Accounts", icon: Users },
  { id: "teams", label: "Teams", icon: Building2 },
  { id: "servers", label: "Servers", icon: Server },
  { id: "settings", label: "Settings", icon: Settings2 },
];

export function AdminPage() {
  const { me, refresh } = useAuth();
  const { toast } = useToast();
  const nav = useNavigate();
  const [tab, setTab] = useState<Tab>("overview");
  const [accounts, setAccounts] = useState<AdminAccount[]>([]);
  const [teams, setTeams] = useState<
    {
      id: string;
      name: string;
      owner_name?: string;
      members: number;
      servers: number;
      created_unix?: number;
    }[]
  >([]);
  const [servers, setServers] = useState<
    {
      guild: string;
      name?: string;
      platform?: string;
      team_name?: string;
      claimed_unix?: number;
    }[]
  >([]);
  const [editAccount, setEditAccount] = useState<AdminAccount | null>(null);

  useEffect(() => {
    if (!me?.user.is_operator) return;
    void (async () => {
      if (tab === "accounts") {
        const r = await api<AdminAccount[]>("/api/admin/accounts");
        if (r.ok && Array.isArray(r.body)) setAccounts(r.body);
      } else if (tab === "teams") {
        const r = await api<typeof teams>("/api/admin/teams");
        if (r.ok && Array.isArray(r.body)) setTeams(r.body);
      } else if (tab === "servers") {
        const r = await api<typeof servers>("/api/admin/servers");
        if (r.ok && Array.isArray(r.body)) setServers(r.body);
      }
    })();
  }, [tab, me]);

  if (!me?.user.is_operator) {
    return (
      <Card className="max-w-lg">
        <CardHeader>
          <CardTitle>Operator access required</CardTitle>
          <CardDescription>
            This area is only available to instance operators (
            <code className="text-xs">owner_ids</code> in config).
          </CardDescription>
        </CardHeader>
      </Card>
    );
  }

  async function impersonate(id: string, name: string) {
    if (!confirm(`Impersonate ${name}?`)) return;
    const r = await api(
      `/api/admin/accounts/${encodeURIComponent(id)}/impersonate`,
      { method: "POST" },
    );
    if (!r.ok) {
      toast(r.body.error || "failed", "err");
      return;
    }
    toast(`Viewing as ${r.body.target_name || name}`, "ok");
    await refresh();
    nav("/");
  }

  return (
    <div className="space-y-5">
      {/* Header */}
      <div className="relative overflow-hidden rounded-2xl border border-border bg-gradient-to-br from-primary/15 via-card to-card px-5 py-5 sm:px-6">
        <div className="pointer-events-none absolute -right-8 -top-10 h-40 w-40 rounded-full bg-primary/20 blur-3xl" />
        <div className="relative flex flex-wrap items-start justify-between gap-3">
          <div>
            <div className="mb-1.5 inline-flex items-center gap-1.5 rounded-full border border-primary/30 bg-primary/10 px-2.5 py-0.5 text-[11px] font-semibold uppercase tracking-wide text-primary">
              <Shield className="h-3 w-3" />
              Operator
            </div>
            <h1 className="text-2xl font-semibold tracking-tight">
              Instance control
            </h1>
            <p className="mt-1 max-w-xl text-sm text-muted-foreground">
              Analytics widgets, leads inbox, accounts, teams and servers across
              the whole hosted instance.
            </p>
          </div>
        </div>

        {/* Tabs */}
        <div className="relative mt-5 flex flex-wrap gap-1 rounded-xl border border-border/80 bg-background/50 p-1 backdrop-blur">
          {TABS.map((t) => {
            const Icon = t.icon;
            const active = tab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => setTab(t.id)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-lg px-3 py-2 text-sm font-medium transition-colors",
                  active
                    ? "bg-card text-foreground shadow-sm ring-1 ring-border"
                    : "text-muted-foreground hover:bg-secondary/80 hover:text-foreground",
                )}
              >
                <Icon className="h-3.5 w-3.5" />
                {t.label}
              </button>
            );
          })}
        </div>
      </div>

      {tab === "overview" ? <AdminDashboard /> : null}
      {tab === "leads" ? <AdminLeads /> : null}
      {tab === "settings" ? <AdminSettings /> : null}

      {tab === "accounts" ? (
        <Card>
          <CardHeader>
            <CardTitle>Accounts</CardTitle>
            <CardDescription>
              Customize session TTL, tags and notes per user. Impersonate,
              kill sessions, or disable access.
            </CardDescription>
          </CardHeader>
          <CardContent className="overflow-x-auto p-0">
            <table className="w-full text-sm">
              <thead>
                <tr className="border-y border-border bg-secondary/40 text-left text-xs uppercase tracking-wide text-muted-foreground">
                  <th className="px-5 py-2.5 font-medium">Account</th>
                  <th className="px-3 py-2.5 font-medium">Session</th>
                  <th className="px-3 py-2.5 font-medium">Teams</th>
                  <th className="px-5 py-2.5 font-medium text-right">Actions</th>
                </tr>
              </thead>
              <tbody>
                {accounts.length === 0 ? (
                  <tr>
                    <td
                      colSpan={4}
                      className="px-5 py-8 text-center text-muted-foreground"
                    >
                      No accounts loaded.
                    </td>
                  </tr>
                ) : (
                  accounts.map((a) => (
                    <tr
                      key={a.id}
                      className="border-b border-border/50 last:border-0 hover:bg-secondary/20"
                    >
                      <td className="px-5 py-3">
                        <div className="font-medium">
                          {a.display_name || a.id}
                          {a.operator?.admin_label ? (
                            <Badge className="ml-1.5" variant="premium">
                              {a.operator.admin_label}
                            </Badge>
                          ) : null}
                          {a.is_operator ? (
                            <Badge className="ml-1.5" variant="admin">
                              operator
                            </Badge>
                          ) : null}
                          {a.disabled ? (
                            <Badge className="ml-1.5" variant="warn">
                              disabled
                            </Badge>
                          ) : null}
                          {a.operator?.block_impersonation ? (
                            <Badge className="ml-1.5" variant="default">
                              no-impersonate
                            </Badge>
                          ) : null}
                        </div>
                        {a.email ? (
                          <div className="text-xs text-muted-foreground">
                            {a.email}
                          </div>
                        ) : null}
                        {(a.operator?.tags || []).length ? (
                          <div className="mt-0.5 flex flex-wrap gap-1">
                            {a.operator!.tags!.map((t) => (
                              <span
                                key={t}
                                className="rounded bg-secondary px-1 text-[10px] text-muted-foreground"
                              >
                                {t}
                              </span>
                            ))}
                          </div>
                        ) : null}
                      </td>
                      <td className="px-3 py-3 text-xs tabular-nums text-muted-foreground">
                        <div>
                          {a.effective_session_ttl_secs
                            ? `${(a.effective_session_ttl_secs / 86400).toFixed(
                                a.effective_session_ttl_secs % 86400 === 0
                                  ? 0
                                  : 1,
                              )}d`
                            : "—"}{" "}
                          TTL
                          {a.operator?.session_ttl_secs ? (
                            <span className="text-primary"> · override</span>
                          ) : null}
                        </div>
                        <div>{a.active_sessions ?? 0} sessions</div>
                      </td>
                      <td className="max-w-[14rem] px-3 py-3 text-xs text-muted-foreground">
                        {a.teams.map((t) => `${t.name} (${t.role})`).join(", ") ||
                          "—"}
                      </td>
                      <td className="space-x-1 px-5 py-3 text-right">
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => setEditAccount(a)}
                        >
                          Customize
                        </Button>
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={async () => {
                            const r = await api(
                              `/api/admin/accounts/${encodeURIComponent(a.id)}/kill-sessions`,
                              { method: "POST" },
                            );
                            if (r.ok)
                              toast(`Killed ${r.body.killed} session(s)`, "ok");
                            else toast(r.body.error || "failed", "err");
                          }}
                        >
                          Kill sessions
                        </Button>
                        {!a.is_operator ? (
                          <Button
                            variant="outline"
                            size="sm"
                            type="button"
                            onClick={async () => {
                              const r = await api(
                                `/api/admin/accounts/${encodeURIComponent(a.id)}/disabled`,
                                jsonMethod("PUT", { disabled: !a.disabled }),
                              );
                              if (r.ok) {
                                setAccounts((list) =>
                                  list.map((x) =>
                                    x.id === a.id
                                      ? { ...x, disabled: !a.disabled }
                                      : x,
                                  ),
                                );
                              } else toast(r.body.error || "failed", "err");
                            }}
                          >
                            {a.disabled ? "Enable" : "Disable"}
                          </Button>
                        ) : null}
                        {!a.is_operator &&
                        !a.disabled &&
                        !a.operator?.block_impersonation &&
                        a.id !== me.user.id &&
                        !me.impersonation ? (
                          <Button
                            variant="outline"
                            size="sm"
                            type="button"
                            onClick={() =>
                              void impersonate(a.id, a.display_name || a.id)
                            }
                          >
                            Impersonate
                          </Button>
                        ) : null}
                      </td>
                    </tr>
                  ))
                )}
              </tbody>
            </table>
          </CardContent>
        </Card>
      ) : null}

      {editAccount ? (
        <AccountEditor
          account={editAccount}
          onClose={() => setEditAccount(null)}
          onSaved={(next) => {
            setAccounts((list) =>
              list.map((x) => (x.id === next.id ? { ...x, ...next } : x)),
            );
          }}
        />
      ) : null}

      {tab === "teams" ? (
        <Card>
          <CardHeader>
            <CardTitle>Teams</CardTitle>
            <CardDescription>
              Instance-wide team list. Force-delete is irreversible.
            </CardDescription>
          </CardHeader>
          <CardContent className="overflow-x-auto p-0">
            <table className="w-full text-sm">
              <thead>
                <tr className="border-y border-border bg-secondary/40 text-left text-xs uppercase tracking-wide text-muted-foreground">
                  <th className="px-5 py-2.5 font-medium">Team</th>
                  <th className="px-3 py-2.5 font-medium">Owner</th>
                  <th className="px-3 py-2.5 font-medium">Members</th>
                  <th className="px-3 py-2.5 font-medium">Servers</th>
                  <th className="px-5 py-2.5" />
                </tr>
              </thead>
              <tbody>
                {teams.map((t) => (
                  <tr
                    key={t.id}
                    className="border-b border-border/50 last:border-0 hover:bg-secondary/20"
                  >
                    <td className="px-5 py-3 font-medium">{t.name}</td>
                    <td className="px-3 py-3 text-muted-foreground">
                      {t.owner_name}
                    </td>
                    <td className="px-3 py-3 tabular-nums">{t.members}</td>
                    <td className="px-3 py-3 tabular-nums">{t.servers}</td>
                    <td className="px-5 py-3 text-right">
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onClick={async () => {
                          if (!confirm("Force-delete this team?")) return;
                          const r = await api(
                            `/api/admin/teams/${encodeURIComponent(t.id)}`,
                            { method: "DELETE" },
                          );
                          if (r.ok) {
                            await refresh();
                            setTeams((list) =>
                              list.filter((x) => x.id !== t.id),
                            );
                          } else toast(r.body.error || "failed", "err");
                        }}
                      >
                        Delete
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </CardContent>
        </Card>
      ) : null}

      {tab === "servers" ? (
        <Card>
          <CardHeader>
            <CardTitle>Servers</CardTitle>
            <CardDescription>
              Every claimed guild / chat on this instance.
            </CardDescription>
          </CardHeader>
          <CardContent className="overflow-x-auto p-0">
            <table className="w-full text-sm">
              <thead>
                <tr className="border-y border-border bg-secondary/40 text-left text-xs uppercase tracking-wide text-muted-foreground">
                  <th className="px-5 py-2.5 font-medium">Server</th>
                  <th className="px-3 py-2.5 font-medium">Platform</th>
                  <th className="px-5 py-2.5 font-medium">Team</th>
                </tr>
              </thead>
              <tbody>
                {servers.map((s) => (
                  <tr
                    key={s.guild}
                    className="border-b border-border/50 last:border-0 hover:bg-secondary/20"
                  >
                    <td className="px-5 py-3 font-medium">
                      {s.name || s.guild}
                    </td>
                    <td className="px-3 py-3 capitalize text-muted-foreground">
                      {s.platform || "—"}
                    </td>
                    <td className="px-5 py-3">{s.team_name || "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}
