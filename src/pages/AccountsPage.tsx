import { useState } from "react";
import {
  Archive,
  Check,
  Clock,
  FileUp,
  Lock,
  Pencil,
  Plus,
  ShieldCheck,
  Trash2,
  UserRound,
  X,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tip } from "@/components/ui/tip";
import { CardContent } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import SpotlightCard from "@/components/reactbits/SpotlightCard";
import { resolveAvatarSrc } from "@/lib/assets";
import type { Dictionary } from "@/lib/i18n";
import type { AccountProfile, BackendStatus, LauncherState, SaveStatus } from "@/lib/launcher-api";
import { useLastValue, usePresence } from "@/lib/motion";
import { cn } from "@/lib/utils";

interface AccountsPageProps {
  open: boolean;
  profiles: AccountProfile[];
  activeProfileId: string | null;
  launcherState: LauncherState;
  backendStatus: BackendStatus;
  dict: Dictionary;
  onClose: () => void;
  onOpenCreateProfile: () => void;
  onOpenImportSave: () => void;
  onSetActiveProfile: (profileId: string) => Promise<void>;
  onRenameProfile: (profileId: string, newDisplayName: string) => Promise<void>;
  onDeleteProfile: (profileId: string) => Promise<void>;
  onBackupProfile: (profileId: string) => Promise<void>;
}

function saveStatusText(status: AccountProfile["saveStatus"], dict: Dictionary): string {
  if (status === "protected") return dict.accounts.protectedBadge;
  if (status === "empty") return dict.accounts.saveEmpty;
  if (status === "missing") return dict.accounts.saveMissing;
  return dict.accounts.saveReady;
}

function saveStatusVariant(
  status: SaveStatus
): "success" | "secondary" | "warning" | "destructive" {
  switch (status) {
    case "protected":
      return "warning";
    case "healthy":
      return "success";
    case "empty":
      return "secondary";
    case "missing":
      return "destructive";
  }
}

export function AccountsPage({
  open,
  profiles,
  activeProfileId,
  launcherState,
  backendStatus,
  dict,
  onClose,
  onOpenCreateProfile,
  onOpenImportSave,
  onSetActiveProfile,
  onRenameProfile,
  onDeleteProfile,
  onBackupProfile,
}: AccountsPageProps) {
  const [renameTarget, setRenameTarget] = useState<AccountProfile | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<AccountProfile | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const { mounted, closing } = usePresence(open, 210);
  // Keeps the name readable while a confirmation dialog animates out.
  const renameLabel = useLastValue(renameTarget);
  const deleteLabel = useLastValue(deleteTarget);

  const handleRenameSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!renameTarget) return;
    setBusyId(renameTarget.id);
    try {
      await onRenameProfile(renameTarget.id, renameValue);
      setRenameTarget(null);
    } catch {
      // Already reported; the dialog stays open for another try.
    } finally {
      setBusyId(null);
    }
  };

  const handleDeleteConfirm = async () => {
    if (!deleteTarget) return;
    setBusyId(deleteTarget.id);
    try {
      await onDeleteProfile(deleteTarget.id);
      setDeleteTarget(null);
    } catch {
      // Already reported; the dialog stays open for another try.
    } finally {
      setBusyId(null);
    }
  };

  if (!mounted) return null;

  return (
    <div
      onClick={onClose}
      data-closing={closing}
      className="m-backdrop fixed inset-0 z-40 flex items-center justify-center bg-black/70 p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="m-panel flex h-[600px] max-h-[86vh] w-[940px] max-w-[94vw] flex-col overflow-hidden rounded-2xl border border-white/10 bg-[#1a1a1d] shadow-2xl"
      >
        <div className="flex items-center justify-between gap-4 border-b border-white/[0.08] bg-[#151518] px-6 py-4">
          <div className="min-w-0">
            <h1 className="text-lg font-bold tracking-tight text-white">
              {dict.accounts.title}
            </h1>
            <p className="mt-0.5 truncate text-xs text-zinc-400">
              {dict.accounts.subtitle}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Button variant="outline" size="sm" onClick={onOpenImportSave} className="gap-1.5">
              <FileUp className="m-icon m-icon-rise h-3.5 w-3.5 text-zinc-300" />
              {dict.accounts.importButton}
            </Button>
            <Button size="sm" onClick={onOpenCreateProfile} className="gap-1.5 bg-[#F5E400] text-[#141416] hover:bg-[#ffe91a]">
              <Plus className="m-icon m-icon-spin h-3.5 w-3.5" />
              {dict.accounts.createButton}
            </Button>
            <button
              type="button"
              onClick={onClose}
              aria-label={dict.common.close}
              className="group m-press ml-1 flex h-8 w-8 items-center justify-center rounded-full text-zinc-400 hover:bg-white/10 hover:text-white"
            >
              <X className="m-icon m-icon-spin h-4 w-4" />
            </button>
          </div>
        </div>

        <div
          onWheel={(e) => e.stopPropagation()}
          className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden p-6 overscroll-contain"
        >
          {profiles.length === 0 && (
            <div className="m-enter flex h-full flex-col items-center justify-center text-center [--m-d:120ms]">
              <UserRound className="h-9 w-9 text-zinc-500" />
              <p className="mt-4 text-base font-semibold text-white">{dict.home.noProfileTitle}</p>
              <p className="mt-1.5 max-w-xs text-xs leading-relaxed text-zinc-400">
                {dict.home.noProfileHint}
              </p>
            </div>
          )}
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {profiles.map((profile, idx) => {
            const isActive = profile.id === activeProfileId;
            return (
              <SpotlightCard
                key={profile.id}
                spotlightColor={isActive ? "#F5E400" : "#ffffff"}
                intensity={0.09}
                borderGlow={isActive ? 0.65 : 0.4}
                spotlightSize={220}
                proximity={50}
                style={
                  {
                    "--spotlight-card-surface": "#242428",
                    "--spotlight-card-border": isActive
                      ? "rgba(245, 228, 0, 0.55)"
                      : "rgba(255, 255, 255, 0.08)",
                    "--m-d": `${110 + Math.min(idx, 8) * 60}ms`,
                  } as React.CSSProperties
                }
                className={cn(
                  "group/card m-enter m-lift relative overflow-hidden rounded-xl [--m-lift:-4px] [--m-s:0.92] [--m-y:34px] [transition:translate_460ms_var(--e-snap),box-shadow_260ms_ease-out] hover:shadow-[0_18px_36px_-16px_rgba(0,0,0,0.8)]",
                  isActive && "shadow-[0_0_24px_rgba(245,228,0,0.08)]"
                )}
              >
                <CardContent className="p-5">
                  <div className="flex items-start gap-3.5">
                    <img
                      src={resolveAvatarSrc(profile.avatarId)}
                      alt={profile.displayName}
                      className="h-14 w-14 shrink-0 rounded-xl border border-white/15 object-cover [transition:rotate_560ms_var(--e-pop),scale_560ms_var(--e-pop)] group-hover/card:[rotate:-4deg] group-hover/card:[scale:1.08]"
                    />

                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <h2 className="truncate text-base font-bold text-white">
                          {profile.displayName}
                        </h2>
                        {isActive && (
                          <Badge className="m-enter-pop border-transparent bg-[#F5E400] text-[#141416]">
                            <Check className="h-3 w-3" />
                            {dict.accounts.activeBadge}
                          </Badge>
                        )}
                      </div>

                      <p className="mt-0.5 font-mono text-xs text-zinc-400">
                        UID {profile.uid}
                      </p>

                      <div className="mt-2 flex flex-wrap items-center gap-1.5">
                        <Badge variant={saveStatusVariant(profile.saveStatus)}>
                          {profile.isProtected && <Lock className="h-3 w-3" />}
                          {saveStatusText(profile.isProtected ? "protected" : profile.saveStatus, dict)}
                        </Badge>
                      </div>
                    </div>
                  </div>

                  <div className="mt-4 flex items-center gap-1.5 text-xs text-zinc-400">
                    <Clock className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                    <span>
                      {dict.accounts.lastPlayed}:{" "}
                      {profile.lastPlayed
                        ? new Date(profile.lastPlayed).toLocaleString()
                        : dict.accounts.neverPlayed}
                    </span>
                  </div>

                  {profile.isProtected && (
                    <div className="mt-3 flex items-center gap-1.5 rounded-xl border border-amber-400/25 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200">
                      <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-amber-300" />
                      <span>{dict.accounts.protectedHint}</span>
                    </div>
                  )}

                  <div className="mt-4 flex flex-wrap items-center gap-2 border-t border-white/[0.08] pt-3.5">
                    <Button
                      size="sm"
                      variant={isActive ? "secondary" : "default"}
                      disabled={isActive || busyId === profile.id}
                      onClick={() => void onSetActiveProfile(profile.id)}
                      className="flex-1"
                    >
                      {isActive ? dict.accounts.activeBadge : dict.accounts.setActive}
                    </Button>

                    <Button
                      size="sm"
                      variant="outline"
                      disabled={busyId === profile.id}
                      onClick={async () => {
                        setBusyId(profile.id);
                        await onBackupProfile(profile.id);
                        setBusyId(null);
                      }}
                    >
                      <Archive className="m-icon m-icon-drop h-3.5 w-3.5" />
                      {dict.accounts.backupSave}
                    </Button>

                    <Tip text={dict.accounts.rename}>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={
                          profile.isProtected ||
                          busyId === profile.id ||
                          launcherState === "playing" ||
                          launcherState === "starting_backend" ||
                          (backendStatus.running &&
                            (!backendStatus.activeProfileId ||
                              backendStatus.activeProfileId === profile.id))
                        }
                        onClick={() => {
                          setRenameTarget(profile);
                          setRenameValue(profile.displayName);
                        }}
                        aria-label={dict.accounts.rename}
                      >
                        <Pencil className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      </Button>
                    </Tip>

                    <Tip text={dict.accounts.delete}>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={
                          profile.isProtected ||
                          busyId === profile.id ||
                          launcherState === "playing" ||
                          launcherState === "starting_backend" ||
                          (backendStatus.running &&
                            (!backendStatus.activeProfileId ||
                              backendStatus.activeProfileId === profile.id))
                        }
                        onClick={() => setDeleteTarget(profile)}
                        className="text-rose-300 hover:bg-rose-500/15 hover:text-rose-200 disabled:text-zinc-600"
                        aria-label={dict.accounts.delete}
                      >
                        <Trash2 className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      </Button>
                    </Tip>
                  </div>
                </CardContent>
              </SpotlightCard>
            );
          })}
          </div>
        </div>
      </div>

      {/* Rename Modal */}
      <Dialog
        open={Boolean(renameTarget)}
        onOpenChange={(open) => {
          if (!open) setRenameTarget(null);
        }}
      >
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>{dict.accounts.renameTitle}</DialogTitle>
            <DialogDescription>
              {renameLabel?.displayName} (UID {renameLabel?.uid})
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={handleRenameSubmit} className="space-y-4">
            <div className="space-y-1.5">
              <Label htmlFor="rename-input">{dict.accounts.displayNameLabel}</Label>
              <Input
                id="rename-input"
                value={renameValue}
                onChange={(e) => setRenameValue(e.target.value)}
                maxLength={32}
                autoFocus
              />
            </div>
            <DialogFooter>
              <Button
                type="button"
                variant="ghost"
                onClick={() => setRenameTarget(null)}
              >
                {dict.accounts.cancel}
              </Button>
              <Button type="submit" disabled={!renameValue.trim() || busyId !== null}>
                {dict.accounts.renameConfirm}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      {/* Delete Confirmation Modal */}
      <Dialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
      >
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>{dict.accounts.deleteTitle}</DialogTitle>
            <DialogDescription>
              {deleteLabel?.displayName} (UID {deleteLabel?.uid})
            </DialogDescription>
          </DialogHeader>
          <p className="text-xs leading-relaxed text-slate-300">
            {dict.accounts.deleteConfirmText}
          </p>
          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              onClick={() => setDeleteTarget(null)}
            >
              {dict.accounts.cancel}
            </Button>
            <Button
              type="button"
              variant="destructive"
              disabled={busyId !== null}
              onClick={() => void handleDeleteConfirm()}
            >
              {dict.accounts.deleteButton}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
