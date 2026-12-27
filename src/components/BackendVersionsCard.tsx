import { useCallback, useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  FileCog,
  History,
  Loader2,
  RefreshCw,
} from "lucide-react";

import { ChangeList } from "@/components/ChangeList";
import { VersionRows } from "@/components/VersionRows";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { describeError } from "@/lib/errors";
import { formatDateTime, formatSize } from "@/lib/format";
import { fill, type Dictionary } from "@/lib/i18n";
import {
  isTauriRuntime,
  launcherApi,
  type BackendBinaryInfo,
  type BackendSwitchPlan,
  type SaveSwitchPlan,
  type UiLanguage,
  type UpdateProgressPayload,
  type VersionInfo,
  type VersionList,
} from "@/lib/launcher-api";
import { BACKEND_RELEASES, openExternal } from "@/lib/links";
import { useLastValue } from "@/lib/motion";

interface BackendVersionsCardProps {
  /** Reloads the list when the installed version changes elsewhere. */
  installedVersion: string | null;
  disabled: boolean;
  progress: UpdateProgressPayload | null;
  language: UiLanguage;
  dict: Dictionary;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
  onSwitched: () => Promise<void>;
  /** Asks the server again instead of reusing a recent answer. */
  onRecheck: () => Promise<void>;
}


const ERROR_BOX =
  "rounded-lg border border-rose-400/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-200";

export function BackendVersionsCard({
  installedVersion,
  disabled,
  progress,
  language,
  dict,
  onNotify,
  onSwitched,
  onRecheck,
}: BackendVersionsCardProps) {
  const t = dict.updates;
  const [list, setList] = useState<VersionList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [target, setTarget] = useState<VersionInfo | null>(null);
  const [plan, setPlan] = useState<BackendSwitchPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [accepted, setAccepted] = useState(false);
  const [switching, setSwitching] = useState(false);
  const shown = useLastValue(target);
  const [file, setFile] = useState<BackendBinaryInfo | null>(null);
  const [savingFile, setSavingFile] = useState(false);
  const [fileError, setFileError] = useState<string | null>(null);
  const shownFile = useLastValue(file);
  const customPath = list?.customPath ?? null;

  const load = useCallback(async () => {
    try {
      setList(await launcherApi.listBackendVersions());
      setError(null);
    } catch (err) {
      setError(describeError(err, dict));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, installedVersion]);

  const openPlan = async (version: VersionInfo) => {
    setTarget(version);
    setPlan(null);
    setPlanError(null);
    setAccepted(false);
    try {
      setPlan(await launcherApi.planBackendSwitch(version.version));
    } catch (err) {
      setPlanError(describeError(err, dict));
    }
  };

  const confirmSwitch = async () => {
    if (!target) return;
    setSwitching(true);
    try {
      await launcherApi.switchBackendVersion(target.version, accepted);
      onNotify("success", fill(t.switched, { version: target.version }));
      setTarget(null);
    } catch (err) {
      setPlanError(describeError(err, dict));
    } finally {
      setSwitching(false);
      await onSwitched();
      await load();
    }
  };

  const pickFile = async () => {
    const path = isTauriRuntime()
      ? await openDialog({ multiple: false, filters: [{ name: "Backend", extensions: ["exe"] }] })
      : "D:\\Backend\\lh-server-W5.1.1.exe";
    if (typeof path !== "string") return;
    try {
      const info = await launcherApi.inspectBackendFile(path);
      setFileError(null);
      setFile(info);
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  /** `null` goes back to the installed version. */
  const applyFile = async (picked: BackendBinaryInfo | null) => {
    setSavingFile(true);
    setFileError(null);
    try {
      await launcherApi.selectBackendBinary(picked?.path ?? null);
      setFile(null);
      onNotify("success", picked ? fill(t.switched, { version: picked.name }) : t.backToInstalledDone);
    } catch (err) {
      if (picked) setFileError(describeError(err, dict));
      else onNotify("error", describeError(err, dict));
    } finally {
      setSavingFile(false);
      await onSwitched();
      await load();
    }
  };

  const describe = (save: SaveSwitchPlan) => {
    if (save.status === "compatible") return t.saveCompatible;
    if (save.status === "downgrade") return t.saveDowngrade;
    return save.backup
      ? fill(t.saveRestore, { time: formatDateTime(save.backup.createdAt, language) })
      : t.saveBlocked;
  };
  const hasBlocked = plan?.saves.some((s) => s.status === "blocked") ?? false;

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <History className="h-4 w-4 text-[#F5E400]" />
          {t.versionsTitle}
        </CardTitle>
        <CardDescription>{t.versionsDesc}</CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {disabled && !switching && (
          <p className="text-[11px] text-amber-200">{t.blockedBySession}</p>
        )}
        {list?.offline && <p className="text-[11px] text-zinc-400">{t.versionsOffline}</p>}
        {error && (
          <p role="alert" className={ERROR_BOX}>
            {error}
          </p>
        )}
        {customPath && (
          <div className="m-enter flex items-center justify-between gap-3 rounded-xl border border-[#F5E400]/35 bg-[#F5E400]/[0.06] px-3.5 py-2.5">
            <div className="min-w-0 space-y-1">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="break-all font-mono text-xs font-semibold text-white">
                  {customPath.split(/[\\/]/).pop()}
                </span>
                <Badge variant="success">{t.installed}</Badge>
                <Badge variant="secondary">{t.ownFile}</Badge>
              </div>
              <p className="break-all text-[11px] text-zinc-400">{customPath}</p>
            </div>
            <Button
              size="sm"
              variant="outline"
              className="shrink-0"
              disabled={disabled || savingFile}
              onClick={() => void applyFile(null)}
            >
              {t.backToInstalled}
            </Button>
          </div>
        )}
        <VersionRows
          list={list}
          disabled={disabled || savingFile}
          language={language}
          dict={dict}
          onPick={(v) => void (v.installed ? applyFile(null) : openPlan(v))}
        />
        <Button
          size="sm"
          variant="outline"
          disabled={disabled || savingFile}
          onClick={() => void pickFile()}
        >
          <FileCog className="h-3.5 w-3.5" />
          {t.pickFile}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => void onRecheck().then(load)}>
          <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
          {t.recheck}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => void openExternal(BACKEND_RELEASES)}>
          <ExternalLink className="h-3.5 w-3.5" />
          {t.releasesOnGithub}
        </Button>
      </CardContent>

      <Dialog open={target !== null} onOpenChange={(open) => !open && !switching && setTarget(null)}>
        <DialogContent className="max-w-[560px]">
          <DialogHeader>
            <DialogTitle className="pr-6">
              {fill(t.switchTitle, { version: shown?.version ?? "" })}
            </DialogTitle>
            <DialogDescription className="leading-relaxed">
              {t.switchDesc}{" "}
              {plan &&
                (plan.downloadBytes > 0
                  ? fill(t.switchDownload, { size: formatSize(plan.downloadBytes) })
                  : t.switchFromDisk)}{" "}
              {shown && !shown.latest && t.switchPinNote}
            </DialogDescription>
          </DialogHeader>

          {shown?.changelog && (
            <div className="max-h-32 overflow-y-auto rounded-xl border border-white/[0.08] bg-black/25 p-3">
              <ChangeList changelog={shown.changelog} language={language} empty={t.noChangelog} />
            </div>
          )}

          {!plan && !planError && (
            <p className="flex items-center gap-2 text-xs text-zinc-400">
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
              {t.planning}
            </p>
          )}
          {plan && plan.saves.length > 0 && (
            <ul className="max-h-60 space-y-1.5 overflow-y-auto">
              {plan.saves.map((save) => (
                <li
                  key={save.profileId}
                  className="flex items-start gap-2.5 rounded-lg border border-white/[0.08] bg-white/[0.03] px-3 py-2 text-xs"
                >
                  {save.status === "blocked" ? (
                    <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-300" />
                  ) : (
                    <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
                  )}
                  <div className="min-w-0">
                    <p className="truncate font-semibold text-zinc-100">{save.profileName}</p>
                    <p className={save.status === "blocked" ? "text-amber-200" : "text-zinc-400"}>
                      {describe(save)}
                    </p>
                  </div>
                </li>
              ))}
            </ul>
          )}
          {hasBlocked && (
            <label className="flex cursor-pointer items-start gap-2.5 text-xs leading-relaxed text-zinc-200">
              <Checkbox
                className="mt-0.5"
                checked={accepted}
                disabled={switching}
                onCheckedChange={(v) => setAccepted(Boolean(v))}
              />
              <span>{t.acceptBlocked}</span>
            </label>
          )}
          {planError && (
            <p role="alert" className={ERROR_BOX}>
              {planError}
            </p>
          )}
          {switching && (
            <div className="space-y-1.5" role="status">
              <p className="flex items-center gap-2 text-xs text-zinc-300">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[#F5E400]" />
                {t.switching}
              </p>
              {progress && <Progress value={progress.percent} className="h-1.5" />}
            </div>
          )}

          <DialogFooter>
            <Button variant="ghost" disabled={switching} onClick={() => setTarget(null)}>
              {t.cancel}
            </Button>
            <Button
              disabled={disabled || switching || !plan || (hasBlocked && !accepted)}
              onClick={() => void confirmSwitch()}
            >
              {t.confirmSwitch}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={file !== null} onOpenChange={(open) => !open && !savingFile && setFile(null)}>
        <DialogContent className="max-w-[520px]">
          <DialogHeader>
            <DialogTitle className="pr-6">{t.fileTitle}</DialogTitle>
            <DialogDescription className="leading-relaxed">{t.fileDesc}</DialogDescription>
          </DialogHeader>
          {shownFile && (
            <div className="space-y-1 rounded-xl border border-white/[0.08] bg-black/25 p-3">
              <p className="break-all font-mono text-xs font-semibold text-white">{shownFile.name}</p>
              <p className="break-all text-[11px] text-zinc-400">{shownFile.path}</p>
              <p className="text-[11px] text-zinc-400">
                {formatSize(shownFile.sizeBytes)} · {formatDateTime(shownFile.modifiedAt, language)}
              </p>
            </div>
          )}
          <p className="flex items-start gap-2.5 text-xs leading-relaxed text-amber-200">
            <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
            {t.fileWarning}
          </p>
          {fileError && (
            <p role="alert" className={ERROR_BOX}>
              {fileError}
            </p>
          )}
          <DialogFooter>
            <Button variant="ghost" disabled={savingFile} onClick={() => setFile(null)}>
              {t.cancel}
            </Button>
            <Button disabled={disabled || savingFile} onClick={() => void applyFile(file)}>
              {savingFile && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {t.useFile}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}
