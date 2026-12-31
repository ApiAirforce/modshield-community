<script lang="ts">
  import { onMount } from "svelte";
  import { auth } from "@/lib/auth.svelte";
  import { notice } from "@/lib/toast.svelte";
  import { listen, navigate, route } from "@/lib/router.svelte";
  import Layout from "@/components/Layout.svelte";
  import { Button } from "@/components/ui";

  onMount(() => {
    void auth.refresh();
    return listen();
  });

  function selectPage(path: string, operator: boolean) {
    switch (path) {
      case "/": return import("./views/HomePage.svelte").then(m => ({kind: "plain" as const, View: m.default}));
      case "/teams": return import("./views/TeamsPage.svelte").then(m => ({kind: "plain" as const, View: m.default}));
      case "/alerts": return import("./views/AlertsPage.svelte").then(m => ({kind: "plain" as const, View: m.default}));
      case "/account": return import("./views/AccountPage.svelte").then(m => ({kind: "plain" as const, View: m.default}));
      case "/admin": return operator ? import("./views/AdminPage.svelte").then(m => ({kind: "plain" as const, View: m.default})) : null;
    }
    if (/^\/teams\/[^/]+$/.test(path)) return import("./views/TeamDetailPage.svelte").then(m => ({kind: "team" as const, View: m.default}));
    if (/^\/servers\/[^/]+$/.test(path)) return import("./views/ServerPage.svelte").then(m => ({kind: "guild" as const, View: m.default}));
    return null;
  }
  function parseId(path: string) {
    try { return decodeURIComponent(path.split("/")[2] ?? ""); }
    catch { return ""; }
  }
  const member = $derived(auth.me?.user);
  // Depend only on primitives so a same-account session refresh, which replaces
  // the user object, reuses the import promise and keeps the view mounted.
  const memberId = $derived(member?.id);
  const operator = $derived(!!member?.is_operator);
  const page = $derived(memberId !== undefined ? selectPage(route.pathname, operator) : null);
  const id = $derived(parseId(route.pathname));
  $effect(() => {
    if (member && (!page || (/^\/(teams|servers)\//.test(route.pathname) && !id))) navigate("/", true);
  });
</script>

{#snippet loading()}
  <div class="grid min-h-48 place-items-center text-sm text-muted-foreground" role="status">Loading…</div>
{/snippet}
{#snippet failed()}
  <div class="mx-auto my-16 max-w-sm space-y-4 p-6 text-center" role="alert">
    <h1 class="font-semibold">Unable to load the dashboard</h1>
    <p class="text-sm text-muted-foreground">Check your connection and try again.</p>
    <Button onclick={() => location.reload()}>Reload</Button>
  </div>
{/snippet}

{#if auth.loading}
  {@render loading()}
{:else if auth.unavailable}
  {@render failed()}
{:else if !member}
  {#await import("./views/LoginPage.svelte")}
    {@render loading()}
  {:then login}
    <login.default />
  {:catch}
    {@render failed()}
  {/await}
{:else}
  {#key memberId}
    <Layout>
      {#key route.pathname}
        {#if page}
          {#await page}
            {@render loading()}
          {:then view}
            {#if view.kind === "guild"}
              <view.View guildId={id} />
            {:else if view.kind === "team"}
              <view.View tid={id} />
            {:else}
              <view.View />
            {/if}
          {:catch}
            {@render failed()}
          {/await}
        {/if}
      {/key}
    </Layout>
  {/key}
{/if}
{#if notice.message}
  <div class={["fixed bottom-6 left-1/2 z-50 max-w-[90vw] -translate-x-1/2 rounded-lg border bg-card px-4 py-3 text-sm shadow-lg", {"border-destructive": notice.kind === "err", "border-green-600": notice.kind === "ok"}]} role="status">
    {notice.message}
  </div>
{/if}
