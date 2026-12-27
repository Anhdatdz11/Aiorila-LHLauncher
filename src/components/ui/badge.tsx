import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11px] font-semibold tracking-wide transition-colors duration-200",
  {
    variants: {
      variant: {
        default: "border-sky-400/30 bg-sky-500/15 text-sky-200",
        secondary: "border-white/15 bg-white/10 text-slate-200",
        success: "border-emerald-400/35 bg-emerald-500/15 text-emerald-200",
        warning: "border-amber-400/35 bg-amber-500/15 text-amber-200",
        destructive: "border-rose-400/35 bg-rose-500/15 text-rose-200",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  }
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLDivElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, variant, ...props }: BadgeProps) {
  return (
    <div className={cn(badgeVariants({ variant }), className)} {...props} />
  );
}
