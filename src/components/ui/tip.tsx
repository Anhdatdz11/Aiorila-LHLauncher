import type { ReactElement } from "react";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

/** Hover text in the launcher's own style, in place of the browser's `title` box. */
export function Tip({
  text,
  side = "top",
  children,
}: {
  text: string;
  side?: "top" | "bottom";
  children: ReactElement;
}) {
  return (
    <Tooltip delayDuration={350}>
      <TooltipTrigger asChild>{children}</TooltipTrigger>
      <TooltipContent side={side} className="max-w-[360px] whitespace-pre-line leading-relaxed">
        {text}
      </TooltipContent>
    </Tooltip>
  );
}
