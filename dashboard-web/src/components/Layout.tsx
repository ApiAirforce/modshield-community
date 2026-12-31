import { useCallback, useEffect, useState } from "react";
import { Link, NavLink, Outlet } from "react-router-dom";
import { Bell } from "lucide-react";

import { CommandPalette } from "@/components/CommandPalette";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";
import { cn } from "@/lib/utils";

const navCls = ({ isActive }: { isActive: boolean }) =>
  cn(
    "rounded-md px-2.5 py-1.5 text-sm",
    isActive
      ? "bg-secondary text-foreground"
      : "text-muted-foreground hover:bg-secondary hover:text-foreground",
  );

export function Layout() {
  const { me, setMe, refresh } = useAuth();
  const { toast } = useToast();
  const [unread, setUnread] = useState(0);

  const loadUnread = useCallback(async () => {
    const r = await api<{ unread?: number }>("/api/alerts/unread-count");
    if (r.ok) setUnread(Number(r.body.unread) || 0);
  }, []);

  useEffect(() => {
    void loadUnread();
    const t = window.setInterval(() => void loadUnread(), 60_000);
    return () => window.clearInterval(t);
  }, [loadUnread]);

  if (!me) return null;
  const imp = me.impersonation;

  async function stopImpersonation() {
    const r = await api("/api/impersonation/stop", { method: "POST" });
    if (!r.ok) {
      toast(r.body.error || "could not stop impersonation", "err");
      return;
    }
    toast("Back to your account", "ok");
    await refresh();
  }

  async function logout() {
    await api("/api/logout", { method: "POST" });
    setMe(null);
  }

  return (
    <div className="flex min-h-screen flex-col">
      <header className="sticky top-0 z-20 flex items-center justify-between border-b border-border bg-card px-5 py-3">
        <Link to="/" className="font-semibold text-[17px] no-underline text-foreground">
          🛡️ <span className="text-primary">ModShield</span> Dashboard
          <span className="ml-2 rounded bg-primary/15 px-1.5 py-0.5 text-[10px] font-bold uppercase tracking-wide text-primary">
            next
          </span>
        </Link>
        <div className="flex items-center gap-1">
          <nav className="mr-3 flex gap-1">
            <NavLink to="/" end className={navCls}>
              Servers
            </NavLink>
            <NavLink to="/teams" className={navCls}>
              Teams
            </NavLink>
            <NavLink to="/account" className={navCls}>
              Account
            </NavLink>
            <NavLink to="/alerts" className={navCls}>
              <span className="inline-flex items-center gap-1">
                <Bell className="h-3.5 w-3.5" />
                Alerts
                {unread > 0 ? (
                  <span className="rounded-full bg-primary px-1.5 py-0 text-[10px] font-bold text-primary-foreground">
                    {unread > 99 ? "99+" : unread}
                  </span>
                ) : null}
              </span>
            </NavLink>
            {me.user.is_operator ? (
              <NavLink to="/admin" className={navCls}>
                Admin
              </NavLink>
            ) : null}
          </nav>
          <CommandPalette />
          <span className="mr-2 ml-2 max-w-[12rem] truncate text-sm text-muted-foreground">
            {me.user.name}
            {imp ? (
              <span className="ml-1 rounded-full bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-bold uppercase text-amber-400">
                impersonating
              </span>
            ) : null}
          </span>
          <Button
            variant="outline"
            size="sm"
            type="button"
            onClick={() => void logout()}
          >
            Log out
          </Button>
        </div>
      </header>

      {imp ? (
        <div className="sticky top-[53px] z-10 bg-gradient-to-r from-violet-700 to-indigo-600 px-4 py-2 text-sm text-white">
          <div className="mx-auto flex max-w-[1480px] flex-wrap items-center justify-between gap-3">
            <span>
              Viewing as <strong>{imp.target_name || me.user.name}</strong>
              <span className="opacity-85">
                {" "}
                · started by {imp.actor_name || imp.actor_id} (
                {imp.via === "team" ? "team owner" : "operator"})
              </span>
            </span>
            <Button
              size="sm"
              type="button"
              className="bg-white text-zinc-900 hover:bg-zinc-100"
              onClick={() => void stopImpersonation()}
            >
              Stop impersonating
            </Button>
          </div>
        </div>
      ) : null}

      <main className="mx-auto w-full max-w-[1480px] flex-1 px-5 py-4">
        <Outlet />
      </main>

      <footer className="px-5 py-6 text-center text-xs text-muted-foreground">
        ModShield · React dashboard ·{" "}
        <kbd className="rounded border border-border px-1 font-mono text-[10px]">
          Ctrl/⌘K
        </kbd>{" "}
        search · classic UI at{" "}
        <a className="text-primary hover:underline" href="/legacy">
          /legacy
        </a>
      </footer>
    </div>
  );
}
