import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, useParams, useSearchParams } from "react-router-dom";

import { SettingsTools } from "@/components/SettingsTools";
import { ServerHealth } from "@/components/ServerHealth";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { GuildAnalytics } from "@/pages/GuildAnalytics";
import {
  channelTypeLabel,
  isChannelIdKey,
  isRoleIdKey,
  useGuildPickers,
  type ChannelOpt,
  type RoleOpt,
} from "@/hooks/useGuildPickers";
// ChannelOpt/RoleOpt used by FieldEditor
import { api, jsonMethod } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import {
  FIELD_LABELS,
  prettifyKey,
  sectionsForPlatform,
  type SectionDef,
} from "@/lib/sections";
import { useToast } from "@/lib/toast";
import { flattenServers } from "@/lib/types";
import { cn } from "@/lib/utils";

const TABS = [
  "settings",
  "setup",
  "health",
  "analytics",
  "audit",
  "cases",
  "tickets",
  "strikes",
  "jails",
] as const;

type Tab = (typeof TABS)[number];

type ConfigMap = Record<string, Record<string, unknown>>;

export function ServerPage() {
  const { guildId = "" } = useParams();
  const id = decodeURIComponent(guildId);
  const { me } = useAuth();
  const [params, setParams] = useSearchParams();
  // Legacy ?tab=insights → analytics
  const rawTab = params.get("tab");
  const tab = (
    rawTab === "insights" ? "analytics" : rawTab || "settings"
  ) as Tab;
  const server = useMemo(
    () => flattenServers(me!).find((s) => s.id === id),
    [me, id],
  );

  function setTab(t: Tab) {
    setParams(t === "settings" ? {} : { tab: t });
  }

  if (!me) return null;
  if (!server) {
    return (
      <div className="space-y-2">
        <Link to="/" className="text-sm text-muted-foreground hover:underline">
          ← Servers
        </Link>
        <p className="text-destructive">Server not found or no access.</p>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <Link to="/" className="text-sm text-muted-foreground hover:underline">
            ← Servers
          </Link>
          <h1 className="mt-1 text-xl font-semibold">{server.name}</h1>
          {server.teamName ? (
            <p className="text-sm text-muted-foreground">
              via {server.teamName}
              {server.role ? ` · ${server.role}` : ""}
            </p>
          ) : (
            <p className="text-sm text-muted-foreground">Unclaimed / platform admin</p>
          )}
        </div>
      </div>

      {!server.writable ? (
        <div className="rounded-lg border border-border bg-secondary/50 px-4 py-2.5 text-sm text-muted-foreground">
          {server.canModerate
            ? "🛡️ Moderator — settings read-only; you can act on strikes/jails."
            : "👁️ Read-only access via your team."}
        </div>
      ) : null}

      <div className="flex flex-wrap gap-1.5">
        {TABS.map((t) => (
          <button
            key={t}
            type="button"
            onClick={() => setTab(t)}
            className={cn(
              "rounded-md border px-3 py-1.5 text-sm capitalize",
              tab === t
                ? "border-primary bg-card text-foreground"
                : "border-border bg-secondary text-muted-foreground hover:text-foreground",
            )}
          >
            {t}
          </button>
        ))}
      </div>

      {tab === "settings" ? (
        <SettingsPane
          guildId={id}
          serverName={server.name}
          canWrite={server.writable}
        />
      ) : tab === "setup" ? (
        <SetupPane guildId={id} />
      ) : tab === "health" ? (
        <ServerHealth guildId={id} />
      ) : tab === "audit" ? (
        <AuditPane guildId={id} />
      ) : tab === "analytics" ? (
        <GuildAnalytics guildId={id} />
      ) : tab === "cases" ||
        tab === "tickets" ||
        tab === "strikes" ||
        tab === "jails" ? (
        <ListPane
          guildId={id}
          kind={tab}
          canModerate={!!(server.canModerate || server.writable)}
        />
      ) : null}
    </div>
  );
}

function SettingsPane({
  guildId,
  serverName,
  canWrite,
}: {
  guildId: string;
  serverName: string;
  canWrite: boolean;
}) {
  const { me } = useAuth();
  const { toast } = useToast();
  const pickers = useGuildPickers(guildId);
  const sections = sectionsForPlatform(guildId);
  const [cfg, setCfg] = useState<ConfigMap | null>(null);
  const [active, setActive] = useState(
    canWrite ? "__tools" : sections[0]?.key || "brand",
  );
  const [q, setQ] = useState("");
  const [draft, setDraft] = useState<Record<string, unknown>>({});
  const [msg, setMsg] = useState("");

  const reloadConfig = useCallback(async () => {
    const r = await api<ConfigMap>(
      `/api/guilds/${encodeURIComponent(guildId)}/config`,
    );
    if (r.ok) setCfg(r.body);
    else toast(r.body.error || "failed to load config", "err");
  }, [guildId, toast]);

  useEffect(() => {
    void reloadConfig();
  }, [reloadConfig]);

  useEffect(() => {
    if (active === "__tools") {
      setDraft({});
      setMsg("");
      return;
    }
    if (!cfg || !cfg[active]) {
      setDraft({});
      return;
    }
    const next: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(cfg[active])) {
      if (k === "guild_id") continue;
      next[k] = v;
    }
    setDraft(next);
    setMsg("");
  }, [cfg, active]);

  const filtered = useMemo(() => {
    const needle = q.trim().toLowerCase();
    if (!needle) return sections;
    return sections.filter(
      (s) =>
        s.label.toLowerCase().includes(needle) ||
        s.desc.toLowerCase().includes(needle) ||
        s.key.includes(needle),
    );
  }, [sections, q]);

  const byGroup = useMemo(() => {
    const m = new Map<string, SectionDef[]>();
    for (const s of filtered) {
      const arr = m.get(s.group) || [];
      arr.push(s);
      m.set(s.group, arr);
    }
    return m;
  }, [filtered]);

  const otherServers = useMemo(
    () => flattenServers(me!).filter((s) => s.id !== guildId),
    [me, guildId],
  );

  const showToolsNav =
    canWrite &&
    (!q.trim() ||
      "backup clone export import structure recovery snapshot".includes(
        q.trim().toLowerCase(),
      ) ||
      "tools".includes(q.trim().toLowerCase()));

  async function save() {
    if (active === "__tools") return;
    setMsg("Saving…");
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/config/${encodeURIComponent(active)}`,
      jsonMethod("PUT", draft),
    );
    if (r.ok) {
      setMsg("✓ Saved");
      toast("Saved", "ok");
      await reloadConfig();
    } else {
      setMsg("✗ " + (r.body.error || "failed"));
      toast(r.body.error || "save failed", "err");
    }
  }

  if (!cfg) {
    return <p className="text-muted-foreground">Loading settings…</p>;
  }

  const meta = sections.find((s) => s.key === active);
  const isDiscord =
    !guildId.startsWith("tg:") && !guildId.startsWith("slack:");

  return (
    <div className="grid gap-4 lg:grid-cols-[220px_minmax(0,1fr)]">
      <aside className="sticky top-20 flex max-h-[calc(100vh-6rem)] flex-col gap-2 self-start rounded-lg border border-border bg-card p-2.5">
        <Input
          type="search"
          placeholder="Search settings…"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          className="h-8 text-sm"
        />
        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto">
          {showToolsNav ? (
            <div>
              <div className="mb-1 px-2 text-[11px] font-bold uppercase tracking-wide text-muted-foreground">
                Tools
              </div>
              <button
                type="button"
                onClick={() => setActive("__tools")}
                className={cn(
                  "mb-0.5 block w-full rounded-md px-2.5 py-1.5 text-left text-[13px]",
                  active === "__tools"
                    ? "bg-primary text-primary-foreground"
                    : "text-foreground hover:bg-secondary",
                )}
              >
                Backup &amp; recovery
              </button>
            </div>
          ) : null}
          {[...byGroup.entries()].map(([group, items]) => (
            <div key={group}>
              <div className="mb-1 px-2 text-[11px] font-bold uppercase tracking-wide text-muted-foreground">
                {group}
              </div>
              {items.map((s) => (
                <button
                  key={s.key}
                  type="button"
                  onClick={() => setActive(s.key)}
                  className={cn(
                    "mb-0.5 block w-full rounded-md px-2.5 py-1.5 text-left text-[13px]",
                    active === s.key
                      ? "bg-primary text-primary-foreground"
                      : "text-foreground hover:bg-secondary",
                  )}
                >
                  {s.label}
                </button>
              ))}
            </div>
          ))}
        </div>
      </aside>

      {active === "__tools" ? (
        <SettingsTools
          guildId={guildId}
          serverName={serverName}
          otherServers={otherServers}
          isDiscord={isDiscord}
          onConfigChanged={() => void reloadConfig()}
        />
      ) : (
        <Card>
          <CardHeader>
            <CardTitle>{meta?.label || active}</CardTitle>
            <CardDescription>
              {meta?.desc}
              {!pickers.loading &&
              (pickers.channels.length || pickers.roles.length) ? (
                <span className="mt-1 block text-xs">
                  Channel/role fields suggest names from this server (
                  {pickers.channels.length} channels
                  {pickers.roles.length
                    ? `, ${pickers.roles.length} roles`
                    : ""}
                  ).
                </span>
              ) : null}
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-0 divide-y divide-border">
            {Object.entries(draft).map(([key, value]) => (
              <FieldEditor
                key={key}
                fieldKey={key}
                value={value}
                disabled={!canWrite}
                channels={pickers.channels}
                roles={pickers.roles}
                onChange={(v) => setDraft((d) => ({ ...d, [key]: v }))}
              />
            ))}
          </CardContent>
          {canWrite ? (
            <CardFooter className="gap-3">
              <Button type="button" onClick={() => void save()}>
                Save {meta?.label || active}
              </Button>
              <span
                className={cn(
                  "text-sm",
                  msg.startsWith("✓") && "text-green-500",
                  msg.startsWith("✗") && "text-destructive",
                )}
              >
                {msg}
              </span>
            </CardFooter>
          ) : null}
        </Card>
      )}
    </div>
  );
}

function FieldEditor({
  fieldKey,
  value,
  disabled,
  channels,
  roles,
  onChange,
}: {
  fieldKey: string;
  value: unknown;
  disabled: boolean;
  channels: ChannelOpt[];
  roles: RoleOpt[];
  onChange: (v: unknown) => void;
}) {
  const queueLabels: Record<string, string> = {
    queue_enabled: "Route tickets by next reply",
    queue_team_category_id: "Waiting for Team",
    queue_user_category_id: "Waiting for User",
    queue_owner_category_id: "Waiting for Owner",
    queue_staff_role_ids: "Additional staff roles",
    queue_escalation_role_ids: "Owner escalation roles",
    queue_move_priority_tickets: "Move priority tickets too",
    queue_internal_prefixes: "Ignore messages starting with",
  };
  if (fieldKey === "queue" && value && typeof value === "object" && "team_category_id" in value) {
    const queue = value as Record<string, unknown>;
    return (
      <fieldset disabled={disabled} className="min-w-0 space-y-2 py-4">
        <legend className="font-semibold">Ticket queues</legend>
        <p className="text-sm text-muted-foreground">
          Choose a Discord category for each status. New tickets and customer replies go to Team.
          Staff replies go to User. Authorized staff can use <code>!ticket status owner</code> to
          request a decision. A blank category only tracks the status.
        </p>
        {Object.keys(queueLabels).map((id) => {
          const key = id.slice("queue_".length);
          if (!(key in queue)) return null;
          return (
            <FieldEditor
              key={id}
              fieldKey={id}
              value={queue[key]}
              disabled={disabled}
              channels={channels.filter((c) => c.type === 4)}
              roles={roles}
              onChange={(v) => onChange({ ...queue, [key]: v })}
            />
          );
        })}
      </fieldset>
    );
  }
  const label = queueLabels[fieldKey] || FIELD_LABELS[fieldKey] || prettifyKey(fieldKey);

  if (typeof value === "boolean") {
    return (
      <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-center">
        <Label htmlFor={fieldKey}>{label}</Label>
        <input
          id={fieldKey}
          type="checkbox"
          className="h-[18px] w-[18px] accent-[hsl(var(--primary))]"
          checked={value}
          disabled={disabled}
          onChange={(e) => onChange(e.target.checked)}
        />
      </div>
    );
  }
  if (typeof value === "number") {
    return (
      <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-center">
        <Label htmlFor={fieldKey}>{label}</Label>
        <Input
          id={fieldKey}
          type="number"
          value={value}
          disabled={disabled}
          onChange={(e) => onChange(Number(e.target.value))}
        />
      </div>
    );
  }
  if (typeof value === "string") {
    const isCh = isChannelIdKey(fieldKey);
    const isRo = isRoleIdKey(fieldKey);
    if ((isCh && channels.length > 0) || (isRo && roles.length > 0)) {
      const options = isCh ? channels : roles;
      const known = options.some((o) => o.id === value);
      return (
        <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-center">
          <Label htmlFor={fieldKey}>{label}</Label>
          <select
            id={fieldKey}
            disabled={disabled}
            className="h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
            value={value}
            onChange={(e) => onChange(e.target.value)}
          >
            <option value="">— none —</option>
            {!known && value ? (
              <option value={value}>unknown id · {value}</option>
            ) : null}
            {isCh
              ? channels.map((c) => (
                  <option key={c.id} value={c.id}>
                    {channelTypeLabel(c.type)} {c.name}
                  </option>
                ))
              : roles.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.name}
                  </option>
                ))}
          </select>
        </div>
      );
    }
    return (
      <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-center">
        <Label htmlFor={fieldKey}>{label}</Label>
        <Input
          id={fieldKey}
          type="text"
          value={value}
          disabled={disabled}
          onChange={(e) => onChange(e.target.value)}
        />
      </div>
    );
  }
  if (Array.isArray(value) && value.every((x) => typeof x === "string")) {
    const isRoleList =
      /role_ids$/.test(fieldKey) || fieldKey === "allowed_role_ids";
    if (isRoleList && roles.length > 0) {
      const selected = new Set(value);
      return (
        <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-start">
          <Label>{label}</Label>
          <div className="max-h-48 space-y-1.5 overflow-y-auto rounded-md border border-border p-2">
            {roles.map((r) => (
              <label
                key={r.id}
                className="flex items-center gap-2 text-sm text-foreground"
              >
                <input
                  type="checkbox"
                  className="h-4 w-4 accent-[hsl(var(--primary))]"
                  checked={selected.has(r.id)}
                  disabled={disabled}
                  onChange={(e) => {
                    const next = new Set(selected);
                    if (e.target.checked) next.add(r.id);
                    else next.delete(r.id);
                    onChange(Array.from(next));
                  }}
                />
                <span>{r.name}</span>
                <span className="text-[11px] text-muted-foreground">{r.id}</span>
              </label>
            ))}
            <p className="pt-1 text-[11px] text-muted-foreground">
              {fieldKey === "queue_escalation_role_ids"
                ? "If empty, only the server owner can escalate or release an owner decision."
                : fieldKey === "queue_staff_role_ids"
                ? "The ticket support role and server owner are included automatically."
                : "Empty ticket allow-lists let anyone open a ticket."}
            </p>
          </div>
        </div>
      );
    }
    return (
      <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-start">
        <Label htmlFor={fieldKey}>{label}</Label>
        <Textarea
          id={fieldKey}
          value={fieldKey === "queue_internal_prefixes" ? undefined : value.join("\n")}
          defaultValue={fieldKey === "queue_internal_prefixes" ? value.join("\n") : undefined}
          disabled={disabled}
          placeholder="one per line"
          onChange={(e) =>
            onChange(
              e.target.value
                .split("\n")
                .map((s) => s.trim())
                .filter(Boolean),
            )
          }
        />
      </div>
    );
  }
  return (
    <div className="grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-start">
      <Label htmlFor={fieldKey}>{label}</Label>
      <Textarea
        id={fieldKey}
        value={JSON.stringify(value, null, 2)}
        disabled={disabled}
        onChange={(e) => {
          try {
            onChange(JSON.parse(e.target.value));
          } catch {
            /* keep typing */
          }
        }}
      />
    </div>
  );
}

type OnboardItem = {
  id?: string;
  ok?: boolean;
  skipped?: boolean;
  resolved?: boolean;
  label?: string;
  hint?: string;
  settings_section?: string | null;
};

type OnboardData = {
  done?: number;
  resolved?: number;
  total?: number;
  percent?: number;
  fully_done?: boolean;
  complete_ack?: boolean;
  items?: OnboardItem[];
};

function SetupPane({ guildId }: { guildId: string }) {
  const { toast } = useToast();
  const [, setParams] = useSearchParams();
  const [data, setData] = useState<OnboardData | null>(null);

  const load = useCallback(async () => {
    const r = await api<OnboardData>(
      `/api/guilds/${encodeURIComponent(guildId)}/onboarding`,
    );
    if (r.ok) setData(r.body);
  }, [guildId]);

  useEffect(() => {
    void load();
  }, [load]);

  async function patch(body: Record<string, unknown>) {
    const r = await api<OnboardData>(
      `/api/guilds/${encodeURIComponent(guildId)}/onboarding`,
      jsonMethod("PUT", body),
    );
    if (r.ok) {
      setData(r.body);
      toast("Setup updated", "ok");
    } else toast(r.body.error || "failed", "err");
  }

  if (!data) return <p className="text-muted-foreground">Loading setup…</p>;

  const percent = Number(data.percent) || 0;
  const remaining = (data.items || []).filter((i) => !i.resolved);

  return (
    <div className="space-y-4">
      <Card
        className={cn(
          data.fully_done
            ? "border-emerald-500/40"
            : "border-primary/30",
        )}
      >
        <CardHeader>
          <CardTitle>Setup checklist</CardTitle>
          <CardDescription>
            {data.fully_done
              ? "Setup looks complete — you can still tweak filters under Settings."
              : "Turn on core protection features. Skip optional items you don’t need."}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="flex flex-wrap items-end justify-between gap-2">
            <div>
              <div className="text-3xl font-semibold tabular-nums">
                {percent}%
              </div>
              <div className="text-xs text-muted-foreground">
                {data.resolved ?? 0}/{data.total ?? 0} resolved ·{" "}
                {data.done ?? 0} configured
                {data.complete_ack ? " · marked done" : ""}
              </div>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() => void load()}
              >
                Refresh
              </Button>
              {!data.fully_done ? (
                <Button
                  type="button"
                  size="sm"
                  onClick={() => void patch({ complete_ack: true })}
                >
                  Mark setup done
                </Button>
              ) : data.complete_ack ? (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onClick={() => void patch({ complete_ack: false })}
                >
                  Undo mark done
                </Button>
              ) : null}
            </div>
          </div>
          <div className="h-2.5 overflow-hidden rounded-full bg-secondary">
            <div
              className="h-full rounded-full bg-gradient-to-r from-emerald-400 to-primary transition-all"
              style={{ width: `${percent}%` }}
            />
          </div>
          {remaining.length > 0 ? (
            <p className="text-xs text-muted-foreground">
              {remaining.length} open item
              {remaining.length === 1 ? "" : "s"} left.
            </p>
          ) : (
            <p className="text-sm text-emerald-400">
              All checklist items are configured or skipped.
            </p>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle className="text-base">Items</CardTitle>
        </CardHeader>
        <CardContent className="divide-y divide-border/60 p-0">
          {(data.items || []).map((it) => (
            <div
              key={it.id || it.label}
              className="flex flex-wrap items-start justify-between gap-2 px-5 py-3"
            >
              <div className="min-w-0 flex-1">
                <div className="text-sm font-medium">
                  {it.ok ? (
                    <span className="text-emerald-400">✓ </span>
                  ) : it.skipped ? (
                    <span className="text-muted-foreground">⊘ </span>
                  ) : (
                    <span className="text-amber-400">○ </span>
                  )}
                  {it.label}
                  {it.ok ? (
                    <Badge className="ml-1.5" variant="default">
                      on
                    </Badge>
                  ) : it.skipped ? (
                    <Badge className="ml-1.5" variant="default">
                      skipped
                    </Badge>
                  ) : (
                    <Badge className="ml-1.5" variant="warn">
                      todo
                    </Badge>
                  )}
                </div>
                {it.hint ? (
                  <p className="mt-0.5 text-xs text-muted-foreground">
                    {it.hint}
                  </p>
                ) : null}
              </div>
              <div className="flex shrink-0 gap-1">
                {it.settings_section && !it.ok ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => {
                      setParams({ tab: "settings" });
                      // section deep-link via hash for settings tools
                      window.location.hash = it.settings_section || "";
                    }}
                  >
                    Open settings
                  </Button>
                ) : null}
                {!it.ok && !it.skipped && it.id ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={() => void patch({ skip: it.id })}
                  >
                    Skip
                  </Button>
                ) : null}
                {it.skipped && it.id ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={() => void patch({ unskip: it.id })}
                  >
                    Unskip
                  </Button>
                ) : null}
              </div>
            </div>
          ))}
        </CardContent>
      </Card>
    </div>
  );
}

function AuditPane({ guildId }: { guildId: string }) {
  const [entries, setEntries] = useState<
    {
      unix?: number;
      actor_label?: string;
      actor_id?: string;
      source?: string;
      action?: string;
      section?: string;
    }[]
  >([]);

  useEffect(() => {
    void (async () => {
      const r = await api<{ entries?: typeof entries }>(
        `/api/guilds/${encodeURIComponent(guildId)}/config/audit?limit=80`,
      );
      if (r.ok) setEntries(r.body.entries || []);
    })();
  }, [guildId]);

  return (
    <Card>
      <CardHeader>
        <CardTitle>Config audit</CardTitle>
        <CardDescription>Who changed which settings.</CardDescription>
      </CardHeader>
      <CardContent className="overflow-x-auto">
        {entries.length === 0 ? (
          <p className="text-sm text-muted-foreground">No changes recorded yet.</p>
        ) : (
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-border text-left text-muted-foreground">
                <th className="py-2 pr-2">When</th>
                <th className="py-2 pr-2">Who</th>
                <th className="py-2 pr-2">Source</th>
                <th className="py-2 pr-2">Action</th>
                <th className="py-2">Section</th>
              </tr>
            </thead>
            <tbody>
              {entries.map((e, i) => (
                <tr key={i} className="border-b border-border/50">
                  <td className="py-2 pr-2">
                    {e.unix ? new Date(e.unix * 1000).toLocaleString() : "?"}
                  </td>
                  <td className="py-2 pr-2">{e.actor_label || e.actor_id || "?"}</td>
                  <td className="py-2 pr-2">
                    <code className="text-xs">{e.source}</code>
                  </td>
                  <td className="py-2 pr-2">
                    <code className="text-xs">{e.action}</code>
                  </td>
                  <td className="py-2">
                    <code className="text-xs">{e.section}</code>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </CardContent>
    </Card>
  );
}

async function exportCasesCsv(
  guildId: string,
  toast: (m: string, k?: "ok" | "err") => void,
) {
  try {
    const res = await fetch(
      `/api/guilds/${encodeURIComponent(guildId)}/cases/export`,
      { credentials: "include" },
    );
    if (!res.ok) {
      toast("Export failed", "err");
      return;
    }
    const blob = await res.blob();
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = `modshield-cases-${guildId}.csv`;
    a.click();
    URL.revokeObjectURL(a.href);
    toast("CSV downloaded", "ok");
  } catch {
    toast("Export failed", "err");
  }
}

function ListPane({
  guildId,
  kind,
  canModerate,
}: {
  guildId: string;
  kind: "cases" | "tickets" | "strikes" | "jails";
  canModerate: boolean;
}) {
  const { toast } = useToast();
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [statusFilter, setStatusFilter] = useState<string>("all");
  const [openId, setOpenId] = useState<number | null>(null);
  const [notes, setNotes] = useState("");
  const [status, setStatus] = useState("open");
  const [assignee, setAssignee] = useState("");

  const load = useCallback(async () => {
    const r = await api<Record<string, unknown>[]>(
      `/api/guilds/${encodeURIComponent(guildId)}/${kind}?limit=200`,
    );
    setRows(r.ok && Array.isArray(r.body) ? r.body : []);
  }, [guildId, kind]);

  useEffect(() => {
    void load();
  }, [load]);

  const cols =
    kind === "cases"
      ? ["id", "user_id", "action", "status", "reason", "created_unix"]
      : kind === "tickets"
        ? [
            "id",
            "opener_id",
            "status",
            "label",
            "priority",
            "assignee_id",
            "channel_id",
            "created_unix",
          ]
        : kind === "strikes"
          ? ["discord_user_id", "count", "last_reason", "last_strike_unix"]
          : ["discord_user_id", "reason", "jailed_by", "jailed_at_unix", "expires_at_unix"];

  function fmt(h: string, v: unknown) {
    if (v == null || v === "") return "—";
    if (typeof v === "number" && /unix$|_at$/.test(h)) {
      return new Date(v * 1000).toLocaleString();
    }
    return String(v);
  }

  const workflowKind = kind === "cases" || kind === "tickets";
  const visible =
    workflowKind && statusFilter !== "all"
      ? rows.filter((r) => String(r.status || "open") === statusFilter)
      : rows;

  function openWorkflow(row: Record<string, unknown>) {
    setOpenId(Number(row.id));
    setNotes(String(row.notes || ""));
    setStatus(String(row.status || "open"));
    setAssignee(String(row.assignee_id || ""));
  }

  async function saveWorkflow() {
    if (openId == null) return;
    const path =
      kind === "tickets"
        ? `/api/guilds/${encodeURIComponent(guildId)}/tickets/${openId}`
        : `/api/guilds/${encodeURIComponent(guildId)}/cases/${openId}`;
    const r = await api(
      path,
      jsonMethod("PATCH", {
        status,
        notes,
        assignee_id: assignee,
      }),
    );
    if (r.ok) {
      toast(kind === "tickets" ? "Ticket updated" : "Case updated", "ok");
      setOpenId(null);
      await load();
    } else toast(r.body.error || "failed", "err");
  }

  async function forgive(uid: string) {
    if (!confirm(`Clear link-filter strikes for ${uid}?`)) return;
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/strikes/${encodeURIComponent(uid)}`,
      { method: "DELETE" },
    );
    if (r.ok) {
      toast("Strikes cleared", "ok");
      await load();
    } else toast(r.body.error || "failed", "err");
  }

  async function unjail(uid: string) {
    if (!confirm(`Unjail user ${uid}?`)) return;
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/jails/${encodeURIComponent(uid)}/unjail`,
      jsonMethod("POST", {}),
    );
    if (r.ok) {
      toast("Unjailed", "ok");
      await load();
    } else toast(r.body.error || "failed", "err");
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle className="capitalize">{kind}</CardTitle>
        {kind === "cases" ? (
          <CardDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>
              Workflow: open → reviewing → closed. Add staff notes without
              posting to Discord.
            </span>
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => void exportCasesCsv(guildId, toast)}
            >
              Export CSV
            </Button>
          </CardDescription>
        ) : kind === "tickets" ? (
          <CardDescription>
            Discord support tickets. Claim and set status here; conversation
            stays in the Discord channel. Closing with <code>!close</code> marks
            the ticket closed.
          </CardDescription>
        ) : kind === "strikes" ? (
          <CardDescription>
            Forgive clears link-filter strikes (same as /strikes reset).
          </CardDescription>
        ) : kind === "jails" ? (
          <CardDescription>
            Unjail restores snapshotted roles (same as /unjail).
          </CardDescription>
        ) : null}
        {kind === "cases" ? (
          <div className="mt-2 flex flex-wrap gap-1.5">
            {["all", "open", "reviewing", "closed"].map((s) => (
              <button
                key={s}
                type="button"
                onClick={() => setStatusFilter(s)}
                className={cn(
                  "rounded-full border px-2.5 py-0.5 text-xs capitalize",
                  statusFilter === s
                    ? "border-primary bg-primary/15 text-primary"
                    : "border-border text-muted-foreground",
                )}
              >
                {s}
              </button>
            ))}
          </div>
        ) : null}
        {kind === "tickets" ? (
          <div className="mt-2 flex flex-wrap gap-1.5">
            {["all", "open", "claimed", "waiting", "closed"].map((s) => (
              <button
                key={s}
                type="button"
                onClick={() => setStatusFilter(s)}
                className={cn(
                  "rounded-full border px-2.5 py-0.5 text-xs capitalize",
                  statusFilter === s
                    ? "border-primary bg-primary/15 text-primary"
                    : "border-border text-muted-foreground",
                )}
              >
                {s}
              </button>
            ))}
          </div>
        ) : null}
      </CardHeader>
      <CardContent className="overflow-x-auto">
        {visible.length === 0 ? (
          <p className="text-sm text-muted-foreground">No {kind} recorded.</p>
        ) : (
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-border text-left text-muted-foreground">
                {cols.map((c) => (
                  <th key={c} className="py-2 pr-2">
                    {prettifyKey(c)}
                  </th>
                ))}
                {canModerate || workflowKind ? (
                  <th className="py-2" />
                ) : null}
              </tr>
            </thead>
            <tbody>
              {visible.map((r, i) => {
                const uid = String(
                  r.discord_user_id || r.user_id || r.opener_id || "",
                );
                return (
                  <tr key={i} className="border-b border-border/50">
                    {cols.map((c) => (
                      <td key={c} className="py-2 pr-2 align-top">
                        {c === "status" ? (
                          <Badge
                            variant={
                              String(r.status) === "closed"
                                ? "default"
                                : String(r.status) === "reviewing" ||
                                    String(r.status) === "claimed"
                                  ? "premium"
                                  : String(r.status) === "waiting"
                                    ? "moderator"
                                    : "warn"
                            }
                          >
                            {String(r.status || "open")}
                          </Badge>
                        ) : (
                          fmt(c, r[c])
                        )}
                      </td>
                    ))}
                    {workflowKind ? (
                      <td className="py-2 text-right">
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => openWorkflow(r)}
                        >
                          {canModerate ? "Edit" : "View"}
                        </Button>
                      </td>
                    ) : null}
                    {canModerate && kind === "strikes" && uid ? (
                      <td className="py-2 text-right">
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => void forgive(uid)}
                        >
                          Forgive
                        </Button>
                      </td>
                    ) : null}
                    {canModerate && kind === "jails" && uid ? (
                      <td className="py-2 text-right">
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => void unjail(uid)}
                        >
                          Unjail
                        </Button>
                      </td>
                    ) : null}
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}

        {openId != null && workflowKind ? (
          <div className="fixed inset-0 z-50 flex items-end justify-center sm:items-center sm:p-4">
            <button
              type="button"
              className="absolute inset-0 bg-black/60"
              aria-label="Close"
              onClick={() => setOpenId(null)}
            />
            <div className="relative w-full max-w-md rounded-t-2xl border border-border bg-card p-5 shadow-xl sm:rounded-2xl">
              <h3 className="text-base font-semibold">
                {kind === "tickets" ? "Ticket" : "Case"} #{openId}
              </h3>
              <p className="mt-0.5 text-xs text-muted-foreground">
                Staff workflow fields — not posted to Discord.
              </p>
              <div className="mt-3 space-y-3">
                <div className="space-y-1">
                  <Label>Status</Label>
                  <select
                    className="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
                    value={status}
                    disabled={!canModerate}
                    onChange={(e) => setStatus(e.target.value)}
                  >
                    {kind === "tickets" ? (
                      <>
                        <option value="open">Open</option>
                        <option value="claimed">Claimed</option>
                        <option value="waiting">Waiting</option>
                        <option value="closed">Closed</option>
                      </>
                    ) : (
                      <>
                        <option value="open">Open</option>
                        <option value="reviewing">Reviewing</option>
                        <option value="closed">Closed</option>
                      </>
                    )}
                  </select>
                </div>
                <div className="space-y-1">
                  <Label>Assignee (optional id)</Label>
                  <Input
                    value={assignee}
                    disabled={!canModerate}
                    onChange={(e) => setAssignee(e.target.value)}
                    placeholder="staff account or discord id"
                  />
                </div>
                <div className="space-y-1">
                  <Label>Notes</Label>
                  <Textarea
                    value={notes}
                    disabled={!canModerate}
                    onChange={(e) => setNotes(e.target.value)}
                    rows={4}
                    placeholder="Internal staff notes…"
                  />
                </div>
              </div>
              <div className="mt-4 flex justify-end gap-2">
                <Button
                  type="button"
                  variant="ghost"
                  onClick={() => setOpenId(null)}
                >
                  Close
                </Button>
                {canModerate ? (
                  <Button type="button" onClick={() => void saveWorkflow()}>
                    Save
                  </Button>
                ) : null}
              </div>
            </div>
          </div>
        ) : null}
      </CardContent>
    </Card>
  );
}
