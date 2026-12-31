import {
  useEffect,
  useRef,
  useState,
  type DragEvent,
  type ReactNode,
} from "react";
import {
  ChevronDown,
  ChevronUp,
  GripVertical,
  MoreVertical,
  Trash2,
  X,
} from "lucide-react";

import type { WidgetSize } from "@/components/widgets/types";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { cn } from "@/lib/utils";

type DragProps = {
  draggable: boolean;
  onDragStart: (e: DragEvent) => void;
  onDragEnd: () => void;
};

type Props = {
  title: string;
  description?: string;
  children: ReactNode;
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

/**
 * Shared widget frame: always shows close (X) + ⋯ menu for size / order / remove.
 * Drag handle is optional (usually when the board is in edit mode).
 */
export function WidgetChrome({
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
}: Props) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onDoc = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMenuOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenuOpen(false);
    };
    document.addEventListener("mousedown", onDoc);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDoc);
      document.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  const controls = (
    <div className="flex shrink-0 items-center gap-0.5" ref={menuRef}>
      <div className="relative">
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="h-7 w-7 text-muted-foreground hover:text-foreground"
          title="Widget options"
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={() => setMenuOpen((v) => !v)}
        >
          <MoreVertical className="h-3.5 w-3.5" />
        </Button>
        {menuOpen ? (
          <div
            role="menu"
            className="absolute right-0 z-40 mt-1 w-44 rounded-lg border border-border bg-card p-1 shadow-xl"
          >
            <p className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground">
              Width
            </p>
            {(
              [
                ["sm", "Small"],
                ["md", "Medium"],
                ["lg", "Large"],
                ["full", "Full width"],
              ] as const
            ).map(([val, label]) => (
              <button
                key={val}
                type="button"
                role="menuitem"
                className={cn(
                  "flex w-full items-center justify-between rounded-md px-2 py-1.5 text-left text-xs hover:bg-secondary",
                  size === val && "bg-secondary font-medium text-primary",
                )}
                onClick={() => {
                  onSize(val);
                  setMenuOpen(false);
                }}
              >
                {label}
                {size === val ? (
                  <span className="text-[10px] text-primary">✓</span>
                ) : null}
              </button>
            ))}
            <div className="my-1 border-t border-border" />
            {onMoveUp ? (
              <button
                type="button"
                role="menuitem"
                className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-secondary"
                onClick={() => {
                  onMoveUp();
                  setMenuOpen(false);
                }}
              >
                <ChevronUp className="h-3.5 w-3.5" />
                Move up
              </button>
            ) : null}
            {onMoveDown ? (
              <button
                type="button"
                role="menuitem"
                className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-secondary"
                onClick={() => {
                  onMoveDown();
                  setMenuOpen(false);
                }}
              >
                <ChevronDown className="h-3.5 w-3.5" />
                Move down
              </button>
            ) : null}
            {(onMoveUp || onMoveDown) && (
              <div className="my-1 border-t border-border" />
            )}
            <button
              type="button"
              role="menuitem"
              className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs text-destructive hover:bg-destructive/10"
              onClick={() => {
                onRemove();
                setMenuOpen(false);
              }}
            >
              <Trash2 className="h-3.5 w-3.5" />
              Remove widget
            </button>
          </div>
        ) : null}
      </div>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="h-7 w-7 text-muted-foreground hover:bg-destructive/15 hover:text-destructive"
        title="Remove widget"
        onClick={onRemove}
      >
        <X className="h-3.5 w-3.5" />
      </Button>
    </div>
  );

  if (bare) {
    return (
      <div className={cn("group relative", className)}>
        <div className="mb-1.5 flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-1.5">
            {dragHandleProps ? (
              <button
                type="button"
                className="cursor-grab touch-none rounded p-0.5 text-muted-foreground hover:bg-secondary active:cursor-grabbing"
                title="Drag to reorder"
                {...dragHandleProps}
              >
                <GripVertical className="h-3.5 w-3.5" />
              </button>
            ) : null}
            <span className="truncate text-[11px] font-medium text-muted-foreground">
              {title}
            </span>
          </div>
          {controls}
        </div>
        {children}
      </div>
    );
  }

  return (
    <Card
      className={cn(
        "group flex h-full flex-col overflow-visible border-border/80 shadow-sm",
        className,
      )}
    >
      <CardHeader className="flex flex-row items-start justify-between gap-2 space-y-0 pb-2">
        <div className="flex min-w-0 items-start gap-1.5">
          {dragHandleProps ? (
            <button
              type="button"
              className="mt-0.5 cursor-grab touch-none rounded p-0.5 text-muted-foreground opacity-60 hover:bg-secondary hover:opacity-100 active:cursor-grabbing group-hover:opacity-100"
              title="Drag to reorder"
              {...dragHandleProps}
            >
              <GripVertical className="h-4 w-4" />
            </button>
          ) : null}
          <div className="min-w-0">
            <CardTitle className="text-[15px]">{title}</CardTitle>
            {description ? (
              <CardDescription className="mt-0.5 text-xs">
                {description}
              </CardDescription>
            ) : null}
          </div>
        </div>
        {controls}
      </CardHeader>
      <CardContent className="flex-1 pt-2">{children}</CardContent>
    </Card>
  );
}
