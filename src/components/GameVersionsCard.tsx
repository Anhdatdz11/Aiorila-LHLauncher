import { useCallback, useEffect, useState } from "react";
import { Gamepad2, Loader2, RefreshCw } from "lucide-react";

import { ChangeList } from "@/components/ChangeList";
import { VersionRows } from "@/components/VersionRows";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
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
import { formatSize } from "@/lib/format";
import { fill, type Dictionary } from "@/lib/i18n";
import {
  launcherApi,
  type GameSwitchPlan,
  type UiLanguage,
  type UpdateProgressPayload,
  type VersionInfo,
  type VersionList,
} from "@/lib/launcher-api";
import { useLastValue } from "@/lib/motion";

interface GameVersionsCardProps {
  /** Reloads the list when the installed version changes elsewhere. */
  installedVersion: string | null;
  disabled: boolean;
  progress: UpdateProgressPayload | null;
  language: UiLanguage;
  dict: Dictionary;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
  onSwitched: () => Promise<void>;
}


const ERROR_BOX =
  "rounded-lg border border-rose-400/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-200";

export function GameVersionsCard({
  installedVersion,
  disabled,
  progress,
  language,
  dict,
  onNotify,
  onSwitched,
}: GameVersionsCardProps) {
  const t = dict.updates;
  const [list, setList] = useState<VersionList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [target, setTarget] = useState<VersionInfo | null>(null);
  const [plan, setPlan] = useState<GameSwitchPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [switching, setSwitching] = useState(false);
  const shown = useLastValue(target);

  const load = useCallback(async () => {
    try {
      setList(await launcherApi.listGameVersions());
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
    try {
      setPlan(await launcherApi.planGameSwitch(version.version));
    } catch (err) {
      setPlanError(describeError(err, dict));
    }
  };

  const confirmSwitch = async () => {
    if (!target) return;
    setSwitching(true);
    setPlanError(null);
    try {
      await launcherApi.switchGameVersion(target.version);
      onNotify("success", fill(t.game.switched, { version: target.version }));
      setTarget(null);
    } catch (err) {
      setPlanError(describeError(err, dict));
    } finally {
      setSwitching(false);
      await onSwitched();
      await load();
    }
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Gamepad2 className="h-4 w-4 text-[#F5E400]" />
          {t.game.title}
        </CardTitle>
        <CardDescription>{t.game.desc}</CardDescription>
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
        <VersionRows
          list={list}
          disabled={disabled}
          language={language}
          dict={dict}
          onPick={(v) => void openPlan(v)}
        />
        {list && !list.offline && list.versions.length < 2 && (
          <p className="text-[11px] text-zinc-400">{t.game.onlyOne}</p>
        )}
        <Button size="sm" variant="ghost" onClick={() => void load()}>
          <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
          {t.recheck}
        </Button>
      </CardContent>

      <Dialog open={target !== null} onOpenChange={(open) => !open && !switching && setTarget(null)}>
        <DialogContent className="max-w-[560px]">
          <DialogHeader>
            <DialogTitle className="pr-6">
              {fill(t.game.switchTitle, { version: shown?.version ?? "" })}
            </DialogTitle>
            <DialogDescription className="leading-relaxed">
              {t.game.switchDesc} {shown && !shown.latest && t.switchPinNote}
            </DialogDescription>
          </DialogHeader>

          {shown?.changelog && (
            <div className="max-h-32 overflow-y-auto rounded-xl border border-white/[0.08] bg-black/25 p-3">
              <ChangeList changelog={shown.changelog} language={language} empty={t.noChangelog} />
            </div>
          )}
          {!switching && !planError && (
            <p className="flex items-center gap-2 text-xs text-zinc-300" role="status">
              {plan ? (
                fill(t.game.download, {
                  size: formatSize(plan.downloadBytes),
                  files: String(plan.fileCount),
                })
              ) : (
                <>
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  {t.game.planning}
                </>
              )}
            </p>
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
            <Button
              variant="ghost"
              onClick={() =>
                switching ? void launcherApi.cancelGameUpdate() : setTarget(null)
              }
            >
              {t.cancel}
            </Button>
            <Button
              disabled={disabled || switching || !plan}
              onClick={() => void confirmSwitch()}
            >
              {t.confirmSwitch}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}
