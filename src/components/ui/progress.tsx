import * as React from "react";
import * as ProgressPrimitive from "@radix-ui/react-progress";
import { cn } from "@/lib/utils";

export const Progress = React.forwardRef<
  React.ElementRef<typeof ProgressPrimitive.Root>,
  React.ComponentPropsWithoutRef<typeof ProgressPrimitive.Root>
>(({ className, value, ...props }, ref) => (
  <ProgressPrimitive.Root
    ref={ref}
    className={cn(
      "relative h-2 w-full overflow-hidden rounded-full bg-white/15",
      className
    )}
    {...props}
  >
    <ProgressPrimitive.Indicator
      className="m-progress-fill relative h-full w-full flex-1 overflow-hidden rounded-full bg-[#F5E400]"
      style={{ transform: `translateX(-${100 - (value || 0)}%)` }}
    >
      <span aria-hidden="true" className="m-progress-sheen" />
    </ProgressPrimitive.Indicator>
  </ProgressPrimitive.Root>
));
Progress.displayName = ProgressPrimitive.Root.displayName;
