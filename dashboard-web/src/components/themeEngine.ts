/**
 * Types and helpers for the global theme engine (`window.ModshieldTheme`),
 * loaded by the static shell before the app mounts.
 */

export type ThemeShape = { radius: string; density: string };

export type ThemePreset = {
  id: string;
  label: string;
  description?: string;
  colorScheme: string;
  colors: Record<string, string>;
};

export type ResolvedTheme = {
  mode: string;
  presetId: string;
  colors: Record<string, string>;
  colorScheme: string;
  shape?: ThemeShape;
};

export type ThemeApi = {
  catalog: {
    defaultPreset: string;
    defaultShape?: ThemeShape;
    radiusOptions?: Record<string, { label: string; value: string }>;
    densityOptions?: Record<
      string,
      { label: string; description?: string; vars?: Record<string, string> }
    >;
    presets: Record<
      string,
      {
        label: string;
        description?: string;
        colorScheme: string;
        colors: Record<string, string>;
      }
    >;
  };
  listPresets: () => ThemePreset[];
  load: () => {
    mode?: string;
    presetId?: string;
    colors?: Record<string, string>;
    shape?: ThemeShape;
  } | null;
  save: (s: unknown) => void;
  apply: (s: unknown) => ResolvedTheme;
  resolve: (s: unknown) => ResolvedTheme;
  bootstrap: () => unknown;
  defaultShape?: () => ThemeShape;
};

declare global {
  interface Window {
    ModshieldTheme?: ThemeApi;
  }
}

export const TOKEN_GROUPS: { label: string; tokens: [string, string][] }[] = [
  {
    label: "Surfaces",
    tokens: [
      ["bg", "Background"],
      ["bgSoft", "Soft bg"],
      ["panel", "Panel"],
      ["panel2", "Panel 2"],
      ["line", "Border"],
    ],
  },
  {
    label: "Content",
    tokens: [
      ["text", "Text"],
      ["muted", "Muted"],
    ],
  },
  {
    label: "Brand",
    tokens: [
      ["accent", "Accent"],
      ["accentHover", "Accent hover"],
      ["accentFg", "On accent"],
      ["ring", "Focus ring"],
    ],
  },
  {
    label: "Status",
    tokens: [
      ["success", "Success"],
      ["danger", "Danger"],
      ["warning", "Warning"],
    ],
  },
];

export function toColorInput(hex: string | undefined): string {
  if (!hex) return "#888888";
  let h = hex.trim();
  if (h.startsWith("rgba") || h.startsWith("rgb")) return "#888888";
  if (!h.startsWith("#")) h = `#${h}`;
  if (/^#[0-9a-fA-F]{3}$/.test(h)) {
    h = `#${h[1]}${h[1]}${h[2]}${h[2]}${h[3]}${h[3]}`;
  }
  return /^#[0-9a-fA-F]{6}$/.test(h) ? h : "#888888";
}

export function shapeOf(
  themeApi: ThemeApi,
  resolved?: { shape?: ThemeShape } | null,
): ThemeShape {
  if (resolved?.shape?.radius && resolved?.shape?.density) return resolved.shape;
  if (themeApi.defaultShape) return themeApi.defaultShape();
  return (
    themeApi.catalog.defaultShape || { radius: "md", density: "comfortable" }
  );
}

export function getThemeApi(): ThemeApi | undefined {
  return typeof window !== "undefined" ? window.ModshieldTheme : undefined;
}
