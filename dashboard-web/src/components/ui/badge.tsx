import { cva, type VariantProps } from "class-variance-authority";
import type { HTMLAttributes } from "react";

import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] font-bold uppercase tracking-wide",
  {
    variants: {
      variant: {
        default: "border-border bg-secondary text-muted-foreground",
        owner: "border-transparent bg-violet-700 text-white",
        admin: "border-transparent bg-primary text-primary-foreground",
        moderator: "border-transparent bg-emerald-800 text-white",
        viewer: "border-border bg-secondary text-muted-foreground",
        warn: "border-transparent bg-amber-500/20 text-amber-400",
        premium: "border-transparent bg-primary text-primary-foreground",
      },
    },
    defaultVariants: { variant: "default" },
  },
);

export function Badge({
  className,
  variant,
  ...props
}: HTMLAttributes<HTMLSpanElement> & VariantProps<typeof badgeVariants>) {
  return (
    <span className={cn(badgeVariants({ variant }), className)} {...props} />
  );
}

export function roleBadgeVariant(
  role: string,
): NonNullable<VariantProps<typeof badgeVariants>["variant"]> {
  if (role === "owner") return "owner";
  if (role === "admin") return "admin";
  if (role === "moderator") return "moderator";
  if (role === "viewer") return "viewer";
  return "default";
}
