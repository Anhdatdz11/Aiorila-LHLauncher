import { useRef, useState, type CSSProperties } from "react";

import { useParallax } from "@/lib/motion";

interface HeroBackdropProps {
  /** Null shows the gradient backdrop. */
  src: string | null;
  /** Memory-saving mode: only the picture, without floating light and depth. */
  still: boolean;
}

/* Fixed layout: x%, size px, duration s, delay s, drift px, opacity. Negative delays pre-scatter. */
const MOTES: Array<[number, number, number, number, number, number]> = [
  [6, 5, 21, -3, 46, 0.5],
  [17, 8, 27, -16, -38, 0.35],
  [29, 4, 18, -9, 52, 0.6],
  [41, 6, 24, -20, 30, 0.45],
  [53, 4, 20, -5, -44, 0.55],
  [64, 9, 30, -12, 40, 0.3],
  [75, 5, 22, -18, -30, 0.5],
  [86, 7, 26, -7, 36, 0.4],
  [94, 4, 19, -14, -48, 0.55],
];

const GRADIENT_BACKDROP =
  "radial-gradient(circle at 22% 24%, rgba(245, 228, 0, 0.14), transparent 45%), radial-gradient(circle at 80% 78%, rgba(255, 255, 255, 0.08), transparent 48%), linear-gradient(135deg, #111114 0%, #18181c 55%, #0d0d0f 100%)";

interface Layer {
  id: number;
  src: string | null;
}

/** Full-bleed key art with depth: cross-fades between images and shifts slightly with the pointer. */
export function HeroBackdrop({ src, still }: HeroBackdropProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const [layers, setLayers] = useState<Layer[]>([{ id: 0, src }]);
  const top = layers[layers.length - 1];
  if (top.src !== src) setLayers([top, { id: top.id + 1, src }]);

  useParallax(rootRef, still);

  return (
    <div ref={rootRef} className="pointer-events-none absolute inset-0 overflow-hidden">
      <div data-depth="9" className="absolute -inset-3 will-change-transform">
        {layers.map((layer) =>
          layer.src ? (
            <img
              key={layer.id}
              src={layer.src}
              alt="OverField Key Art"
              decoding="async"
              className="m-hero-settle absolute inset-0 h-full w-full object-cover object-center"
            />
          ) : (
            <div
              key={layer.id}
              className="m-hero-settle absolute inset-0"
              style={{ background: GRADIENT_BACKDROP }}
            />
          )
        )}
      </div>

      {/* Subtle GRYPHLINK scrims so key art shines cleanly */}
      <div className="absolute inset-0 bg-gradient-to-t from-black/75 via-transparent to-black/25" />
      <div className="absolute inset-0 bg-gradient-to-r from-black/45 via-transparent to-transparent" />
      <div className="absolute inset-0 [background:radial-gradient(420px_220px_at_12%_8%,rgba(0,0,0,0.62),transparent_72%)]" />

      <div data-depth="-18" className="absolute inset-0 will-change-transform">
        {(still ? [] : MOTES).map(([x, size, duration, delay, drift, opacity]) => (
          <span
            key={x}
            className="m-mote m-ambient"
            style={
              {
                left: `${x}%`,
                width: size,
                height: size,
                "--m-t": `${duration}s`,
                "--m-d": `${delay}s`,
                "--m-dx": `${drift}px`,
                "--m-o": opacity,
              } as CSSProperties
            }
          />
        ))}
      </div>
    </div>
  );
}
