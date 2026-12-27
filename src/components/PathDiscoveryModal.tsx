import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  Download,
  FolderOpen,
  HardDrive,
  Loader2,
  RefreshCw,
  Search,
  X,
} from "lucide-react";

import { OverFieldCoreLogo } from "@/components/OverFieldCoreLogo";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Progress } from "@/components/ui/progress";
import { describeError } from "@/lib/errors";
import type { Dictionary } from "@/lib/i18n";
import {
  isTauriRuntime,
  type DiscoveryProgressPayload,
} from "@/lib/launcher-api";
import { RollingNumber, usePresence } from "@/lib/motion";
import { cn } from "@/lib/utils";

interface PathDiscoveryModalProps {
  open: boolean;
  discovery: DiscoveryProgressPayload | null;
  dict: Dictionary;
  onSubmitManualPath: (path: string) => Promise<void>;
  onCancel: () => Promise<void>;
  onRetry: () => Promise<void>;
  onDownloadTool: () => Promise<void>;
  onDownloadGame: () => void;
  onAutoCloseComplete: () => void;
}

export function PathDiscoveryModal({
  open,
  discovery,
  dict,
  onSubmitManualPath,
  onCancel,
  onRetry,
  onDownloadTool,
  onDownloadGame,
  onAutoCloseComplete,
}: PathDiscoveryModalProps) {
  const [manualPath, setManualPath] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { mounted, closing } = usePresence(open, 220);

  const stage = discovery?.stage ?? "checking_existing_everything";
  const isComplete = stage === "complete";
  const offersTool = stage === "needs_tool" || stage === "tool_failed";
  const isNotFound = stage === "not_found" || offersTool;
  const usesEverything =
    discovery?.usingExistingEverything ||
    ["downloading_everything", "indexing", "querying"].includes(stage);
  const isNeedsSelection = stage === "needs_selection";
  const isSearching =
    !isComplete && !isNotFound && !isNeedsSelection && stage !== "cancelled";

  useEffect(() => {
    if (!open || !isComplete) return;
    const timer = window.setTimeout(() => {
      onAutoCloseComplete();
    }, 1300);
    return () => window.clearTimeout(timer);
  }, [open, isComplete, onAutoCloseComplete]);

  useEffect(() => {
    if (open) {
      setErrorMsg(null);
    }
  }, [open]);

  if (!mounted) return null;

  const t = dict.discovery;
  const stageTexts: Partial<Record<typeof stage, string>> = {
    downloading_everything: t.downloading,
    verifying: t.verifying,
    needs_selection: t.needsChoice,
    not_found: t.notFound,
    needs_tool: t.notFound,
    tool_failed: t.toolFailed,
    cancelled: t.stopped,
    complete: t.found,
  };
  const stageText = stageTexts[stage] ?? t.searching;

  const coreState = isComplete
    ? "healthy"
    : isNotFound
      ? "error"
      : "transitioning";

  const applyPath = async (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    setSubmitting(true);
    setErrorMsg(null);
    try {
      await onSubmitManualPath(trimmed);
    } catch (err) {
      setErrorMsg(describeError(err, dict));
    } finally {
      setSubmitting(false);
    }
  };

  const handleBrowse = async () => {
    if (!isTauriRuntime()) return;
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: dict.discovery.manualLabel,
    });
    if (typeof selected === "string") {
      setManualPath(selected);
      await applyPath(selected);
    }
  };

  return (
    <div
      data-closing={closing}
      className="m-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6"
    >
      <div className="m-panel relative flex w-[560px] max-w-[94vw] flex-col gap-5 rounded-2xl border border-white/10 bg-[#1a1a1d] p-6 text-zinc-100 shadow-2xl">
        <button
          type="button"
          onClick={() => void onCancel()}
          aria-label={dict.common.close}
          className="group m-press absolute right-4 top-4 z-10 flex h-8 w-8 items-center justify-center rounded-full text-zinc-400 hover:bg-white/10 hover:text-white"
        >
          <X className="m-icon m-icon-spin h-4 w-4" />
        </button>

        {/* Top Core Logo + Title */}
        <div className="flex items-center gap-4 pr-6">
          <div className="flex h-16 w-16 shrink-0 items-center justify-center rounded-2xl border border-white/10 bg-[#141416]">
            <OverFieldCoreLogo
              state={coreState}
              progress={isComplete ? 100 : (discovery?.percent ?? null)}
              className="h-12 w-12"
            />
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2
                key={isComplete ? "complete" : isNotFound ? "missing" : "searching"}
                className="m-swap text-lg font-bold tracking-tight text-white"
              >
                {isComplete
                  ? dict.discovery.completeBadge
                  : isNotFound
                    ? dict.discovery.notFoundTitle
                    : dict.discovery.title}
              </h2>
              {!isComplete && !isNotFound && usesEverything && (
                <span className="inline-flex items-center gap-1 rounded-full border border-white/12 bg-[#242428] px-2.5 py-0.5 text-[10px] font-semibold text-zinc-200">
                  <Search className="h-2.5 w-2.5 text-[#F5E400]" />
                  {discovery?.usingExistingEverything
                    ? dict.discovery.usingSystemEverything
                    : dict.discovery.usingPortableEverything}
                </span>
              )}
            </div>
            <p className="mt-1 text-xs leading-relaxed text-zinc-400">
              {isComplete
                ? dict.discovery.completeHint
                : isNotFound
                  ? null
                  : dict.discovery.subtitle}
            </p>
          </div>
        </div>

        {/* Live Status & Progress Bar */}
        {isComplete ? (
          <div className="m-enter flex items-start gap-3 rounded-xl border border-emerald-400/35 bg-emerald-950/35 px-4 py-3 text-xs text-emerald-100 [--m-s:0.92]">
            <CheckCircle2 className="m-enter-pop mt-0.5 h-4 w-4 shrink-0 text-emerald-400" />
            <div className="min-w-0">
              <p className="font-semibold text-emerald-200">
                {dict.discovery.completeBadge}
              </p>
              <p className="mt-0.5 break-all font-mono text-[11px] text-emerald-100/90">
                {discovery?.selectedPath ?? manualPath}
              </p>
            </div>
          </div>
        ) : (
          <div className="space-y-2 rounded-xl border border-white/[0.08] bg-[#242428] px-4 py-3">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="flex min-w-0 items-center gap-2 text-zinc-200">
                {isSearching && (
                  <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-[#F5E400]" />
                )}
                <span key={stage} className={cn("m-swap", !offersTool && "truncate")}>
                  {stageText}
                </span>
              </span>
              {typeof discovery?.percent === "number" && (
                <span className="shrink-0 font-mono text-[11px] text-[#F5E400]">
                  <RollingNumber value={Math.round(discovery.percent)} suffix="%" />
                </span>
              )}
            </div>
            <Progress
              value={isNotFound ? 0 : (discovery?.percent ?? 15)}
              className="h-1.5 bg-white/10"
            />
          </div>
        )}

        {offersTool && (
          <div className="m-enter space-y-3 rounded-xl border border-[#F5E400]/30 bg-[#F5E400]/[0.06] px-4 py-3 text-xs">
            <p className="leading-relaxed text-zinc-200">{t.toolOffer}</p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void onDownloadTool()}
              className="gap-1.5"
            >
              <Download className="m-icon m-icon-drop h-3.5 w-3.5" />
              {t.toolDownload}
            </Button>
          </div>
        )}

        {/* Multiple Equal-Score Candidates */}
        {isNeedsSelection && discovery && discovery.candidates.length > 0 && (
          <div className="m-stagger max-h-[190px] space-y-2 overflow-y-auto pr-1 overscroll-contain">
            {discovery.candidates.map((cand) => (
              <div
                key={cand.path}
                className="flex items-center justify-between gap-3 rounded-xl border border-white/10 bg-[#242428] p-3 transition-colors hover:border-white/20"
              >
                <div className="min-w-0">
                  <p className="flex items-center gap-1.5 text-xs font-semibold text-white">
                    <HardDrive className="h-3.5 w-3.5 shrink-0 text-[#F5E400]" />
                    <span className="truncate">{t.found}</span>
                  </p>
                  <p className="mt-0.5 break-all font-mono text-[11px] text-zinc-400">
                    {cand.path}
                  </p>
                </div>
                <Button
                  size="sm"
                  onClick={() => void applyPath(cand.path)}
                  disabled={submitting}
                  className="shrink-0 bg-[#F5E400] text-[#141416] hover:bg-[#ffe91a]"
                >
                  {dict.discovery.pickCandidate}
                </Button>
              </div>
            ))}
          </div>
        )}

        {/* Always-Interactive Manual Paste / Browse Bar */}
        {!isComplete && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void applyPath(manualPath);
            }}
            className="space-y-2.5 border-t border-white/[0.08] pt-4"
          >
            <label className="block text-xs font-medium text-zinc-200">
              {dict.discovery.manualLabel}
            </label>
            <div className="flex items-center gap-2">
              <Input
                value={manualPath}
                onChange={(e) => {
                  setManualPath(e.target.value);
                  setErrorMsg(null);
                }}
                placeholder={dict.discovery.manualPlaceholder}
                className="flex-1 bg-[#141416] font-mono text-xs"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void handleBrowse()}
                disabled={submitting}
                className="shrink-0 gap-1.5"
              >
                <FolderOpen className="m-icon m-icon-tilt h-3.5 w-3.5" />
                {dict.discovery.browse}
              </Button>
              <Button
                type="submit"
                size="sm"
                disabled={submitting || !manualPath.trim()}
                className="shrink-0 bg-[#F5E400] font-bold text-[#141416] hover:bg-[#ffe91a]"
              >
                {submitting ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : null}
                {dict.discovery.applyNow}
              </Button>
            </div>
            {errorMsg && (
              <p key={errorMsg} role="alert" className="m-shake text-[11px] text-rose-300">
                {errorMsg}
              </p>
            )}
          </form>
        )}

        {/* Footer */}
        {!isComplete && (
          <div className="flex items-center justify-end gap-2">
            {isNotFound && (
              <Button type="button" size="sm" onClick={onDownloadGame} className="gap-1.5">
                <Download className="m-icon m-icon-drop h-3.5 w-3.5" />
                {dict.discovery.downloadGame}
              </Button>
            )}
            {isNotFound && !offersTool && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void onRetry()}
                className="gap-1.5"
              >
                <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
                {dict.discovery.retry}
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => void onCancel()}
            >
              {dict.discovery.cancel}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
