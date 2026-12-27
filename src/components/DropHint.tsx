import { createPortal } from "react-dom";
import { ImagePlus } from "lucide-react";

import { useLastValue, usePresence } from "@/lib/motion";
import { cn } from "@/lib/utils";

/** Covers the window while a file is held over it and says what letting go will do. */
export function DropHint({ text }: { text: string | null }) {
  const { mounted, closing } = usePresence(text !== null, 200);
  const shown = useLastValue(text);
  if (!mounted) return null;
  // In the body, like the dialogs, so it also covers an open one.
  return createPortal(
    <div
      data-state={closing ? "closed" : "open"}
      className="m-overlay pointer-events-none fixed inset-0 z-[70] flex items-center justify-center rounded-xl bg-black/60 p-5"
    >
      <div
        className={cn(
          "flex h-full w-full flex-col items-center justify-center gap-3 rounded-2xl border-2 border-dashed border-[#F5E400]/80 bg-[#F5E400]/[0.06]",
          !closing && "m-enter-pop"
        )}
      >
        <ImagePlus className="h-10 w-10 text-[#F5E400]" />
        <p className="text-sm font-semibold text-white">{shown}</p>
      </div>
    </div>,
    document.body
  );
}
