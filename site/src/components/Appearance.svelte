<script lang="ts">
  import { onMount } from "svelte";
  type Shape = { radius: string; density: string };
  type Option = { label: string; description?: string };
  type Palette = Record<string, string>;
  type Theme = { mode: "custom" | "preset"; presetId: string; colors: Palette; colorScheme: string; shape: Shape };
  type Choice = Pick<Theme, "mode" | "presetId" | "shape"> & Partial<Theme>;
  type Engine = {
    catalog: { radiusOptions: Record<string, Option>; densityOptions: Record<string, Option>; defaultPreset: string; storageKey?: string };
    listPresets(): (Option & { id: string; colors: Palette })[];
    resolve(theme: Choice | null): Theme;
    load(): Choice | null;
    apply(choice: Choice): void;
    save(choice: Choice): void;
  };
  const groups = [
    ["Surfaces", [["bg", "Background"], ["bgSoft", "Soft background"], ["panel", "Panel"], ["panel2", "Secondary panel"], ["line", "Border"]]],
    ["Content", [["text", "Text"], ["muted", "Muted"]]],
    ["Brand", [["accent", "Accent"], ["accentHover", "Accent hover"], ["accentFg", "On accent"], ["ring", "Focus ring"]]],
    ["Status", [["success", "Success"], ["danger", "Danger"], ["warning", "Warning"]]],
  ] as const;
  const shapeLabels = [["radius", "Corner radius"], ["density", "Page density"]] as const;
  let engine = $state.raw<Engine>();
  let theme = $state.raw<Theme>();
  let draft = $state<Palette>({});
  let failed = $state(false);
  function refresh() {
    if (!engine) return;
    theme = engine.resolve(engine.load());
    draft = { ...theme.colors };
  }
  onMount(() => {
    /** Picks up the engine if `/theme.js` has run; never reports failure itself. */
    function tryInit(): boolean {
      if (engine) return true;
      const found = (window as Window & { ModshieldTheme?: Engine }).ModshieldTheme;
      if (!found) return false;
      engine = found;
      failed = false;
      // A lazy picker may have missed storage events before hydration.
      engine.apply(engine.load() ?? engine.resolve(null));
      refresh();
      return true;
    }
    /** Deferred scripts have all run by window `load`; only then is a missing engine final. */
    function settle() {
      if (!tryInit()) failed = true;
    }
    function onReady() {
      tryInit();
    }
    function onStorage(event: StorageEvent) {
      if (!engine) return;
      if (event.storageArea && event.storageArea !== window.localStorage) return;
      const key = engine.catalog.storageKey || "modshield_ui_theme";
      // `key === null` means localStorage.clear() in another tab.
      if (event.key !== null && event.key !== key) return;
      engine.apply(engine.load() ?? engine.resolve(null));
      refresh();
    }
    if (!tryInit()) {
      if (document.readyState === "complete") failed = true;
      else {
        document.addEventListener("DOMContentLoaded", onReady, { once: true });
        window.addEventListener("load", settle, { once: true });
      }
    }
    window.addEventListener("modshield-theme-change", refresh);
    window.addEventListener("storage", onStorage);
    return () => {
      document.removeEventListener("DOMContentLoaded", onReady);
      window.removeEventListener("load", settle);
      window.removeEventListener("modshield-theme-change", refresh);
      window.removeEventListener("storage", onStorage);
    };
  });

  function persist(choice: Choice) {
    engine?.apply(choice);
    engine?.save(choice);
    window.dispatchEvent(new Event("modshield-theme-change"));
  }
  function preset(id: string) {
    if (theme) persist({ mode:"preset", presetId:id, shape:theme.shape });
  }
  function shape(key: keyof Shape, value: string) {
    if (theme) persist({ ...theme, shape: { ...theme.shape, [key]: value } });
  }
  function applyColors() {
    if (theme) persist({ ...theme, mode:"custom", colors:{...draft} });
  }
  function hex(raw: string | undefined): string {
    // The theme engine accepts padded values such as " #123456 ", so trim before validating.
    const value = typeof raw === "string" ? raw.trim() : "";
    if (/^#[a-f0-9]{6}$/i.test(value)) return value;
    if (/^#[a-f0-9]{3}$/i.test(value)) return value.replace(/[a-f0-9]/gi, "$&$&");
    return "#888888";
  }
</script>

<div class="theme-picker-panel" data-control="theme-picker-panel">
  <header class="theme-picker-head">
    <strong class="theme-picker-title">Appearance</strong>
    <p class="theme-picker-hint">Choose a preset or adjust the colors and spacing. Changes are saved in this browser.</p>
  </header>
  {#if engine && theme}
    <section class="theme-section">
      <h3 class="theme-section-title">Presets</h3>
      <div class="theme-preset-grid" data-control="theme-preset-grid">
        {#each engine.listPresets() as item (item.id)}
          {const active = $derived(theme.mode === "preset" && theme.presetId === item.id)}
          <button type="button" class={["theme-preset-btn", { active }]} aria-pressed={active} onclick={() => preset(item.id)}>
            <span class="theme-preset-preview" aria-hidden="true">
              {#each ["bg", "panel", "accent", "text"] as key}<span style:background={item.colors[key]}></span>{/each}
            </span>
            <span class="theme-preset-meta">
              <span class="theme-preset-name">{item.label}</span>
              <span class="theme-preset-desc">{item.description || ""}</span>
            </span>
          </button>
        {/each}
      </div>
    </section>
    <section class="theme-section">
      <h3 class="theme-section-title">Shape &amp; spacing</h3>
      <div class="theme-shape-block">
        {#each shapeLabels as [key, label]}
          <div class="theme-shape-row">
            <span class="theme-shape-label">{label}</span>
            <div class="theme-seg" data-control={"theme-" + key + "-seg"} role="group" aria-label={label}>
              {#each Object.entries(key === "radius" ? engine.catalog.radiusOptions : engine.catalog.densityOptions) as [id, option]}
                <button type="button" class={{active: theme.shape[key] === id}} aria-pressed={theme.shape[key] === id} onclick={() => shape(key, id)}>{option.label}</button>
              {/each}
            </div>
          </div>
        {/each}
        <p class="theme-shape-note">{engine.catalog.densityOptions[theme.shape.density]?.description ?? ""}</p>
      </div>
    </section>
    <section class="theme-section theme-section-custom">
      <div class="theme-custom-head">
        <h3 class="theme-section-title">Custom colors</h3>
        <button type="button" class="theme-btn ghost" onclick={() => theme && preset(theme.presetId)}>Reset colors</button>
      </div>
      <div class="theme-custom-groups">
        {#each groups as [name, fields]}
          <div>
            <div class="theme-token-group-label">{name}</div>
            <div class="theme-token-grid">
              {#each fields as [token, label]}
                <label class="theme-field">{label}
                  <input type="color" data-token={token} value={hex(draft[token])} oninput={event => draft[token] = event.currentTarget.value} />
                </label>
              {/each}
            </div>
          </div>
        {/each}
      </div>
      <div class="theme-custom-actions">
        <button type="button" class="theme-btn primary" onclick={applyColors}>Apply colors</button>
        {#if theme.mode === "custom"}<span class="theme-custom-status" role="status">Custom theme active</span>{/if}
      </div>
    </section>
  {:else}
    <p class="theme-section" role="status">{failed ? "Appearance settings are unavailable." : "Loading presets…"}</p>
  {/if}
</div>

<style>
  .theme-picker-panel {
    position: absolute; right: 0; top: calc(100% + 12px);
    width: min(420px, 94vw);
    max-height: min(78vh, 640px); overflow: auto;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    padding: 0;
    box-shadow: 0 16px 40px rgba(var(--shadow-rgb, 0, 0, 0), .5);
    z-index: 40;
  }

  .theme-picker-head {
    padding: 16px 18px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--panel-2);
    border-radius: var(--radius) var(--radius) 0 0;
  }
  .theme-picker-title {
    display: block; font-size: 14px; font-weight: 650; color: var(--text);
    margin: 0 0 4px;
  }
  .theme-picker-hint {
    margin: 0; font-size: 12px; color: var(--muted); line-height: 1.45;
  }

  .theme-section {
    padding: 14px 18px 16px;
    border-bottom: 1px solid var(--line);
  }
  .theme-section:last-child { border-bottom: none; }
  .theme-section-title {
    margin: 0 0 10px;
    font-size: 11px; font-weight: 700;
    letter-spacing: 0.06em; text-transform: uppercase;
    color: var(--muted);
  }

  .theme-preset-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .theme-preset-btn {
    display: flex; flex-direction: column; gap: 8px;
    text-align: left;
    border: 1px solid var(--line);
    background: var(--bg-soft);
    border-radius: var(--radius-md, 8px);
    padding: 0;
    overflow: hidden;
    cursor: pointer; color: var(--text);
    font: inherit; font-size: 13px;
    transition: border-color .12s, box-shadow .12s;
  }
  .theme-preset-btn:hover { border-color: var(--accent); }
  .theme-preset-btn.active {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .theme-preset-preview {
    display: flex; height: 28px;
    border-bottom: 1px solid rgba(127,127,127,.2);
  }
  .theme-preset-preview span { flex: 1; }
  .theme-preset-meta {
    display: flex; flex-direction: column; gap: 3px;
    padding: 8px 10px 10px;
  }
  .theme-preset-name { font-weight: 650; font-size: 13px; line-height: 1.25; }
  .theme-preset-desc {
    font-size: 11px; color: var(--muted); line-height: 1.35;
  }

  .theme-shape-block { display: flex; flex-direction: column; gap: 12px; }
  .theme-shape-row { display: flex; flex-direction: column; gap: 6px; }
  .theme-shape-label {
    font-size: 12px; color: var(--text); font-weight: 500;
  }
  .theme-shape-note {
    margin: 0; font-size: 11px; color: var(--muted); line-height: 1.4;
  }

  .theme-seg {
    display: flex; flex-wrap: wrap; gap: 6px;
  }
  .theme-seg button {
    flex: 1 1 auto;
    min-width: 0;
    font: inherit; font-size: 12px; font-weight: 600;
    padding: 8px 10px;
    border-radius: var(--radius-sm, 6px);
    border: 1px solid var(--line);
    background: var(--bg-soft);
    color: var(--muted);
    cursor: pointer;
    transition: border-color .12s, background .12s, color .12s;
  }
  .theme-seg button:hover { color: var(--text); border-color: var(--accent); }
  .theme-seg button.active {
    background: var(--accent);
    border-color: transparent;
    color: var(--accent-fg, #fff);
  }

  .theme-custom-head {
    display: flex; align-items: center; justify-content: space-between;
    gap: 12px; margin-bottom: 4px;
  }
  .theme-custom-head .theme-section-title { margin: 0; }

  .theme-custom-groups {
    display: flex; flex-direction: column; gap: 14px;
  }
  .theme-token-group-label {
    font-size: 11px; font-weight: 600; color: var(--muted);
    margin: 0 0 8px;
  }
  .theme-token-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .theme-field {
    display: flex; flex-direction: column; gap: 6px;
    font-size: 12px; color: var(--muted);
  }
  .theme-field input[type="color"] {
    width: 100%; height: 36px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm, 6px);
    background: var(--bg);
    padding: 3px;
    cursor: pointer;
  }

  .theme-custom-actions {
    display: flex; flex-wrap: wrap; align-items: center;
    gap: 10px; margin-top: 14px;
  }
  .theme-custom-status {
    font-size: 11px; color: var(--muted);
  }

  .theme-btn {
    font: inherit; font-size: 13px; font-weight: 600;
    border-radius: var(--radius-sm, 6px);
    padding: 9px 14px;
    border: 1px solid var(--line);
    cursor: pointer;
  }
  .theme-btn.primary {
    background: var(--accent);
    color: var(--accent-fg, #fff);
    border-color: transparent;
  }
  .theme-btn.primary:hover { filter: brightness(1.05); }
  .theme-btn.ghost {
    background: transparent; color: var(--muted);
    padding: 6px 8px; font-size: 12px; font-weight: 500;
  }
  .theme-btn.ghost:hover { color: var(--text); }

  @media (max-width: 760px) {

    .theme-picker-panel { right: -8px; width: min(380px, 94vw); }
  }
  :global(.menu-theme) .theme-picker-panel {
    position: static;
    width: 100%;
    margin-block-start: 0.6rem;
    max-height: none;
    box-shadow: none;
  }
  :global(.menu-theme) .theme-preset-grid { grid-template-columns: 1fr; }
</style>
