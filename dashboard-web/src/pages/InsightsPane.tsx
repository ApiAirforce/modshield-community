import { useCallback, useEffect, useState, type ReactNode } from "react";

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

function formatVoiceHours(secs: unknown): string {
  const h = (Number(secs) || 0) / 3600;
  return h >= 10 ? `${h.toFixed(0)}h` : `${h.toFixed(1)}h`;
}

type Props = { guildId: string };

export function InsightsPane({ guildId }: Props) {
  const [days, setDays] = useState(7);
  const [modBody, setModBody] = useState<Record<string, unknown> | null>(null);
  const [actBody, setActBody] = useState<Record<string, unknown> | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const load = useCallback(async () => {
    setErr(null);
    const gid = encodeURIComponent(guildId);
    const [r1, r2] = await Promise.all([
      api<Record<string, unknown>>(`/api/guilds/${gid}/insights?days=${days}`),
      api<Record<string, unknown>>(
        `/api/guilds/${gid}/community-insights?days=${days}`,
      ),
    ]);
    if (!r1.ok) {
      setErr(r1.body.error || "failed to load insights");
      return;
    }
    setModBody(r1.body);
    setActBody(r2.ok ? r2.body : null);
    const max = Number(r1.body.insights_max_days) || 7;
    if (days > max) setDays(max);
  }, [guildId, days]);

  useEffect(() => {
    void load();
  }, [load]);

  if (err) return <p className="text-destructive text-sm">{err}</p>;
  if (!modBody) return <p className="text-muted-foreground text-sm">Loading…</p>;

  const i = (modBody.insights || {}) as Record<string, unknown>;
  const maxAllowed = Number(modBody.insights_max_days) || 7;
  const premium = !!modBody.premium;
  const byAction = (i.by_action || {}) as Record<string, number>;
  const topMods = (i.top_moderators || []) as {
    mod_id?: string;
    cases?: number;
  }[];
  const a = ((actBody?.activity || {}) as Record<string, unknown>) || {};
  const actOn = !!actBody?.enabled;
  const net = (Number(a.joins) || 0) - (Number(a.leaves) || 0);

  const topList = (
    items: { user_id?: string; channel_id?: string; count?: number }[],
    kind: "user" | "channel" | "voice" | "help",
  ) =>
    items.length ? (
      items.map((u, idx) => (
        <div
          key={idx}
          className="flex justify-between border-t border-border py-1.5 text-sm first:border-0"
        >
          <span>
            #{idx + 1}{" "}
            <code className="text-xs">
              {u.user_id || u.channel_id || "?"}
            </code>
          </span>
          <span className="text-muted-foreground">
            {kind === "voice"
              ? formatVoiceHours(u.count)
              : `${u.count ?? 0}${kind === "help" ? " helps" : " msgs"}`}
          </span>
        </div>
      ))
    ) : (
      <p className="text-sm text-muted-foreground">No data yet.</p>
    );

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle>
            Moderation insights · last {String(i.days || days)} days
          </CardTitle>
          <CardDescription className="flex flex-wrap items-center gap-2">
            Window:
            {[7, 30, 90].map((d) => (
              <Button
                key={d}
                type="button"
                size="sm"
                variant={d === days ? "default" : "outline"}
                disabled={d > maxAllowed}
                title={
                  d > maxAllowed ? "Premium for longer windows" : undefined
                }
                onClick={() => setDays(d)}
              >
                {d}d
              </Button>
            ))}
            {!premium ? ` · Free max ${maxAllowed}d` : ""}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-2 text-sm">
          <Row
            label="Cases (window)"
            value={
              <>
                <b>{String(i.cases_in_window ?? 0)}</b> · total stored{" "}
                {String(i.cases_total ?? 0)}
              </>
            }
          />
          <Row
            label="Human vs automod"
            value={`${i.human_cases ?? 0} human · ${i.automated_cases ?? 0} automated`}
          />
          <Row label="Active strikes" value={String(i.active_strikes ?? 0)} />
          <Row label="Active jails" value={String(i.active_jails ?? 0)} />
          <Row
            label="Premium"
            value={
              premium
                ? `Yes · AI cap ${String(modBody.ai_daily_cap)}/day`
                : `Free · AI cap ${String(modBody.ai_daily_cap)}/day`
            }
          />
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>By action</CardTitle>
        </CardHeader>
        <CardContent>
          {Object.keys(byAction).length ? (
            Object.entries(byAction).map(([k, v]) => (
              <Row key={k} label={k} value={<b>{v}</b>} />
            ))
          ) : (
            <p className="text-sm text-muted-foreground">
              No cases in this window.
            </p>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Top moderators</CardTitle>
        </CardHeader>
        <CardContent>
          {topMods.length ? (
            topMods.map((m, idx) => (
              <Row
                key={idx}
                label={m.mod_id || "?"}
                value={`${m.cases ?? 0} case(s)`}
              />
            ))
          ) : (
            <p className="text-sm text-muted-foreground">No moderators.</p>
          )}
        </CardContent>
      </Card>

      {actOn ? (
        <>
          <Card>
            <CardHeader>
              <CardTitle>
                Community activity · {String(a.days || days)}d
              </CardTitle>
              <CardDescription>
                Messages, voice, member flow. Members: /stats · /top · /thanks
              </CardDescription>
            </CardHeader>
            <CardContent className="space-y-2 text-sm">
              <Row
                label="Messages"
                value={<b>{String(a.messages_total ?? 0)}</b>}
              />
              <Row
                label="Voice"
                value={<b>{formatVoiceHours(a.voice_seconds_total)}</b>}
              />
              <Row
                label="Joins / leaves"
                value={
                  <>
                    <b>{String(a.joins ?? 0)}</b> / <b>{String(a.leaves ?? 0)}</b>{" "}
                    · net {net >= 0 ? "+" : ""}
                    {net}
                  </>
                }
              />
            </CardContent>
          </Card>
          <div className="grid gap-4 md:grid-cols-2">
            <Card>
              <CardHeader>
                <CardTitle className="text-base">Top messagers</CardTitle>
              </CardHeader>
              <CardContent>
                {topList(
                  (a.top_messagers as { user_id?: string; count?: number }[]) ||
                    [],
                  "user",
                )}
              </CardContent>
            </Card>
            <Card>
              <CardHeader>
                <CardTitle className="text-base">Top voice</CardTitle>
              </CardHeader>
              <CardContent>
                {topList(
                  (a.top_voice as { user_id?: string; count?: number }[]) || [],
                  "voice",
                )}
              </CardContent>
            </Card>
            <Card>
              <CardHeader>
                <CardTitle className="text-base">Top helpers</CardTitle>
              </CardHeader>
              <CardContent>
                {topList(
                  (a.top_helpers as { user_id?: string; count?: number }[]) ||
                    [],
                  "help",
                )}
              </CardContent>
            </Card>
            <Card>
              <CardHeader>
                <CardTitle className="text-base">Top channels</CardTitle>
              </CardHeader>
              <CardContent>
                {topList(
                  (a.top_channels as {
                    channel_id?: string;
                    count?: number;
                  }[]) || [],
                  "channel",
                )}
              </CardContent>
            </Card>
          </div>
        </>
      ) : (
        <Card>
          <CardHeader>
            <CardTitle>Community activity</CardTitle>
            <CardDescription>
              Off for this server. Enable{" "}
              <strong>Community activity</strong> under Settings.
            </CardDescription>
          </CardHeader>
        </Card>
      )}
    </div>
  );
}

function Row({
  label,
  value,
}: {
  label: string;
  value: ReactNode;
}) {
  return (
    <div
      className={cn(
        "flex flex-wrap justify-between gap-2 border-t border-border py-2 text-sm first:border-0",
      )}
    >
      <span className="text-muted-foreground">{label}</span>
      <span>{value}</span>
    </div>
  );
}
