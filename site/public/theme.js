(function (global) {
  "use strict";
  var catalog = {"version":2,"storageKey":"modshield_ui_theme","tokens":[{"id":"bg","label":"Page background","group":"surfaces"},{"id":"bgSoft","label":"Soft background","group":"surfaces"},{"id":"panel","label":"Panel / card","group":"surfaces"},{"id":"panel2","label":"Panel elevated","group":"surfaces"},{"id":"line","label":"Borders","group":"surfaces"},{"id":"text","label":"Primary text","group":"content"},{"id":"muted","label":"Muted text","group":"content"},{"id":"accent","label":"Accent / primary","group":"brand"},{"id":"accentHover","label":"Accent hover","group":"brand"},{"id":"accentFg","label":"Text on accent","group":"brand"},{"id":"success","label":"Success","group":"status"},{"id":"danger","label":"Danger / error","group":"status"},{"id":"warning","label":"Warning","group":"status"},{"id":"ring","label":"Focus ring","group":"brand"},{"id":"navBg","label":"Nav background","group":"surfaces"},{"id":"shadow","label":"Shadow color (rgb)","group":"surfaces"}],"defaultPreset":"midnight","defaultShape":{"radius":"md","density":"comfortable"},"radiusOptions":{"none":{"label":"None","value":"0px"},"sm":{"label":"Small","value":"6px"},"md":{"label":"Medium","value":"10px"},"lg":{"label":"Large","value":"14px"},"xl":{"label":"XL","value":"20px"}},"densityOptions":{"compact":{"label":"Compact","description":"Tighter spacing across the page","vars":{"--space-1":"3px","--space-2":"6px","--space-3":"10px","--space-4":"14px","--space-5":"20px","--section-y":"56px","--card-pad-y":"16px","--card-pad-x":"18px","--grid-gap":"14px","--control-py":"8px","--control-px":"14px","--nav-h":"56px","--content-pad-x":"18px"}},"comfortable":{"label":"Comfortable","description":"Default balanced spacing","vars":{"--space-1":"4px","--space-2":"8px","--space-3":"12px","--space-4":"16px","--space-5":"24px","--section-y":"76px","--card-pad-y":"22px","--card-pad-x":"24px","--grid-gap":"18px","--control-py":"11px","--control-px":"20px","--nav-h":"62px","--content-pad-x":"24px"}},"spacious":{"label":"Spacious","description":"More air between sections","vars":{"--space-1":"5px","--space-2":"10px","--space-3":"14px","--space-4":"20px","--space-5":"32px","--section-y":"96px","--card-pad-y":"28px","--card-pad-x":"28px","--grid-gap":"22px","--control-py":"13px","--control-px":"22px","--nav-h":"68px","--content-pad-x":"28px"}}},"presets":{"midnight":{"label":"Midnight","description":"Default ModShield dark (Discord-adjacent)","colorScheme":"dark","colors":{"bg":"#1a1b1e","bgSoft":"#1e1f22","panel":"#2b2d31","panel2":"#313338","line":"#3f4147","text":"#e6e8ea","muted":"#969ba3","accent":"#5865f2","accentHover":"#4752c4","accentFg":"#ffffff","success":"#3ba55d","danger":"#e2555a","warning":"#f0b232","ring":"#5865f2","navBg":"rgba(26, 27, 30, 0.88)","shadow":"0, 0, 0"}},"slate":{"label":"Slate","description":"Cooler blue-gray dark","colorScheme":"dark","colors":{"bg":"#0f1419","bgSoft":"#151b23","panel":"#1c2430","panel2":"#243041","line":"#2f3b4d","text":"#e8eef6","muted":"#8b9bb0","accent":"#5b9fd4","accentHover":"#3d86bd","accentFg":"#ffffff","success":"#3dbe7a","danger":"#ef5f67","warning":"#e6b84d","ring":"#5b9fd4","navBg":"rgba(15, 20, 25, 0.9)","shadow":"0, 0, 0"}},"ember":{"label":"Ember","description":"Warm dark with amber accent","colorScheme":"dark","colors":{"bg":"#14110f","bgSoft":"#1c1714","panel":"#2a221c","panel2":"#352b23","line":"#4a3c32","text":"#f3ebe4","muted":"#a89888","accent":"#e67e22","accentHover":"#ca6f1e","accentFg":"#1a120c","success":"#4caf72","danger":"#e74c3c","warning":"#f1c40f","ring":"#e67e22","navBg":"rgba(20, 17, 15, 0.9)","shadow":"20, 10, 0"}},"forest":{"label":"Forest","description":"Deep green accents","colorScheme":"dark","colors":{"bg":"#0e1411","bgSoft":"#121a16","panel":"#1a2620","panel2":"#22322a","line":"#2f4338","text":"#e6f0ea","muted":"#8fa89a","accent":"#3d9b6e","accentHover":"#2f7d58","accentFg":"#ffffff","success":"#4caf72","danger":"#d95c63","warning":"#d4a84b","ring":"#3d9b6e","navBg":"rgba(14, 20, 17, 0.9)","shadow":"0, 10, 5"}},"violet":{"label":"Violet","description":"Purple night mode","colorScheme":"dark","colors":{"bg":"#13111c","bgSoft":"#191523","panel":"#241f33","panel2":"#2e2740","line":"#3d3554","text":"#eee9f8","muted":"#9d94b5","accent":"#9b6dff","accentHover":"#8257e0","accentFg":"#ffffff","success":"#4caf72","danger":"#e2555a","warning":"#f0b232","ring":"#9b6dff","navBg":"rgba(19, 17, 28, 0.9)","shadow":"10, 0, 20"}},"rose":{"label":"Rose","description":"Dark with rose primary","colorScheme":"dark","colors":{"bg":"#161214","bgSoft":"#1c1719","panel":"#2a2226","panel2":"#352a30","line":"#4a3a42","text":"#f5eef1","muted":"#b09aa3","accent":"#e85d8a","accentHover":"#d14a75","accentFg":"#ffffff","success":"#3ba55d","danger":"#ef5350","warning":"#f0b232","ring":"#e85d8a","navBg":"rgba(22, 18, 20, 0.9)","shadow":"20, 0, 10"}},"daylight":{"label":"Daylight","description":"Clean light mode","colorScheme":"light","colors":{"bg":"#f4f5f7","bgSoft":"#eef0f3","panel":"#ffffff","panel2":"#f0f2f5","line":"#d8dce3","text":"#1e1f22","muted":"#5c6370","accent":"#5865f2","accentHover":"#4752c4","accentFg":"#ffffff","success":"#248046","danger":"#da373c","warning":"#c08c00","ring":"#5865f2","navBg":"rgba(255, 255, 255, 0.9)","shadow":"15, 20, 30"}},"paper":{"label":"Paper","description":"Warm light parchment","colorScheme":"light","colors":{"bg":"#f7f3eb","bgSoft":"#f0e9dc","panel":"#fffdf8","panel2":"#f5efe4","line":"#e0d5c4","text":"#2a241c","muted":"#6e6356","accent":"#b45309","accentHover":"#92400e","accentFg":"#fffdf8","success":"#3f7d4e","danger":"#b91c1c","warning":"#a16207","ring":"#b45309","navBg":"rgba(255, 253, 248, 0.92)","shadow":"40, 30, 15"}},"highContrast":{"label":"High contrast","description":"Accessibility-oriented dark","colorScheme":"dark","colors":{"bg":"#000000","bgSoft":"#0a0a0a","panel":"#121212","panel2":"#1a1a1a","line":"#666666","text":"#ffffff","muted":"#c0c0c0","accent":"#66b3ff","accentHover":"#3399ff","accentFg":"#000000","success":"#5cff8a","danger":"#ff6b6b","warning":"#ffd166","ring":"#66b3ff","navBg":"rgba(0, 0, 0, 0.95)","shadow":"0, 0, 0"}}}};
  var CSS_VAR_MAP = {"bg":["--bg","--background","--ms-bg"],"bgSoft":["--bg-soft","--ms-bg-soft"],"panel":["--panel","--card","--popover","--ms-panel"],"panel2":["--panel-2","--panel2","--secondary","--ms-panel-2"],"line":["--line","--border","--input","--ms-line"],"text":["--text","--foreground","--card-foreground","--popover-foreground","--secondary-foreground","--ms-text"],"muted":["--muted","--muted-foreground","--ms-muted"],"accent":["--accent","--primary","--ms-accent"],"accentHover":["--accent-hover","--ms-accent-hover"],"accentFg":["--accent-fg","--primary-foreground","--ms-accent-fg"],"success":["--green","--success","--ms-success"],"danger":["--red","--destructive","--ms-danger"],"warning":["--warning","--ms-warning"],"ring":["--ring","--ms-ring"],"navBg":["--nav-bg","--ms-nav-bg"],"shadow":["--shadow-rgb","--ms-shadow-rgb"]};
  var SHAPE_VAR_KEYS = ["--space-1","--space-2","--space-3","--space-4","--space-5","--section-y","--card-pad-y","--card-pad-x","--grid-gap","--control-py","--control-px","--nav-h","--content-pad-x","--radius","--radius-sm","--radius-md","--radius-lg","--radius-xl"];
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
