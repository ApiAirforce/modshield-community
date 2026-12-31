/**
 * Generates:
 *   - shared/themes/presets.css  (data-theme=… rule blocks)
 *   - bot/src/web/theme.js
 *   - site/public/theme.js
 *   - dashboard-web/public/theme.js
 *   - app-local theme-presets.css copies
 *
 * Run from repo root: node shared/themes/generate.mjs
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(__dirname, "../..");
const catalog = JSON.parse(
  fs.readFileSync(path.join(__dirname, "presets.json"), "utf8"),
);

const CSS_VAR_MAP = {
  bg: ["--bg", "--background", "--ms-bg"],
  bgSoft: ["--bg-soft", "--ms-bg-soft"],
  panel: ["--panel", "--card", "--popover", "--ms-panel"],
  panel2: ["--panel-2", "--panel2", "--secondary", "--ms-panel-2"],
  line: ["--line", "--border", "--input", "--ms-line"],
  text: [
    "--text",
    "--foreground",
    "--card-foreground",
    "--popover-foreground",
    "--secondary-foreground",
    "--ms-text",
  ],
  muted: ["--muted", "--muted-foreground", "--ms-muted"],
  accent: ["--accent", "--primary", "--ms-accent"],
  accentHover: ["--accent-hover", "--ms-accent-hover"],
  accentFg: ["--accent-fg", "--primary-foreground", "--ms-accent-fg"],
  success: ["--green", "--success", "--ms-success"],
  danger: ["--red", "--destructive", "--ms-danger"],
  warning: ["--warning", "--ms-warning"],
  ring: ["--ring", "--ms-ring"],
  navBg: ["--nav-bg", "--ms-nav-bg"],
  shadow: ["--shadow-rgb", "--ms-shadow-rgb"],
};

const SHAPE_VAR_KEYS = [
  "--space-1",
  "--space-2",
  "--space-3",
  "--space-4",
  "--space-5",
  "--section-y",
  "--card-pad-y",
  "--card-pad-x",
  "--grid-gap",
  "--control-py",
  "--control-px",
  "--nav-h",
  "--content-pad-x",
  "--radius",
  "--radius-sm",
  "--radius-md",
  "--radius-lg",
  "--radius-xl",
];

let css =
  "/* AUTO-GENERATED from shared/themes/presets.json — run: node shared/themes/generate.mjs */\n\n";

for (const [id, p] of Object.entries(catalog.presets)) {
  css += `html[data-theme="${id}"] {\n  color-scheme: ${p.colorScheme};\n`;
  for (const [tok, val] of Object.entries(p.colors)) {
    for (const v of CSS_VAR_MAP[tok] || [`--ms-${tok}`]) {
      css += `  ${v}: ${val};\n`;
    }
  }
  css += "}\n\n";
}

fs.writeFileSync(path.join(__dirname, "presets.css"), css);

const themeJs = `(function (global) {
  "use strict";
  var catalog = ${JSON.stringify(catalog)};
  var CSS_VAR_MAP = ${JSON.stringify(CSS_VAR_MAP)};
  var SHAPE_VAR_KEYS = ${JSON.stringify(SHAPE_VAR_KEYS)};
  var KEY = catalog.storageKey || "modshield_ui_theme";

  function defaultShape() {
    var d = catalog.defaultShape || { radius: "md", density: "comfortable" };
    return { radius: d.radius || "md", density: d.density || "comfortable" };
  }

  function normalizeShape(shape) {
    var base = defaultShape();
    if (!shape || typeof shape !== "object") return base;
    var radius = shape.radius && catalog.radiusOptions && catalog.radiusOptions[shape.radius]
      ? shape.radius
      : base.radius;
    var density = shape.density && catalog.densityOptions && catalog.densityOptions[shape.density]
      ? shape.density
      : base.density;
    return { radius: radius, density: density };
  }

  function resolveTheme(state) {
    var shape = normalizeShape(state && state.shape);
    if (!state || typeof state !== "object") {
      var d = catalog.defaultPreset;
      return {
        mode: "preset",
        presetId: d,
        colors: Object.assign({}, catalog.presets[d].colors),
        colorScheme: catalog.presets[d].colorScheme,
        shape: shape,
      };
    }
    if (state.mode === "custom" && state.colors) {
      var baseId =
        state.presetId && catalog.presets[state.presetId]
          ? state.presetId
          : catalog.defaultPreset;
      var colors = Object.assign(
        {},
        catalog.presets[baseId].colors,
        state.colors,
      );
      return {
        mode: "custom",
        presetId: state.presetId || "custom",
        colors: colors,
        colorScheme: state.colorScheme || "dark",
        shape: shape,
      };
    }
    var id =
      state.presetId && catalog.presets[state.presetId]
        ? state.presetId
        : catalog.defaultPreset;
    var p = catalog.presets[id];
    return {
      mode: "preset",
      presetId: id,
      colors: Object.assign({}, p.colors),
      colorScheme: p.colorScheme,
      shape: shape,
    };
  }

  function applyShape(el, shape) {
    shape = normalizeShape(shape);
    el.dataset.radius = shape.radius;
    el.dataset.density = shape.density;

    var radiusPx =
      (catalog.radiusOptions &&
        catalog.radiusOptions[shape.radius] &&
        catalog.radiusOptions[shape.radius].value) ||
      "10px";
    var n = parseFloat(radiusPx) || 0;
    el.style.setProperty("--radius", radiusPx);
    el.style.setProperty("--radius-sm", Math.max(0, n - 4) + "px");
    el.style.setProperty("--radius-md", Math.max(0, n - 2) + "px");
    el.style.setProperty("--radius-lg", radiusPx);
    el.style.setProperty("--radius-xl", n + 4 + "px");

    var dens =
      (catalog.densityOptions && catalog.densityOptions[shape.density]) ||
      (catalog.densityOptions && catalog.densityOptions.comfortable);
    if (dens && dens.vars) {
      Object.keys(dens.vars).forEach(function (k) {
        el.style.setProperty(k, dens.vars[k]);
      });
    }
  }

  function clearShape(el) {
    SHAPE_VAR_KEYS.forEach(function (v) {
      el.style.removeProperty(v);
    });
    delete el.dataset.radius;
    delete el.dataset.density;
  }

  function apply(state, el) {
    el = el || document.documentElement;
    var r = resolveTheme(state);
    el.dataset.theme = r.presetId;
    el.dataset.themeMode = r.mode;
    el.style.colorScheme = r.colorScheme;
    el.setAttribute("data-color-scheme", r.colorScheme);

    if (r.mode === "preset") {
      Object.keys(CSS_VAR_MAP).forEach(function (token) {
        (CSS_VAR_MAP[token] || []).forEach(function (v) {
          el.style.removeProperty(v);
        });
      });
    }
    Object.keys(r.colors).forEach(function (token) {
      var vars = CSS_VAR_MAP[token] || ["--ms-" + token];
      vars.forEach(function (v) {
        el.style.setProperty(v, r.colors[token]);
      });
    });

    // Shape always applied as inline vars so custom radius/density stick
    // even when colors come from [data-theme] CSS presets.
    applyShape(el, r.shape);
    return r;
  }

  function load() {
    try {
      var raw = localStorage.getItem(KEY);
      return raw ? JSON.parse(raw) : null;
    } catch (e) {
      return null;
    }
  }
  function save(state) {
    try {
      localStorage.setItem(KEY, JSON.stringify(state));
    } catch (e) {}
  }
  function listPresets() {
    return Object.keys(catalog.presets).map(function (id) {
      var p = catalog.presets[id];
      return {
        id: id,
        label: p.label,
        description: p.description,
        colorScheme: p.colorScheme,
        colors: p.colors,
      };
    });
  }
  function bootstrap() {
    var s = load() || { mode: "preset", presetId: catalog.defaultPreset };
    return apply(s);
  }

  global.ModshieldTheme = {
    catalog: catalog,
    KEY: KEY,
    resolve: resolveTheme,
    apply: apply,
    load: load,
    save: save,
    listPresets: listPresets,
    bootstrap: bootstrap,
    normalizeShape: normalizeShape,
    defaultShape: defaultShape,
  };
})(typeof window !== "undefined" ? window : globalThis);
`;

const outs = [
  path.join(root, "bot/src/web/theme.js"),
  path.join(root, "site/public/theme.js"),
  path.join(root, "dashboard-web/public/theme.js"),
];
for (const out of outs) {
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, themeJs);
}

console.log("Wrote presets.css +", outs.length, "theme.js copies");

const cssOuts = [
  path.join(root, "site/src/styles/theme-presets.css"),
  path.join(root, "dashboard-web/src/theme-presets.css"),
  path.join(root, "bot/src/web/theme-presets.css"),
];
const cssBody = fs.readFileSync(path.join(__dirname, "presets.css"), "utf8");
for (const o of cssOuts) {
  fs.mkdirSync(path.dirname(o), { recursive: true });
  fs.writeFileSync(o, cssBody);
}
console.log("Also wrote app-local theme-presets.css copies");
