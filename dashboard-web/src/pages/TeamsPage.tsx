import { useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";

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
import { api, jsonPost } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";
import type { TeamListItem } from "@/lib/types";

export function TeamsPage() {
  const { refresh } = useAuth();
  const { toast } = useToast();
  const nav = useNavigate();
  const [teams, setTeams] = useState<TeamListItem[] | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void (async () => {
      const r = await api<TeamListItem[]>("/api/teams");
      setTeams(r.ok && Array.isArray(r.body) ? r.body : []);
    })();
  }, []);

  async function createTeam(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const body: { name: string; description?: string } = {
        name: name.trim(),
      };
      if (description.trim()) body.description = description.trim();
      const r = await api<{ id: string }>("/api/teams", jsonPost(body));
      if (!r.ok) {
        toast(r.body.error || "could not create team", "err");
        return;
      }
      await refresh();
      toast("Team created", "ok");
      nav(`/teams/${encodeURIComponent(r.body.id)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-5">
      <div className="space-y-1">
        <h1 className="text-xl font-semibold">Teams</h1>
        <p className="text-sm text-muted-foreground">
          Open a team to manage servers, members, invites, rename, or delete.
          Only the owner can change settings or delete the team.
        </p>
      </div>

      <div className="space-y-2">
        {teams === null ? (
          <p className="text-sm text-muted-foreground">Loading…</p>
        ) : teams.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            You&apos;re not in any team yet. Create one below or accept an invite.
          </p>
        ) : (
          teams.map((t) => (
            <Link
              key={t.id}
              to={`/teams/${encodeURIComponent(t.id)}`}
              className="group flex items-center justify-between gap-4 rounded-lg border border-border bg-card px-4 py-3.5 no-underline text-foreground transition-colors hover:border-primary"
            >
              <div className="min-w-0 space-y-1">
                <div className="flex flex-wrap items-center gap-2 font-semibold">
                  <span className="truncate">{t.name}</span>
                  <Badge variant={roleBadgeVariant(t.role)}>{t.role}</Badge>
                </div>
                {t.description?.trim() ? (
                  <p className="line-clamp-2 text-sm text-muted-foreground">
                    {t.description}
                  </p>
                ) : null}
                <div className="text-sm text-muted-foreground">
                  {t.server_count} server{t.server_count === 1 ? "" : "s"} ·{" "}
                  {t.member_count} member{t.member_count === 1 ? "" : "s"}
                  {t.role === "owner" ? (
                    <span className="text-muted-foreground/80">
                      {" "}
                      · settings &amp; delete inside
                    </span>
                  ) : null}
                </div>
              </div>
              <span className="shrink-0 text-sm font-medium text-primary opacity-80 group-hover:opacity-100">
                Open →
              </span>
            </Link>
          ))
        )}
      </div>

      <Card>
        <CardHeader>
          <CardTitle>Create a team</CardTitle>
          <CardDescription>
            A team groups servers under one roof and lets you invite others with a
            role (admin, moderator, or viewer).
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form
            className="flex max-w-lg flex-col gap-3"
            onSubmit={(e) => void createTeam(e)}
          >
            <div className="space-y-1.5">
              <label className="text-xs font-medium text-muted-foreground" htmlFor="team-name">
                Name
              </label>
              <Input
                id="team-name"
                placeholder="Team name"
                maxLength={80}
                required
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </div>
            <div className="space-y-1.5">
              <label
                className="text-xs font-medium text-muted-foreground"
                htmlFor="team-desc"
              >
                Description{" "}
                <span className="font-normal">(optional)</span>
              </label>
              <Textarea
                id="team-desc"
                placeholder="What this team is for…"
                maxLength={280}
                rows={2}
                value={description}
                onChange={(e) => setDescription(e.target.value)}
              />
              <p className="text-[11px] text-muted-foreground">
                {description.length}/280
              </p>
            </div>
            <div>
              <Button type="submit" disabled={busy}>
                Create
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
