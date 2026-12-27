import { useState } from "react";
import {
  Archive,
  Download,
  FolderOpen,
  FolderSync,
  Gamepad2,
  Loader2,
  Menu,
  Pause,
  Play,
  RefreshCw,
  Settings2,
  ShieldAlert,
  Square,
  Wrench,
  X,
} from "lucide-react";

import GlareHover from "@/components/reactbits/GlareHover";
import Magnet from "@/components/reactbits/Magnet";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Progress } from "@/components/ui/progress";
import type { Dictionary } from "@/lib/i18n";
import type {
  AccountProfile,
  LauncherState,
  ProgressPayload,
  UpdateProgressPayload,
} from "@/lib/launcher-api";
import { RollingNumber, SheenText, useLastValue, usePresence } from "@/lib/motion";
import { cn } from "@/lib/utils";

interface PlayActionClusterProps {
  launcherState: LauncherState;
  progress: ProgressPayload | null;
  updateProgress?: UpdateProgressPayload | null;
  activeProfile: AccountProfile | undefined;
  autoLogin: boolean;
  /** Something is downloading, checking or running: nothing else may touch the game files. */
  busy: boolean;
  dict: Dictionary;
  onPrimaryAction: () => Promise<void>;
  onStopSession: () => Promise<void>;
  onVerifyFiles: () => Promise<void>;
  onVerifyRepairSha256?: () => Promise<void>;
  onCheckGameUpdate?: () => Promise<void>;
  onMoveInstallFolder?: () => Promise<void>;
  onPauseUpdate?: () => Promise<void>;
  onResumeUpdate?: () => Promise<void>;
  onCancelUpdate?: () => Promise<void>;
  onOpenGameFolder: () => Promise<void>;
  onBackupActiveSave: () => Promise<void>;
  onOpenProfileDrawer: () => void;
  onOpenGameSettings: () => void;
}

const STATE_STYLES: Record<
  LauncherState,
  {
    pillBg: string;
    iconRing: string;
    icon: typeof Play;
    spin?: boolean;
    disabled?: boolean;
  }
> = {
  not_installed: {
    pillBg: "bg-[#F5E400] text-[#141416] hover:bg-[#ffe91a]",
    iconRing: "border-[#141416]/85 text-[#141416]",
    icon: Download,
  },
  downloading: {
    pillBg: "bg-[#e6d535]/85 text-[#141416] cursor-wait",
    iconRing: "border-[#141416]/60 text-[#141416]",
    icon: Loader2,
    spin: true,
    disabled: true,
  },
  installing: {
    pillBg: "bg-[#e6d535]/85 text-[#141416] cursor-wait",
    iconRing: "border-[#141416]/60 text-[#141416]",
    icon: Loader2,
    spin: true,
    disabled: true,
  },
  update_available: {
    pillBg: "bg-[#F5E400] text-[#141416] hover:bg-[#ffe91a]",
    iconRing: "border-[#141416]/85 text-[#141416]",
    icon: RefreshCw,
  },
  ready: {
    pillBg: "bg-[#F5E400] text-[#141416] hover:bg-[#ffe91a]",
    iconRing: "border-[#141416]/85 text-[#141416]",
    icon: Play,
  },
  starting_backend: {
    pillBg: "bg-[#e6d535]/85 text-[#141416] cursor-wait",
    iconRing: "border-[#141416]/60 text-[#141416]",
    icon: Loader2,
    spin: true,
    disabled: true,
  },
  playing: {
    pillBg:
      "border border-emerald-400/45 bg-[#1f2e28]/95 text-emerald-200 cursor-default",
    iconRing: "border-emerald-300/70 text-emerald-200",
    icon: Gamepad2,
    disabled: true,
  },
  corrupted: {
    pillBg: "bg-rose-600 text-white hover:bg-rose-500",
    iconRing: "border-white/75 text-white",
    icon: ShieldAlert,
  },
};

function formatGb(bytes: number): string {
  return (bytes / (1024 * 1024 * 1024)).toFixed(2);
}

/** Coarse on purpose: a per-second countdown of a 50-minute download is only noise. */
function formatEta(seconds: number, units: Dictionary["updater"]["eta"]): string {
  if (seconds < 60) return `${Math.max(1, Math.round(seconds))} ${units.seconds}`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} ${units.minutes}`;
  return `${Math.floor(minutes / 60)} ${units.hours} ${minutes % 60} ${units.minutes}`;
}

const FOCUS_RING =
  "group-focus-visible:ring-2 group-focus-visible:ring-[#141416] group-focus-visible:ring-offset-2 group-focus-visible:ring-offset-[#F5E400]";

export function PlayActionCluster({
  launcherState,
  progress,
  updateProgress,
  activeProfile,
  autoLogin,
  busy,
  dict,
  onPrimaryAction,
  onStopSession,
  onVerifyFiles,
  onVerifyRepairSha256,
  onCheckGameUpdate,
  onMoveInstallFolder,
  onPauseUpdate,
  onResumeUpdate,
  onCancelUpdate,
  onOpenGameFolder,
  onBackupActiveSave,
  onOpenProfileDrawer,
  onOpenGameSettings,
}: PlayActionClusterProps) {
  const [menuOpen, setMenuOpen] = useState(false);

  const style = STATE_STYLES[launcherState];
  const Icon = style.icon;
  const label = dict.home.cta[launcherState];

  const showTufProgress =
    Boolean(updateProgress) &&
    updateProgress !== null &&
    updateProgress !== undefined &&
    ["checking", "downloading", "verifying", "applying", "paused"].includes(
      updateProgress.phase
    );
  const showProgress =
    !showTufProgress &&
    (launcherState === "downloading" ||
      launcherState === "installing" ||
      launcherState === "starting_backend");

  // Hold the last payload so the card can animate out after the backend clears it.
  const tuf = useLastValue(showTufProgress ? updateProgress : null);
  const tufCard = usePresence(showTufProgress, 220);
  const step = useLastValue(showProgress ? progress : null);
  const stepCard = usePresence(showProgress && progress !== null, 220);
  const canPlay = !style.disabled;
  const stepText = step
    ? ((dict.home.steps as Record<string, string>)[step.stepLabel] ?? dict.home.cta[step.state])
    : "";

  return (
    <div className="flex flex-col items-end gap-2">
      {tufCard.mounted && tuf && (
        <div
          data-closing={tufCard.closing}
          className="m-enter m-leave w-[460px] max-w-[90vw] rounded-2xl border border-white/10 bg-[#18181b]/95 px-5 py-3.5 shadow-2xl [--m-s:0.9] [--m-y:30px]"
        >
          <div className="mb-2 flex items-baseline justify-between gap-4">
            <span key={tuf.phase} className="m-swap text-[13px] font-semibold text-white">
              {dict.updater.phase[tuf.phase]}
            </span>
            <span className="text-[15px] font-bold text-[#F5E400]">
              <RollingNumber value={tuf.percent} decimals={1} suffix="%" />
            </span>
          </div>
          <Progress value={tuf.percent} className="h-1.5 bg-white/10" />
          {/* Fixed columns: a value that gains a digit never pushes or clips its neighbours. */}
          <div className="mt-2.5 grid grid-cols-[112px_88px_78px_1fr] gap-x-3 whitespace-nowrap text-[11px] font-medium tabular-nums text-zinc-200">
            <span>
              {tuf.totalBytes > 0
                ? `${formatGb(tuf.bytesDone)} / ${formatGb(tuf.totalBytes)} GB`
                : "—"}
            </span>
            <span>
              {tuf.totalFiles > 0
                ? `${tuf.filesDone}/${tuf.totalFiles} ${dict.updater.filesUnit}`
                : "—"}
            </span>
            <span>{tuf.speedMbps > 0 ? `${tuf.speedMbps.toFixed(1)} MB/s` : "—"}</span>
            <span className="text-right text-zinc-400">
              {tuf.etaSeconds !== null && !tuf.paused
                ? dict.updater.etaLeft.replace("{time}", formatEta(tuf.etaSeconds, dict.updater.eta))
                : "—"}
            </span>
          </div>
          <div className="mt-2.5 flex items-center justify-between gap-4">
            <span className="min-w-0 truncate font-mono text-[10px] text-zinc-500">
              {tuf.currentFile?.split(/[\\/]/).pop() ?? ""}
            </span>
            {["downloading", "verifying", "paused"].includes(tuf.phase) && (
              <div className="flex shrink-0 items-center gap-1.5">
                {tuf.paused ? (
                  <button
                    type="button"
                    onClick={() => void onResumeUpdate?.()}
                    className="m-press inline-flex items-center gap-1 rounded-md border border-[#F5E400]/40 bg-[#F5E400]/15 px-2.5 py-1 text-[11px] font-semibold text-[#F5E400] hover:bg-[#F5E400]/25"
                  >
                    <Play className="h-2.5 w-2.5" />
                    {dict.updater.resume}
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => void onPauseUpdate?.()}
                    className="m-press inline-flex items-center gap-1 rounded-md border border-white/15 bg-white/10 px-2.5 py-1 text-[11px] font-semibold text-zinc-200 hover:bg-white/20"
                  >
                    <Pause className="h-2.5 w-2.5" />
                    {dict.updater.pause}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => void onCancelUpdate?.()}
                  className="m-press inline-flex items-center gap-1 rounded-md border border-rose-400/35 bg-rose-500/15 px-2.5 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/25"
                >
                  <X className="h-2.5 w-2.5" />
                  {dict.updater.cancel}
                </button>
              </div>
            )}
          </div>
        </div>
      )}

      {stepCard.mounted && step && (
        <div
          data-closing={stepCard.closing}
          className="m-enter m-leave w-[360px] max-w-[90vw] rounded-2xl border border-white/10 bg-[#18181b]/95 px-4 py-2.5 shadow-2xl [--m-s:0.9] [--m-y:30px]"
        >
          <div className="mb-1.5 flex items-center justify-between gap-4 text-[11px] font-medium text-zinc-200">
            <span key={step.stepLabel} className="m-swap min-w-0 truncate">
              {step.stepIndex && step.totalSteps
                ? `${step.stepIndex}/${step.totalSteps} · ${stepText}`
                : stepText}
            </span>
            <span className="shrink-0 font-mono text-[#F5E400]">
              <RollingNumber value={step.percent} suffix="%" />
              {step.speedMbps ? ` · ${step.speedMbps.toFixed(1)} MB/s` : ""}
              {step.etaSeconds !== null ? ` · ${formatEta(step.etaSeconds, dict.updater.eta)}` : ""}
            </span>
          </div>
          <Progress value={step.percent} className="h-1.5 bg-white/10" />
        </div>
      )}

      {/* GRYPHLINK Unified Yellow Pill CTA + Embedded Dark Circle Menu Button */}
      <div className="relative">
      {canPlay && (
        <span
          aria-hidden="true"
          className={cn(
            "m-breathe m-ambient pointer-events-none absolute -inset-x-7 -inset-y-5 rounded-full",
            launcherState === "corrupted"
              ? "[background:radial-gradient(closest-side,rgba(244,63,94,0.6),transparent)]"
              : "[background:radial-gradient(closest-side,rgba(245,228,0,0.6),transparent)]"
          )}
        />
      )}
      <Magnet
        padding={34}
        magnetStrength={9}
        maxOffset={5}
        scale={1.018}
        spring={{ stiffness: 220, damping: 18 }}
      >
        <GlareHover
          borderRadius="9999px"
          glareColor="#ffffff"
          glareOpacity={0.42}
          glareAngle={-32}
          glareSize={36}
          variant="twin"
          transitionDuration={550}
          intro={true}
          rimGlint={false}
          className="border-0 shadow-2xl"
        >
          <div
            className={cn(
              "flex h-[58px] items-center rounded-full pl-2.5 pr-2 transition-colors duration-300",
              style.pillBg
            )}
          >
            <button
              type="button"
              disabled={style.disabled || showTufProgress}
              onClick={() => void onPrimaryAction()}
              className="group m-press flex h-full items-center gap-3 pr-2 outline-none disabled:cursor-inherit"
            >
              <span
                className={cn(
                  "m-icon m-icon-pop flex h-9 w-9 shrink-0 items-center justify-center rounded-full border-[2px]",
                  FOCUS_RING,
                  style.iconRing
                )}
              >
                <span key={launcherState} className="m-icon-swap flex">
                  <Icon className={cn("h-4 w-4", style.spin && "animate-spin")} />
                </span>
              </span>
              <span
                key={label}
                className="m-swap min-w-[132px] px-2 text-center text-[15px] font-extrabold tracking-wide"
              >
                {label}
              </span>
            </button>

            <DropdownMenu open={menuOpen} onOpenChange={setMenuOpen}>
              <DropdownMenuTrigger asChild>
                <button
                  type="button"
                  aria-label={dict.common.gameActions}
                  className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-[#242427] text-white outline-none m-press m-grow hover:bg-[#323236] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[#F5E400]"
                >
                  <span
                    key={menuOpen ? "open" : "closed"}
                    className="m-icon-swap flex items-center justify-center"
                  >
                    {menuOpen ? (
                      <X className="h-[18px] w-[18px]" />
                    ) : (
                      <Menu className="h-[18px] w-[18px]" />
                    )}
                  </span>
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" side="top" sideOffset={10}>
                <DropdownMenuItem onClick={() => onOpenGameSettings()}>
                  <Settings2 className="h-4 w-4 text-zinc-300" />
                  {dict.home.menuGameSettings}
                </DropdownMenuItem>
                <DropdownMenuItem disabled={busy} onClick={() => void onVerifyFiles()}>
                  <Wrench className="h-4 w-4 text-zinc-300" />
                  {dict.home.menuVerify}
                </DropdownMenuItem>
                {onVerifyRepairSha256 && (
                  <DropdownMenuItem disabled={busy} onClick={() => void onVerifyRepairSha256()}>
                    <ShieldAlert className="h-4 w-4 text-[#F5E400]" />
                    {dict.updater.verifyRepairSha256}
                  </DropdownMenuItem>
                )}
                {onCheckGameUpdate && (
                  <DropdownMenuItem disabled={busy} onClick={() => void onCheckGameUpdate()}>
                    <RefreshCw className="h-4 w-4 text-zinc-300" />
                    {dict.updater.checkGameUpdate}
                  </DropdownMenuItem>
                )}
                {onMoveInstallFolder && (
                  <DropdownMenuItem disabled={busy} onClick={() => void onMoveInstallFolder()}>
                    <FolderSync className="h-4 w-4 text-zinc-300" />
                    {dict.updater.moveInstallFolder}
                  </DropdownMenuItem>
                )}
                <DropdownMenuItem onClick={() => void onOpenGameFolder()}>
                  <FolderOpen className="h-4 w-4 text-zinc-300" />
                  {dict.home.menuOpenGame}
                </DropdownMenuItem>
                <DropdownMenuItem
                  disabled={!activeProfile}
                  onClick={() => void onBackupActiveSave()}
                >
                  <Archive className="h-4 w-4 text-emerald-400" />
                  {dict.home.menuBackupSave}
                </DropdownMenuItem>
                {launcherState === "playing" && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem
                      onClick={() => void onStopSession()}
                      className="text-rose-300 focus:bg-rose-500/20 focus:text-rose-100"
                    >
                      <Square className="h-4 w-4" />
                      {dict.home.menuStopGame}
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </GlareHover>
      </Magnet>
      </div>

      {/* Subtle clickable status caption below pill */}
      <button
        type="button"
        onClick={onOpenProfileDrawer}
        className="flex items-center gap-1.5 pr-2 text-xs font-medium text-zinc-200/85 drop-shadow m-press m-nudge [--m-nudge:-3px] hover:text-white"
      >
        {activeProfile ? (
          <>
            <span>{dict.home.launchingAsPrefix}</span>
            <span key={activeProfile.id} className="m-swap font-semibold text-white">
              {activeProfile.displayName}
            </span>
          </>
        ) : (
          <span className="m-swap font-semibold text-white">{dict.home.noProfileCaption}</span>
        )}
        <span className="text-zinc-400">·</span>
        {autoLogin ? (
          <SheenText
            text={dict.home.autoLoginEnabled}
            color="#d9ca14"
            shineColor="#fffbd0"
            period={6}
          />
        ) : (
          <span className="text-zinc-300">{dict.home.manualSignIn}</span>
        )}
      </button>
    </div>
  );
}
