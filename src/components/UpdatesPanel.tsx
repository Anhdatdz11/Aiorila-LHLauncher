import { Loader2, RefreshCw } from "lucide-react";

import { changeLines } from "@/components/ChangeList";
import { Tip } from "@/components/ui/tip";
import { fill, type Dictionary } from "@/lib/i18n";
import type { UiLanguage, UpdateOverview } from "@/lib/launcher-api";
import { cn } from "@/lib/utils";

export interface UpdateStatus {
  overview: UpdateOverview | null;
  checkedAt: Date | null;
  checking: boolean;
}

interface UpdatesPanelProps {
  status: UpdateStatus;
  /** The game is running or something is being downloaded. */
  busy: boolean;
  language: UiLanguage;
  dict: Dictionary;
  onRecheck: () => void;
  onUpdateBackend: () => void;
  onUpdateLauncher: () => void;
  onOpenVersions: () => void;
}

interface Row {
  key: string;
  tag: string;
  warn?: boolean;
  text: string;
  action?: { label: string; run: () => void };
}

/** Content of the "Updates" tab on the home card: what the signed channels offer right now. */
export function UpdatesPanel({
  status: { overview, checkedAt, checking },
  busy,
  language,
  dict,
  onRecheck,
  onUpdateBackend,
  onUpdateLauncher,
  onOpenVersions,
}: UpdatesPanelProps) {
  const t = dict.updates;
  const backend = overview?.backend;
  const launcher = overview?.launcher;
  const pinned = overview?.pinnedBackendVersion;
  const versions = { label: t.openVersions, run: onOpenVersions };

  const rows: Row[] = [];
  if (backend?.installedRevoked) {
    rows.push({
      key: "revoked",
      tag: t.warningTag,
      warn: true,
      text: t.revokedInstalled,
      action: versions,
    });
  } else if (backend?.updateAvailable && pinned) {
    rows.push({
      key: "pinned",
      tag: t.pinnedTag,
      text: fill(t.newerExists, { version: `Backend ${backend.latestVersion}` }),
      action: versions,
    });
  } else if (backend?.updateAvailable) {
    rows.push({
      key: "backend",
      tag: t.newTag,
      text: `Backend ${backend.latestVersion}`,
      action: { label: t.update, run: onUpdateBackend },
    });
  }
  if (launcher?.updateAvailable) {
    rows.push({
      key: "launcher",
      tag: t.newTag,
      text: `Launcher v${launcher.latestVersion}`,
      action: { label: t.update, run: onUpdateLauncher },
    });
  }
  if (rows.length === 0 && (backend || launcher)) {
    rows.push(
      pinned
        ? {
            key: "held",
            tag: t.pinnedTag,
            text: fill(t.pinnedTo, { version: pinned }),
            action: versions,
          }
        : { key: "latest", tag: t.latestTag, text: t.upToDate }
    );
  }

  const lines = backend?.updateAvailable
    ? changeLines(backend.changelog, backend.releaseNotes, language)
    : launcher?.updateAvailable
      ? changeLines(launcher.channelManifest?.changelog, launcher.releaseNotes, language)
      : changeLines(overview?.installedChangelog, null, language);
  // The card has a fixed height: two rows of news leave no room for the change list.
  const showLine = rows.length < 2 && lines.length > 0;

  const foot = overview?.signatureError
    ? { text: t.signature, tone: "text-rose-300" }
    : overview?.offline
      ? { text: t.offline, tone: "text-amber-200" }
      : checkedAt
        ? {
            text: fill(t.checkedAt, {
              time: checkedAt.toLocaleTimeString(language === "vi" ? "vi-VN" : "en-GB", {
                hour: "2-digit",
                minute: "2-digit",
              }),
            }),
            tone: "text-zinc-400",
          }
        : { text: t.notChecked, tone: "text-zinc-400" };

  return (
    <div className="m-stagger mt-2.5 flex min-h-0 flex-1 flex-col justify-between text-xs [--m-x:-22px] [--m-y:0px]">
      <div className="space-y-1.5">
        {rows.map((row) => (
          <div key={row.key} className="flex h-5 items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <span
                className={cn(
                  "shrink-0 rounded-[4px] px-1.5 py-0.5 text-[9px] font-extrabold uppercase",
                  row.warn ? "bg-rose-500 text-white" : "bg-[#F5E400] text-[#141416]"
                )}
              >
                {row.tag}
              </span>
              <Tip text={row.text}>
                <span className="truncate font-medium text-zinc-100">{row.text}</span>
              </Tip>
            </div>
            {row.action && (
              <button
                type="button"
                disabled={busy && row.action !== versions}
                onClick={row.action.run}
                className="m-press shrink-0 rounded-full bg-[#F5E400] px-2.5 py-0.5 text-[10px] font-bold text-[#141416] hover:bg-[#ffe91a] disabled:pointer-events-none disabled:opacity-50"
              >
                {row.action.label}
              </button>
            )}
          </div>
        ))}
        {showLine && (
          <Tip text={lines.join("\n")}>
            <p className="flex gap-1 text-[11px] text-zinc-300/90">
              <span className="truncate">{lines[0]}</span>
              {lines.length > 1 && (
                <span className="shrink-0 text-zinc-500">+{lines.length - 1}</span>
              )}
            </p>
          </Tip>
        )}
      </div>
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <Tip text={foot.text}>
          <span className={cn("truncate", foot.tone)}>{foot.text}</span>
        </Tip>
        <Tip text={t.recheck}>
          <button
            type="button"
            onClick={onRecheck}
            disabled={checking}
            aria-label={t.recheck}
            className="group m-press shrink-0 rounded-full p-1 text-zinc-400 hover:bg-white/10 hover:text-white disabled:opacity-60"
          >
            {checking ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <RefreshCw className="m-icon m-icon-spin h-3 w-3" />
            )}
          </button>
        </Tip>
      </div>
    </div>
  );
}
