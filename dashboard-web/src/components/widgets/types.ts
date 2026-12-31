export type WidgetSize = "sm" | "md" | "lg" | "full";

export type WidgetInstance = {
  id: string;
  type: string;
  size: WidgetSize;
};

export type WidgetCategoryId =
  | "overview"
  | "growth"
  | "community"
  | "moderation"
  | "billing"
  | "pipeline"
  | "lists"
  | "people";

export type WidgetCatalogItem = {
  type: string;
  title: string;
  description: string;
  category: WidgetCategoryId;
  tags: string[];
  defaultSize: WidgetSize;
  /** short label for card badge */
  badge?: string;
};

export const CATEGORY_META: Record<
  WidgetCategoryId,
  { label: string; description: string }
> = {
  overview: {
    label: "Overview",
    description: "KPI strips and health at a glance",
  },
  growth: {
    label: "Growth",
    description: "Signups, claims and trend charts",
  },
  community: {
    label: "Community",
    description: "Messages, voice and member flow",
  },
  moderation: {
    label: "Moderation",
    description: "Cases, strikes, jails and actions",
  },
  billing: {
    label: "Billing",
    description: "Premium subscriptions and revenue",
  },
  pipeline: {
    label: "Pipeline",
    description: "Enterprise leads and status",
  },
  lists: {
    label: "Lists",
    description: "Recent rows and rankings",
  },
  people: {
    label: "People",
    description: "Top members, mods and channels",
  },
};

export function sizeClass(size: WidgetSize): string {
  switch (size) {
    case "full":
      return "col-span-12";
    case "lg":
      return "col-span-12 lg:col-span-8";
    case "md":
      return "col-span-12 md:col-span-6 lg:col-span-4";
    case "sm":
      return "col-span-12 sm:col-span-6 lg:col-span-4";
  }
}

export function normalizeWidgets(
  raw: unknown,
  known: Set<string>,
): WidgetInstance[] {
  if (!Array.isArray(raw)) return [];
  const out: WidgetInstance[] = [];
  for (const w of raw) {
    if (!w || typeof w !== "object") continue;
    const o = w as Record<string, unknown>;
    const type = String(o.type || "");
    if (!known.has(type)) continue;
    const sizeRaw = String(o.size || "md");
    const size = (["sm", "md", "lg", "full"].includes(sizeRaw)
      ? sizeRaw
      : "md") as WidgetSize;
    const id = String(o.id || `w-${type}-${out.length}`).slice(0, 64);
    out.push({ id, type, size });
  }
  return out;
}
