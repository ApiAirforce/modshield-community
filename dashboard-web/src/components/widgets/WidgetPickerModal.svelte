<script lang="ts" module>
  import type { WidgetCatalogItem } from "@/components/widgets/types";

  export type WidgetPickerModalProps = {
    open: boolean;
    onClose: () => void;
    catalog: WidgetCatalogItem[];
    /** How many of each type are already on the board. */
    presentCounts: Record<string, number>;
    onAdd: (type: string) => void;
    title?: string;
    subtitle?: string;
  };
</script>

<script lang="ts">
  import { Check, LayoutGrid, Plus, Search, X } from "@lucide/svelte";

  import { CATEGORY_META, type WidgetCategoryId } from "@/components/widgets/types";
  import { Badge, Button, Input } from "@/components/ui";
  import { cn } from "@/lib/utils";

  let {
    open,
    onClose,
    catalog,
    presentCounts,
    onAdd,
    title = "Add widget",
    subtitle = "Browse by category or search the catalog.",
  }: WidgetPickerModalProps = $props();

  let q = $state("");
  let category = $state<WidgetCategoryId | "all">("all");
  let searchWrap = $state<HTMLDivElement | null>(null);

  // Reset filters, focus search and listen for Escape while open.
  $effect(() => {
    if (!open) return;
    q = "";
    category = "all";
    const t = setTimeout(() => {
      searchWrap?.querySelector("input")?.focus();
    }, 50);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", onKey);
    };
  });

  // Lock body scroll while open.
  $effect(() => {
    if (!open) return;
    const prev = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = prev;
    };
  });

  const categories = $derived.by(() => {
    const ids = new Set(catalog.map((c) => c.category));
    return (Object.keys(CATEGORY_META) as WidgetCategoryId[]).filter((id) =>
      ids.has(id),
    );
  });

  const categoryCounts = $derived.by(() => {
    const m: Partial<Record<WidgetCategoryId, number>> = {};
    for (const c of catalog) m[c.category] = (m[c.category] || 0) + 1;
    return m;
  });

  const filtered = $derived.by(() => {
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
  });

  const grouped = $derived.by(() => {
    const map = new Map<WidgetCategoryId, WidgetCatalogItem[]>();
    for (const item of filtered) {
      const list = map.get(item.category) || [];
      list.push(item);
      map.set(item.category, list);
    }
    return categories
      .filter((c) => map.has(c))
      .map((c) => ({ id: c, items: map.get(c)! }));
  });

  function clearFilters() {
    q = "";
    category = "all";
  }
</script>

{#snippet filterChip(active: boolean, onclick: () => void, label: string)}
  <button
    type="button"
    {onclick}
    aria-pressed={active}
    class={cn(
      "rounded-full border px-2.5 py-1 text-xs font-medium transition-colors",
      active
        ? "border-primary bg-primary/15 text-primary"
        : "border-border bg-secondary/50 text-muted-foreground hover:text-foreground",
    )}
  >
    {label}
  </button>
{/snippet}

{#if open}
  <div
    class="fixed inset-0 z-50 flex items-end justify-center sm:items-center sm:p-4"
    role="dialog"
    aria-modal="true"
    aria-labelledby="widget-picker-title"
  >
    <button
      type="button"
      class="absolute inset-0 bg-black/60 backdrop-blur-[2px]"
      aria-label="Close"
      onclick={() => onClose()}
    ></button>
    <div
      class="relative flex max-h-[min(92vh,860px)] w-full max-w-4xl flex-col overflow-hidden rounded-t-2xl border border-border bg-card shadow-2xl sm:rounded-2xl"
    >
      <!-- Header -->
      <div class="flex items-start justify-between gap-3 border-b border-border px-5 py-4">
        <div class="min-w-0">
          <div class="mb-1 inline-flex items-center gap-1.5 text-primary">
            <LayoutGrid class="h-4 w-4" />
            <span class="text-[11px] font-semibold uppercase tracking-wide">
              Widget catalog
            </span>
          </div>
          <h2 id="widget-picker-title" class="text-lg font-semibold tracking-tight">
            {title}
          </h2>
          <p class="mt-0.5 text-sm text-muted-foreground">{subtitle}</p>
        </div>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          class="shrink-0"
          aria-label="Close"
          onclick={() => onClose()}
        >
          <X class="h-4 w-4" />
        </Button>
      </div>

      <!-- Search + filters -->
      <div class="border-b border-border px-5 py-3">
        <div class="relative" bind:this={searchWrap}>
          <Search
            class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            bind:value={q}
            placeholder="Search widgets… (growth, messages, leads, cases)"
            aria-label="Search widgets"
            class="pl-9"
          />
        </div>
        <div class="mt-2.5 flex flex-wrap gap-1.5">
          {@render filterChip(
            category === "all",
            () => (category = "all"),
            `All (${catalog.length})`,
          )}
          {#each categories as id (id)}
            {@render filterChip(
              category === id,
              () => (category = id),
              `${CATEGORY_META[id].label} (${categoryCounts[id] || 0})`,
            )}
          {/each}
        </div>
      </div>

      <!-- Body -->
      <div class="flex-1 overflow-y-auto px-5 py-4">
        {#if filtered.length === 0}
          <div class="flex flex-col items-center gap-2 py-16 text-center">
            <Search class="h-8 w-8 text-muted-foreground/50" />
            <p class="text-sm font-medium">No widgets match</p>
            <p class="max-w-sm text-xs text-muted-foreground">
              Try another search term or category.
            </p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              class="mt-2"
              onclick={clearFilters}
            >
              Clear filters
            </Button>
          </div>
        {:else}
          <div class="space-y-6">
            {#each grouped as group (group.id)}
              <section>
                <div class="mb-2.5">
                  <h3 class="text-sm font-semibold">
                    {CATEGORY_META[group.id].label}
                  </h3>
                  <p class="text-xs text-muted-foreground">
                    {CATEGORY_META[group.id].description}
                  </p>
                </div>
                <div class="grid gap-2.5 sm:grid-cols-2">
                  {#each group.items as item (item.type)}
                    {const count = $derived(presentCounts[item.type] || 0)}
                    <article
                      class="group flex flex-col rounded-xl border border-border bg-secondary/20 p-3.5 transition-colors hover:border-primary/40 hover:bg-secondary/40"
                    >
                      <div class="flex items-start justify-between gap-2">
                        <div class="min-w-0">
                          <div class="flex flex-wrap items-center gap-1.5">
                            <h4 class="text-sm font-semibold">{item.title}</h4>
                            {#if item.badge}
                              <Badge variant="default">{item.badge}</Badge>
                            {/if}
                            {#if count > 0}
                              <Badge variant="premium">on board ×{count}</Badge>
                            {/if}
                          </div>
                          <p class="mt-1 text-xs leading-relaxed text-muted-foreground">
                            {item.description}
                          </p>
                        </div>
                      </div>
                      <div class="mt-3 flex items-center justify-between gap-2">
                        <div class="flex flex-wrap gap-1">
                          {#each item.tags.slice(0, 3) as t (t)}
                            <span
                              class="rounded bg-secondary px-1.5 py-0.5 text-[10px] text-muted-foreground"
                            >
                              {t}
                            </span>
                          {/each}
                        </div>
                        <Button
                          type="button"
                          size="sm"
                          variant={count > 0 ? "outline" : "default"}
                          aria-label="{count > 0 ? 'Add again' : 'Add'}: {item.title}"
                          onclick={() => onAdd(item.type)}
                        >
                          {#if count > 0}
                            <Check class="h-3.5 w-3.5" />
                            Add again
                          {:else}
                            <Plus class="h-3.5 w-3.5" />
                            Add
                          {/if}
                        </Button>
                      </div>
                    </article>
                  {/each}
                </div>
              </section>
            {/each}
          </div>
        {/if}
      </div>

      <div class="flex items-center justify-between gap-2 border-t border-border px-5 py-3">
        <p class="text-xs text-muted-foreground">
          {filtered.length} widget{filtered.length === 1 ? "" : "s"}{q || category !== "all"
            ? " matching"
            : " available"}
        </p>
        <Button type="button" variant="secondary" onclick={() => onClose()}>Done</Button>
      </div>
    </div>
  </div>
{/if}
