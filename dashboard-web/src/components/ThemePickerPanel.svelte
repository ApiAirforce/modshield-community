<script lang="ts">
  import { untrack } from "svelte";

  import { Button } from "@/components/ui";
  import {
    getThemeApi,
    shapeOf,
    toColorInput,
    TOKEN_GROUPS,
    type ThemeApi,
    type ThemeShape,
  } from "@/components/themeEngine";
  import { api, jsonMethod } from "@/lib/api";
  import { auth } from "@/lib/auth.svelte";
  import { toast } from "@/lib/toast.svelte";
  import { cn } from "@/lib/utils";

  let { compact = false }: { compact?: boolean } = $props();

  const themeApi: ThemeApi | undefined = getThemeApi();
  const SWATCH_KEYS = ["bg", "panel", "accent", "text"] as const;
  const FALLBACK_SHAPE: ThemeShape = { radius: "md", density: "comfortable" };

  let tick = $state(0);

  // Sync the server-stored theme (or local bootstrap) whenever it changes.
  $effect(() => {
    const server = auth.me?.user?.ui_theme;
    if (!themeApi) return;
    untrack(() => {
      if (server && typeof server === "object") {
        themeApi.apply(server);
        themeApi.save(server);
      } else {
        themeApi.bootstrap();
      }
      tick += 1;
    });
  });

  const resolved = $derived.by(() => {
    void tick;
    if (!themeApi) return null;
    return themeApi.resolve(
      themeApi.load() || {
        mode: "preset",
        presetId: themeApi.catalog.defaultPreset,
      },
    );
  });

  const presets = $derived.by(() => {
    void tick;
    return themeApi?.listPresets() || [];
  });
  const shape = $derived(
    themeApi ? shapeOf(themeApi, resolved) : FALLBACK_SHAPE,
  );
  const radiusOptions = themeApi?.catalog.radiusOptions || {};
  const densityOptions = themeApi?.catalog.densityOptions || {};

  async function persist(state: unknown) {
    if (!themeApi) return;
    themeApi.apply(state);
    themeApi.save(state);
    tick += 1;
    if (auth.me) {
      const r = await api("/api/me/theme", jsonMethod("PUT", state));
      if (r.ok) {
        await auth.refresh();
      } else if (r.status !== 401) {
        toast(r.body.error || "could not save theme to account", "err");
      }
    }
  }

  function selectPreset(id: string) {
    void persist({ mode: "preset", presetId: id, shape });
  }

  function setShape(next: ThemeShape) {
    if (!resolved) return;
    if (resolved.mode === "custom") {
      void persist({
        mode: "custom",
        presetId: resolved.presetId,
        colors: resolved.colors,
        colorScheme: resolved.colorScheme,
        shape: next,
      });
    } else {
      void persist({
        mode: "preset",
        presetId: resolved.presetId,
        shape: next,
      });
    }
  }

  function applyCustom(form: HTMLFormElement) {
    if (!resolved) return;
    const colors = { ...resolved.colors };
    const data = new FormData(form);
    for (const [k, v] of data.entries()) {
      if (typeof v === "string") colors[k] = v;
    }
    void persist({
      mode: "custom",
      presetId: resolved.presetId,
      colors,
      colorScheme: resolved.colorScheme,
      shape,
    });
  }

  function resetCustom() {
    if (!resolved || !themeApi) return;
    const id =
      resolved.presetId && themeApi.catalog.presets[resolved.presetId]
        ? resolved.presetId
        : themeApi.catalog.defaultPreset;
    void persist({ mode: "preset", presetId: id, shape });
  }

  function onSubmit(e: SubmitEvent & { currentTarget: HTMLFormElement }) {
    e.preventDefault();
    applyCustom(e.currentTarget);
  }
</script>

{#if !themeApi}
  <p class="text-sm text-muted-foreground">
    Theme engine loading… refresh if this persists.
  </p>
{:else}
  <div class={cn("space-y-6", compact && "space-y-4")}>
    <!-- Presets -->
    <section class="space-y-3">
      <h3
        class="text-[11px] font-bold uppercase tracking-wider text-muted-foreground"
      >
        Presets
      </h3>
      <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
        {#each presets as p (p.id)}
          {const active = $derived(resolved?.mode === "preset" && resolved.presetId === p.id)}
          <button
            type="button"
            onclick={() => selectPreset(p.id)}
            aria-pressed={active}
            class={cn(
              "overflow-hidden rounded-lg border text-left transition-colors",
              active
                ? "border-primary ring-1 ring-primary"
                : "border-border hover:border-primary/60",
            )}
          >
            <span class="flex h-7">
              {#each SWATCH_KEYS as k (k)}
                <span class="flex-1" style:background={p.colors[k]}></span>
              {/each}
            </span>
            <span class="block space-y-0.5 px-3 py-2.5">
              <span class="block text-sm font-semibold leading-tight">
                {p.label}
              </span>
              {#if !compact}
                <span
                  class="block text-[11px] leading-snug text-muted-foreground"
                >
                  {p.description}
                </span>
              {/if}
            </span>
          </button>
        {/each}
      </div>
    </section>

    <!-- Shape -->
    <section class="space-y-3 border-t border-border pt-5">
      <h3
        class="text-[11px] font-bold uppercase tracking-wider text-muted-foreground"
      >
        Shape &amp; spacing
      </h3>
      <div class="space-y-4">
        <div class="space-y-2">
          <p class="text-xs font-medium">Corner radius</p>
          <div class="flex flex-wrap gap-2">
            {#each Object.entries(radiusOptions) as [id, opt] (id)}
              <button
                type="button"
                aria-pressed={shape.radius === id}
                onclick={() => setShape({ ...shape, radius: id })}
                class={cn(
                  "min-w-[4.5rem] flex-1 rounded-md border px-3 py-2 text-xs font-semibold transition-colors",
                  shape.radius === id
                    ? "border-transparent bg-primary text-primary-foreground"
                    : "border-border bg-background text-muted-foreground hover:border-primary/60 hover:text-foreground",
                )}
              >
                {opt.label}
              </button>
            {/each}
          </div>
        </div>
        <div class="space-y-2">
          <p class="text-xs font-medium">Page density</p>
          <div class="flex flex-wrap gap-2">
            {#each Object.entries(densityOptions) as [id, opt] (id)}
              <button
                type="button"
                title={opt.description}
                aria-pressed={shape.density === id}
                onclick={() => setShape({ ...shape, density: id })}
                class={cn(
                  "min-w-[5.5rem] flex-1 rounded-md border px-3 py-2 text-xs font-semibold transition-colors",
                  shape.density === id
                    ? "border-transparent bg-primary text-primary-foreground"
                    : "border-border bg-background text-muted-foreground hover:border-primary/60 hover:text-foreground",
                )}
              >
                {opt.label}
              </button>
            {/each}
          </div>
          <p class="text-[11px] leading-snug text-muted-foreground">
            {densityOptions[shape.density]?.description ||
              "Adjusts padding, section gaps, and control sizes across the UI."}
          </p>
        </div>
      </div>
    </section>

    <!-- Custom colors -->
    <form class="space-y-4 border-t border-border pt-5" onsubmit={onSubmit}>
      <div class="flex items-center justify-between gap-3">
        <h3
          class="text-[11px] font-bold uppercase tracking-wider text-muted-foreground"
        >
          Custom colors
        </h3>
        <Button type="button" variant="ghost" size="sm" onclick={resetCustom}>
          Reset colors
        </Button>
      </div>
      <div class="space-y-5">
        {#each TOKEN_GROUPS as group (group.label)}
          <div class="space-y-2.5">
            <p class="text-xs font-medium text-muted-foreground">
              {group.label}
            </p>
            <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {#each group.tokens as [tok, label] (tok)}
                <label class="flex flex-col gap-1.5 text-xs text-muted-foreground">
                  {label}
                  {#key `${tick}-${tok}-${resolved?.colors[tok]}`}
                    <input
                      type="color"
                      name={tok}
                      value={toColorInput(resolved?.colors[tok])}
                      class="h-9 w-full cursor-pointer rounded-md border border-border bg-background p-1"
                    />
                  {/key}
                </label>
              {/each}
            </div>
          </div>
        {/each}
      </div>
      <div class="flex flex-wrap items-center gap-3">
        <Button type="submit" size="sm">Apply colors</Button>
        {#if resolved?.mode === "custom"}
          <p class="text-xs text-muted-foreground">
            Custom theme active (based on {resolved.presetId}).
          </p>
        {/if}
      </div>
    </form>
  </div>
{/if}
