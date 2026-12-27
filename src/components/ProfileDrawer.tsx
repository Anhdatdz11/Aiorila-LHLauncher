import { useEffect, useRef, type CSSProperties } from "react";
import { FileUp, Lock, Plus, UserRound, Users, X } from "lucide-react";

import {
  OverFieldCoreLogo,
  type CoreVisualState,
} from "@/components/OverFieldCoreLogo";
import { Checkbox } from "@/components/ui/checkbox";
import { resolveAvatarSrc } from "@/lib/assets";
import { fill, type Dictionary } from "@/lib/i18n";
import type { AccountProfile } from "@/lib/launcher-api";
import { usePresence } from "@/lib/motion";
import { cn } from "@/lib/utils";

interface ProfileDrawerProps {
  open: boolean;
  coreState?: CoreVisualState;
  coreProgress?: number | null;
  profiles: AccountProfile[];
  activeProfile: AccountProfile | undefined;
  autoLogin: boolean;
  disabled?: boolean;
  dict: Dictionary;
  onClose: () => void;
  onSelectProfile: (profileId: string) => Promise<void>;
  onToggleAutoLogin: (checked: boolean) => Promise<void>;
  onOpenCreateProfile: () => void;
  onOpenImportSave: () => void;
  onOpenAccountsModal: () => void;
}

function formatLastPlayed(iso: string | null, fallback: string): string {
  if (!iso) return fallback;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return fallback;
  return date.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function ProfileDrawer({
  open,
  coreState = "healthy",
  coreProgress,
  profiles,
  activeProfile,
  autoLogin,
  disabled,
  dict,
  onClose,
  onSelectProfile,
  onToggleAutoLogin,
  onOpenCreateProfile,
  onOpenImportSave,
  onOpenAccountsModal,
}: ProfileDrawerProps) {
  const activeItemRef = useRef<HTMLButtonElement | null>(null);
  const { mounted, closing } = usePresence(open, 230);

  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => {
      activeItemRef.current?.scrollIntoView({ block: "nearest" });
    });
    return () => cancelAnimationFrame(frame);
  }, [open, activeProfile?.id]);

  if (!mounted) return null;

  return (
    <div
      onClick={onClose}
      data-closing={closing}
      className="m-backdrop fixed inset-0 z-40 flex justify-end bg-black/65"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="m-drawer relative flex h-full w-[420px] max-w-[92vw] flex-col border-l border-white/10 bg-[#18181b] px-7 py-6 text-zinc-100 shadow-2xl"
      >
        <button
          type="button"
          onClick={onClose}
          aria-label={dict.common.close}
          className="group m-press absolute right-5 top-5 z-10 flex h-8 w-8 items-center justify-center rounded-full text-zinc-400 hover:bg-white/10 hover:text-white"
        >
          <X className="m-icon m-icon-spin h-4 w-4" />
        </button>

        {/* Centered Brand Header */}
        <div className="m-stagger mb-5 flex flex-col items-center pt-2 text-center [--m-base:80ms]">
          <div className="flex items-center gap-2.5 text-white">
            <OverFieldCoreLogo
              state={coreState}
              progress={coreProgress}
              className="h-8 w-8"
            />
            <span className="text-sm font-extrabold uppercase tracking-[0.2em]">
              Aiorila-LHLauncher
            </span>
          </div>
          <h2 className="mt-4 text-xl font-bold tracking-tight text-white">
            {dict.home.selectProfile}
          </h2>
          <p className="mt-1.5 max-w-[320px] text-xs leading-relaxed text-zinc-400">
            {dict.home.drawerSubtitle}
          </p>
        </div>

        <div className="mb-2.5 flex items-center justify-between px-0.5 text-[11px] font-medium uppercase tracking-wider text-zinc-400">
          <span>{dict.nav.accounts}</span>
          <span className="font-mono text-zinc-300">
            {fill(dict.home.profileCount, { count: String(profiles.length) })}
          </span>
        </div>

        {/* Scrollable Profile List */}
        <div
          onWheel={(e) => e.stopPropagation()}
          className="min-h-0 flex-1 space-y-2 overflow-y-auto overflow-x-hidden pr-1.5 overscroll-contain [scrollbar-gutter:stable]"
        >
          {profiles.length === 0 && (
            <div className="m-enter flex flex-col items-center rounded-xl border border-dashed border-white/15 px-5 py-8 text-center [--m-d:140ms]">
              <UserRound className="h-7 w-7 text-zinc-500" />
              <p className="mt-3 text-sm font-semibold text-white">{dict.home.noProfileTitle}</p>
              <p className="mt-1 text-xs leading-relaxed text-zinc-400">
                {dict.home.noProfileHint}
              </p>
            </div>
          )}
          {profiles.map((profile, idx) => {
            const isSelected = profile.id === activeProfile?.id;
            return (
              <button
                key={profile.id}
                ref={isSelected ? activeItemRef : undefined}
                type="button"
                disabled={disabled}
                onClick={async () => {
                  await onSelectProfile(profile.id);
                  onClose();
                }}
                style={{ "--m-d": `${140 + Math.min(idx, 8) * 45}ms` } as CSSProperties}
                className={cn(
                  "group m-enter m-press m-nudge flex w-full items-center gap-3 rounded-xl border px-3 py-2.5 text-left [--m-press:0.975] [--m-x:56px] [--m-y:0px] disabled:cursor-not-allowed disabled:opacity-60",
                  isSelected
                    ? "border-[#F5E400]/75 bg-[#F5E400]/[0.09]"
                    : "border-white/[0.06] bg-[#242428] hover:border-white/15 hover:bg-[#2c2c31]"
                )}
              >
                <div
                  className={cn(
                    "flex h-4 w-4 shrink-0 items-center justify-center rounded-full border",
                    isSelected
                      ? "border-[#F5E400] bg-[#F5E400]/20"
                      : "border-zinc-500"
                  )}
                >
                  {isSelected && (
                    <span className="m-enter-pop h-2 w-2 rounded-full bg-[#F5E400]" />
                  )}
                </div>

                <img
                  src={resolveAvatarSrc(profile.avatarId)}
                  alt={profile.displayName}
                  className="m-icon m-icon-pop h-10 w-10 shrink-0 rounded-lg border border-white/15 object-cover"
                />

                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <span className="truncate text-sm font-semibold text-white">
                      {profile.displayName}
                    </span>
                    {profile.isProtected && (
                      <Lock className="h-3 w-3 shrink-0 text-[#F5E400]" />
                    )}
                    <span className="ml-auto shrink-0 rounded bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px] font-medium text-zinc-300">
                      UID {profile.uid}
                    </span>
                  </div>
                  <p className="mt-0.5 text-[11px] leading-snug text-zinc-400">
                    {dict.home.localProfileSub}:{" "}
                    <span className="text-zinc-300">
                      {formatLastPlayed(profile.lastPlayed, dict.home.neverPlayed)}
                    </span>
                  </p>
                </div>
              </button>
            );
          })}
        </div>

        {/* Auto-login Toggle */}
        <label className="m-enter mt-4 flex cursor-pointer items-center justify-between rounded-xl border border-white/[0.06] bg-[#242428] px-3.5 py-3 transition-colors [--m-d:260ms] hover:bg-[#2c2c31]">
          <span className="text-xs font-medium text-zinc-200">
            {dict.home.autoSignInLabel}
          </span>
          <Checkbox
            checked={autoLogin}
            onCheckedChange={(checked) => {
              void onToggleAutoLogin(checked === true);
            }}
          />
        </label>

        {/* Primary White Pill CTA */}
        <button
          type="button"
          onClick={() => {
            onClose();
            onOpenCreateProfile();
          }}
          className="group m-enter m-press m-lift mt-4 flex h-11 w-full items-center justify-center gap-2 rounded-full bg-white text-sm font-bold text-[#141416] [--m-d:320ms] [--m-press:0.97] hover:bg-zinc-200"
        >
          <Plus className="m-icon m-icon-spin h-4 w-4" />
          {dict.home.createNewProfile.replace(/^\+\s*/, "")}
        </button>

        {/* Footer Links */}
        <div className="m-enter mt-3 flex items-center justify-between text-xs text-zinc-400 [--m-d:380ms]">
          <button
            type="button"
            onClick={() => {
              onClose();
              onOpenImportSave();
            }}
            className="group m-press inline-flex items-center gap-1.5 hover:text-white"
          >
            <FileUp className="m-icon m-icon-rise h-3.5 w-3.5" />
            {dict.accounts.importButton}
          </button>
          <button
            type="button"
            onClick={() => {
              onOpenAccountsModal();
            }}
            className="group m-press inline-flex items-center gap-1.5 uppercase tracking-wide hover:text-white"
          >
            <Users className="m-icon m-icon-pop h-3.5 w-3.5" />
            {dict.home.manageProfiles}
          </button>
        </div>
      </div>
    </div>
  );
}
