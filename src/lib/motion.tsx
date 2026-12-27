import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";

import { cn } from "@/lib/utils";

/** Keeps an element mounted for `exitMs` after `open` turns false so it can animate out. */
export function usePresence(open: boolean, exitMs = 220) {
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);

  useEffect(() => {
    if (open || !mounted) return;
    const timer = window.setTimeout(() => setMounted(false), exitMs);
    return () => window.clearTimeout(timer);
  }, [open, mounted, exitMs]);

  return { mounted: open || mounted, closing: !open && mounted };
}

/** Last non-null value, so content stays readable while its container animates out. */
export function useLastValue<T>(value: T | null | undefined): T | null {
  const ref = useRef<T | null>(value ?? null);
  if (value !== null && value !== undefined) ref.current = value;
  return ref.current;
}

const IDLE_AFTER_MS = 45_000;
/** About 30 pictures a second: slow drifting looks the same as at 144, for a third of the work. */
const AMBIENT_STEP_MS = 33;
const AMBIENT_RESCAN_MS = 500;

/** Moves the paused `.m-ambient` animations forward. Returns the stop function. */
function runAmbient(): () => void {
  let animations: Animation[] = [];
  let scanned = -Infinity;
  let last = performance.now();
  const timer = window.setInterval(() => {
    const now = performance.now();
    // After a hitch the motion continues where it was instead of jumping.
    const step = Math.min(now - last, 100);
    last = now;
    if (now - scanned > AMBIENT_RESCAN_MS) {
      scanned = now;
      animations = document.getAnimations().filter((animation) => {
        const target = (animation.effect as KeyframeEffect | null)?.target;
        return target instanceof Element && target.classList.contains("m-ambient");
      });
    }
    for (const animation of animations) {
      animation.currentTime = Number(animation.currentTime ?? 0) + step;
    }
  }, AMBIENT_STEP_MS);
  return () => window.clearInterval(timer);
}

/**
 * Runs endless decorative animation only while somebody can see it: the window is visible and
 * focused, nothing covers the home screen, the game is not running, and there was recent input.
 */
export function useAmbientMotion(paused: boolean) {
  useEffect(() => {
    const root = document.documentElement;
    let idle = false;
    let timer = 0;
    let lastInput = 0;
    let stop: (() => void) | null = null;

    const sync = () => {
      const on = !paused && !idle && !document.hidden && document.hasFocus();
      if (on && !stop) stop = runAmbient();
      if (!on && stop) {
        stop();
        stop = null;
      }
      root.dataset.ambient = on ? "on" : "off";
    };
    const arm = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        idle = true;
        sync();
      }, IDLE_AFTER_MS);
    };
    const onInput = () => {
      const now = performance.now();
      if (!idle && now - lastInput < 1000) return;
      lastInput = now;
      idle = false;
      arm();
      sync();
    };

    arm();
    sync();
    window.addEventListener("focus", onInput);
    window.addEventListener("blur", sync);
    window.addEventListener("pointermove", onInput, { passive: true });
    window.addEventListener("keydown", onInput);
    document.addEventListener("visibilitychange", sync);
    return () => {
      stop?.();
      window.clearTimeout(timer);
      window.removeEventListener("focus", onInput);
      window.removeEventListener("blur", sync);
      window.removeEventListener("pointermove", onInput);
      window.removeEventListener("keydown", onInput);
      document.removeEventListener("visibilitychange", sync);
    };
  }, [paused]);
}

/**
 * Moves one shared indicator to the active item. Items carry `data-ind="<key>"` inside `container`.
 * `shape` decides what is scaled: "underline" stretches a 1px-wide bar, "block" only travels.
 */
export function useSlidingIndicator(
  container: RefObject<HTMLElement | null>,
  indicator: RefObject<HTMLElement | null>,
  activeKey: string | null,
  shape: "underline" | "block" = "block"
) {
  useLayoutEffect(() => {
    const box = container.current;
    const bar = indicator.current;
    if (!box || !bar) return;

    const place = () => {
      const item = activeKey
        ? box.querySelector<HTMLElement>(`[data-ind="${activeKey}"]`)
        : null;
      if (!item) {
        bar.style.opacity = "0";
        return;
      }
      bar.style.opacity = "1";
      // Walk up to the container: an ancestor in mid-animation becomes the offsetParent.
      let left = 0;
      let top = 0;
      let node: HTMLElement | null = item;
      while (node && node !== box) {
        left += node.offsetLeft;
        top += node.offsetTop;
        node = node.offsetParent as HTMLElement | null;
      }
      if (shape === "underline") {
        bar.style.transform = `translate3d(${left}px, ${
          top + item.offsetHeight - bar.offsetHeight
        }px, 0) scaleX(${item.offsetWidth})`;
      } else {
        bar.style.width = `${item.offsetWidth}px`;
        bar.style.height = `${item.offsetHeight}px`;
        bar.style.transform = `translate3d(${left}px, ${top}px, 0)`;
      }
    };

    place();
    // Enable transitions only after the first placement so it does not fly in from 0,0.
    const frame = requestAnimationFrame(() => {
      bar.dataset.ready = "true";
    });
    const observer = new ResizeObserver(place);
    observer.observe(box);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [container, indicator, activeKey, shape]);
}

const DIGITS = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/** Number whose digits roll to their next value. Screen readers get the plain text. */
export function RollingNumber({
  value,
  decimals = 0,
  suffix = "",
  className,
}: {
  value: number;
  decimals?: number;
  suffix?: string;
  className?: string;
}) {
  const text = (Number.isFinite(value) ? value : 0).toFixed(decimals);
  const chars = text.split("");
  return (
    <span className={cn("tabular-nums", className)}>
      <span className="sr-only">
        {text}
        {suffix}
      </span>
      <span aria-hidden="true">
        {chars.map((char, index) => {
          const key = chars.length - index;
          if (char < "0" || char > "9") return <span key={key}>{char}</span>;
          return (
            <span key={key} className="m-digit">
              <span style={{ transform: `translate3d(0, ${-Number(char)}em, 0)` }}>
                {DIGITS.map((digit) => (
                  <span key={digit}>{digit}</span>
                ))}
              </span>
            </span>
          );
        })}
        {suffix}
      </span>
    </span>
  );
}

/** Text with a periodic band of light. Compositor-only replacement for a repainted gradient. */
export function SheenText({
  text,
  color,
  shineColor,
  period = 6,
  className,
}: {
  text: string;
  color: string;
  shineColor: string;
  period?: number;
  className?: string;
}) {
  return (
    <span
      className={cn("relative inline-block overflow-hidden whitespace-pre align-bottom", className)}
      style={{ color, "--m-t": `${period}s` } as CSSProperties}
    >
      {text}
      <span aria-hidden="true" className="m-sheen-window m-ambient" style={{ color: shineColor }}>
        <span className="m-sheen-text m-ambient">{text}</span>
      </span>
    </span>
  );
}

/** Height-animated disclosure. Content is unmounted after it has collapsed. */
export function Collapse({
  open,
  children,
  className,
}: {
  open: boolean;
  children: ReactNode;
  className?: string;
}) {
  const { mounted } = usePresence(open, 300);
  const [expanded, setExpanded] = useState(open);

  useEffect(() => {
    if (!open) {
      setExpanded(false);
      return;
    }
    const frame = requestAnimationFrame(() => setExpanded(true));
    return () => cancelAnimationFrame(frame);
  }, [open]);

  if (!mounted) return null;
  return (
    <div className={cn("m-collapse", className)} data-open={expanded}>
      <div>{children}</div>
    </div>
  );
}

/**
 * Pointer parallax: eases `--px` / `--py` style offsets onto each `[data-depth]` child.
 * The loop stops as soon as the layers settle, so a still pointer costs nothing.
 */
export function useParallax(rootRef: RefObject<HTMLElement | null>, disabled: boolean) {
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const layers = Array.from(root.querySelectorAll<HTMLElement>("[data-depth]")).map((el) => ({
      el,
      depth: Number(el.dataset.depth) || 0,
    }));
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (disabled || reduce || layers.length === 0) return;

    let raf = 0;
    let last = 0;
    let x = 0;
    let y = 0;
    let tx = 0;
    let ty = 0;

    const tick = (now: number) => {
      const dt = last ? Math.min((now - last) / 1000, 0.05) : 1 / 60;
      last = now;
      const follow = 1 - Math.exp(-dt / 0.16);
      x += (tx - x) * follow;
      y += (ty - y) * follow;
      const settled = Math.abs(tx - x) < 0.002 && Math.abs(ty - y) < 0.002;
      if (settled) {
        x = tx;
        y = ty;
      }
      for (const { el, depth } of layers) {
        el.style.transform = `translate3d(${(x * depth).toFixed(2)}px, ${(y * depth).toFixed(2)}px, 0)`;
      }
      raf = settled ? 0 : requestAnimationFrame(tick);
      if (settled) last = 0;
    };
    const wake = () => {
      if (!raf) raf = requestAnimationFrame(tick);
    };
    const onMove = (event: PointerEvent) => {
      tx = -((event.clientX / window.innerWidth) * 2 - 1);
      ty = -((event.clientY / window.innerHeight) * 2 - 1);
      wake();
    };
    const onLeave = () => {
      tx = 0;
      ty = 0;
      wake();
    };

    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("pointerleave", onLeave);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", onLeave);
    };
  }, [rootRef, disabled]);
}
