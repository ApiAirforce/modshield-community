<script lang="ts">
  import { onMount, type Snippet } from "svelte";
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
  let unread = $state(0);
  let searching = $state(false);
  let trigger = $state<HTMLButtonElement>();
  let busy = $state(false);

  async function loadUnread() {
    const r = await api<{ unread?: number }>("/api/alerts/unread-count");
    if (r.ok) unread = Number(r.body.unread) || 0;
  }
  onMount(() => {
    void loadUnread();
    const timer = window.setInterval(loadUnread, 60000);
    return () => clearInterval(timer);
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
            <a href={link.href} aria-current={selected(link.href) ? "page" : undefined}
              class={cn("flex shrink-0 items-center gap-1.5 rounded-md px-2 py-1.5 text-sm sm:px-3",
                selected(link.href) ? "bg-secondary text-foreground" : "text-muted-foreground hover:bg-secondary hover:text-foreground")}>
              {#if link.name === "Alerts"}<Bell class="hidden size-3.5 sm:block" />{/if}
              {link.name}
              {#if link.name === "Alerts" && unread}
                <span class="rounded-full bg-primary px-1.5 text-[11px] font-semibold text-primary-foreground">{unread > 99 ? "99+" : unread}</span>
              {/if}
            </a>
          {/each}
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
