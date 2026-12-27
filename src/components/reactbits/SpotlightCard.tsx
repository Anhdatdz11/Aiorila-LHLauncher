import { useEffect, useRef, type CSSProperties, type HTMLAttributes } from "react";

import { cn } from "@/lib/utils";

/*
 * Derived from React Bits <SpotlightCard /> (see THIRD-PARTY-NOTICES.txt).
 * The light is a fixed gradient moved with `transform` inside a clipped layer. The original rebuilt
 * a 17-stop `radial-gradient()` string per card per frame, which repainted every card.
 */

type SpotlightCardProps = HTMLAttributes<HTMLDivElement> & {
  spotlightColor?: string;
  /** Peak opacity of the light inside the card. */
  intensity?: number;
  /** Radius in px. */
  spotlightSize?: number;
  /** Peak opacity of the light that follows the border. */
  borderGlow?: number;
  /** Distance in px at which an outside pointer starts to light the card. */
  proximity?: number;
};

interface Ticker {
  /** Reads layout. */
  measure: () => void;
  /** Writes styles. Returns false once settled. */
  step: (dt: number) => boolean;
}

/* One shared frame loop: all cards measure first, then all write, so no card forces a style flush
   on the next. The loop stops when every card has settled. */
const awake = new Set<Ticker>();
let frame = 0;
let lastTime = 0;

function runFrame(now: number) {
  const dt = Math.min(0.05, Math.max(0.001, (now - lastTime) / 1000));
  lastTime = now;
  for (const ticker of awake) ticker.measure();
  for (const ticker of awake) {
    if (!ticker.step(dt)) awake.delete(ticker);
  }
  frame = awake.size > 0 ? requestAnimationFrame(runFrame) : 0;
}

function wake(ticker: Ticker) {
  awake.add(ticker);
  if (!frame) {
    lastTime = performance.now();
    frame = requestAnimationFrame(runFrame);
  }
}

const falloff = (color: string) =>
  `radial-gradient(circle closest-side, ${color}, color-mix(in srgb, ${color} 62%, transparent) 28%, color-mix(in srgb, ${color} 22%, transparent) 60%, color-mix(in srgb, ${color} 5%, transparent) 84%, transparent)`;

const BORDER_MASK =
  "pointer-events-none absolute inset-0 z-[1] rounded-[inherit] p-px [-webkit-mask:linear-gradient(#000_0_0)_content-box,linear-gradient(#000_0_0)] [-webkit-mask-composite:xor] [mask:linear-gradient(#000_0_0)_content-box_exclude,linear-gradient(#000_0_0)]";

export default function SpotlightCard({
  children,
  className,
  style,
  spotlightColor = "#ffffff",
  intensity = 0.15,
  spotlightSize = 240,
  borderGlow = 0.6,
  proximity = 80,
  ...rest
}: SpotlightCardProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const fillRef = useRef<HTMLSpanElement>(null);
  const rimRef = useRef<HTMLSpanElement>(null);
  const settingsRef = useRef({ intensity, borderGlow, proximity });
  settingsRef.current = { intensity, borderGlow, proximity };

  useEffect(() => {
    const root = rootRef.current;
    const fill = fillRef.current;
    const rim = rimRef.current;
    if (!root || !fill || !rim) return;

    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const pointer = { x: 0, y: 0, active: false };
    let focused: Element | null = null;
    let pressed = false;
    let x = 0;
    let y = 0;
    let light = 0;
    let flare = 0;
    let tx = 0;
    let ty = 0;
    let target = 0;

    const ticker: Ticker = {
      measure: () => {
        const rect = root.getBoundingClientRect();
        target = 0;
        tx = x;
        ty = y;
        if (focused && root.contains(focused)) {
          const box = focused.getBoundingClientRect();
          tx = box.left + box.width / 2 - rect.left;
          ty = box.top + box.height / 2 - rect.top;
          target = 1;
        } else if (pointer.active) {
          tx = pointer.x - rect.left;
          ty = pointer.y - rect.top;
          const gap = Math.hypot(
            Math.max(0, -tx, tx - rect.width),
            Math.max(0, -ty, ty - rect.height)
          );
          const reach = settingsRef.current.proximity;
          target = gap === 0 ? 1 : reach > 0 ? Math.max(0, 1 - gap / reach) ** 2 : 0;
        }
      },
      step: (dt) => {
        if (light === 0 && target === 0 && flare === 0) return false;
        if (light < 0.02) {
          x = tx;
          y = ty;
        }
        const follow = reduce ? 1 : 1 - Math.exp(-dt / 0.08);
        x += (tx - x) * follow;
        y += (ty - y) * follow;
        light += (target - light) * (reduce ? 1 : 1 - Math.exp(-dt / (target > light ? 0.1 : 0.3)));
        if (Math.abs(target - light) < 0.004) light = target;
        const press = pressed && !reduce ? 1 : 0;
        flare += (press - flare) * (1 - Math.exp(-dt / (press ? 0.05 : 0.28)));
        if (Math.abs(press - flare) < 0.004) flare = press;

        const transform = `translate3d(${x.toFixed(1)}px, ${y.toFixed(1)}px, 0) scale(${(1 + 0.2 * flare).toFixed(3)})`;
        const boost = light * (1 + 0.7 * flare);
        fill.style.transform = transform;
        rim.style.transform = transform;
        fill.style.opacity = Math.min(1, boost * settingsRef.current.intensity).toFixed(3);
        rim.style.opacity = Math.min(1, boost * settingsRef.current.borderGlow).toFixed(3);
        return !(
          light === target &&
          flare === press &&
          Math.abs(tx - x) < 0.1 &&
          Math.abs(ty - y) < 0.1
        );
      },
    };

    const onMove = (event: PointerEvent) => {
      pointer.x = event.clientX;
      pointer.y = event.clientY;
      pointer.active = true;
      wake(ticker);
    };
    const onOut = (event: PointerEvent) => {
      if (event.relatedTarget) return;
      pointer.active = false;
      wake(ticker);
    };
    const onDown = () => {
      pressed = true;
      wake(ticker);
    };
    const onUp = () => {
      if (!pressed) return;
      pressed = false;
      wake(ticker);
    };
    const onFocusIn = (event: FocusEvent) => {
      if (!(event.target instanceof Element) || !event.target.matches(":focus-visible")) return;
      focused = event.target;
      wake(ticker);
    };
    const onFocusOut = () => {
      focused = null;
      wake(ticker);
    };
    const onScroll = () => {
      if (light > 0) wake(ticker);
    };

    window.addEventListener("pointermove", onMove, { passive: true });
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    window.addEventListener("scroll", onScroll, { capture: true, passive: true });
    document.addEventListener("pointerout", onOut);
    root.addEventListener("pointerdown", onDown);
    root.addEventListener("focusin", onFocusIn);
    root.addEventListener("focusout", onFocusOut);
    return () => {
      awake.delete(ticker);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      window.removeEventListener("scroll", onScroll, { capture: true });
      document.removeEventListener("pointerout", onOut);
      root.removeEventListener("pointerdown", onDown);
      root.removeEventListener("focusin", onFocusIn);
      root.removeEventListener("focusout", onFocusOut);
    };
  }, []);

  const lightStyle = (radius: number): CSSProperties => ({
    width: radius * 2,
    height: radius * 2,
    left: -radius,
    top: -radius,
    background: falloff(spotlightColor),
    opacity: 0,
  });

  return (
    <div
      ref={rootRef}
      className={cn(
        "relative isolate overflow-hidden rounded-2xl [background-color:var(--spotlight-card-surface,#111111)]",
        className
      )}
      style={style}
      {...rest}
    >
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 -z-10 overflow-hidden rounded-[inherit]"
      >
        <span ref={fillRef} className="absolute will-change-transform" style={lightStyle(spotlightSize)} />
      </span>
      {children}
      <span
        aria-hidden="true"
        className={cn(BORDER_MASK, "[background:var(--spotlight-card-border,rgba(255,255,255,0.08))]")}
      />
      <span aria-hidden="true" className={cn(BORDER_MASK, "overflow-hidden")}>
        <span
          ref={rimRef}
          className="absolute will-change-transform"
          style={lightStyle(spotlightSize * 0.6)}
        />
      </span>
    </div>
  );
}
