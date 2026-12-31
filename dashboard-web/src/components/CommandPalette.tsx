import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
  Activity,
  Bell,
  Building2,
  FileText,
  Home,
  LayoutGrid,
  Search,
  Server,
  Settings,
  Shield,
  User,
} from "lucide-react";

import { Input } from "@/components/ui/input";
import { useAuth } from "@/lib/auth";
import { SECTIONS } from "@/lib/sections";
import { flattenServers } from "@/lib/types";
import { cn } from "@/lib/utils";

type CommandItem = {
  id: string;
  title: string;
  subtitle?: string;
  group: string;
  keywords: string;
  icon: ReactNode;
  run: () => void;
};

const SERVER_TABS: { tab: string; label: string; keywords: string }[] = [
  { tab: "settings", label: "Settings", keywords: "config filters" },
  { tab: "setup", label: "Setup checklist", keywords: "onboarding progress" },
  { tab: "health", label: "Health", keywords: "score grade slash" },
  { tab: "analytics", label: "Analytics", keywords: "widgets charts growth" },
  { tab: "audit", label: "Config audit", keywords: "history changes" },
  { tab: "cases", label: "Cases", keywords: "modlog workflow notes" },
  { tab: "tickets", label: "Tickets", keywords: "support inbox claim" },
  { tab: "strikes", label: "Strikes", keywords: "warns forgive" },
  { tab: "jails", label: "Jails", keywords: "unjail quarantine" },
];

function scoreMatch(query: string, item: CommandItem): number {
  if (!query) return 1;
  const q = query.toLowerCase().trim();
  const hay = `${item.title} ${item.subtitle || ""} ${item.keywords} ${item.group}`.toLowerCase();
  if (hay.includes(q)) return 10 + (item.title.toLowerCase().startsWith(q) ? 5 : 0);
  // token AND
  const tokens = q.split(/\s+/).filter(Boolean);
  if (tokens.every((t) => hay.includes(t))) return 5;
  return 0;
}

export function CommandPalette() {
  const { me } = useAuth();
  const nav = useNavigate();
  const { guildId: routeGuild } = useParams();
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const close = useCallback(() => {
    setOpen(false);
    setQ("");
    setActive(0);
  }, []);

  const go = useCallback(
    (path: string) => {
      close();
      nav(path);
    },
    [close, nav],
  );

  const commands = useMemo(() => {
    if (!me) return [] as CommandItem[];
    const servers = flattenServers(me);
    const currentGuild = routeGuild ? decodeURIComponent(routeGuild) : null;
    const list: CommandItem[] = [];

    list.push({
      id: "nav-home",
      title: "Servers",
      subtitle: "Home / server picker",
      group: "Navigate",
      keywords: "home dashboard",
      icon: <Home className="h-4 w-4" />,
      run: () => go("/"),
    });
    list.push({
      id: "nav-teams",
      title: "Teams",
      subtitle: "Team list",
      group: "Navigate",
      keywords: "org members invites",
      icon: <Building2 className="h-4 w-4" />,
      run: () => go("/teams"),
    });
    list.push({
      id: "nav-account",
      title: "Account",
      subtitle: "Profile, digest, billing, theme",
      group: "Navigate",
      keywords: "profile password email digest weekly",
      icon: <User className="h-4 w-4" />,
      run: () => go("/account"),
    });
    list.push({
      id: "nav-alerts",
      title: "Alerts",
      subtitle: "Notifications inbox",
      group: "Navigate",
      keywords: "notifications bell leads health",
      icon: <Bell className="h-4 w-4" />,
      run: () => go("/alerts"),
    });
    if (me.user.is_operator) {
      list.push({
        id: "nav-admin",
        title: "Admin",
        subtitle: "Operator console",
        group: "Navigate",
        keywords: "operator metrics accounts settings",
        icon: <Shield className="h-4 w-4" />,
        run: () => go("/admin"),
      });
      list.push({
        id: "nav-admin-settings",
        title: "Admin · Settings",
        subtitle: "Session policy & instance notes",
        group: "Navigate",
        keywords: "ttl sessions operator",
        icon: <Settings className="h-4 w-4" />,
        run: () => go("/admin"),
      });
    }

    for (const s of servers) {
      const base = `/servers/${encodeURIComponent(s.id)}`;
      list.push({
        id: `srv-${s.id}`,
        title: s.name || s.id,
        subtitle: [s.teamName, s.platform, s.role].filter(Boolean).join(" · ") || s.id,
        group: "Servers",
        keywords: `server guild ${s.id} ${s.platform || ""}`,
        icon: <Server className="h-4 w-4" />,
        run: () => go(base),
      });
      for (const t of SERVER_TABS) {
        list.push({
          id: `srv-${s.id}-${t.tab}`,
          title: `${s.name || s.id} · ${t.label}`,
          subtitle: t.tab,
          group: "Server tabs",
          keywords: `${t.keywords} ${s.name} ${s.id}`,
          icon:
            t.tab === "analytics" ? (
              <LayoutGrid className="h-4 w-4" />
            ) : t.tab === "health" ? (
              <Activity className="h-4 w-4" />
            ) : t.tab === "cases" ? (
              <FileText className="h-4 w-4" />
            ) : (
              <Settings className="h-4 w-4" />
            ),
          run: () =>
            go(t.tab === "settings" ? base : `${base}?tab=${t.tab}`),
        });
      }
    }

    // Settings sections for current server (or first server)
    const focusId = currentGuild || servers[0]?.id;
    if (focusId) {
      const name =
        servers.find((s) => s.id === focusId)?.name || focusId.slice(0, 8);
      for (const sec of SECTIONS) {
        list.push({
          id: `sec-${focusId}-${sec.key}`,
          title: `${sec.label}`,
          subtitle: `${name} · Settings · ${sec.group}`,
          group: "Settings sections",
          keywords: `${sec.desc} ${sec.key} ${sec.group} filter config`,
          icon: <Settings className="h-4 w-4" />,
          run: () => {
            go(`/servers/${encodeURIComponent(focusId)}`);
            // hash after navigation
            window.setTimeout(() => {
              window.location.hash = sec.key;
            }, 50);
          },
        });
      }
    }

    for (const t of me.teams || []) {
      list.push({
        id: `team-${t.id}`,
        title: t.name,
        subtitle: `Team · ${t.role}`,
        group: "Teams",
        keywords: `team ${t.id} members invites`,
        icon: <Building2 className="h-4 w-4" />,
        run: () => go(`/teams/${encodeURIComponent(t.id)}`),
      });
    }

    return list;
  }, [me, go, routeGuild]);

  const filtered = useMemo(() => {
    const scored = commands
      .map((c) => ({ c, s: scoreMatch(q, c) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s || a.c.group.localeCompare(b.c.group));
    return scored.map((x) => x.c).slice(0, 40);
  }, [commands, q]);

  useEffect(() => {
    setActive(0);
  }, [q, open]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!open) return;
    const t = window.setTimeout(() => inputRef.current?.focus(), 20);
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("keydown", onEsc);
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", onEsc);
    };
  }, [open, close]);

  useEffect(() => {
    if (!open || !listRef.current) return;
    const el = listRef.current.querySelector<HTMLElement>(
      `[data-idx="${active}"]`,
    );
    el?.scrollIntoView({ block: "nearest" });
  }, [active, open, filtered]);

  function onInputKey(e: ReactKeyboardEvent<HTMLInputElement>) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((i) => Math.min(i + 1, Math.max(filtered.length - 1, 0)));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((i) => Math.max(i - 1, 0));
    } else if (e.key === "Enter") {
      e.preventDefault();
      const item = filtered[active];
      if (item) item.run();
    }
  }

  // Group labels for display
  const groups = useMemo(() => {
    const order: string[] = [];
    const map = new Map<string, CommandItem[]>();
    for (const c of filtered) {
      if (!map.has(c.group)) {
        map.set(c.group, []);
        order.push(c.group);
      }
      map.get(c.group)!.push(c);
    }
    return order.map((g) => ({ name: g, items: map.get(g)! }));
  }, [filtered]);

  // flat index for active highlight across groups
  let flat = 0;

  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="inline-flex items-center gap-2 rounded-md border border-border bg-secondary/40 px-2 py-1 text-xs text-muted-foreground hover:bg-secondary hover:text-foreground"
        title="Command palette (Ctrl+K / ⌘K)"
      >
        <Search className="h-3.5 w-3.5" />
        <span className="hidden sm:inline">Search</span>
        <kbd className="hidden rounded border border-border bg-card px-1 font-mono text-[10px] sm:inline">
          ⌘K
        </kbd>
      </button>

      {open ? (
        <div className="fixed inset-0 z-[60] flex items-start justify-center px-3 pt-[12vh] sm:px-4">
          <button
            type="button"
            className="absolute inset-0 bg-black/60 backdrop-blur-[2px]"
            aria-label="Close command palette"
            onClick={close}
          />
          <div
            role="dialog"
            aria-modal="true"
            aria-label="Command palette"
            className="relative flex max-h-[min(70vh,520px)] w-full max-w-xl flex-col overflow-hidden rounded-xl border border-border bg-card shadow-2xl"
          >
            <div className="flex items-center gap-2 border-b border-border px-3 py-2.5">
              <Search className="h-4 w-4 shrink-0 text-muted-foreground" />
              <Input
                ref={inputRef}
                value={q}
                onChange={(e) => setQ(e.target.value)}
                onKeyDown={onInputKey}
                placeholder="Jump to server, settings, cases…"
                className="border-0 bg-transparent shadow-none focus-visible:ring-0"
              />
              <kbd className="hidden rounded border border-border px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground sm:inline">
                esc
              </kbd>
            </div>
            <div ref={listRef} className="flex-1 overflow-y-auto p-2">
              {filtered.length === 0 ? (
                <p className="px-3 py-8 text-center text-sm text-muted-foreground">
                  No matches for “{q}”
                </p>
              ) : (
                groups.map((g) => (
                  <div key={g.name} className="mb-2">
                    <p className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground">
                      {g.name}
                    </p>
                    <ul>
                      {g.items.map((item) => {
                        const idx = flat++;
                        const isActive = idx === active;
                        return (
                          <li key={item.id}>
                            <button
                              type="button"
                              data-idx={idx}
                              className={cn(
                                "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm",
                                isActive
                                  ? "bg-primary/15 text-foreground"
                                  : "hover:bg-secondary",
                              )}
                              onMouseEnter={() => setActive(idx)}
                              onClick={() => item.run()}
                            >
                              <span className="text-muted-foreground">
                                {item.icon}
                              </span>
                              <span className="min-w-0 flex-1">
                                <span className="block truncate font-medium">
                                  {item.title}
                                </span>
                                {item.subtitle ? (
                                  <span className="block truncate text-xs text-muted-foreground">
                                    {item.subtitle}
                                  </span>
                                ) : null}
                              </span>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                  </div>
                ))
              )}
            </div>
            <div className="border-t border-border px-3 py-2 text-[11px] text-muted-foreground">
              <span className="mr-3">↑↓ navigate</span>
              <span className="mr-3">↵ open</span>
              <span>esc close · Ctrl/⌘K toggle</span>
            </div>
          </div>
        </div>
      ) : null}
    </>
  );
}
