import { useRef, useState } from "react";
import { CheckCircle2, Info, Sparkles, TriangleAlert } from "lucide-react";

import { HeroBackdrop } from "@/components/HeroBackdrop";
import { PlayActionCluster } from "@/components/PlayActionCluster";
import Magnet from "@/components/reactbits/Magnet";
import SpotlightCard from "@/components/reactbits/SpotlightCard";
import { SocialLinksRail } from "@/components/SocialLinksRail";
import { UpdatesPanel, type UpdateStatus } from "@/components/UpdatesPanel";
import { defaultKeyArt, overfieldLogo } from "@/lib/assets";
import type { Dictionary } from "@/lib/i18n";
import type {
  AccountProfile,
  LauncherConfig,
  LauncherState,
  ProgressPayload,
  UpdateProgressPayload,
  VersionSummary,
} from "@/lib/launcher-api";
import { SheenText, useSlidingIndicator } from "@/lib/motion";
import { cn } from "@/lib/utils";

interface HomePageProps {
  launcherState: LauncherState;
  progress: ProgressPayload | null;
  updateProgress: UpdateProgressPayload | null;
  versions: VersionSummary;
  updateStatus: UpdateStatus;
  updatesBusy: boolean;
  config: LauncherConfig;
  activeProfile: AccountProfile | undefined;
  customBackgroundUrl: string | null;
  dict: Dictionary;
  onPrimaryAction: () => Promise<void>;
  onStopSession: () => Promise<void>;
  onVerifyFiles: () => Promise<void>;
  onVerifyRepairSha256: () => Promise<void>;
  onCheckGameUpdate: () => Promise<void>;
  onMoveInstallFolder: () => Promise<void>;
  onPauseUpdate: () => Promise<void>;
  onResumeUpdate: () => Promise<void>;
  onCancelUpdate: () => Promise<void>;
  onOpenGameFolder: () => Promise<void>;
  onBackupActiveSave: () => Promise<void>;
  onOpenProfileDrawer: () => void;
  onOpenGameSettings: () => void;
  onRecheckUpdates: () => void;
  onUpdateBackend: () => void;
  onUpdateLauncher: () => void;
}

export function HomePage({
  launcherState,
  progress,
  updateProgress,
  versions,
  updateStatus,
  updatesBusy,
  config,
  activeProfile,
  customBackgroundUrl,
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
  onRecheckUpdates,
  onUpdateBackend,
  onUpdateLauncher,
}: HomePageProps) {
  const [infoTab, setInfoTab] = useState<"updates" | "tips">("updates");
  const tabsRef = useRef<HTMLDivElement>(null);
  const underlineRef = useRef<HTMLSpanElement>(null);
  useSlidingIndicator(tabsRef, underlineRef, infoTab, "underline");

  const resolvedBgImage =
    config.backgroundMode === "custom_image" && customBackgroundUrl
      ? customBackgroundUrl
      : config.backgroundMode === "default_key_art"
        ? defaultKeyArt
        : null;

  const isHealthyState =
    launcherState === "ready" ||
    launcherState === "playing" ||
    launcherState === "starting_backend";

  return (
    <div className="relative flex h-full w-full flex-col justify-between overflow-hidden">
      <HeroBackdrop src={resolvedBgImage} still={config.lowMemoryMode === true} />

      {/* Right-edge frosted social icon rail */}
      <SocialLinksRail dict={dict} />

      {/* Top-left OverField logo + subtle matte version pills */}
      <div className="relative z-10 flex items-start px-8 pt-6">
        <div className="flex flex-col gap-2.5">
          <img
            src={overfieldLogo}
            alt="OverField"
            className="m-enter h-16 w-auto object-contain drop-shadow-[0_8px_24px_rgba(0,0,0,0.65)] [--m-d:140ms] [--m-s:0.86] [--m-x:-28px] [--m-y:0px]"
          />
          <div className="m-stagger flex flex-wrap items-center gap-1.5 [--m-base:260ms] [--m-s:0.8] [--m-step:60ms] [--m-x:-18px] [--m-y:0px]">
            <span className="inline-flex items-center gap-1 rounded-full border border-white/12 bg-[#161619]/90 px-2.5 py-0.5 text-[11px] font-semibold text-zinc-100">
              <Sparkles className="h-3 w-3 text-[#F5E400]" />
              <SheenText
                text={`Launcher v${versions.launcherVersion}`}
                color="#c9c9d1"
                shineColor="#ffffff"
                period={7}
              />
            </span>
            <span className="inline-flex items-center rounded-full border border-white/12 bg-[#161619]/90 px-2.5 py-0.5 text-[11px] font-medium text-zinc-200">
              Game {versions.gameVersion ?? "—"}
            </span>
            <span className="inline-flex items-center rounded-full border border-white/12 bg-[#161619]/90 px-2.5 py-0.5 text-[11px] font-medium text-emerald-300">
              Backend {versions.backendVersion ?? "—"}
            </span>
          </div>
        </div>
      </div>

      {/* Bottom Row: Left GRYPHLINK Split News Card + Right Yellow Pill CTA */}
      <div className="relative z-10 flex items-end justify-between gap-6 px-8 pb-7">
        {/* Split News & Status Card */}
        <Magnet
          padding={0}
          magnetStrength={70}
          maxOffset={4}
          tilt={3}
          scale={1.008}
          wrapperClassName="m-enter w-[530px] max-w-[56%] [--m-d:320ms] [--m-x:-40px] [--m-y:26px]"
        >
        <SpotlightCard
          spotlightColor="#F5E400"
          intensity={0.08}
          borderGlow={0.45}
          spotlightSize={240}
          proximity={60}
          style={
            {
              "--spotlight-card-surface": "rgba(24, 24, 27, 0.94)",
            } as React.CSSProperties
          }
          className="group flex h-[148px] w-full rounded-2xl shadow-2xl"
        >
          {/* Left 42%: Mini promo visual */}
          <div className="relative w-[42%] shrink-0 overflow-hidden bg-[#121214]">
            <img
              src={resolvedBgImage ?? defaultKeyArt}
              alt=""
              decoding="async"
              className="m-zoom h-full w-full object-cover object-center"
            />
            <div className="absolute inset-0 bg-gradient-to-t from-black/85 via-black/20 to-black/25" />
            <div className="absolute left-2.5 top-2.5 rounded bg-black/55 px-1.5 py-0.5 text-[10px] font-bold tracking-wide text-white">
              OverField
            </div>
            <div className="absolute inset-x-2.5 bottom-2.5 flex items-center gap-1.5">
              {isHealthyState ? (
                <span key="ok" className="m-swap inline-flex items-center gap-1 rounded-full border border-emerald-400/35 bg-black/65 px-2 py-0.5 text-[10px] font-semibold text-emerald-300">
                  <CheckCircle2 className="h-3 w-3" />
                  {dict.home.packageReady}
                </span>
              ) : (
                <span key="attention" className="m-swap inline-flex items-center gap-1 rounded-full border border-[#F5E400]/40 bg-black/65 px-2 py-0.5 text-[10px] font-semibold text-[#F5E400]">
                  <TriangleAlert className="h-3 w-3" />
                  {dict.home.packageAttention}
                </span>
              )}
            </div>
          </div>

          {/* Right 58%: Underline tabs & compact list */}
          <div className="flex min-w-0 flex-1 flex-col px-4 py-3">
            <div ref={tabsRef} className="relative flex items-center gap-5 border-b border-white/[0.08]">
              <button
                type="button"
                data-ind="updates"
                onClick={() => setInfoTab("updates")}
                className={cn(
                  "m-press pb-2 text-xs font-semibold",
                  infoTab === "updates"
                    ? "text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                )}
              >
                {dict.home.updatesTab}
              </button>
              <button
                type="button"
                data-ind="tips"
                onClick={() => setInfoTab("tips")}
                className={cn(
                  "m-press pb-2 text-xs font-semibold",
                  infoTab === "tips"
                    ? "text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                )}
              >
                {dict.home.tipsTab}
              </button>
              <span
                ref={underlineRef}
                aria-hidden="true"
                className="m-ind h-[2px] w-px origin-left bg-[#F5E400]"
              />
            </div>

            {infoTab === "updates" ? (
              <UpdatesPanel
                key="updates"
                status={updateStatus}
                busy={updatesBusy}
                language={config.language}
                dict={dict}
                onRecheck={onRecheckUpdates}
                onUpdateBackend={onUpdateBackend}
                onUpdateLauncher={onUpdateLauncher}
                onOpenVersions={onOpenGameSettings}
              />
            ) : (
              <div
                key="tips"
                className="m-stagger mt-2.5 flex flex-1 flex-col justify-center gap-2 [--m-x:22px] [--m-y:0px]"
              >
                <div className="flex items-start gap-2 rounded-lg bg-white/[0.05] px-2.5 py-2">
                  <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#F5E400]" />
                  <p className="text-[11px] leading-relaxed text-zinc-300">
                    {dict.home.tipProfiles}
                  </p>
                </div>
              </div>
            )}
          </div>
        </SpotlightCard>
        </Magnet>

        {/* Right: Unified GRYPHLINK Yellow Pill CTA */}
        <div className="m-enter [--m-d:400ms] [--m-s:0.82] [--m-x:40px] [--m-y:30px]">
          <PlayActionCluster
            launcherState={launcherState}
            progress={progress}
            updateProgress={updateProgress}
            activeProfile={activeProfile}
            autoLogin={config.autoLogin}
            busy={updatesBusy}
            dict={dict}
            onPrimaryAction={onPrimaryAction}
            onStopSession={onStopSession}
            onVerifyFiles={onVerifyFiles}
            onVerifyRepairSha256={onVerifyRepairSha256}
            onCheckGameUpdate={onCheckGameUpdate}
            onMoveInstallFolder={onMoveInstallFolder}
            onPauseUpdate={onPauseUpdate}
            onResumeUpdate={onResumeUpdate}
            onCancelUpdate={onCancelUpdate}
            onOpenGameFolder={onOpenGameFolder}
            onBackupActiveSave={onBackupActiveSave}
            onOpenProfileDrawer={onOpenProfileDrawer}
            onOpenGameSettings={onOpenGameSettings}
          />
        </div>
      </div>
    </div>
  );
}
