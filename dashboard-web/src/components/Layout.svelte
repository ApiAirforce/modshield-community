<script lang="ts">
  import type { Snippet } from "svelte";
  import { Bell, LogOut, Search, ShieldCheck } from "@lucide/svelte";
  import { Button } from "@/components/ui";
  import { api } from "@/lib/api";
  import { auth } from "@/lib/auth.svelte";
  import { toast } from "@/lib/toast.svelte";
  import { route } from "@/lib/router.svelte";
  import { cn } from "@/lib/utils";

  let { children }: { children: Snippet } = $props();
  const me = $derived(auth.me);
  const imp = $derived(me?.impersonation);
  const links = $derived([
    { href: "/", name: "Servers" }, { href: "/teams", name: "Teams" },
    { href: "/alerts", name: "Alerts" }, { href: "/account", name: "Account" },
    ...(me?.user.is_operator ? [{ href: "/admin", name: "Admin" }] : []),
  ]);
  const account = $derived(me?.user.id);
  let unread = $state(0);
  // Why the count is not final. Empty once the server has confirmed it.
  let countIssue = $state("");
  let searching = $state(false);
  let trigger = $state<HTMLButtonElement>();
  let busy = $state(false);

  // One poll per account. Switching accounts clears the count and drops answers
  // still on their way for the previous account.
  $effect(() => {
    unread = 0;
    countIssue = "";
    if (!account) return;
    let active = true;
    let sent = 0;
    let shown = 0;
    async function loadUnread() {
      const turn = ++sent;
      const r = await api<{ unread?: number; verification_pending?: boolean; verification_version?: number }>("/api/alerts/unread-count?cursor_version=2&ticket_alerts=1");
      // A slow answer must not replace a newer one.
      if (!active || turn < shown) return;
      shown = turn;
      if (!r.ok || typeof r.body.unread !== "number") {
        unread = 0;
        countIssue = "The alert count could not be loaded. It will be checked again automatically.";
        return;
      }
      unread = r.body.unread;
      const pending = r.body.verification_pending;
      // Like for the list, only the version marker makes an explicit false reliable.
      if (r.body.verification_version === 1 && pending === false) countIssue = "";
      else if (pending) countIssue = "There may be more unread alerts. Discord access could not be verified for every server. Open Alerts to check again.";
      else countIssue = "There may be more unread alerts. The server did not confirm that this count is complete.";
    }
    void loadUnread();
    const timer = window.setInterval(loadUnread, 60000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  });

  async function endSession(impersonating: boolean) {
    if (busy) return;
    busy = true;
    try {
      const r = await api(impersonating ? "/api/impersonation/stop" : "/api/logout", { method: "POST" });
      if (!r.ok) {
        toast(r.body.error || "Could not end the session. Please try again.", "err");
        return;
      }
      if (impersonating) {
        await auth.refresh();
        toast("Back to your account", "ok");
      } else {
        auth.setMe(null);
      }
    } finally { busy = false; }
  }

  function handleKey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      searching = !searching;
    }
  }
  function close() {
    searching = false;
    trigger?.focus();
  }
  function selected(href: string) {
    return route.pathname === href || (href === "/" ? route.pathname.startsWith("/servers/") : route.pathname.startsWith(href + "/"));
  }
</script>

<svelte:window onkeydown={handleKey} />
{#if me}
  <div class="flex min-h-screen flex-col">
    <header class="sticky top-0 z-20 border-b bg-card">
      <div class="mx-auto flex max-w-[1480px] flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3 sm:px-6 lg:gap-6">
        <a href="/" class="mr-auto inline-flex items-center gap-2 font-semibold tracking-tight lg:mr-0">
          <ShieldCheck class="size-6 text-primary" aria-hidden="true" /> ModShield
        </a>
        <nav class="order-last flex w-full max-w-full items-center gap-0.5 overflow-x-auto lg:order-none lg:mr-auto lg:w-auto" aria-label="Dashboard">
          {#each links as link}
            {@const issue = link.name === "Alerts" ? countIssue : ""}
            <a href={link.href} aria-current={selected(link.href) ? "page" : undefined}
              aria-describedby={issue ? "nav-alert-count-note" : undefined} title={issue || undefined}
              class={cn("flex shrink-0 items-center gap-1.5 rounded-md px-2 py-1.5 text-sm sm:px-3",
                selected(link.href) ? "bg-secondary text-foreground" : "text-muted-foreground hover:bg-secondary hover:text-foreground")}>
              {#if link.name === "Alerts"}<Bell class="hidden size-3.5 sm:block" />{/if}
              {link.name}
              {#if issue}
                <span class="rounded-full border border-dashed border-current px-1.5 text-[11px] font-semibold text-foreground">{unread ? `${Math.min(unread, 99)}+` : "…"}</span>
              {:else if link.name === "Alerts" && unread}
                <span class="rounded-full bg-primary px-1.5 text-[11px] font-semibold text-primary-foreground">{unread > 99 ? "99+" : unread}</span>
              {/if}
            </a>
          {/each}
          <!-- Outside the link, so its name stays "Alerts" plus the badge. -->
          {#if countIssue}<span id="nav-alert-count-note" hidden>Alert count incomplete</span>{/if}
        </nav>
        <button bind:this={trigger} class="flex h-8 items-center gap-2 rounded-md border px-2.5 text-sm text-muted-foreground hover:text-foreground"
          onclick={() => searching = true} aria-label="Search servers and settings" aria-haspopup="dialog" aria-keyshortcuts="Control+k Meta+k">
          <Search class="size-4" /><span class="hidden xl:inline">Search</span><kbd class="hidden text-xs md:inline">⌘ K</kbd>
        </button>
        <span class="hidden max-w-36 truncate text-sm text-muted-foreground sm:block">{me.user.name}</span>
        <Button size="sm" variant="outline" aria-label="Log out" disabled={busy} onclick={() => endSession(false)}>
          <LogOut aria-hidden="true" /><span class="hidden sm:inline">Log out</span>
        </Button>
      </div>
      {#if imp}
        <div class="bg-violet-700 px-4 py-2 text-sm text-white">
          <div class="mx-auto flex max-w-[1480px] flex-wrap items-center justify-between gap-2">
            <span>Viewing as <strong>{imp.target_name || me.user.name}</strong> · started by {imp.actor_name || imp.actor_id} ({imp.via === "team" ? "team owner" : "operator"})</span>
            <Button size="sm" class="bg-white text-zinc-900 hover:bg-zinc-100" disabled={busy} onclick={() => endSession(true)}>Stop impersonating</Button>
          </div>
        </div>
      {/if}
    </header>
    <main class="mx-auto w-full max-w-[1480px] min-w-0 flex-1 px-4 py-6 sm:px-6">{@render children()}</main>
    <footer class="px-4 py-6 text-center text-xs text-muted-foreground">
      ModShield · Ctrl/⌘ K to search · <a class="hover:underline" href="/legacy">Classic dashboard</a>
    </footer>
  </div>
  {#if searching}
    {#await import("./CommandPalette.svelte") then palette}
      <palette.default {close} />
    {:catch}
      <button onclick={close} class="fixed inset-x-0 top-14 z-50 bg-card p-3">Search is unavailable. Dismiss</button>
    {/await}
  {/if}
{/if}
