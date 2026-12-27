import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatDate, formatSize } from "@/lib/format";
import type { Dictionary } from "@/lib/i18n";
import type { UiLanguage, VersionInfo, VersionList } from "@/lib/launcher-api";

interface VersionRowsProps {
  list: VersionList | null;
  disabled: boolean;
  language: UiLanguage;
  dict: Dictionary;
  onPick: (version: VersionInfo) => void;
}

/** The versions a player can choose between, shared by the backend and game cards. */
export function VersionRows({ list, disabled, language, dict, onPick }: VersionRowsProps) {
  const t = dict.updates;
  const inUse = (v: VersionInfo) => v.installed && !list?.customPath;
  return (
    <ul className="space-y-2">
      {list?.versions.map((v) => (
        <li
          key={v.version}
          className="flex items-center justify-between gap-3 rounded-xl border border-white/10 bg-white/[0.04] px-3.5 py-2.5"
        >
          <div className="min-w-0 space-y-1">
            <div className="flex flex-wrap items-center gap-1.5">
              <span
                className={`font-mono text-xs font-semibold ${v.retired ? "text-zinc-400" : "text-white"}`}
              >
                {v.version}
              </span>
              {inUse(v) && <Badge variant="success">{t.installed}</Badge>}
              {v.latest && <Badge variant="default">{t.latest}</Badge>}
              {list.pinned === v.version && <Badge variant="secondary">{t.pinnedTag}</Badge>}
              {v.revoked && <Badge variant="destructive">{t.revoked}</Badge>}
            </div>
            <p className="text-[11px] text-zinc-400">
              {[
                formatDate(v.publishedAt, language),
                v.onDisk ? t.onDisk : v.size > 0 ? formatSize(v.size) : "",
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
          </div>
          {v.retired && <span className="shrink-0 text-xs text-zinc-400">{t.retired}</span>}
          {!inUse(v) && !v.revoked && !v.retired && (
            <Button
              size="sm"
              variant={v.latest && !v.installed ? "default" : "outline"}
              disabled={disabled}
              onClick={() => onPick(v)}
              className="shrink-0"
            >
              {v.latest && !v.installed ? t.followLatest : t.use}
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}
