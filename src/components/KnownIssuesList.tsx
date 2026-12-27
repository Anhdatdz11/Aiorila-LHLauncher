import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";

import { IssueStateBadge } from "@/components/IssueStateBadge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { describeError } from "@/lib/errors";
import type { Dictionary } from "@/lib/i18n";
import {
  launcherApi,
  type FixedComponent,
  type KnownIssues,
  type LocalizedText,
  type UiLanguage,
} from "@/lib/launcher-api";

interface KnownIssuesListProps {
  language: UiLanguage;
  dict: Dictionary;
  onUpdate: (component: FixedComponent) => void;
}

/** Every issue the author published, in the author's words. Holds nothing about who reported it. */
export function KnownIssuesList({ language, dict, onUpdate }: KnownIssuesListProps) {
  const t = dict.feedback.mine;
  const [data, setData] = useState<KnownIssues | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    launcherApi
      .listKnownIssues()
      .then((res) => alive && setData(res))
      .catch((err) => alive && setError(describeError(err, dict)));
    return () => {
      alive = false;
    };
  }, []);

  const pick = (text: LocalizedText) => text[language] || text.vi || text.en;

  return (
    <div className="space-y-4">
      <p className="text-xs leading-relaxed text-zinc-400">{t.knownIntro}</p>
      {(data?.offline || data?.signatureError) && (
        <p className="rounded-lg border border-amber-400/35 bg-amber-500/10 px-3 py-2 text-xs text-amber-100">
          {data.signatureError ? t.signature : t.offline}
        </p>
      )}
      {!data && !error && (
        <p className="flex items-center gap-2 text-xs text-zinc-400">
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
          {t.loading}
        </p>
      )}
      {error && (
        <p role="alert" className="text-xs text-rose-300">
          {error}
        </p>
      )}
      {data?.issues.length === 0 && !data.offline && !data.signatureError && (
        <p className="text-xs text-zinc-300">{t.knownEmpty}</p>
      )}
      <ul className="space-y-3">
        {data?.issues.map((issue) => {
          const description = pick(issue.description);
          const fixed = issue.fixedIn;
          return (
            <li
              key={issue.id}
              className="space-y-2.5 rounded-xl border border-white/10 bg-white/[0.04] p-3.5"
            >
              <div className="flex items-start justify-between gap-3">
                <p className="min-w-0 break-words text-sm font-semibold text-white">
                  {pick(issue.title)}
                </p>
                <IssueStateBadge state={issue.state} fixedIn={fixed} dict={dict} />
              </div>
              {description && (
                <p className="whitespace-pre-wrap break-words text-xs leading-relaxed text-zinc-300">
                  {description}
                </p>
              )}
              {(issue.mine || issue.state === "update_needed") && (
                <div className="flex items-center justify-between gap-2">
                  <span>{issue.mine && <Badge variant="secondary">{t.reportedByYou}</Badge>}</span>
                  {issue.state === "update_needed" && fixed && (
                    <Button type="button" size="sm" onClick={() => onUpdate(fixed.component)}>
                      {t.update}
                    </Button>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
