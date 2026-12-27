import { useCallback, useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FileUp, Puzzle, Trash2 } from "lucide-react";

import { Badge } from "@/components/ui/badge";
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
import { Switch } from "@/components/ui/switch";
import { describeError } from "@/lib/errors";
import { formatSize } from "@/lib/format";
import { fill, type Dictionary } from "@/lib/i18n";
import { isTauriRuntime, launcherApi, type ModInfo } from "@/lib/launcher-api";
import { useLastValue } from "@/lib/motion";

interface ModsCardProps {
  playing: boolean;
  dict: Dictionary;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}


export function ModsCard({ playing, dict, onNotify }: ModsCardProps) {
  const t = dict.mods;
  const [mods, setMods] = useState<ModInfo[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [removing, setRemoving] = useState<ModInfo | null>(null);
  const shown = useLastValue(removing);

  const run = useCallback(
    async (action: () => Promise<ModInfo[]>, done?: string) => {
      setBusy(true);
      try {
        setMods(await action());
        if (done) onNotify("success", done);
      } catch (err) {
        onNotify("error", describeError(err, dict));
      } finally {
        setBusy(false);
      }
    },
    [onNotify]
  );

  useEffect(() => {
    launcherApi
      .listMods()
      .then(setMods)
      .catch((err) => onNotify("error", describeError(err, dict)));
  }, [onNotify]);

  const install = async () => {
    const path = isTauriRuntime()
      ? await openDialog({ multiple: false, filters: [{ name: "Mod", extensions: ["zip"] }] })
      : "preview.zip";
    if (typeof path === "string") await run(() => launcherApi.installMod(path), t.installed);
  };

  const status = (mod: ModInfo) => {
    if (!mod.compatible) return t.outdated;
    if (!mod.enabled && mod.conflicts.length > 0) {
      return fill(t.conflict, { mods: mod.conflicts.join(", ") });
    }
    return null;
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Puzzle className="h-4 w-4 text-[#F5E400]" />
          {t.title}
        </CardTitle>
        <CardDescription>{t.desc}</CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {playing && <p className="text-[11px] text-amber-200">{t.nextStart}</p>}
        {mods?.length === 0 && <p className="text-xs text-zinc-400">{t.empty}</p>}
        <ul className="space-y-2">
          {mods?.map((mod) => {
            const problem = status(mod);
            return (
              <li
                key={mod.id}
                className="flex items-center justify-between gap-3 rounded-xl border border-white/10 bg-white/[0.04] px-3.5 py-2.5"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-xs font-semibold text-white">{mod.name}</span>
                    <Badge variant="secondary">{mod.version}</Badge>
                  </div>
                  {mod.description && (
                    <p className="line-clamp-2 text-[11px] text-zinc-300">{mod.description}</p>
                  )}
                  <p className="text-[11px] text-zinc-400">
                    {[mod.author, formatSize(mod.size)].filter(Boolean).join(" · ")}
                  </p>
                  {problem && <p className="text-[11px] text-amber-200">{problem}</p>}
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <Switch
                    aria-label={fill(t.toggle, { name: mod.name })}
                    checked={mod.enabled}
                    disabled={busy || (!mod.enabled && problem !== null)}
                    onCheckedChange={(on) => void run(() => launcherApi.setModEnabled(mod.id, on))}
                  />
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={fill(t.remove, { name: mod.name })}
                    disabled={busy}
                    onClick={() => setRemoving(mod)}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
        <Button size="sm" variant="outline" disabled={busy} onClick={() => void install()}>
          <FileUp className="h-3.5 w-3.5" />
          {t.install}
        </Button>
        <p className="text-[11px] leading-relaxed text-zinc-400">{t.trust}</p>
      </CardContent>

      <Dialog open={removing !== null} onOpenChange={(open) => !open && setRemoving(null)}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader>
            <DialogTitle className="pr-6">{fill(t.remove, { name: shown?.name ?? "" })}</DialogTitle>
            <DialogDescription>{t.removeDesc}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setRemoving(null)}>
              {t.cancel}
            </Button>
            <Button
              onClick={() => {
                if (removing) void run(() => launcherApi.removeMod(removing.id), t.removed);
                setRemoving(null);
              }}
            >
              {t.confirmRemove}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}
