import type { Changelog, UiLanguage } from "@/lib/launcher-api";

interface ChangeListProps {
  changelog: Changelog | null | undefined;
  notes?: string | null;
  language: UiLanguage;
  empty: string;
}

/** The changes of one release in the chosen language, or the other one when it is missing. */
export function changeLines(
  changelog: Changelog | null | undefined,
  notes: string | null | undefined,
  language: UiLanguage
): string[] {
  const other = language === "vi" ? "en" : "vi";
  const lines = changelog?.[language]?.length ? changelog[language] : changelog?.[other];
  return lines?.length ? lines : notes ? [notes] : [];
}

export function ChangeList({ changelog, notes, language, empty }: ChangeListProps) {
  const lines = changeLines(changelog, notes, language);
  if (lines.length === 0) {
    return <p className="text-xs text-zinc-500">{empty}</p>;
  }
  return (
    <ul className="list-disc space-y-1.5 pl-4 text-xs leading-relaxed text-zinc-200 marker:text-[#F5E400]">
      {lines.map((line) => (
        <li key={line}>{line}</li>
      ))}
    </ul>
  );
}
