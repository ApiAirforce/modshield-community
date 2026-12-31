<script lang="ts" module>
  import type { Snippet } from "svelte";
  import type { WidgetSize } from "@/components/widgets/types";

  export type DragProps = {
    draggable: boolean;
    onDragStart: (e: DragEvent) => void;
    onDragEnd: () => void;
  };

  export type WidgetChromeProps = {
    title: string;
    description?: string;
    children: Snippet;
    size: WidgetSize;
    onSize: (s: WidgetSize) => void;
    onRemove: () => void;
    onMoveUp?: () => void;
    onMoveDown?: () => void;
    /** When set, show a drag handle (reorder). */
    dragHandleProps?: DragProps;
    /** Compact strip style (e.g. KPI) without card body padding. */
    bare?: boolean;
    className?: string;
  };

  const SIZE_OPTIONS: ReadonlyArray<readonly [WidgetSize, string]> = [
    ["sm", "Small"],
    ["md", "Medium"],
    ["lg", "Large"],
    ["full", "Full width"],
  ];
</script>

<script lang="ts">
  import {
    ChevronDown,
    ChevronUp,
    GripVertical,
    MoreVertical,
    Trash2,
    X,
  } from "@lucide/svelte";

  import {
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
  import { cn } from "@/lib/utils";

  /**
   * Shared widget frame: always shows close (X) + ⋯ menu for size / order / remove.
   * Drag handle is optional (usually when the board is in edit mode).
   */
  let {
    title,
    description,
    children,
    size,
    onSize,
    onRemove,
    onMoveUp,
    onMoveDown,
    dragHandleProps,
    bare,
    className,
  }: WidgetChromeProps = $props();

  let menuOpen = $state(false);
  let menuEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    if (!menuOpen) return;
    const onDoc = (e: MouseEvent) => {
      if (!menuEl?.contains(e.target as Node)) menuOpen = false;
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") menuOpen = false;
    };
    document.addEventListener("mousedown", onDoc);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDoc);
      document.removeEventListener("keydown", onKey);
    };
  });

  function pick(action: () => void) {
    action();
    menuOpen = false;
  }
</script>

{#snippet dragHandle(handleClass: string, iconClass: string)}
  {#if dragHandleProps}
    <button
      type="button"
      class={handleClass}
      title="Drag to reorder"
      aria-label="Drag to reorder"
      draggable={dragHandleProps.draggable}
      ondragstart={dragHandleProps.onDragStart}
      ondragend={dragHandleProps.onDragEnd}
    >
      <GripVertical class={iconClass} />
    </button>
  {/if}
{/snippet}

{#snippet controls()}
  <div class="flex shrink-0 items-center gap-0.5" bind:this={menuEl}>
    <div class="relative">
      <Button
        type="button"
        variant="ghost"
        size="icon"
        class="h-7 w-7 text-muted-foreground hover:text-foreground"
        title="Widget options"
        aria-label="Widget options"
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        onclick={() => (menuOpen = !menuOpen)}
      >
        <MoreVertical class="h-3.5 w-3.5" />
      </Button>
      {#if menuOpen}
        <div
          role="menu"
          class="absolute right-0 z-40 mt-1 w-44 rounded-lg border border-border bg-card p-1 shadow-xl"
        >
          <p
            class="px-2 py-1 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground"
          >
            Width
          </p>
          {#each SIZE_OPTIONS as [val, label] (val)}
            <button
              type="button"
              role="menuitem"
              class={cn(
                "flex w-full items-center justify-between rounded-md px-2 py-1.5 text-left text-xs hover:bg-secondary",
                size === val && "bg-secondary font-medium text-primary",
              )}
              onclick={() => pick(() => onSize(val))}
            >
              {label}
              {#if size === val}
                <span class="text-[10px] text-primary">✓</span>
              {/if}
            </button>
          {/each}
          <div class="my-1 border-t border-border"></div>
          {#if onMoveUp}
            <button
              type="button"
              role="menuitem"
              class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-secondary"
              onclick={() => pick(() => onMoveUp?.())}
            >
              <ChevronUp class="h-3.5 w-3.5" />
              Move up
            </button>
          {/if}
          {#if onMoveDown}
            <button
              type="button"
              role="menuitem"
              class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-secondary"
              onclick={() => pick(() => onMoveDown?.())}
            >
              <ChevronDown class="h-3.5 w-3.5" />
              Move down
            </button>
          {/if}
          {#if onMoveUp || onMoveDown}
            <div class="my-1 border-t border-border"></div>
          {/if}
          <button
            type="button"
            role="menuitem"
            class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs text-destructive hover:bg-destructive/10"
            onclick={() => pick(onRemove)}
          >
            <Trash2 class="h-3.5 w-3.5" />
            Remove widget
          </button>
        </div>
      {/if}
    </div>
    <Button
      type="button"
      variant="ghost"
      size="icon"
      class="h-7 w-7 text-muted-foreground hover:bg-destructive/15 hover:text-destructive"
      title="Remove widget"
      aria-label="Remove widget"
      onclick={() => onRemove()}
    >
      <X class="h-3.5 w-3.5" />
    </Button>
  </div>
{/snippet}

{#if bare}
  <div class={cn("group relative", className)}>
    <div class="mb-1.5 flex items-center justify-between gap-2">
      <div class="flex min-w-0 items-center gap-1.5">
        {@render dragHandle(
          "cursor-grab touch-none rounded p-0.5 text-muted-foreground hover:bg-secondary active:cursor-grabbing",
          "h-3.5 w-3.5",
        )}
        <span class="truncate text-[11px] font-medium text-muted-foreground">
          {title}
        </span>
      </div>
      {@render controls()}
    </div>
    {@render children()}
  </div>
{:else}
  <Card
    class={cn(
      "group flex h-full flex-col overflow-visible border-border/80 shadow-sm",
      className,
    )}
  >
    <CardHeader class="flex flex-row items-start justify-between gap-2 space-y-0 pb-2">
      <div class="flex min-w-0 items-start gap-1.5">
        {@render dragHandle(
          "mt-0.5 cursor-grab touch-none rounded p-0.5 text-muted-foreground opacity-60 hover:bg-secondary hover:opacity-100 active:cursor-grabbing group-hover:opacity-100",
          "h-4 w-4",
        )}
        <div class="min-w-0">
          <CardTitle class="text-[15px]">{title}</CardTitle>
          {#if description}
            <CardDescription class="mt-0.5 text-xs">
              {description}
            </CardDescription>
          {/if}
        </div>
      </div>
      {@render controls()}
    </CardHeader>
    <CardContent class="flex-1 pt-2">{@render children()}</CardContent>
  </Card>
{/if}
