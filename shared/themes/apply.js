/**
 * Shared theme apply helper (vanilla ESM / browser).
 * The website and both dashboards load the generated theme.js at startup.
 */
import catalog from "./presets.json" with { type: "json" };

export const THEME_STORAGE_KEY = catalog.storageKey || "modshield_ui_theme";
export const THEME_CATALOG = catalog;

/** Map semantic tokens → CSS custom properties (site + classic + Svelte). */
export const CSS_VAR_MAP = {
  bg: ["--bg", "--background", "--ms-bg"],
  bgSoft: ["--bg-soft", "--ms-bg-soft"],
  panel: ["--panel", "--card", "--popover", "--ms-panel"],
  panel2: ["--panel-2", "--panel2", "--secondary", "--muted", "--ms-panel-2"],
  line: ["--line", "--border", "--input", "--ms-line"],
  text: ["--text", "--foreground", "--card-foreground", "--popover-foreground", "--secondary-foreground", "--accent-foreground", "--ms-text"],
  muted: ["--muted", "--muted-foreground", "--ms-muted"],
  accent: ["--accent", "--primary", "--ring", "--ms-accent"],
  accentHover: ["--accent-hover", "--ms-accent-hover"],
  accentFg: ["--accent-fg", "--primary-foreground", "--ms-accent-fg"],
  success: ["--green", "--success", "--ms-success"],
  danger: ["--red", "--destructive", "--ms-danger"],
  warning: ["--warning", "--ms-warning"],
  ring: ["--ring", "--ms-ring"],
  navBg: ["--nav-bg", "--ms-nav-bg"],
  shadow: ["--shadow-rgb", "--ms-shadow-rgb"],
};

export function listPresets() {
  return Object.entries(catalog.presets).map(([id, p]) => ({
    id,
    label: p.label,
    description: p.description,
    colorScheme: p.colorScheme,
    preview: {
      bg: p.colors.bg,
      panel: p.colors.panel,
      accent: p.colors.accent,
      text: p.colors.text,
    },
  }));
}

export function getPreset(id) {
  return catalog.presets[id] || null;
}

export function defaultShape() {
  const d = catalog.defaultShape || { radius: "md", density: "comfortable" };
  return { radius: d.radius || "md", density: d.density || "comfortable" };
}

export function normalizeShape(shape) {
  const base = defaultShape();
  if (!shape || typeof shape !== "object") return base;
  const radius =
    shape.radius && catalog.radiusOptions?.[shape.radius]
      ? shape.radius
      : base.radius;
  const density =
    shape.density && catalog.densityOptions?.[shape.density]
      ? shape.density
      : base.density;
  return { radius, density };
}

export function resolveTheme(state) {
  const shape = normalizeShape(state?.shape);
  if (!state || typeof state !== "object") {
    return {
      mode: "preset",
      presetId: catalog.defaultPreset,
      colors: { ...catalog.presets[catalog.defaultPreset].colors },
      colorScheme: catalog.presets[catalog.defaultPreset].colorScheme,
      shape,
    };
  }
  if (state.mode === "custom" && state.colors && typeof state.colors === "object") {
    const base = catalog.presets[state.presetId || catalog.defaultPreset]?.colors
      || catalog.presets[catalog.defaultPreset].colors;
    const colors = { ...base, ...state.colors };
    const colorScheme =
      state.colorScheme ||
      (luminance(colors.bg) > 0.45 ? "light" : "dark");
    return { mode: "custom", presetId: state.presetId || "custom", colors, colorScheme, shape };
  }
  const id = state.presetId && catalog.presets[state.presetId]
    ? state.presetId
    : catalog.defaultPreset;
  const p = catalog.presets[id];
  return {
    mode: "preset",
    presetId: id,
    colors: { ...p.colors },
    colorScheme: p.colorScheme,
    shape,
  };
}

function luminance(hex) {
  const n = parseHex(hex);
  if (!n) return 0;
  const r = ((n >> 16) & 255) / 255;
  const g = ((n >> 8) & 255) / 255;
  const b = (n & 255) / 255;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function parseHex(hex) {
  if (!hex || typeof hex !== "string") return null;
  let h = hex.trim().replace(/^#/, "");
  if (h.length === 3) h = h.split("").map((c) => c + c).join("");
  if (!/^[0-9a-fA-F]{6}$/.test(h)) return null;
  return parseInt(h, 16);
}

function applyShape(el, shape) {
  const s = normalizeShape(shape);
  el.dataset.radius = s.radius;
  el.dataset.density = s.density;

  const radiusPx = catalog.radiusOptions?.[s.radius]?.value || "10px";
  const n = parseFloat(radiusPx) || 0;
  el.style.setProperty("--radius", radiusPx);
  el.style.setProperty("--radius-sm", `${Math.max(0, n - 4)}px`);
  el.style.setProperty("--radius-md", `${Math.max(0, n - 2)}px`);
  el.style.setProperty("--radius-lg", radiusPx);
  el.style.setProperty("--radius-xl", `${n + 4}px`);

  const dens =
    catalog.densityOptions?.[s.density] ||
    catalog.densityOptions?.comfortable;
  if (dens?.vars) {
    for (const [k, v] of Object.entries(dens.vars)) {
      el.style.setProperty(k, v);
    }
  }
}

/** Apply resolved theme to a document element (usually document.documentElement). */
export function applyThemeToElement(el, state) {
  const resolved = resolveTheme(state);
  const { colors, colorScheme } = resolved;
  el.dataset.theme = resolved.presetId;
  el.dataset.themeMode = resolved.mode;
  el.style.colorScheme = colorScheme;
  el.setAttribute("data-color-scheme", colorScheme);

  for (const [token, value] of Object.entries(colors)) {
    const vars = CSS_VAR_MAP[token] || [`--ms-${token}`];
    for (const v of vars) {
      el.style.setProperty(v, value);
    }
  }

  if (colors.navBg) el.style.setProperty("--nav-bg", colors.navBg);
  if (colors.shadow) {
    el.style.setProperty("--shadow-rgb", colors.shadow);
  }

  applyShape(el, resolved.shape);

  return resolved;
}

export function loadStoredTheme() {
  try {
    const raw = localStorage.getItem(THEME_STORAGE_KEY);
    if (!raw) return null;
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

export function saveThemeState(state) {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, JSON.stringify(state));
  } catch {
    /* ignore quota / private mode */
  }
}

export function clearStoredTheme() {
  try {
    localStorage.removeItem(THEME_STORAGE_KEY);
  } catch {
    /* ignore */
  }
}

/** Bootstrap: load storage and apply. Returns resolved theme. */
export function bootstrapTheme(el = typeof document !== "undefined" ? document.documentElement : null) {
  if (!el) return null;
  const stored = loadStoredTheme();
  const state = stored || { mode: "preset", presetId: catalog.defaultPreset };
  return applyThemeToElement(el, state);
}
