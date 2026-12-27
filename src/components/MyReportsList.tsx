import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";

import { IssueStateBadge } from "@/components/IssueStateBadge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { describeError } from "@/lib/errors";
import { formatDate } from "@/lib/format";
import { fill, type Dictionary } from "@/lib/i18n";
import {
  launcherApi,
  type FixedComponent,
  type MyReport,
  type MyReports,
  type UiLanguage,
} from "@/lib/launcher-api";

interface MyReportsListProps {
  language: UiLanguage;
  dict: Dictionary;
  onStillHappening: (report: MyReport) => void;
  onUpdate: (component: FixedComponent) => void;
}

/** The player's own reports: the author's wording on top, the player's words below it. */
export function MyReportsList({ language, dict, onStillHappening, onUpdate }: MyReportsListProps) {
  const t = dict.feedback.mine;
  const [data, setData] = useState<MyReports | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [adding, setAdding] = useState(false);

  useEffect(() => {
    let alive = true;
    launcherApi
      .listMyReports()
      .then((res) => alive && setData(res))
      .catch((err) => alive && setError(describeError(err, dict)));
    return () => {
      alive = false;
    };
  }, []);

  const addCode = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!code.trim()) return;
    setAdding(true);
    setError(null);
    try {
      setData(await launcherApi.addFeedbackCode(code.trim()));
      setCode("");
    } catch {
      setError(t.addCodeError);
    } finally {
      setAdding(false);
    }
  };

  return (
    <div className="space-y-4">
      <p className="text-xs leading-relaxed text-zinc-400">{t.intro}</p>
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
      {data?.reports.length === 0 && <p className="text-xs text-zinc-300">{t.empty}</p>}

      <ul className="space-y-3">
        {data?.reports.map((r) => {
          const pick = (text: MyReport["issueTitle"]) =>
            text?.[language] || text?.vi || text?.en || "";
          const title = pick(r.issueTitle);
          const description = pick(r.issueDescription);
          const fixed = r.fixedIn;
          return (
            <li
              key={r.feedbackId}
              className="space-y-2.5 rounded-xl border border-white/10 bg-white/[0.04] p-3.5"
            >
              <div className="flex items-start justify-between gap-3">
                <p className="min-w-0 break-words text-sm font-semibold text-white">
                  {title || r.title || t.codeOnly}
                </p>
                <IssueStateBadge state={r.state} fixedIn={fixed} dict={dict} />
              </div>
              {description && (
                <p className="whitespace-pre-wrap break-words text-xs leading-relaxed text-zinc-300">
                  {description}
                </p>
              )}
              {r.description && (
                <div className="rounded-lg bg-black/25 px-3 py-2 text-xs leading-relaxed text-zinc-400">
                  <p className="mb-0.5 text-[11px] font-semibold text-zinc-300">
                    {t.yourReport}
                    {title && r.title ? `: ${r.title}` : ""}
                  </p>
                  <p className="line-clamp-3 whitespace-pre-wrap break-words">{r.description}</p>
                </div>
              )}
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="min-w-0 break-all text-[11px] text-zinc-500">
                  {fill(t.sentOn, { date: formatDate(r.submittedAt, language) })} · {r.feedbackId}
                </p>
                {(r.state === "fixed_here" || r.state === "need_info") && (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => onStillHappening(r)}
                  >
                    {r.state === "need_info" ? t.addInfo : t.stillHappening}
                  </Button>
                )}
                {r.state === "update_needed" && fixed && (
                  <Button type="button" size="sm" onClick={() => onUpdate(fixed.component)}>
                    {t.update}
                  </Button>
                )}
              </div>
            </li>
          );
        })}
      </ul>

      <form
        onSubmit={(e) => void addCode(e)}
        className="space-y-1.5 border-t border-white/[0.08] pt-4"
      >
        <Label htmlFor="fb-code" className="text-xs text-zinc-300">
          {t.addCodeLabel}
        </Label>
        <div className="flex gap-2">
          <Input
            id="fb-code"
            value={code}
            maxLength={80}
            placeholder={t.addCodePlaceholder}
            onChange={(e) => setCode(e.target.value)}
            className="font-mono text-xs"
          />
          <Button type="submit" variant="outline" disabled={adding || !code.trim()}>
            {t.addCode}
          </Button>
        </div>
        {error && (
          <p role="alert" className="text-xs text-rose-300">
            {error}
          </p>
        )}
      </form>
    </div>
  );
}
