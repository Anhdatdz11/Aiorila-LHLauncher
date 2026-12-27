import { useEffect, useState, type CSSProperties } from "react";
import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";

import { cn } from "@/lib/utils";

export interface ToastMessage {
  id: number;
  kind: "success" | "error" | "info";
  text: string;
}

interface ToastBannerProps {
  toasts: ToastMessage[];
  dismissLabel: string;
  /** Auto-dismiss time used by the parent, drawn as the countdown bar. */
  lifeMs: number;
  onDismiss: (id: number) => void;
}

const EXIT_MS = 300;

/**
 * Keeps removed toasts around just long enough to slide out and let the stack close the gap.
 * Derived during render, so the DOM node survives and its exit can transition.
 */
function useExitingToasts(toasts: ToastMessage[]) {
  const [previous, setPrevious] = useState(toasts);
  const [exiting, setExiting] = useState<ToastMessage[]>([]);

  if (toasts !== previous) {
    const live = new Set(toasts.map((toast) => toast.id));
    const removed = previous.filter((toast) => !live.has(toast.id));
    setPrevious(toasts);
    if (removed.length > 0) setExiting((prev) => [...prev, ...removed]);
  }

  useEffect(() => {
    if (exiting.length === 0) return;
    const timer = window.setTimeout(() => setExiting([]), EXIT_MS);
    return () => window.clearTimeout(timer);
  }, [exiting]);

  return exiting;
}

export function ToastBanner({ toasts, dismissLabel, lifeMs, onDismiss }: ToastBannerProps) {
  const exiting = useExitingToasts(toasts);
  const live = new Set(toasts.map((toast) => toast.id));
  const items = [
    ...exiting.filter((toast) => !live.has(toast.id)).map((toast) => ({ toast, closing: true })),
    ...toasts.map((toast) => ({ toast, closing: false })),
  ].sort((a, b) => a.toast.id - b.toast.id);

  return (
    <div
      role="status"
      aria-live="polite"
      className="pointer-events-none fixed right-7 top-[68px] z-[60] flex flex-col items-end"
    >
      {items.map(({ toast, closing }) => (
        <div key={toast.id} className="m-collapse" data-open={!closing}>
          <div className="-mr-7 pl-7 pr-7">
            <div
              data-closing={closing}
              className={cn(
                "m-toast group pointer-events-auto relative mb-2 flex max-w-sm items-center gap-2.5 overflow-hidden rounded-xl border px-3.5 py-2.5 text-xs font-medium shadow-[0_10px_24px_-8px_rgba(0,0,0,0.7)]",
                toast.kind === "success" &&
                  "border-emerald-400/35 bg-[#192420] text-emerald-100",
                toast.kind === "error" &&
                  "border-rose-400/35 bg-[#2a191c] text-rose-100",
                toast.kind === "info" &&
                  "border-white/15 bg-[#222226] text-zinc-100"
              )}
            >
              <span
                className="m-enter-pop flex shrink-0"
                style={{ "--m-d": "160ms", "--m-r": "-45deg" } as CSSProperties}
              >
                {toast.kind === "success" && <CheckCircle2 className="h-4 w-4 text-emerald-400" />}
                {toast.kind === "error" && <AlertCircle className="h-4 w-4 text-rose-400" />}
                {toast.kind === "info" && <Info className="h-4 w-4 text-[#F5E400]" />}
              </span>
              <span className="min-w-0 flex-1 leading-snug [overflow-wrap:anywhere]">{toast.text}</span>
              <button
                type="button"
                aria-label={dismissLabel}
                onClick={() => onDismiss(toast.id)}
                className="m-press shrink-0 rounded p-0.5 opacity-70 hover:bg-white/10 hover:opacity-100"
              >
                <X className="h-3.5 w-3.5" />
              </button>
              <span
                aria-hidden="true"
                className={cn(
                  "m-toast-timer absolute inset-x-0 bottom-0 h-[2px]",
                  toast.kind === "success" && "bg-emerald-400/70",
                  toast.kind === "error" && "bg-rose-400/70",
                  toast.kind === "info" && "bg-[#F5E400]/70"
                )}
                style={{ "--m-life": `${lifeMs}ms` } as CSSProperties}
              />
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}
