# Shared UI themes (ModShield)

One token set for:

- Astro + Svelte marketing site (`site/`)
- Astro + Svelte dashboard (`dashboard-web/`)
- Classic dashboard (`bot/src/web/`)

## Model

- **Presets** — named palettes in `presets.json` (`midnight`, `daylight`, …).
- **Custom** — any color token overridden; stored as `{ mode: "custom", colors: {...}, presetId?, colorScheme?, shape? }`.
- **Shape** — `{ radius, density }` controls corner radius + page spacing density.
- **Storage** — `localStorage` key `modshield_ui_theme` (shared only by apps on the same origin).

## Tokens

| Token | Use |
|-------|-----|
| `bg` | Page background |
| `bgSoft` | Slightly elevated page / soft areas |
| `panel` / `panel2` | Cards, menus |
| `line` | Borders |
| `text` / `muted` | Content |
| `accent` / `accentHover` / `accentFg` | Primary actions |
| `success` / `danger` / `warning` | Status |
| `ring` | Focus rings |
| `navBg` | Sticky nav (may be `rgba(...)`) |
| `shadow` | RGB triple for box-shadows |

## Shape

| Field | Options | CSS |
|-------|---------|-----|
| `radius` | none · sm · md · lg · xl | `--radius` (+ sm/md/lg/xl) |
| `density` | compact · comfortable · spacious | section/card/nav spacing vars |

## Regenerate theme assets

After editing `presets.json`, run `node shared/themes/generate.mjs` from the repository root.
It writes the CSS and browser script for the website and both dashboards.

## Apply

```js
import { bootstrapTheme, applyThemeToElement, listPresets } from "./apply.js";

bootstrapTheme(); // on load
applyThemeToElement(document.documentElement, {
  mode: "preset",
  presetId: "forest",
});
applyThemeToElement(document.documentElement, {
  mode: "custom",
  colors: { accent: "#ff00aa", bg: "#0a0a0a" },
});
```
