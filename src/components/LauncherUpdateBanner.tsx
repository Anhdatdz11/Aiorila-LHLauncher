import { ArrowUpCircle, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import type { Dictionary } from "@/lib/i18n";
import type { LauncherUpdateInfo } from "@/lib/launcher-api";
import { useLastValue, usePresence } from "@/lib/motion";

interface LauncherUpdateBannerProps {
  info: LauncherUpdateInfo | null;
  dict: Dictionary;
  /** The launcher restarts to update, so this waits for the game and downloads. */
  disabled: boolean;
  onApply: () => Promise<void>;
  onDismiss: () => void;
}

export function LauncherUpdateBanner({
  info: liveInfo,
  dict,
  disabled,
  onApply,
  onDismiss,
}: LauncherUpdateBannerProps) {
  const info = useLastValue(liveInfo?.updateAvailable ? liveInfo : null);
  const { mounted, closing } = usePresence(Boolean(liveInfo?.updateAvailable), 220);

  if (!mounted || !info) return null;

  return (
    <div
      data-closing={closing}
      className="m-enter m-leave fixed left-[96px] top-4 z-30 flex max-w-[520px] items-center justify-between gap-3 rounded-full border border-[#F5E400]/35 bg-[#18181b] px-4 py-1.5 text-xs text-zinc-100 shadow-2xl [--m-s:0.9] [--m-y:-36px]"
    >
      <div className="flex min-w-0 items-center gap-2">
        <ArrowUpCircle className="m-enter-pop h-4 w-4 shrink-0 text-[#F5E400] [--m-d:220ms] [--m-r:-120deg]" />
        <span className="truncate font-semibold">
          {dict.updater.launcherUpdateReady}: v{info.currentVersion} → v
          {info.latestVersion}
        </span>
        {info.releaseNotes && (
          <span className="hidden truncate text-zinc-400 md:inline">
            · {info.releaseNotes}
          </span>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        <Button
          size="sm"
          disabled={disabled}
          onClick={() => void onApply()}
          className="h-6 rounded-full bg-[#F5E400] px-3 text-[11px] font-bold text-[#141416] hover:bg-[#ffe91a]"
        >
          {dict.updater.updateLauncherNow}
        </Button>
        <button
          type="button"
          onClick={onDismiss}
          className="group m-press rounded-full p-1 text-zinc-400 hover:bg-white/10 hover:text-white"
          aria-label={dict.common.dismiss}
        >
          <X className="m-icon m-icon-spin h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}
