<script lang="ts">
  import { untrack } from "svelte";

  import { route, navigate } from "@/lib/router.svelte";
  import SettingsTools from "@/components/SettingsTools.svelte";
  import FieldEditor from "@/components/server/FieldEditor.svelte";
  import {
    Button,
    Card,
    CardContent,
    CardDescription,
    CardFooter,
    CardHeader,
    CardTitle,
    Input,
  } from "@/components/ui";
  import { useGuildPickers } from "@/hooks/useGuildPickers.svelte";
  import { api, jsonMethod } from "@/lib/api";
  import { auth } from "@/lib/auth.svelte";
  import { sectionsForPlatform, type SectionDef } from "@/lib/sections";
  import { toast } from "@/lib/toast.svelte";
  import { flattenServers } from "@/lib/types";
  import { cn } from "@/lib/utils";

  type ConfigMap = Record<string, Record<string, unknown>>;

  let {
    guildId,
    serverName,
    canWrite,
  }: { guildId: string; serverName: string; canWrite: boolean } = $props();

  const TOOLS = "__tools";

  const pickers = useGuildPickers(() => guildId);
  const sections = $derived(sectionsForPlatform(guildId));

  let cfg = $state.raw<ConfigMap | null>(null);
  let active = $state(
    untrack(() =>
      canWrite ? TOOLS : sectionsForPlatform(guildId)[0]?.key || "brand",
    ),
  );
  let q = $state("");
  let draft = $state.raw<Record<string, unknown>>({});
  let msg = $state("");
  let cfgSeq = 0;
  let editorRevision = $state(0);

  /** Rebuild the editable draft from the loaded config for the active section. */
  function syncDraft() {
    if (active === TOOLS) {
      draft = {};
      msg = "";
      return;
    }
    const sec = cfg?.[active];
    if (!sec) {
      draft = {};
      return;
    }
    const next: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(sec)) {
      if (k === "guild_id") continue;
      next[k] = v;
    }
    draft = next;
    msg = "";
  }

  async function reloadConfig() {
    const id = guildId;
    const mine = ++cfgSeq;
    const r = await api<ConfigMap>(`/api/guilds/${encodeURIComponent(id)}/config`);
    if (mine !== cfgSeq) return;
    if (r.ok) {
      cfg = r.body;
      editorRevision++;
      syncDraft();
    } else toast(r.body.error || "failed to load config", "err");
  }

  $effect(() => {
    void guildId;
    untrack(() => void reloadConfig());
  });

  // Follow the hash (including Back/Forward). A missing or unknown hash selects
  // the default section: Backup & recovery for writers, else the first section.
  // Never rewrites history; selectSection owns URL updates.
  $effect(() => {
    const hashKey = route.hash.slice(1);
    const fallback: string = canWrite ? TOOLS : sections[0]?.key || "brand";
    const key = hashKey && sections.some(section => section.key === hashKey) ? hashKey : fallback;
    untrack(() => {
      if (key !== active) {
        active = key;
        q = "";
        syncDraft();
      }
    });
  });

  function selectSection(key: string) {
    active = key;
    syncDraft();
    navigate(route.pathname + (key === TOOLS ? "" : "#" + key), true);
  }

  const filtered = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    if (!needle) return sections;
    return sections.filter(
      (s) =>
        s.label.toLowerCase().includes(needle) ||
        s.desc.toLowerCase().includes(needle) ||
        s.key.includes(needle),
    );
  });

  const groups = $derived.by(() => {
    const m = new Map<string, SectionDef[]>();
    for (const s of filtered) {
      const arr = m.get(s.group) || [];
      arr.push(s);
      m.set(s.group, arr);
    }
    return [...m.entries()];
  });

  const otherServers = $derived(
    auth.me ? flattenServers(auth.me).filter((s) => s.id !== guildId) : [],
  );

  const showToolsNav = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    return (
      canWrite &&
      (!needle ||
        "backup clone export import structure recovery snapshot".includes(
          needle,
        ) ||
        "tools".includes(needle))
    );
  });

  const meta = $derived(sections.find((s) => s.key === active));
  const isDiscord = $derived(
    !guildId.startsWith("tg:") && !guildId.startsWith("slack:"),
  );

  async function save() {
    if (active === TOOLS) return;
    const section = active;
    msg = "Saving…";
    const r = await api(
      `/api/guilds/${encodeURIComponent(guildId)}/config/${encodeURIComponent(section)}`,
      jsonMethod("PUT", draft),
    );
    if (r.ok) {
      if (active === section) msg = "✓ Saved";
      toast("Saved", "ok");
      await reloadConfig();
    } else {
      if (active === section) msg = "✗ " + (r.body.error || "failed");
      toast(r.body.error || "save failed", "err");
    }
  }

  function setField(key: string, v: unknown) {
    draft = { ...draft, [key]: v };
  }

  const navBtn = "mb-0.5 block w-full rounded-md px-2.5 py-1.5 text-left text-[13px]";
</script>

{#if !cfg}
  <p class="text-muted-foreground">Loading settings…</p>
{:else}
  <div class="grid gap-4 lg:grid-cols-[220px_minmax(0,1fr)]">
    <aside
      class="flex max-h-56 lg:sticky lg:top-20 lg:max-h-[calc(100vh-6rem)] flex-col gap-2 self-start rounded-lg border border-border bg-card p-2.5"
    >
      <Input
        type="search"
        placeholder="Search settings…"
        aria-label="Search settings"
        bind:value={q}
        class="h-8 text-sm"
      />
      <nav
        class="min-h-0 flex-1 space-y-3 overflow-y-auto"
        aria-label="Settings sections"
      >
        {#if showToolsNav}
          <div>
            <div
              class="mb-1 px-2 text-[11px] font-bold uppercase tracking-wide text-muted-foreground"
            >
              Tools
            </div>
            <button
              type="button"
              aria-current={active === TOOLS ? "page" : undefined}
              onclick={() => selectSection(TOOLS)}
              class={cn(
                navBtn,
                active === TOOLS
                  ? "bg-primary text-primary-foreground"
                  : "text-foreground hover:bg-secondary",
              )}
            >
              Backup &amp; recovery
            </button>
          </div>
        {/if}
        {#each groups as [group, items] (group)}
          <div>
            <div
              class="mb-1 px-2 text-[11px] font-bold uppercase tracking-wide text-muted-foreground"
            >
              {group}
            </div>
            {#each items as s (s.key)}
              <button
                type="button"
                aria-current={active === s.key ? "page" : undefined}
                onclick={() => selectSection(s.key)}
                class={cn(
                  navBtn,
                  active === s.key
                    ? "bg-primary text-primary-foreground"
                    : "text-foreground hover:bg-secondary",
                )}
              >
                {s.label}
              </button>
            {/each}
          </div>
        {/each}
      </nav>
    </aside>

    {#if active === TOOLS}
      <SettingsTools
        {guildId}
        {serverName}
        {otherServers}
        {isDiscord}
        onConfigChanged={() => void reloadConfig()}
      />
    {:else}
      <Card>
        <CardHeader>
          <CardTitle>{meta?.label || active}</CardTitle>
          <CardDescription>
            {meta?.desc}
            {#if !pickers.loading && (pickers.channels.length || pickers.roles.length)}
              <span class="mt-1 block text-xs">
                Channel/role fields suggest names from this server ({pickers.channels.length} channels{pickers.roles.length ? `, ${pickers.roles.length} roles` : ""}).
              </span>
            {/if}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-0 divide-y divide-border">
          {#key active + ":" + editorRevision}
            {#each Object.entries(draft) as [key, value] (key)}
              <FieldEditor
                fieldKey={key}
                {value}
                disabled={!canWrite}
                channels={pickers.channels}
                roles={pickers.roles}
                onChange={(v) => setField(key, v)}
              />
            {/each}
          {/key}
        </CardContent>
        {#if canWrite}
          <CardFooter class="gap-3">
            <Button type="button" onclick={() => void save()}>
              Save {meta?.label || active}
            </Button>
            <span
              role="status"
              class={cn(
                "text-sm",
                msg.startsWith("✓") && "text-green-500",
                msg.startsWith("✗") && "text-destructive",
              )}
            >
              {msg}
            </span>
          </CardFooter>
        {/if}
      </Card>
    {/if}
  </div>
{/if}
