import { useEffect, useMemo, useState } from "react";

import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { api, jsonMethod } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";
import { cn } from "@/lib/utils";

type ThemeShape = { radius: string; density: string };

type ThemeApi = {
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
  listPresets: () => {
    id: string;
    label: string;
    description?: string;
    colorScheme: string;
    colors: Record<string, string>;
  }[];
  load: () => {
    mode?: string;
    presetId?: string;
    colors?: Record<string, string>;
    shape?: ThemeShape;
  } | null;
  save: (s: unknown) => void;
  apply: (s: unknown) => {
    mode: string;
    presetId: string;
    colors: Record<string, string>;
    colorScheme: string;
    shape?: ThemeShape;
  };
  resolve: (s: unknown) => {
    mode: string;
    presetId: string;
    colors: Record<string, string>;
    colorScheme: string;
    shape?: ThemeShape;
  };
  bootstrap: () => unknown;
  defaultShape?: () => ThemeShape;
};

declare global {
  interface Window {
    ModshieldTheme?: ThemeApi;
  }
}

const TOKEN_GROUPS: { label: string; tokens: [string, string][] }[] = [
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

function toColorInput(hex: string | undefined): string {
  if (!hex) return "#888888";
  let h = hex.trim();
  if (h.startsWith("rgba") || h.startsWith("rgb")) return "#888888";
  if (!h.startsWith("#")) h = `#${h}`;
  if (/^#[0-9a-fA-F]{3}$/.test(h)) {
    h = `#${h[1]}${h[1]}${h[2]}${h[2]}${h[3]}${h[3]}`;
  }
  return /^#[0-9a-fA-F]{6}$/.test(h) ? h : "#888888";
}

function shapeOf(themeApi: ThemeApi, resolved?: { shape?: ThemeShape } | null): ThemeShape {
  if (resolved?.shape?.radius && resolved?.shape?.density) return resolved.shape;
  if (themeApi.defaultShape) return themeApi.defaultShape();
  return themeApi.catalog.defaultShape || { radius: "md", density: "comfortable" };
}

export function ThemePickerPanel({ compact = false }: { compact?: boolean }) {
  const [tick, setTick] = useState(0);
  const themeApi =
    typeof window !== "undefined" ? window.ModshieldTheme : undefined;
  const { me, refresh } = useAuth();
  const { toast } = useToast();

  useEffect(() => {
    if (!themeApi) return;
    const server = me?.user?.ui_theme;
    if (server && typeof server === "object") {
      themeApi.apply(server);
      themeApi.save(server);
    } else {
      themeApi.bootstrap();
    }
    setTick((t) => t + 1);
  }, [themeApi, me?.user?.ui_theme]);

  const resolved = useMemo(() => {
    if (!themeApi) return null;
    return themeApi.resolve(
      themeApi.load() || {
        mode: "preset",
        presetId: themeApi.catalog.defaultPreset,
      },
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [themeApi, tick]);

  const presets = themeApi?.listPresets() || [];
  const shape = themeApi ? shapeOf(themeApi, resolved) : { radius: "md", density: "comfortable" };
  const radiusOptions = themeApi?.catalog.radiusOptions || {};
  const densityOptions = themeApi?.catalog.densityOptions || {};

  async function persist(state: unknown) {
    if (!themeApi) return;
    themeApi.apply(state);
    themeApi.save(state);
    setTick((t) => t + 1);
    if (me) {
      const r = await api("/api/me/theme", jsonMethod("PUT", state));
      if (r.ok) {
        await refresh();
      } else if (r.status !== 401) {
        toast(r.body.error || "could not save theme to account", "err");
      }
    }
  }

  if (!themeApi) {
    return (
      <p className="text-sm text-muted-foreground">
        Theme engine loading… refresh if this persists.
      </p>
    );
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

  return (
    <div className={cn("space-y-6", compact && "space-y-4")}>
      {/* Presets */}
      <section className="space-y-3">
        <h3 className="text-[11px] font-bold uppercase tracking-wider text-muted-foreground">
          Presets
        </h3>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
          {presets.map((p) => {
            const active =
              resolved?.mode === "preset" && resolved.presetId === p.id;
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => selectPreset(p.id)}
                className={cn(
                  "overflow-hidden rounded-lg border text-left transition-colors",
                  active
                    ? "border-primary ring-1 ring-primary"
                    : "border-border hover:border-primary/60",
                )}
              >
                <span className="flex h-7">
                  {(["bg", "panel", "accent", "text"] as const).map((k) => (
                    <span
                      key={k}
                      className="flex-1"
                      style={{ background: p.colors[k] }}
                    />
                  ))}
                </span>
                <span className="block space-y-0.5 px-3 py-2.5">
                  <span className="block text-sm font-semibold leading-tight">
                    {p.label}
                  </span>
                  {!compact ? (
                    <span className="block text-[11px] leading-snug text-muted-foreground">
                      {p.description}
                    </span>
                  ) : null}
                </span>
              </button>
            );
          })}
        </div>
      </section>

      {/* Shape */}
      <section className="space-y-3 border-t border-border pt-5">
        <h3 className="text-[11px] font-bold uppercase tracking-wider text-muted-foreground">
          Shape & spacing
        </h3>
        <div className="space-y-4">
          <div className="space-y-2">
            <p className="text-xs font-medium">Corner radius</p>
            <div className="flex flex-wrap gap-2">
              {Object.entries(radiusOptions).map(([id, opt]) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setShape({ ...shape, radius: id })}
                  className={cn(
                    "min-w-[4.5rem] flex-1 rounded-md border px-3 py-2 text-xs font-semibold transition-colors",
                    shape.radius === id
                      ? "border-transparent bg-primary text-primary-foreground"
                      : "border-border bg-background text-muted-foreground hover:border-primary/60 hover:text-foreground",
                  )}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>
          <div className="space-y-2">
            <p className="text-xs font-medium">Page density</p>
            <div className="flex flex-wrap gap-2">
              {Object.entries(densityOptions).map(([id, opt]) => (
                <button
                  key={id}
                  type="button"
                  title={opt.description}
                  onClick={() => setShape({ ...shape, density: id })}
                  className={cn(
                    "min-w-[5.5rem] flex-1 rounded-md border px-3 py-2 text-xs font-semibold transition-colors",
                    shape.density === id
                      ? "border-transparent bg-primary text-primary-foreground"
                      : "border-border bg-background text-muted-foreground hover:border-primary/60 hover:text-foreground",
                  )}
                >
                  {opt.label}
                </button>
              ))}
            </div>
            <p className="text-[11px] leading-snug text-muted-foreground">
              {densityOptions[shape.density]?.description ||
                "Adjusts padding, section gaps, and control sizes across the UI."}
            </p>
          </div>
        </div>
      </section>

      {/* Custom colors */}
      <form
        className="space-y-4 border-t border-border pt-5"
        onSubmit={(e) => {
          e.preventDefault();
          applyCustom(e.currentTarget);
        }}
      >
        <div className="flex items-center justify-between gap-3">
          <h3 className="text-[11px] font-bold uppercase tracking-wider text-muted-foreground">
            Custom colors
          </h3>
          <Button type="button" variant="ghost" size="sm" onClick={resetCustom}>
            Reset colors
          </Button>
        </div>
        <div className="space-y-5">
          {TOKEN_GROUPS.map((group) => (
            <div key={group.label} className="space-y-2.5">
              <p className="text-xs font-medium text-muted-foreground">
                {group.label}
              </p>
              <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
                {group.tokens.map(([tok, label]) => (
                  <label
                    key={tok}
                    className="flex flex-col gap-1.5 text-xs text-muted-foreground"
                  >
                    {label}
                    <input
                      type="color"
                      name={tok}
                      defaultValue={toColorInput(resolved?.colors[tok])}
                      key={`${tick}-${tok}-${resolved?.colors[tok]}`}
                      className="h-9 w-full cursor-pointer rounded-md border border-border bg-background p-1"
                    />
                  </label>
                ))}
              </div>
            </div>
          ))}
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <Button type="submit" size="sm">
            Apply colors
          </Button>
          {resolved?.mode === "custom" ? (
            <p className="text-xs text-muted-foreground">
              Custom theme active (based on {resolved.presetId}).
            </p>
          ) : null}
        </div>
      </form>
    </div>
  );
}

/** Full card for Account settings. */
export function ThemeSettingsCard() {
  return (
    <Card>
      <CardHeader className="space-y-1.5 pb-4">
        <CardTitle>Appearance</CardTitle>
        <CardDescription>
          Presets, corner radius, page density, and full color control. Saved in
          this browser and, when logged in, on your account.
        </CardDescription>
      </CardHeader>
      <CardContent className="pt-0">
        <ThemePickerPanel />
      </CardContent>
    </Card>
  );
}
