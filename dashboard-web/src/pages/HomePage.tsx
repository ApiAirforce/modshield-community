import { Link } from "react-router-dom";

import { Badge, roleBadgeVariant } from "@/components/ui/badge";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { useAuth } from "@/lib/auth";
import { flattenServers } from "@/lib/types";

const SERVER_FEATURES = [
  "Settings (all filters & plugins)",
  "Setup checklist",
  "Analytics (widgets)",
  "Config audit",
  "Cases · Strikes · Jails",
  "Backup / clone / structure recovery",
];

export function HomePage() {
  const { me, pub } = useAuth();
  if (!me) return null;

  const servers = flattenServers(me);
  const invite = pub.discord_invite;
  const emptyTeams = (me.teams || []).filter((t) => !t.guilds?.length);

  if (!servers.length) {
    return (
      <div className="space-y-4">
        <Card>
          <CardHeader>
            <CardTitle>No servers yet</CardTitle>
            <CardDescription>
              You manage a server once you have Manage Server on Discord (bot in
              guild), are a Telegram group admin, or accept a team invite.
            </CardDescription>
          </CardHeader>
          <CardContent className="flex flex-col gap-3">
            {invite ? (
              <a
                className="inline-flex h-9 items-center justify-center rounded-md bg-primary px-4 text-sm font-medium text-primary-foreground hover:bg-primary/90"
                href={invite}
                target="_blank"
                rel="noopener noreferrer"
              >
                Invite the bot to Discord
              </a>
            ) : null}
            <Link to="/account" className="text-sm text-primary hover:underline">
              Link a platform on Account →
            </Link>
            <Link to="/teams" className="text-sm text-primary hover:underline">
              Create or open a team →
            </Link>
          </CardContent>
        </Card>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-xl font-semibold">Servers</h1>
        <p className="mt-1 max-w-2xl text-sm text-muted-foreground">
          <strong className="text-foreground">Click a server</strong> to open the
          full control panel (settings, setup, analytics, cases, strikes, jails,
          backup). The home page is only the server picker — nothing was removed.
        </p>
      </div>

      <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_280px]">
        <div className="space-y-4">
          {me.teams.map((t) =>
            t.guilds.length ? (
              <Card key={t.id}>
                <CardHeader className="pb-2">
                  <CardTitle className="flex flex-wrap items-center gap-2 text-base">
                    {t.name}
                    <Badge variant={roleBadgeVariant(t.role)}>{t.role}</Badge>
                  </CardTitle>
                  <CardDescription>
                    <Link
                      to={`/teams/${encodeURIComponent(t.id)}`}
                      className="text-primary hover:underline"
                    >
                      Team settings (members, invites, API keys)
                    </Link>
                  </CardDescription>
                </CardHeader>
                <CardContent className="flex flex-col gap-1.5">
                  {t.guilds.map((g) => (
                    <Link
                      key={g.id}
                      to={`/servers/${encodeURIComponent(g.id)}`}
                      className="flex items-center justify-between rounded-md border border-border px-3 py-2.5 text-sm no-underline text-foreground hover:border-primary hover:bg-secondary/50"
                    >
                      <span className="font-medium">{g.name}</span>
                      <span className="text-xs text-primary">Open →</span>
                    </Link>
                  ))}
                </CardContent>
              </Card>
            ) : null,
          )}

          {(me.unclaimed || []).length > 0 ? (
            <Card>
              <CardHeader className="pb-2">
                <CardTitle className="text-base">
                  Servers you administer
                </CardTitle>
                <CardDescription>
                  Click a row to configure the bot. Claim into a{" "}
                  <Link to="/teams" className="text-primary hover:underline">
                    team
                  </Link>{" "}
                  if you want to share access with others.
                </CardDescription>
              </CardHeader>
              <CardContent className="flex flex-col gap-1.5">
                {me.unclaimed.map((g) => (
                  <Link
                    key={g.id}
                    to={`/servers/${encodeURIComponent(g.id)}`}
                    className="flex items-center justify-between rounded-md border border-primary/40 bg-primary/5 px-3 py-3 text-sm no-underline text-foreground hover:border-primary hover:bg-primary/10"
                  >
                    <span>
                      <span className="font-medium">{g.name}</span>
                      <span className="mt-0.5 block text-xs text-muted-foreground">
                        Settings · Setup · Insights · Cases · Strikes · Jails
                      </span>
                    </span>
                    <span className="shrink-0 text-sm font-medium text-primary">
                      Open →
                    </span>
                  </Link>
                ))}
              </CardContent>
            </Card>
          ) : null}

          {emptyTeams.length > 0 ? (
            <Card>
              <CardHeader className="pb-2">
                <CardTitle className="text-base">Teams without servers</CardTitle>
                <CardDescription>
                  Claim a server into the team to share it with members.
                </CardDescription>
              </CardHeader>
              <CardContent className="flex flex-col gap-1.5">
                {emptyTeams.map((t) => (
                  <Link
                    key={t.id}
                    to={`/teams/${encodeURIComponent(t.id)}`}
                    className="flex items-center justify-between rounded-md border border-border px-3 py-2 text-sm no-underline hover:border-primary"
                  >
                    <span className="flex items-center gap-2">
                      {t.name}
                      <Badge variant={roleBadgeVariant(t.role)}>{t.role}</Badge>
                    </span>
                    <span className="text-primary text-xs">Manage →</span>
                  </Link>
                ))}
              </CardContent>
            </Card>
          ) : null}
        </div>

        <aside className="space-y-3">
          <Card>
            <CardHeader className="pb-2">
              <CardTitle className="text-base">Inside a server</CardTitle>
              <CardDescription>After you open one:</CardDescription>
            </CardHeader>
            <CardContent>
              <ul className="list-inside list-disc space-y-1 text-sm text-muted-foreground">
                {SERVER_FEATURES.map((f) => (
                  <li key={f}>{f}</li>
                ))}
              </ul>
            </CardContent>
          </Card>
          <Card>
            <CardHeader className="pb-2">
              <CardTitle className="text-base">Also in the nav</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-2 text-sm">
              <Link to="/teams" className="text-primary hover:underline">
                Teams — members, invites, API keys, View as
              </Link>
              <Link to="/account" className="text-primary hover:underline">
                Account — theme, billing, providers
              </Link>
              {me.user.is_operator ? (
                <Link to="/admin" className="text-primary hover:underline">
                  Admin — accounts, leads, impersonate
                </Link>
              ) : null}
              <a
                href="/legacy"
                className="text-muted-foreground hover:text-foreground hover:underline"
              >
                Classic UI (/legacy) if you prefer the old layout
              </a>
            </CardContent>
          </Card>
        </aside>
      </div>
    </div>
  );
}
