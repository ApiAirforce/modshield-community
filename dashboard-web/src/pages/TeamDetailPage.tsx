import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";

import { Badge, roleBadgeVariant } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { api, jsonMethod, jsonPost } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";
import type { ApiKeyRow, TeamDetail, TeamInvite } from "@/lib/types";

export function TeamDetailPage() {
  const { tid = "" } = useParams();
  const { me, refresh } = useAuth();
  const { toast } = useToast();
  const nav = useNavigate();
  const [team, setTeam] = useState<TeamDetail | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [rename, setRename] = useState("");
  const [description, setDescription] = useState("");
  const [settingsBusy, setSettingsBusy] = useState(false);
  const [invRole, setInvRole] = useState("viewer");
  const [invEmail, setInvEmail] = useState("");
  const [invites, setInvites] = useState<TeamInvite[]>([]);
  const [keys, setKeys] = useState<ApiKeyRow[]>([]);
  const [keyLabel, setKeyLabel] = useState("");
  const [keyWrite, setKeyWrite] = useState(false);
  const [newKeySecret, setNewKeySecret] = useState<string | null>(null);
  const [claimId, setClaimId] = useState("");

  const load = useCallback(async () => {
    const r = await api<TeamDetail>(`/api/teams/${encodeURIComponent(tid)}`);
    if (!r.ok) {
      setErr(r.body.error || "failed to load team");
      setTeam(null);
      return;
    }
    setTeam(r.body);
    setRename(r.body.name);
    setDescription(r.body.description || "");
    setErr(null);
    if (r.body.role === "owner") {
      const inv = await api<TeamInvite[]>(
        `/api/teams/${encodeURIComponent(tid)}/invites`,
      );
      setInvites(inv.ok && Array.isArray(inv.body) ? inv.body : []);
    }
    if (r.body.role === "owner" || r.body.role === "admin") {
      const k = await api<ApiKeyRow[]>(
        `/api/teams/${encodeURIComponent(tid)}/keys`,
      );
      setKeys(k.ok && Array.isArray(k.body) ? k.body : []);
    }
  }, [tid]);

  useEffect(() => {
    void load();
  }, [load]);

  if (err) {
    return (
      <div className="space-y-2">
        <Link to="/teams" className="text-sm text-muted-foreground hover:underline">
          ← Teams
        </Link>
        <p className="text-destructive">{err}</p>
      </div>
    );
  }
  if (!team) {
    return <p className="text-muted-foreground">Loading…</p>;
  }

  const isOwner = team.role === "owner";
  const canEdit = isOwner || team.role === "admin";
  const unclaimed = (me?.unclaimed || []).filter(
    (g) => canEdit && !team.guilds.some((tg) => tg.id === g.id),
  );

  async function onSaveSettings(e?: FormEvent) {
    e?.preventDefault();
    setSettingsBusy(true);
    try {
      const r = await api(
        `/api/teams/${encodeURIComponent(tid)}`,
        jsonMethod("PATCH", {
          name: rename.trim(),
          description: description.trim(),
        }),
      );
      if (r.ok) {
        toast("Team settings saved", "ok");
        await load();
        await refresh();
      } else toast(r.body.error || "could not save settings", "err");
    } finally {
      setSettingsBusy(false);
    }
  }

  async function claim() {
    const guild = claimId || unclaimed[0]?.id;
    if (!guild) return;
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/guilds`,
      jsonPost({ guild }),
    );
    if (r.ok) {
      toast("Claimed", "ok");
      await refresh();
      await load();
    } else toast(r.body.error || "claim failed", "err");
  }

  async function unclaim(gid: string) {
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/guilds/${encodeURIComponent(gid)}`,
      { method: "DELETE" },
    );
    if (r.ok) {
      toast("Released", "ok");
      await refresh();
      await load();
    } else toast(r.body.error || "release failed", "err");
  }

  async function changeRole(aid: string, role: string) {
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/members/${encodeURIComponent(aid)}`,
      jsonMethod("PATCH", { role }),
    );
    if (!r.ok) {
      toast(r.body.error || "could not change role", "err");
      await load();
    }
  }

  async function removeMember(aid: string, self: boolean) {
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/members/${encodeURIComponent(aid)}`,
      { method: "DELETE" },
    );
    if (!r.ok) {
      toast(r.body.error || "could not remove", "err");
      return;
    }
    if (self) {
      await refresh();
      nav("/teams");
    } else await load();
  }

  async function transfer(aid: string) {
    if (!confirm("Transfer ownership? You'll become an admin.")) return;
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/transfer`,
      jsonPost({ account_id: aid }),
    );
    if (r.ok) {
      toast("Ownership transferred", "ok");
      await refresh();
      await load();
    } else toast(r.body.error || "transfer failed", "err");
  }

  async function impersonate(aid: string, label: string) {
    if (
      !confirm(
        `View the dashboard as ${label}?\n\nYou keep their permissions until you stop.`,
      )
    )
      return;
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/members/${encodeURIComponent(aid)}/impersonate`,
      { method: "POST" },
    );
    if (!r.ok) {
      toast(r.body.error || "impersonation failed", "err");
      return;
    }
    toast(`Now viewing as ${r.body.target_name || label}`, "ok");
    await refresh();
    nav("/");
  }

  async function createInvite(e: FormEvent) {
    e.preventDefault();
    const body: Record<string, string> = { role: invRole };
    if (invEmail.trim()) body.email = invEmail.trim();
    const r = await api(
      `/api/teams/${encodeURIComponent(tid)}/invites`,
      jsonPost(body),
    );
    if (r.ok) {
      toast("Invite created", "ok");
      setInvEmail("");
      await load();
    } else toast(r.body.error || "could not create invite", "err");
  }

  async function createKey(e: FormEvent) {
    e.preventDefault();
    const r = await api<{ id: string; secret?: string; token?: string }>(
      `/api/teams/${encodeURIComponent(tid)}/keys`,
      jsonPost({ label: keyLabel.trim(), write: keyWrite }),
    );
    if (!r.ok) {
      toast(r.body.error || "could not create key", "err");
      return;
    }
    const secret =
      (r.body as { secret?: string; token?: string; key?: string }).secret ||
      (r.body as { token?: string }).token ||
      (r.body as { key?: string }).key ||
      "";
    setNewKeySecret(secret || JSON.stringify(r.body));
    setKeyLabel("");
    setKeyWrite(false);
    toast("API key created — copy it now", "ok");
    await load();
  }

  async function deleteTeam() {
    if (
      !confirm(
        "Delete team? Releases claimed servers (moderation settings stay) and removes members.",
      )
    )
      return;
    const r = await api(`/api/teams/${encodeURIComponent(tid)}`, {
      method: "DELETE",
    });
    if (r.ok) {
      await refresh();
      nav("/teams");
    } else toast(r.body.error || "delete failed", "err");
  }

  return (
    <div className="space-y-4">
      <p className="text-sm">
        <Link to="/teams" className="text-muted-foreground hover:underline">
          ← Teams
        </Link>
      </p>
      <div className="space-y-1">
        <h1 className="flex flex-wrap items-center gap-2 text-xl font-semibold">
          {team.name}
          <Badge variant={roleBadgeVariant(team.role)}>{team.role}</Badge>
        </h1>
        {team.description?.trim() ? (
          <p className="max-w-2xl text-sm text-muted-foreground">
            {team.description}
          </p>
        ) : null}
      </div>

      {isOwner ? (
        <Card>
          <CardHeader>
            <CardTitle>Team settings</CardTitle>
            <CardDescription>
              Rename the team or set a short description. Only the owner can
              change this.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <form
              className="flex max-w-lg flex-col gap-3"
              onSubmit={(e) => void onSaveSettings(e)}
            >
              <div className="space-y-1.5">
                <label className="text-xs font-medium text-muted-foreground" htmlFor="team-rename">
                  Name
                </label>
                <Input
                  id="team-rename"
                  value={rename}
                  onChange={(e) => setRename(e.target.value)}
                  maxLength={80}
                  required
                />
              </div>
              <div className="space-y-1.5">
                <label
                  className="text-xs font-medium text-muted-foreground"
                  htmlFor="team-description"
                >
                  Description
                </label>
                <Textarea
                  id="team-description"
                  value={description}
                  onChange={(e) => setDescription(e.target.value)}
                  maxLength={280}
                  rows={3}
                  placeholder="Optional — shown on the teams list"
                />
                <p className="text-[11px] text-muted-foreground">
                  {description.length}/280
                </p>
              </div>
              <div>
                <Button type="submit" size="sm" disabled={settingsBusy}>
                  Save settings
                </Button>
              </div>
            </form>
          </CardContent>
        </Card>
      ) : null}

      <Card>
        <CardHeader>
          <CardTitle>Servers</CardTitle>
        </CardHeader>
        <CardContent className="space-y-2">
          {team.guilds.length === 0 ? (
            <p className="text-sm text-muted-foreground">No servers claimed yet.</p>
          ) : (
            team.guilds.map((g) => (
              <div
                key={g.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2 text-sm"
              >
                <Link
                  to={`/servers/${encodeURIComponent(g.id)}`}
                  className="text-primary hover:underline"
                >
                  {g.name}
                </Link>
                {canEdit ? (
                  <Button
                    variant="outline"
                    size="sm"
                    type="button"
                    onClick={() => void unclaim(g.id)}
                  >
                    Release
                  </Button>
                ) : null}
              </div>
            ))
          )}
          {canEdit && unclaimed.length > 0 ? (
            <div className="flex flex-wrap gap-2 pt-2">
              <select
                className="h-9 rounded-md border border-input bg-background px-2 text-sm"
                value={claimId || unclaimed[0].id}
                onChange={(e) => setClaimId(e.target.value)}
              >
                {unclaimed.map((g) => (
                  <option key={g.id} value={g.id}>
                    {g.name}
                  </option>
                ))}
              </select>
              <Button type="button" size="sm" onClick={() => void claim()}>
                Claim into team
              </Button>
            </div>
          ) : canEdit ? (
            <p className="text-sm text-muted-foreground">
              No unclaimed servers you administer.
            </p>
          ) : null}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Members</CardTitle>
        </CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-border text-left text-muted-foreground">
                <th className="py-2 pr-2">Member</th>
                <th className="py-2 pr-2">Role</th>
                <th className="py-2" />
              </tr>
            </thead>
            <tbody>
              {team.members.map((m) => (
                <tr key={m.account_id} className="border-b border-border/60">
                  <td className="py-2 pr-2">
                    {m.display_name || m.account_id}
                    {m.is_you ? (
                      <Badge className="ml-1" variant="default">
                        you
                      </Badge>
                    ) : null}
                  </td>
                  <td className="py-2 pr-2">
                    {m.role === "owner" ? (
                      <Badge variant="owner">owner</Badge>
                    ) : isOwner ? (
                      <select
                        className="h-8 rounded-md border border-input bg-background px-2 text-sm"
                        value={m.role}
                        onChange={(e) =>
                          void changeRole(m.account_id, e.target.value)
                        }
                      >
                        <option value="admin">admin</option>
                        <option value="moderator">moderator</option>
                        <option value="viewer">viewer</option>
                      </select>
                    ) : (
                      <Badge variant={roleBadgeVariant(m.role)}>{m.role}</Badge>
                    )}
                  </td>
                  <td className="py-2 text-right">
                    {isOwner && m.role !== "owner" ? (
                      <span className="inline-flex flex-wrap justify-end gap-1">
                        {!m.is_you && !me?.impersonation ? (
                          <Button
                            variant="outline"
                            size="sm"
                            type="button"
                            onClick={() =>
                              void impersonate(
                                m.account_id,
                                m.display_name || m.account_id,
                              )
                            }
                          >
                            View as
                          </Button>
                        ) : null}
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => void transfer(m.account_id)}
                        >
                          Make owner
                        </Button>
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => void removeMember(m.account_id, false)}
                        >
                          Remove
                        </Button>
                      </span>
                    ) : m.is_you && m.role !== "owner" ? (
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onClick={() => void removeMember(m.account_id, true)}
                      >
                        Leave
                      </Button>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>

      {isOwner ? (
        <Card>
          <CardHeader>
            <CardTitle>Invites</CardTitle>
            <CardDescription>
              Single-use links. Optional email pin.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <form
              className="flex flex-wrap gap-2"
              onSubmit={(e) => void createInvite(e)}
            >
              <select
                className="h-9 rounded-md border border-input bg-background px-2 text-sm"
                value={invRole}
                onChange={(e) => setInvRole(e.target.value)}
              >
                <option value="viewer">Viewer (read-only)</option>
                <option value="moderator">
                  Moderator (strikes/jails)
                </option>
                <option value="admin">Admin (can edit settings)</option>
              </select>
              <Input
                className="max-w-xs"
                type="email"
                placeholder="Pin to email (optional)"
                value={invEmail}
                onChange={(e) => setInvEmail(e.target.value)}
              />
              <Button type="submit" size="sm">
                Create invite
              </Button>
            </form>
            {invites.length === 0 ? (
              <p className="text-sm text-muted-foreground">No pending invites.</p>
            ) : (
              invites.map((i) => {
                const url = `${window.location.origin}/?invite=${i.token}`;
                return (
                  <div
                    key={i.token}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2 text-sm"
                  >
                    <span>
                      <Badge variant={roleBadgeVariant(i.role)}>{i.role}</Badge>
                      {i.email ? ` · ${i.email}` : ""}{" "}
                      <code className="break-all text-xs">{url}</code>
                    </span>
                    <span className="flex gap-1">
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onClick={() => {
                          void navigator.clipboard?.writeText(url);
                          toast("Invite link copied", "ok");
                        }}
                      >
                        Copy
                      </Button>
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onClick={async () => {
                          const r = await api(
                            `/api/teams/${encodeURIComponent(tid)}/invites/${encodeURIComponent(i.token)}`,
                            { method: "DELETE" },
                          );
                          if (r.ok) await load();
                          else toast(r.body.error || "revoke failed", "err");
                        }}
                      >
                        Revoke
                      </Button>
                    </span>
                  </div>
                );
              })
            )}
          </CardContent>
        </Card>
      ) : null}

      {canEdit ? (
        <Card>
          <CardHeader>
            <CardTitle>API keys</CardTitle>
            <CardDescription>
              Scoped to this team&apos;s claimed servers. Secret shown once.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <form
              className="flex flex-wrap items-center gap-2"
              onSubmit={(e) => void createKey(e)}
            >
              <Input
                className="max-w-xs"
                placeholder="Label (e.g. CI)"
                maxLength={80}
                value={keyLabel}
                onChange={(e) => setKeyLabel(e.target.value)}
              />
              <label className="flex items-center gap-1.5 text-sm text-muted-foreground">
                <input
                  type="checkbox"
                  checked={keyWrite}
                  onChange={(e) => setKeyWrite(e.target.checked)}
                />
                allow writes
              </label>
              <Button type="submit" size="sm">
                Create key
              </Button>
            </form>
            {newKeySecret ? (
              <div className="rounded-md border border-primary bg-primary/10 p-3 text-sm">
                <p className="mb-1 font-medium">Copy this secret now</p>
                <code className="break-all text-xs">{newKeySecret}</code>
              </div>
            ) : null}
            {keys.map((k) => (
              <div
                key={k.id}
                className="flex items-center justify-between rounded-md border border-border px-3 py-2 text-sm"
              >
                <span>
                  {k.label || k.id}{" "}
                  <span className="text-muted-foreground">
                    {k.write || (k.scopes || []).includes("write")
                      ? "· write"
                      : "· read"}
                  </span>
                </span>
                <Button
                  variant="outline"
                  size="sm"
                  type="button"
                  onClick={async () => {
                    if (!confirm("Revoke this key?")) return;
                    const r = await api(
                      `/api/teams/${encodeURIComponent(tid)}/keys/${encodeURIComponent(k.id)}`,
                      { method: "DELETE" },
                    );
                    if (r.ok) {
                      toast("Revoked", "ok");
                      await load();
                    } else toast(r.body.error || "revoke failed", "err");
                  }}
                >
                  Revoke
                </Button>
              </div>
            ))}
          </CardContent>
        </Card>
      ) : null}

      {isOwner ? (
        <Card className="border-destructive/40">
          <CardHeader>
            <CardTitle>Danger zone</CardTitle>
            <CardDescription>
              Releases all claimed servers; moderation settings are untouched.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <Button
              variant="destructive"
              type="button"
              onClick={() => void deleteTeam()}
            >
              Delete team
            </Button>
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}
