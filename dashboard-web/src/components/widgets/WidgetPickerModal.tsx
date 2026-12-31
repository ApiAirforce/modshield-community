import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  LayoutGrid,
  Plus,
  Search,
  X,
} from "lucide-react";

import {
  CATEGORY_META,
  type WidgetCatalogItem,
  type WidgetCategoryId,
} from "@/components/widgets/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

type Props = {
  open: boolean;
  onClose: () => void;
  catalog: WidgetCatalogItem[];
  /** How many of each type are already on the board. */
  presentCounts: Record<string, number>;
  onAdd: (type: string) => void;
  title?: string;
  subtitle?: string;
};

export function WidgetPickerModal({
  open,
  onClose,
  catalog,
  presentCounts,
  onAdd,
  title = "Add widget",
  subtitle = "Browse by category or search the catalog.",
}: Props) {
  const [q, setQ] = useState("");
  const [category, setCategory] = useState<WidgetCategoryId | "all">("all");
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setQ("");
    setCategory("all");
    const t = setTimeout(() => searchRef.current?.focus(), 50);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, onClose]);

  // Lock body scroll while open.
  useEffect(() => {
    if (!open) return;
    const prev = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = prev;
    };
  }, [open]);

  const categories = useMemo(() => {
    const ids = new Set(catalog.map((c) => c.category));
    return (Object.keys(CATEGORY_META) as WidgetCategoryId[]).filter((id) =>
      ids.has(id),
    );
  }, [catalog]);

  const filtered = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return catalog.filter((item) => {
      if (category !== "all" && item.category !== category) return false;
      if (!needle) return true;
      const hay = [
        item.title,
        item.description,
        item.type,
        item.badge || "",
        ...item.tags,
        CATEGORY_META[item.category].label,
      ]
        .join(" ")
        .toLowerCase();
      return hay.includes(needle);
    });
  }, [catalog, category, q]);

  const grouped = useMemo(() => {
    const map = new Map<WidgetCategoryId, WidgetCatalogItem[]>();
    for (const item of filtered) {
      const list = map.get(item.category) || [];
      list.push(item);
      map.set(item.category, list);
    }
    return categories
      .filter((c) => map.has(c))
      .map((c) => ({ id: c, items: map.get(c)! }));
  }, [filtered, categories]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-end justify-center sm:items-center sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="widget-picker-title"
    >
      <button
        type="button"
        className="absolute inset-0 bg-black/60 backdrop-blur-[2px]"
        aria-label="Close"
        onClick={onClose}
      />
      <div className="relative flex max-h-[min(92vh,860px)] w-full max-w-4xl flex-col overflow-hidden rounded-t-2xl border border-border bg-card shadow-2xl sm:rounded-2xl">
        {/* Header */}
        <div className="flex items-start justify-between gap-3 border-b border-border px-5 py-4">
          <div className="min-w-0">
            <div className="mb-1 inline-flex items-center gap-1.5 text-primary">
              <LayoutGrid className="h-4 w-4" />
              <span className="text-[11px] font-semibold uppercase tracking-wide">
                Widget catalog
              </span>
            </div>
            <h2
              id="widget-picker-title"
              className="text-lg font-semibold tracking-tight"
            >
              {title}
            </h2>
            <p className="mt-0.5 text-sm text-muted-foreground">{subtitle}</p>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="shrink-0"
            onClick={onClose}
          >
            <X className="h-4 w-4" />
          </Button>
        </div>

        {/* Search + filters */}
        <div className="border-b border-border px-5 py-3">
          <div className="relative">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
            <Input
              ref={searchRef}
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Search widgets… (growth, messages, leads, cases)"
              className="pl-9"
            />
          </div>
          <div className="mt-2.5 flex flex-wrap gap-1.5">
            <FilterChip
              active={category === "all"}
              onClick={() => setCategory("all")}
              label={`All (${catalog.length})`}
            />
            {categories.map((id) => {
              const count = catalog.filter((c) => c.category === id).length;
              return (
                <FilterChip
                  key={id}
                  active={category === id}
                  onClick={() => setCategory(id)}
                  label={`${CATEGORY_META[id].label} (${count})`}
                />
              );
            })}
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto px-5 py-4">
          {filtered.length === 0 ? (
            <div className="flex flex-col items-center gap-2 py-16 text-center">
              <Search className="h-8 w-8 text-muted-foreground/50" />
              <p className="text-sm font-medium">No widgets match</p>
              <p className="max-w-sm text-xs text-muted-foreground">
                Try another search term or category.
              </p>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="mt-2"
                onClick={() => {
                  setQ("");
                  setCategory("all");
                }}
              >
                Clear filters
              </Button>
            </div>
          ) : (
            <div className="space-y-6">
              {grouped.map((group) => (
                <section key={group.id}>
                  <div className="mb-2.5">
                    <h3 className="text-sm font-semibold">
                      {CATEGORY_META[group.id].label}
                    </h3>
                    <p className="text-xs text-muted-foreground">
                      {CATEGORY_META[group.id].description}
                    </p>
                  </div>
                  <div className="grid gap-2.5 sm:grid-cols-2">
                    {group.items.map((item) => {
                      const count = presentCounts[item.type] || 0;
                      return (
                        <article
                          key={item.type}
                          className="group flex flex-col rounded-xl border border-border bg-secondary/20 p-3.5 transition-colors hover:border-primary/40 hover:bg-secondary/40"
                        >
                          <div className="flex items-start justify-between gap-2">
                            <div className="min-w-0">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <h4 className="text-sm font-semibold">
                                  {item.title}
                                </h4>
                                {item.badge ? (
                                  <Badge variant="default">{item.badge}</Badge>
                                ) : null}
                                {count > 0 ? (
                                  <Badge variant="premium">
                                    on board ×{count}
                                  </Badge>
                                ) : null}
                              </div>
                              <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                                {item.description}
                              </p>
                            </div>
                          </div>
                          <div className="mt-3 flex items-center justify-between gap-2">
                            <div className="flex flex-wrap gap-1">
                              {item.tags.slice(0, 3).map((t) => (
                                <span
                                  key={t}
                                  className="rounded bg-secondary px-1.5 py-0.5 text-[10px] text-muted-foreground"
                                >
                                  {t}
                                </span>
                              ))}
                            </div>
                            <Button
                              type="button"
                              size="sm"
                              variant={count > 0 ? "outline" : "default"}
                              onClick={() => onAdd(item.type)}
                            >
                              {count > 0 ? (
                                <>
                                  <Check className="h-3.5 w-3.5" />
                                  Add again
                                </>
                              ) : (
                                <>
                                  <Plus className="h-3.5 w-3.5" />
                                  Add
                                </>
                              )}
                            </Button>
                          </div>
                        </article>
                      );
                    })}
                  </div>
                </section>
              ))}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between gap-2 border-t border-border px-5 py-3">
          <p className="text-xs text-muted-foreground">
            {filtered.length} widget{filtered.length === 1 ? "" : "s"}
            {q || category !== "all" ? " matching" : " available"}
          </p>
          <Button type="button" variant="secondary" onClick={onClose}>
            Done
          </Button>
        </div>
      </div>
    </div>
  );
}

function FilterChip({
  active,
  onClick,
  label,
}: {
  active: boolean;
  onClick: () => void;
  label: string;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn(
        "rounded-full border px-2.5 py-1 text-xs font-medium transition-colors",
        active
          ? "border-primary bg-primary/15 text-primary"
          : "border-border bg-secondary/50 text-muted-foreground hover:text-foreground",
      )}
    >
      {label}
    </button>
  );
}
