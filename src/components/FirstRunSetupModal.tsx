import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Folder, FolderOpen, FileCode2, Loader2 } from "lucide-react";

import { OverFieldCoreLogo } from "@/components/OverFieldCoreLogo";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { describeError } from "@/lib/errors";
import type { Dictionary } from "@/lib/i18n";
import {
  isTauriRuntime,
  launcherApi,
  type InstallLayoutSummary,
} from "@/lib/launcher-api";
import { usePresence } from "@/lib/motion";

interface FirstRunSetupModalProps {
  open: boolean;
  dict: Dictionary;
  onConfirm: (rootPath: string) => Promise<void>;
}

export function FirstRunSetupModal({
  open,
  dict,
  onConfirm,
}: FirstRunSetupModalProps) {
  const [rootPath, setRootPath] = useState("");
  const [preview, setPreview] = useState<InstallLayoutSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { mounted, closing } = usePresence(open, 220);

  useEffect(() => {
    if (!open) return;
    let active = true;
    void launcherApi
      .getInstallLayoutPreview(null)
      .then((summary) => {
        if (!active) return;
        setPreview(summary);
        setRootPath(summary.root);
      })
      .catch(() => {
        if (active) setRootPath("C:\\Aiorila\\OverField-LH");
      });
    return () => {
      active = false;
    };
  }, [open]);

  if (!mounted) return null;

  const versionLabel = preview?.version ?? "1.2.2";

  const handleBrowse = async () => {
    if (!isTauriRuntime()) return;
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: dict.firstRun.rootLabel,
    });
    if (typeof selected === "string") {
      setRootPath(selected);
      setErrorMsg(null);
      const nextPreview = await launcherApi
        .getInstallLayoutPreview(selected)
        .catch(() => null);
      if (nextPreview) setPreview(nextPreview);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = rootPath.trim();
    if (!trimmed) return;
    setBusy(true);
    setErrorMsg(null);
    try {
      await onConfirm(trimmed);
    } catch (err) {
      setErrorMsg(describeError(err, dict));
    } finally {
      setBusy(false);
    }
  };

  const folderRows = [
    { name: `${versionLabel}\\`, note: dict.firstRun.noteTools },
    { name: "Cache\\", note: dict.firstRun.noteCache },
    { name: "Logs\\", note: dict.firstRun.noteLogs },
    { name: "Backend\\", note: dict.firstRun.noteBackend },
    { name: "Saves\\", note: dict.firstRun.noteSaves },
    { name: "games\\OverField\\", note: dict.firstRun.noteGame },
  ];

  return (
    <div
      data-closing={closing}
      className="m-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6"
    >
      <form
        onSubmit={handleSubmit}
        className="m-panel m-stagger flex w-[560px] max-w-[94vw] flex-col gap-5 rounded-2xl border border-white/10 bg-[#1a1a1d] p-6 text-zinc-100 shadow-2xl"
      >
        <div className="flex items-center gap-4">
          <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-2xl border border-white/10 bg-[#141416]">
            <OverFieldCoreLogo state="healthy" className="h-11 w-11" />
          </div>
          <div>
            <h2 className="text-lg font-bold tracking-tight text-white">
              {dict.firstRun.title}
            </h2>
            <p className="mt-1 text-xs leading-relaxed text-zinc-400">
              {dict.firstRun.subtitle}
            </p>
          </div>
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="install-root-input">{dict.firstRun.rootLabel}</Label>
            {typeof preview?.suggestedDriveFreeBytes === "number" && preview.suggestedDriveFreeBytes > 0 && (
              <span className="m-enter-pop rounded-full border border-emerald-400/25 bg-emerald-500/10 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
                {(preview.suggestedDriveFreeBytes / (1024 * 1024 * 1024)).toFixed(1)} GB free
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <Input
              id="install-root-input"
              value={rootPath}
              onChange={(e) => {
                setRootPath(e.target.value);
                setErrorMsg(null);
              }}
              className="h-10 flex-1 bg-[#141416] font-mono text-xs"
            />
            <Button
              type="button"
              variant="outline"
              onClick={() => void handleBrowse()}
              disabled={busy}
              className="h-10 shrink-0 gap-1.5"
            >
              <FolderOpen className="m-icon m-icon-tilt h-4 w-4" />
              {dict.firstRun.browse}
            </Button>
          </div>
          {errorMsg && (
            <p key={errorMsg} role="alert" className="m-shake text-[11px] text-rose-300">
              {errorMsg}
            </p>
          )}
        </div>

        {/* GRYPHLINK-style hierarchy preview */}
        <div className="rounded-xl border border-white/[0.08] bg-[#141416] p-4 font-mono text-xs">
          <p className="mb-2.5 font-sans text-[11px] font-semibold uppercase tracking-wider text-zinc-400">
            {dict.firstRun.previewTitle}
          </p>
          <div className="m-stagger space-y-1.5 text-zinc-200 [--m-base:260ms] [--m-s:1] [--m-step:50ms] [--m-x:-20px] [--m-y:0px]">
            <div className="flex items-center gap-2 text-white">
              <Folder className="h-3.5 w-3.5 shrink-0 text-[#F5E400]" />
              <span className="truncate font-semibold">
                {rootPath.trim() || "C:\\Aiorila\\OverField-LH"}\
              </span>
            </div>
            <div className="ml-4 flex items-center gap-2 text-emerald-300">
              <FileCode2 className="h-3.5 w-3.5 shrink-0" />
              <span>AiorilaLH.exe</span>
              <span className="ml-auto font-sans text-[10px] text-zinc-500">
                {dict.firstRun.launcherFile}
              </span>
            </div>
            {folderRows.map((row) => (
              <div
                key={row.name}
                className="ml-4 flex items-center gap-2 text-zinc-300"
              >
                <Folder className="h-3.5 w-3.5 shrink-0 text-amber-300/80" />
                <span>{row.name}</span>
                <span className="ml-auto truncate font-sans text-[10px] text-zinc-500">
                  {row.note}
                </span>
              </div>
            ))}
          </div>
        </div>

        <div className="flex items-center justify-between gap-3">
          <span className="text-[11px] text-zinc-400">{dict.firstRun.hint}</span>
          <Button
            type="submit"
            disabled={busy || !rootPath.trim()}
            className="shrink-0 gap-2 rounded-full bg-[#F5E400] px-6 font-bold text-[#141416] hover:bg-[#ffe91a]"
          >
            {busy && <Loader2 className="h-4 w-4 animate-spin" />}
            {dict.firstRun.confirm}
          </Button>
        </div>
      </form>
    </div>
  );
}
