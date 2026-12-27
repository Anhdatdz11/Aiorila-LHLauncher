import { Lock, MessageSquarePlus, Minus, Settings, Users, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { resolveAvatarSrc } from "@/lib/assets";
import type { Dictionary } from "@/lib/i18n";
import { isTauriRuntime, type AccountProfile } from "@/lib/launcher-api";

interface TitleBarProps {
  activeProfile: AccountProfile | undefined;
  dict: Dictionary;
  onOpenProfileDrawer: () => void;
  onOpenAccounts: () => void;
  onOpenFeedback: () => void;
  onOpenSettings: () => void;
}

export function TitleBar({
  activeProfile,
  dict,
  onOpenProfileDrawer,
  onOpenAccounts,
  onOpenFeedback,
  onOpenSettings,
}: TitleBarProps) {
  const handleMinimize = async () => {
    if (!isTauriRuntime()) return;
    await getCurrentWindow().minimize();
  };

  const handleClose = async () => {
    if (!isTauriRuntime()) return;
    await getCurrentWindow().close();
  };

  return (
    <>
      {/* Invisible full-width drag region along top edge */}
      <div
        data-tauri-drag-region
        className="fixed inset-x-0 top-0 z-20 h-11 select-none"
      />

      {/* GRYPHLINK floating top-right control cluster */}
      <div className="m-stagger absolute right-5 top-5 z-30 flex select-none items-center gap-2.5 [--m-base:220ms] [--m-s:0.7] [--m-step:50ms] [--m-y:-30px]">
        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={onOpenProfileDrawer}
              className="group m-press m-lift flex h-10 items-center gap-2 rounded-full border border-white/12 bg-[#161619]/90 px-2.5 pr-3.5 text-xs font-semibold text-white shadow-lg hover:bg-[#2a2a30]"
            >
              <img
                key={`avatar-${activeProfile?.id ?? "none"}`}
                src={resolveAvatarSrc(activeProfile?.avatarId ?? "avatar-01")}
                alt={activeProfile?.displayName ?? ""}
                className="m-icon-swap h-6 w-6 shrink-0 rounded-full border border-white/20 object-cover"
              />
              <span
                key={`name-${activeProfile?.id ?? "none"}`}
                className="m-swap max-w-[120px] truncate"
              >
                {activeProfile?.displayName ?? dict.home.selectProfile}
              </span>
              {activeProfile?.isProtected && (
                <Lock className="h-3 w-3 shrink-0 text-[#F5E400]" />
              )}
            </button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{dict.home.selectProfile}</TooltipContent>
        </Tooltip>

        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={onOpenAccounts}
              aria-label={dict.nav.accounts}
              className="group m-press m-lift flex h-10 w-10 items-center justify-center rounded-full border border-white/12 bg-[#161619]/90 text-zinc-200 shadow-lg hover:bg-[#2a2a30] hover:text-white"
            >
              <Users className="m-icon m-icon-pop h-[17px] w-[17px]" />
            </button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{dict.nav.accounts}</TooltipContent>
        </Tooltip>

        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={onOpenFeedback}
              aria-label={dict.feedback.openButton}
              className="group m-press m-lift flex h-10 w-10 items-center justify-center rounded-full border border-white/12 bg-[#161619]/90 text-zinc-200 shadow-lg hover:bg-[#2a2a30] hover:text-[#F5E400]"
            >
              <MessageSquarePlus className="m-icon m-icon-tilt h-[17px] w-[17px]" />
            </button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{dict.feedback.openButton}</TooltipContent>
        </Tooltip>

        <Tooltip delayDuration={120}>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={onOpenSettings}
              aria-label={dict.nav.settings}
              className="group m-press m-lift flex h-10 w-10 items-center justify-center rounded-full border border-white/12 bg-[#161619]/90 text-zinc-200 shadow-lg hover:bg-[#2a2a30] hover:text-white"
            >
              <Settings className="m-icon m-icon-spin h-[17px] w-[17px]" />
            </button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{dict.nav.settings}</TooltipContent>
        </Tooltip>

        <button
          type="button"
          onClick={() => void handleMinimize()}
          aria-label={dict.common.minimizeWindow}
          className="group m-press m-lift flex h-10 w-10 items-center justify-center rounded-full border border-white/12 bg-[#161619]/90 text-zinc-200 shadow-lg hover:bg-[#2a2a30] hover:text-white"
        >
          <Minus className="m-icon m-icon-drop h-4 w-4" />
        </button>

        <button
          type="button"
          onClick={() => void handleClose()}
          aria-label={dict.common.closeWindow}
          className="group m-press m-lift flex h-10 w-10 items-center justify-center rounded-full border border-white/12 bg-[#161619]/90 text-zinc-200 shadow-lg hover:border-rose-400/50 hover:bg-rose-500/85 hover:text-white"
        >
          <X className="m-icon m-icon-spin h-4 w-4" />
        </button>
      </div>
    </>
  );
}
