<script lang="ts">
  import { onMount, tick } from "svelte";
  import { Search, CornerDownLeft } from "@lucide/svelte";
  import { auth } from "@/lib/auth.svelte";
  import { SECTIONS } from "@/lib/sections";
  import { flattenServers } from "@/lib/types";
  import { navigate, route } from "@/lib/router.svelte";
  let { close }: { close: () => void } = $props();

  type Entry = { title: string; detail: string; href: string; tags: string };
  const tabs = [
    ["settings", "Settings", "config filters"], ["setup", "Setup checklist", "onboarding"],
    ["health", "Health", "score"], ["analytics", "Analytics", "charts widgets"],
    ["audit", "Config audit", "history"], ["cases", "Cases", "modlog"],
    ["tickets", "Tickets", "support queues"], ["strikes", "Strikes", "warnings"],
    ["jails", "Jails", "quarantine"],
  ];
  const entries = $derived.by(() => {
    const me = auth.me;
    if (!me) return [];
    const items: Entry[] = [];
    function add(title: string, detail: string, href: string, tags = "") {
      items.push({title, detail, href, tags});
    }
    add("Servers", "Dashboard", "/", "home");
    add("Teams", "Members and invites", "/teams", "org members invites");
    add("Account", "Profile, billing and appearance", "/account", "theme password link");
    add("Alerts", "Notifications", "/alerts", "inbox");
    if (me.user.is_operator) add("Admin", "Operator console", "/admin", "leads metrics settings accounts");
    const guilds = flattenServers(me);
    for (const g of guilds) {
      const prefix = "/servers/" + encodeURIComponent(g.id);
      add(g.name, [g.teamName,g.platform,g.role].filter(Boolean).join(" · ") || "Server", prefix, "guild " + g.id);
    }
    for (const t of me.teams) add(t.name, "Team · " + t.role, "/teams/" + encodeURIComponent(t.id), "team members invites");
    const focus = guilds.find(g => route.pathname === "/servers/" + encodeURIComponent(g.id)) ?? guilds[0];
    if (focus) {
      for (const sec of SECTIONS) {
        add(sec.label, focus.name + " · " + sec.group, "/servers/" + encodeURIComponent(focus.id) + "#" + sec.key, sec.key + " " + sec.desc);
      }
    }
    for (const g of guilds) {
      for (const [tab, title, tags] of tabs) {
        add(g.name + " · " + title, "Server", "/servers/" + encodeURIComponent(g.id) + "?tab=" + tab, tags + " " + g.id);
      }
    }
    return items;
  });

  let dialog: HTMLDialogElement;
  let input: HTMLInputElement;
  let term = $state("");
  let active = $state(0);
  const hits = $derived.by(() => {
    const q = term.trim().toLowerCase();
    if (!q) return entries.slice(0,40);
    const words = q.split(/\s+/);
    return entries.map(item => {
      const text = [item.title,item.detail,item.tags].join(" ").toLowerCase();
      return { item, score: text.startsWith(q) ? 3 : text.includes(q) ? 2 : words.every(w => text.includes(w)) ? 1 : 0 };
    }).filter(row => row.score).sort((a,b) => b.score - a.score).slice(0,40).map(row => row.item);
  });
  function go(entry: Entry) { close(); navigate(entry.href); }
  async function arrow(event: KeyboardEvent) {
    if (!hits.length) return;
    if (event.key === "Enter") {
      event.preventDefault();
      go(hits[active]);
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      active = (active + (event.key === "ArrowUp" ? -1 : 1) + hits.length) % hits.length;
      await tick();
      document.getElementById("result-" + active)?.scrollIntoView({block:"nearest"});
    }
  }
  onMount(() => {
    dialog.showModal();
    input.focus();
    return () => dialog.close();
  });
</script>
<dialog bind:this={dialog} oncancel={close} aria-label="Search servers and settings"
  class="mx-auto mt-[10vh] w-[min(94vw,36rem)] overflow-hidden rounded-xl border bg-card text-foreground shadow-xl backdrop:bg-black/50">
  <div class="flex items-center gap-3 border-b px-4 py-3">
    <Search class="size-4 text-muted-foreground" />
    <input bind:this={input} bind:value={term} oninput={() => active = 0} onkeydown={arrow} autocomplete="off"
      class="min-w-0 flex-1 text-sm outline-none" placeholder="Search servers, teams and settings" aria-label="Search"
      role="combobox" aria-controls="results" aria-expanded="true" aria-activedescendant={hits.length ? "result-" + active : undefined} />
    <button class="rounded border px-1.5 py-0.5 text-xs text-muted-foreground" onclick={close}>Esc</button>
  </div>
  <div id="results" role="listbox" aria-label="Search results" class="max-h-[55vh] overflow-y-auto p-2">
    {#each hits as entry, i}
      <button role="option" aria-selected={i === active} id={"result-" + i} tabindex="-1"
        class="flex w-full items-center gap-3 rounded-md px-3 py-2 text-left hover:bg-secondary aria-selected:bg-secondary"
        onclick={() => go(entry)}>
        <span class="min-w-0 flex-1">
          <span class="block truncate text-sm font-medium">{entry.title}</span>
          <span class="block truncate text-xs text-muted-foreground">{entry.detail}</span>
        </span>
        {#if active === i}<CornerDownLeft class="size-4 text-muted-foreground" />{/if}
      </button>
    {:else}
      <p class="p-6 text-center text-sm text-muted-foreground">No matching servers or settings.</p>
    {/each}
  </div>
</dialog>
