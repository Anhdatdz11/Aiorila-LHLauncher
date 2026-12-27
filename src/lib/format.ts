import type { UiLanguage } from "@/lib/launcher-api";

export function formatSize(bytes: number): string {
  const mb = bytes / (1024 * 1024);
  return mb >= 1 ? `${mb.toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

const locale = (language: UiLanguage) => (language === "vi" ? "vi-VN" : "en-GB");

export function formatDate(iso: string | null | undefined, language: UiLanguage): string {
  const date = iso ? new Date(iso) : null;
  return date && !Number.isNaN(date.getTime())
    ? date.toLocaleDateString(locale(language))
    : "";
}

export function formatDateTime(iso: string, language: UiLanguage): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime())
    ? iso
    : date.toLocaleString(locale(language), { dateStyle: "short", timeStyle: "short" });
}
