import { useRef } from "react";
import { LayoutGrid } from "lucide-react";

import {
  OverFieldCoreLogo,
  type CoreVisualState,
} from "@/components/OverFieldCoreLogo";
import GlareHover from "@/components/reactbits/GlareHover";
import Magnet from "@/components/reactbits/Magnet";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { overfieldTile } from "@/lib/assets";
import type { Dictionary } from "@/lib/i18n";
import type { UiLanguage } from "@/lib/launcher-api";
import { useSlidingIndicator } from "@/lib/motion";
import { cn } from "@/lib/utils";

export type OverlayView =
  | "none"
  | "profile_drawer"
  | "accounts_modal"
  | "settings_modal";

export function AiorilaEmblem({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 36 36"
      fill="none"
      aria-hidden="true"
      className={className}
    >
      <circle
        cx="18"
        cy="18"
        r="11.5"
        stroke="currentColor"
        strokeWidth="2.4"
        strokeDasharray="28 8"
        transform="rotate(-22 18 18)"
      />
      <path
        d="M18 7.5L23.5 22.5H12.5L18 7.5Z"
        stroke="currentColor"
        strokeWidth="2.2"
        strokeLinejoin="round"
      />
      <circle cx="18" cy="20" r="2.2" fill="currentColor" />
    </svg>
  );
}

interface LeftRailProps {
  overlay: OverlayView;
  coreState: CoreVisualState;
  coreProgress?: number | null;
  onSelectHome: () => void;
  onOpenAccounts: () => void;
  language: UiLanguage;
  onToggleLanguage: () => void;
  dict: Dictionary;
}

export function LeftRail({
  overlay,
  coreState,
  coreProgress,
  onSelectHome,
  onOpenAccounts,
  language,
  onToggleLanguage,
  dict,
}: LeftRailProps) {
  const isHomeActive = overlay === "none";
  const isAccountsActive = overlay === "accounts_modal";
  const railRef = useRef<HTMLElement>(null);
  const markerRef = useRef<HTMLSpanElement>(null);
  useSlidingIndicator(
    railRef,
    markerRef,
    isHomeActive ? "home" : isAccountsActive ? "accounts" : null
  );
  const coreTooltip =
    coreState === "error"
      ? "OverField LH-Core · Error / Attention required"
      : coreState === "transitioning"
        ? "OverField LH-Core · Repairing / Updating..."
        : "OverField LH-Core · Healthy";

  return (
    <aside
      ref={railRef}
      className="m-enter relative z-30 flex w-[68px] shrink-0 select-none flex-col items-center justify-between rounded-2xl border border-white/[0.06] bg-[#141416] py-5 [--m-s:1] [--m-x:-72px] [--m-y:0px]"
    >
      {/* One marker that travels between the active destinations */}
      <span ref={markerRef} aria-hidden="true" className="m-ind flex items-center">
        <span className="absolute -left-3 h-6 w-[3px] rounded-r-full bg-[#F5E400] shadow-[0_0_10px_rgba(245,228,0,0.6)]" />
      </span>

      {/* Top: Reactive OverField LH-Core emblem (drag-safe) */}
      <Tooltip delayDuration={120}>
        <TooltipTrigger asChild>
          <div
            data-tauri-drag-region
            className="flex h-12 w-12 cursor-default items-center justify-center rounded-xl"
          >
            <Magnet padding={24} magnetStrength={7} maxOffset={4} scale={1.06} tilt={8}>
              <OverFieldCoreLogo
                state={coreState}
                progress={coreProgress}
                className="pointer-events-none h-10 w-10"
              />
            </Magnet>
          </div>
        </TooltipTrigger>
        <TooltipContent side="right">{coreTooltip}</TooltipContent>
      </Tooltip>

      {/* Middle: OverField square game tile */}
      <div className="m-enter-pop flex flex-col items-center gap-3 [--m-d:260ms]">
        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              data-ind="home"
              onClick={onSelectHome}
              aria-label="OverField"
              className={cn(
                "group m-press m-grow relative h-11 w-11 overflow-hidden rounded-xl",
                isHomeActive
                  ? "ring-2 ring-white/90 ring-offset-2 ring-offset-[#141416]"
                  : "opacity-75 hover:opacity-100 ring-1 ring-white/15"
              )}
            >
              <GlareHover
                width="100%"
                height="100%"
                borderRadius="12px"
                glareColor="#ffffff"
                glareOpacity={0.35}
                glareAngle={-35}
                glareSize={45}
                transitionDuration={500}
                rimGlint={false}
                className="border-0"
              >
                <img
                  src={overfieldTile}
                  alt="OverField"
                  className="m-zoom h-full w-full object-cover"
                />
              </GlareHover>
            </button>
          </TooltipTrigger>
          <TooltipContent side="right">OverField</TooltipContent>
        </Tooltip>
      </div>

      {/* Bottom: 4-square Accounts trigger + VI/EN pill */}
      <div className="m-stagger flex flex-col items-center gap-2.5 [--m-base:340ms]">
        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              data-ind="accounts"
              onClick={onOpenAccounts}
              aria-label={dict.nav.accounts}
              className={cn(
                "group m-press flex h-10 w-10 items-center justify-center rounded-xl",
                isAccountsActive
                  ? "bg-white/15 text-white"
                  : "text-zinc-400 hover:bg-white/10 hover:text-white"
              )}
            >
              <LayoutGrid className="m-icon m-icon-spin h-5 w-5" />
            </button>
          </TooltipTrigger>
          <TooltipContent side="right">{dict.nav.accounts}</TooltipContent>
        </Tooltip>

        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={onToggleLanguage}
              className="m-press m-lift flex h-7 w-10 items-center justify-center overflow-hidden rounded-lg border border-white/10 bg-white/5 text-[10px] font-bold uppercase tracking-wider text-zinc-300 hover:bg-white/15 hover:text-white"
            >
              <span key={language} className="m-swap">
                {language.toUpperCase()}
              </span>
            </button>
          </TooltipTrigger>
          <TooltipContent side="right">
            {language === "vi" ? "Switch to English" : "Chuyển sang Tiếng Việt"}
          </TooltipContent>
        </Tooltip>
      </div>
    </aside>
  );
}
