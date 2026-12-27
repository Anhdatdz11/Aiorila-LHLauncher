/** Mirrors the types in `uninstaller/src/{inventory,engine,process,safefs}.rs`. */

export type Component =
  | "launcher"
  | "backend"
  | "game"
  | "catalog"
  | "cache"
  | "temp"
  | "config"
  | "profiles"
  | "saves"
  | "snapshots"
  | "logs"
  | "shortcuts"
  | "legacy"
  | "game_data"
  | "game_registry";

export type Reason =
  | "protected_folder"
  | "link"
  | "unsafe_path"
  | "outside_root"
  | "modified"
  | "changed_since_preview"
  | "not_owned"
  | "external_game"
  | "no_record"
  | "protected_profile"
  | "other_install"
  | "official_game"
  | "unproven"
  | "locked"
  | "access_denied"
  | "io_error";

export type Lang = "vi" | "en";

export interface Running {
  pid: number;
  kind: "launcher" | "updater" | "backend" | "tool" | "game";
  path: string;
}

export interface Location {
  component: Component;
  path: string;
  files: number;
  bytes: number;
}

export interface Kept {
  path: string;
  files: number;
  bytes: number;
  reason: Reason;
  components: Component[];
}

export interface Inventory {
  version: string;
  language: string | null;
  launcherDir: string | null;
  /** Each file is in exactly one group, so overlapping components are never counted twice. */
  groups: { components: Component[]; files: number; bytes: number }[];
  locations: Location[];
  kept: Kept[];
}

export interface Progress {
  component: Component;
  path: string;
  doneFiles: number;
  totalFiles: number;
  freedBytes: number;
  problems: number;
}

export interface ComponentResult {
  component: Component;
  status: "removed" | "skipped" | "failed" | "already_absent";
  removedFiles: number;
  removedBytes: number;
  leftFiles: number;
}

export interface Report {
  results: ComponentResult[];
  problems: { component: Component; path: string; reason: Reason }[];
  kept: Kept[];
  freedBytes: number;
  cancelled: boolean;
  selfPending: boolean;
  selfKept: boolean;
}

export type Refused =
  | { code: "nothing_selected" | "data_loss_not_confirmed" }
  | { code: "game_running" | "still_running"; processes: Running[] };

export interface Outcome {
  report: Report | null;
  refused: Refused | null;
  logPath: string | null;
  launcherOpen: boolean;
}

export const COMPONENTS: Component[] = [
  "launcher",
  "backend",
  "cache",
  "temp",
  "shortcuts",
  "config",
  "profiles",
  "saves",
  "snapshots",
  "logs",
  "legacy",
  "game",
  "catalog",
  "game_data",
  "game_registry",
];

export const PLAYER_DATA: Component[] = ["profiles", "saves", "snapshots", "legacy", "game_data"];

export type Preset = "full" | "launcher" | "launcher_data" | "advanced";

const LAUNCHER: Component[] = ["launcher", "backend", "cache", "temp", "shortcuts"];

export const PRESETS: Record<Preset, Component[]> = {
  full: COMPONENTS,
  launcher: LAUNCHER,
  launcher_data: [...LAUNCHER, "config", "profiles", "saves", "snapshots", "logs"],
  advanced: [],
};

export function isCustomized(preset: Preset, selected: ReadonlySet<Component>): boolean {
  if (preset === "advanced") return false;
  const base = PRESETS[preset];
  return base.length !== selected.size || base.some((c) => !selected.has(c));
}

export function totals(inv: Inventory, selected: ReadonlySet<Component>) {
  let files = 0;
  let bytes = 0;
  for (const g of inv.groups) {
    if (g.components.some((c) => selected.has(c))) {
      files += g.files;
      bytes += g.bytes;
    }
  }
  return { files, bytes };
}

export function formatBytes(bytes: number, lang: Lang): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  // From 1000 up the next unit reads better: "0,99 MB" instead of "1.016 KB".
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toLocaleString(lang, { maximumFractionDigits: digits })} ${units[unit]}`;
}
