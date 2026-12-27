import { useId, type CSSProperties } from "react";

import { cn } from "@/lib/utils";

export type CoreVisualState = "healthy" | "error" | "transitioning";

interface OverFieldCoreLogoProps {
  state: CoreVisualState;
  /** 0..100 when transitioning (red -> amber -> emerald green). Null/undefined triggers a smooth animated sweep. */
  progress?: number | null;
  className?: string;
}

function lerpChannel(a: number, b: number, t: number): number {
  return Math.round(a + (b - a) * t);
}

function lerpRgb(
  c1: [number, number, number],
  c2: [number, number, number],
  t: number
): string {
  const clamped = Math.max(0, Math.min(1, t));
  const r = lerpChannel(c1[0], c2[0], clamped);
  const g = lerpChannel(c1[1], c2[1], clamped);
  const b = lerpChannel(c1[2], c2[2], clamped);
  return `rgb(${r}, ${g}, ${b})`;
}

function getSphereStops(
  state: CoreVisualState,
  progress: number | null | undefined
): {
  highlight: string;
  mid: string;
  shadow: string;
  accent: string;
  glow: string;
} {
  if (state === "error") {
    return {
      highlight: "#f87171",
      mid: "#dc2626",
      shadow: "#7f1d1d",
      accent: "#fecaca",
      glow: "rgba(220, 38, 38, 0.55)",
    };
  }
  if (
    state === "transitioning" &&
    typeof progress === "number" &&
    Number.isFinite(progress)
  ) {
    const p = Math.max(0, Math.min(100, progress)) / 100;
    if (p <= 0.5) {
      const t = p * 2;
      return {
        highlight: lerpRgb([248, 113, 113], [250, 204, 21], t),
        mid: lerpRgb([220, 38, 38], [202, 138, 4], t),
        shadow: lerpRgb([127, 29, 29], [113, 63, 18], t),
        accent: lerpRgb([254, 202, 202], [253, 224, 71], t),
        glow: lerpRgb([220, 38, 38], [234, 179, 8], t),
      };
    }
    const t = (p - 0.5) * 2;
    return {
      highlight: lerpRgb([250, 204, 21], [53, 184, 128], t),
      mid: lerpRgb([202, 138, 4], [23, 128, 85], t),
      shadow: lerpRgb([113, 63, 18], [10, 63, 44], t),
      accent: lerpRgb([253, 224, 71], [140, 216, 176], t),
      glow: lerpRgb([234, 179, 8], [23, 128, 85], t),
    };
  }
  return {
    highlight: "#35b880",
    mid: "#178055",
    shadow: "#0a3f2c",
    accent: "#8cd8b0",
    glow: "rgba(23, 128, 85, 0.55)",
  };
}

/**
 * Official OverField LH-Core "D. Quill" emblem (`concept-d-quill-on-dark.svg`)
 * with a reactive core sphere and luminous inner ribbons:
 * - `healthy`: jade/emerald orb (`#35b880` -> `#178055` -> `#0a3f2c`) + `#8cd8b0` ribbons with gentle green pulse.
 * - `error`: vivid crimson orb (`#f87171` -> `#dc2626` -> `#7f1d1d`) + `#fecaca` ribbons with warning glow.
 * - `transitioning`: smooth red -> amber -> emerald interpolation driven by `progress` (0..100)
 *   or an animated sweep when indeterminate.
 */
export function OverFieldCoreLogo({
  state,
  progress,
  className,
}: OverFieldCoreLogoProps) {
  const reactId = useId().replace(/:/g, "");
  const gradId = `lh-core-orb-d-${reactId}`;
  const isIndeterminateSweep =
    state === "transitioning" && (progress === null || progress === undefined);
  const stops = getSphereStops(state, progress);

  return (
    <span className={cn("relative inline-flex shrink-0", className)}>
      {/* Glow lives on its own layer and only breathes opacity/scale. Animating drop-shadow on the
          SVG itself forced a full repaint on every frame. */}
      <span
        aria-hidden="true"
        className="m-breathe m-ambient pointer-events-none absolute -inset-[22%] rounded-full"
        style={
          {
            background: `radial-gradient(circle, ${isIndeterminateSweep ? "rgba(234, 179, 8, 0.5)" : stops.glow} 0%, transparent 66%)`,
            "--m-t": state === "healthy" ? "3.2s" : "1.8s",
            "--m-lo": state === "healthy" ? 0.35 : 0.5,
            "--m-hi": state === "healthy" ? 0.85 : 1,
          } as CSSProperties
        }
      />
      {/* One ring per state change, so healthy/error/repairing reads as an event. */}
      <span
        key={state}
        aria-hidden="true"
        className="m-ping pointer-events-none absolute inset-0 rounded-full border"
        style={{ borderColor: stops.accent }}
      />
      <svg
        xmlns="http://www.w3.org/2000/svg"
        viewBox="-256 -258 512 512"
        role="img"
        aria-label="OverField LH-Core"
        className="relative h-full w-full"
      >
      <defs>
        <radialGradient
          id={gradId}
          gradientUnits="userSpaceOnUse"
          cx="-30"
          cy="-46"
          r="138"
        >
          <stop offset="0%" stopColor={stops.highlight} />
          <stop offset="50%" stopColor={stops.mid} />
          <stop offset="100%" stopColor={stops.shadow} />
        </radialGradient>
      </defs>

      <title>OverField LH-Core</title>

      {/* Reactive Core Orb */}
      <circle
        cx="0"
        cy="-4"
        r="100"
        fill={`url(#${gradId})`}
        className={cn(
          "transition-[fill] duration-300",
          isIndeterminateSweep && "lh-core-sphere-sweep"
        )}
      />

      {/* Reactive Inner Luminous Wave / Rim Ribbons */}
      <path
        fill={stops.accent}
        className={cn(
          "transition-[fill] duration-300",
          isIndeterminateSweep && "lh-core-ribbon-sweep"
        )}
        d="M-96.5 22C-56.4 58.5 -11.6 2.6 19.8 -19C27.6 -24.3 36.4 -29.3 45.7 -31.3C51 -32.4 57.3 -32.4 62.7 -32.4C72 -32.4 87.3 -30.9 93 -40C75.8 -32.8 58.6 -56.7 20.4 -34.1C10.4 -28.1 1.2 -20.4 -7.5 -12.7C-24.8 2.5 -49.4 28.8 -74 28.3C-82.7 28.1 -88.7 25.5 -96.5 22Z"
      />
      <path
        fill={stops.accent}
        fillOpacity=".45"
        className={cn(
          "transition-[fill] duration-300",
          isIndeterminateSweep && "lh-core-ribbon-sweep"
        )}
        d="M-80 56C-40.7 74.6 -1.5 26.5 28.5 6.8C36.1 1.8 44.2 -2.6 53.1 -4.5C66.5 -7.4 88.5 -2.4 98.5 -10C92.5 -7.8 87.5 -8.4 81.3 -9.2C64.5 -11.6 54.4 -13.3 37.6 -5.4C5.4 10 -26.8 54.6 -60.9 58C-68.1 58.8 -73.1 57.8 -80 56Z"
      />
      <path
        fill={stops.accent}
        fillOpacity=".7"
        className={cn(
          "transition-[fill] duration-300",
          isIndeterminateSweep && "lh-core-ribbon-sweep"
        )}
        d="M97.8 -24.8A100 100 0 0 1 -27.6 92.1A107 107 0 0 0 97.8 -24.8Z"
      />

      {/* Symmetrical Outer Quill Wings */}
      <path
        fill="#f6f0e2"
        d="M18.9 230.4C23.7 224.3 29.9 218.2 34.5 212.1C38.8 206.3 43.2 199.3 47.4 193.3C56.7 179.9 66.1 166.6 75.1 153.1C113 96.1 134.9 50.7 130.3 -19.6C128.8 -40.8 125.6 -61.6 120.6 -82.2C107.1 -137.3 85.4 -181.5 52 -226.5C76.1 -195.7 102.7 -165.7 123.7 -132.7C142.6 -103.1 156.8 -71.6 163.5 -36.9C177.4 34.6 153.5 92.8 107.2 146.5C92.2 164 75.5 180 58.1 195C50.9 201.3 42.4 207.5 35.6 213.8C29.9 218.9 24.4 225.1 18.9 230.4ZM-18.9 230.4C-23.7 224.3 -29.9 218.2 -34.5 212.1C-38.8 206.3 -43.2 199.3 -47.4 193.3C-56.7 179.9 -66.1 166.6 -75.1 153.1C-113 96.1 -134.9 50.7 -130.3 -19.6C-128.8 -40.8 -125.6 -61.6 -120.6 -82.2C-107.1 -137.3 -85.4 -181.5 -52 -226.5C-76.1 -195.7 -102.7 -165.7 -123.7 -132.7C-142.6 -103.1 -156.8 -71.6 -163.5 -36.9C-177.4 34.6 -153.5 92.8 -107.2 146.5C-92.2 164 -75.5 180 -58.1 195C-50.9 201.3 -42.4 207.5 -35.6 213.8C-29.9 218.9 -24.4 225.1 -18.9 230.4Z"
      />
      <path
        fill="#dde3dc"
        d="M37.2 223.9C44.4 223.7 58.9 218.7 66.4 216.5C80.8 212.1 95.3 207.3 108.8 200.6C142.7 183.9 178.5 151.9 201 121.8C190.6 131.1 179.9 139.7 168.4 147.8C158.6 154.8 101.5 191.2 89.4 186.4C96 181.8 103.3 179.4 110.5 176C118.7 172.2 126.6 168 134.4 163.3C174.8 138.9 221.9 95.2 236.3 48.9C239.5 38.5 241.3 25.1 241.8 14.2C236.9 28.1 231.1 40.8 223.5 53.4C218.4 61.7 212.8 69.6 206.6 77.1C198.5 86.8 172.5 114.2 158 111.4C162.9 105.4 168.7 102.3 174.8 97.7C181.7 92.4 187.1 87.3 192.9 80.5C219.1 49.5 232.7 9.3 232 -31.2C231.8 -41.7 230.7 -53.7 227.7 -63.9C225.4 -71.3 217 -86.5 212.8 -93.5C215.6 -79.9 217.2 -66.8 217.1 -52.9C217.1 -43.8 216.4 -34.6 214.9 -25.6C213.2 -15.4 205.5 17.3 191.6 18.1C192.3 12.6 196.2 6.5 198.2 1.5C202.9 -10.5 205 -24 205.4 -36.8C206.6 -67.2 199 -98.6 184.8 -125.4C182.3 -130.2 178.5 -137 175.1 -141.2C172.8 -144 166.7 -149.3 163.7 -152C140.8 -172.8 115.7 -189.4 90.1 -206.5C84.1 -210.5 76 -216.7 69.9 -219.9C122.4 -168.1 165.5 -102.6 175.5 -28.2C179.1 -1.2 178.4 23.4 171.6 49.9C160.7 91.7 136.6 128.3 107.8 160C90.9 178.5 72.4 195.4 53.2 211.4C48.5 215.3 42.3 220.9 37.2 223.9ZM-37.2 223.9C-44.4 223.7 -58.9 218.7 -66.4 216.5C-80.8 212.1 -95.3 207.3 -108.8 200.6C-142.7 183.9 -178.5 151.9 -201 121.8C-190.6 131.1 -179.9 139.7 -168.4 147.8C-158.6 154.8 -101.5 191.2 -89.4 186.4C-96 181.8 -103.3 179.4 -110.5 176C-118.7 172.2 -126.6 168 -134.4 163.3C-174.8 138.9 -221.9 95.2 -236.3 48.9C-239.5 38.5 -241.3 25.1 -241.8 14.2C-236.9 28.1 -231.1 40.8 -223.5 53.4C-218.4 61.7 -212.8 69.6 -206.6 77.1C-198.5 86.8 -172.5 114.2 -158 111.4C-162.9 105.4 -168.7 102.3 -174.8 97.7C-181.7 92.4 -187.1 87.3 -192.9 80.5C-219.1 49.5 -232.7 9.3 -232 -31.2C-231.8 -41.7 -230.7 -53.7 -227.7 -63.9C-225.4 -71.3 -217 -86.5 -212.8 -93.5C-215.6 -79.9 -217.2 -66.8 -217.1 -52.9C-217.1 -43.8 -216.4 -34.6 -214.9 -25.6C-213.2 -15.4 -205.5 17.3 -191.6 18.1C-192.3 12.6 -196.2 6.5 -198.2 1.5C-202.9 -10.5 -205 -24 -205.4 -36.8C-206.6 -67.2 -199 -98.6 -184.8 -125.4C-182.3 -130.2 -178.5 -137 -175.1 -141.2C-172.8 -144 -166.7 -149.3 -163.7 -152C-140.8 -172.8 -115.7 -189.4 -90.1 -206.5C-84.1 -210.5 -76 -216.7 -69.9 -219.9C-122.4 -168.1 -165.5 -102.6 -175.5 -28.2C-179.1 -1.2 -178.4 23.4 -171.6 49.9C-160.7 91.7 -136.6 128.3 -107.8 160C-90.9 178.5 -72.4 195.4 -53.2 211.4C-48.5 215.3 -42.3 220.9 -37.2 223.9Z"
      />
      </svg>
    </span>
  );
}
