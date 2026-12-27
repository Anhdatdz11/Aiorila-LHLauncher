import { ArrowUpCircle, Loader2, ShieldCheck } from "lucide-react";

import { ChangeList } from "@/components/ChangeList";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { formatSize } from "@/lib/format";
import { fill, type Dictionary } from "@/lib/i18n";
import type {
  BackendUpdateCheckResult,
  UiLanguage,
  UpdateProgressPayload,
} from "@/lib/launcher-api";
import { useLastValue } from "@/lib/motion";

interface BackendUpdateDialogProps {
  update: BackendUpdateCheckResult | null;
  /** Opened by Play: the player can also start with the installed version. */
  beforePlay: boolean;
  busy: boolean;
  progress: UpdateProgressPayload | null;
  language: UiLanguage;
  dict: Dictionary;
  onUpdate: () => void;
  onPlayCurrent: () => void;
  onSkip: () => void;
  onClose: () => void;
}

export function BackendUpdateDialog({
  update: live,
  beforePlay,
  busy,
  progress,
  language,
  dict,
  onUpdate,
  onPlayCurrent,
  onSkip,
  onClose,
}: BackendUpdateDialogProps) {
  // Keeps the content on screen while the dialog animates out.
  const update = useLastValue(live);
  const t = dict.updates;
  if (!update) return null;

  return (
    <Dialog open={live !== null} onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="max-w-[540px]">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <ArrowUpCircle className="h-5 w-5 shrink-0 text-[#F5E400]" />
            {t.dialogTitle}
          </DialogTitle>
          <DialogDescription className="font-mono">
            {fill(t.dialogDesc, {
              from: update.installedVersion ?? "—",
              to: update.latestVersion,
            })}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-2">
          <p className="text-xs font-semibold text-zinc-200">{t.changes}</p>
          <div className="max-h-56 overflow-y-auto rounded-xl border border-white/[0.08] bg-black/25 p-3.5">
            <ChangeList
              changelog={update.changelog}
              notes={update.releaseNotes}
              language={language}
              empty={t.noChangelog}
            />
          </div>
        </div>

        {busy ? (
          <div className="space-y-1.5" role="status">
            <div className="flex items-center gap-2 text-xs text-zinc-300">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-[#F5E400]" />
              {progress ? dict.updater.phase[progress.phase] : t.updating}
            </div>
            <Progress value={progress?.percent ?? 0} className="h-1.5" />
          </div>
        ) : (
          <div className="space-y-1 text-[11px] leading-relaxed text-zinc-400">
            <p className="flex items-center gap-1.5">
              <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
              {t.backupNote} {fill(t.download, { size: formatSize(update.size) })}
            </p>
            {beforePlay && <p>{t.onceADay}</p>}
          </div>
        )}

        <DialogFooter className="flex-wrap">
          <Button variant="ghost" size="sm" disabled={busy} onClick={onSkip} className="mr-auto">
            {t.skip}
          </Button>
          <Button
            variant="outline"
            disabled={busy}
            onClick={beforePlay ? onPlayCurrent : onClose}
          >
            {beforePlay ? t.playCurrent : t.later}
          </Button>
          <Button disabled={busy} onClick={onUpdate}>
            {beforePlay ? t.updateAndPlay : t.updateNow}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
