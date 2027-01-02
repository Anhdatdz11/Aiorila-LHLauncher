import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Archive,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  FileUp,
  FolderOpen,
  FolderSync,
  HardDrive,
  Image as ImageIcon,
  Play,
  RefreshCw,
  RotateCcw,
  Server,
  ShieldAlert,
  Settings as SettingsIcon,
  Sparkles,
  Square,
  Terminal,
  Trash2,
  X,
} from "lucide-react";

import {
  OverFieldCoreLogo,
  type CoreVisualState,
} from "@/components/OverFieldCoreLogo";
import { BackendVersionsCard } from "@/components/BackendVersionsCard";
import { GameVersionsCard } from "@/components/GameVersionsCard";
import { ModsCard } from "@/components/ModsCard";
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
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { describeError } from "@/lib/errors";
import { fill, type Dictionary } from "@/lib/i18n";
import {
  isTauriRuntime,
  launcherApi,
  type AccountProfile,
  type BackendBinaryInfo,
  type BackendStatus,
  type BackgroundMode,
  type DirectoryKind,
  type GameImportValidation,
  type LauncherConfig,
  type LauncherState,
  type LogLevel,
  type LogLinePayload,
  type PlayBehavior,
  type SaveBackupInfo,
  type ShaPolicyStatus,
  type UiLanguage,
  type UpdateProgressPayload,
  type VersionSummary,
} from "@/lib/launcher-api";
import { usePresence, useSlidingIndicator } from "@/lib/motion";
import { LAUNCHER_RELEASES, openExternal } from "@/lib/links";
import { cn } from "@/lib/utils";

export type SettingsSection = "launcher" | "game" | "mods" | "advanced" | "about";

interface SettingsPageProps {
  open: boolean;
  initialSection?: SettingsSection;
  coreState?: CoreVisualState;
  coreProgress?: number | null;
  config: LauncherConfig;
  launcherState: LauncherState;
  profiles: AccountProfile[];
  backendStatus: BackendStatus;
  logs: LogLinePayload[];
  shaPolicy: ShaPolicyStatus;
  versions: VersionSummary;
  updateProgress: UpdateProgressPayload | null;
  /** The game is running or something is being downloaded. */
  updatesBusy: boolean;
  onBackendSwitched: () => Promise<void>;
  onGameSwitched: () => Promise<void>;
  onRecheckUpdates: () => Promise<void>;
  dict: Dictionary;
  onClose: () => void;
  onUpdateConfig: (patch: Partial<LauncherConfig>) => Promise<void>;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
  onRefreshProfiles: () => Promise<void>;
  onOpenImportSave: () => void;
  onCheckGameUpdate: () => Promise<void>;
  onVerifyRepairSha256: () => Promise<void>;
  onMoveInstallFolder: () => Promise<void>;
  onCheckLauncherUpdate: () => Promise<void>;
  onCheckUpdateBackend: () => Promise<void>;
  onBackendStatusChange?: (status: BackendStatus) => void;
}

const ALL_STATES: LauncherState[] = [
  "not_installed",
  "downloading",
  "installing",
  "update_available",
  "ready",
  "starting_backend",
  "playing",
  "corrupted",
];

function SettingsNav({
  items,
  section,
  onSelect,
}: {
  items: Array<{ id: SettingsSection; label: string }>;
  section: SettingsSection;
  onSelect: (id: SettingsSection) => void;
}) {
  const navRef = useRef<HTMLElement>(null);
  const indicatorRef = useRef<HTMLSpanElement>(null);
  useSlidingIndicator(navRef, indicatorRef, section);

  return (
    <nav ref={navRef} className="relative flex flex-col gap-1">
      <span
        ref={indicatorRef}
        aria-hidden="true"
        className="m-ind rounded-xl bg-[#303034] before:absolute before:left-0 before:top-1/2 before:h-4 before:w-[3px] before:-translate-y-1/2 before:rounded-full before:bg-[#F5E400]"
      />
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          data-ind={item.id}
          aria-current={section === item.id ? "page" : undefined}
          onClick={() => onSelect(item.id)}
          className={cn(
            "m-press relative w-full rounded-xl px-3.5 py-2.5 text-left text-xs font-medium [--m-press:0.96]",
            section === item.id
              ? "text-white"
              : "m-nudge text-zinc-400 [--m-nudge:3px] hover:text-zinc-100"
          )}
        >
          {item.label}
        </button>
      ))}
    </nav>
  );
}

const LogRow = memo(function LogRow({ line }: { line: LogLinePayload }) {
  return (
    <div className="flex gap-2 [contain-intrinsic-size:auto_18px] [content-visibility:auto]">
      <span className="shrink-0 text-slate-500">{line.timestamp}</span>
      <span
        className={cn(
          "shrink-0 font-bold",
          line.level === "ERROR" && "text-rose-400",
          line.level === "WARN" && "text-amber-300",
          line.level === "INFO" && "text-sky-300"
        )}
      >
        [{line.level}]
      </span>
      <span className="shrink-0 text-slate-400">[{line.source}]</span>
      <span className="break-all text-slate-200">{line.message}</span>
    </div>
  );
});

/** Up to 1000 rows: memoised so a new line renders one row instead of all of them. */
const LogConsole = memo(function LogConsole({
  logs,
  filter,
  emptyText,
}: {
  logs: LogLinePayload[];
  filter: "ALL" | LogLevel;
  emptyText: string;
}) {
  const visible = useMemo(
    () => (filter === "ALL" ? logs : logs.filter((line) => line.level === filter)),
    [logs, filter]
  );
  return (
    <div className="h-52 overflow-y-auto rounded-xl border border-white/10 bg-slate-950/90 p-3 font-mono text-[11px] leading-relaxed">
      {visible.length === 0 ? (
        <span className="text-slate-500">{emptyText}</span>
      ) : (
        visible.map((line) => <LogRow key={line.id} line={line} />)
      )}
    </div>
  );
});

export function SettingsPage({
  open,
  initialSection = "launcher",
  coreState = "healthy",
  coreProgress,
  config,
  launcherState,
  profiles,
  backendStatus,
  logs,
  shaPolicy,
  versions,
  updateProgress,
  updatesBusy,
  onBackendSwitched,
  onGameSwitched,
  onRecheckUpdates,
  dict,
  onClose,
  onUpdateConfig,
  onNotify,
  onRefreshProfiles,
  onOpenImportSave,
  onCheckGameUpdate,
  onVerifyRepairSha256,
  onMoveInstallFolder,
  onCheckLauncherUpdate,
  onCheckUpdateBackend,
  onBackendStatusChange,
}: SettingsPageProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  // What this window was created with; part of the mode can only change with a new window.
  const [saverAtStart] = useState(config.lowMemoryMode === true);
  const [httpPort, setHttpPort] = useState(String(config.httpPort));
  const [tcpPort, setTcpPort] = useState(String(config.tcpPort));
  const [speedLimit, setSpeedLimit] = useState(String(config.downloadSpeedLimitMbps ?? 0));
  const [workers, setWorkers] = useState(String(config.downloadConcurrency ?? 6));
  const [logFilter, setLogFilter] = useState<"ALL" | LogLevel>("ALL");
  const [binaries, setBinaries] = useState<BackendBinaryInfo[]>([]);
  const [backups, setBackups] = useState<SaveBackupInfo[]>([]);
  const [importReport, setImportReport] = useState<GameImportValidation | null>(null);
  const [restoreTarget, setRestoreTarget] = useState<SaveBackupInfo | null>(null);
  const [restoreProfileId, setRestoreProfileId] = useState<string>("");
  const { mounted, closing } = usePresence(open, 210);

  useLayoutEffect(() => {
    if (open) {
      setSection(initialSection);
    }
  }, [open, initialSection]);

  useEffect(() => {
    setHttpPort(String(config.httpPort));
    setTcpPort(String(config.tcpPort));
  }, [config.httpPort, config.tcpPort]);

  /** A setting that was not saved says so and keeps its old value. */
  const saveConfig = async (next: Partial<LauncherConfig>, done?: string) => {
    try {
      await onUpdateConfig(next);
      if (done) onNotify("success", done);
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const loadAdvancedData = async () => {
    try {
      const [bins, snaps] = await Promise.all([
        launcherApi.listBackendBinaries(),
        launcherApi.listSaveBackups(),
      ]);
      setBinaries(bins);
      setBackups(snaps);
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  useEffect(() => {
    if (open && config.advancedModeEnabled && section === "advanced") {
      void loadAdvancedData();
    }
  }, [open, config.advancedModeEnabled, section]);

  const pickDirectory = async (title: string): Promise<string | null> => {
    if (!isTauriRuntime()) return null;
    const selected = await openDialog({ directory: true, multiple: false, title });
    return typeof selected === "string" ? selected : null;
  };

  const pickBackgroundImage = async () => {
    if (!isTauriRuntime()) {
      await onUpdateConfig({ backgroundMode: "custom_image" });
      return;
    }
    const selected = await openDialog({
      directory: false,
      multiple: false,
      filters: [{ name: dict.settings.imageFiles, extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
    if (typeof selected !== "string") return;
    await saveConfig(
      { backgroundMode: "custom_image", customBackgroundPath: selected },
      dict.notices.backgroundSet
    );
  };

  const handleApplyPorts = async () => {
    const h = Number.parseInt(httpPort, 10);
    const t = Number.parseInt(tcpPort, 10);
    if (Number.isNaN(h) || Number.isNaN(t)) {
      onNotify("error", dict.notices.portNumber);
      return;
    }
    try {
      await onUpdateConfig({ httpPort: h, tcpPort: t });
      onNotify("success", fill(dict.notices.portsSaved, { http: String(h), tcp: String(t) }));
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const handleImportGameFolder = async () => {
    const dir = await pickDirectory(dict.settings.advImportTitle);
    if (!dir) return;
    try {
      const result = await launcherApi.importGameDirectory(dir);
      setImportReport(result);
      if (result.valid) {
        await onUpdateConfig({ gameDir: dir });
        onNotify("success", dict.notices.filesOk);
      } else {
        onNotify("error", dict.notices.filesMissing);
      }
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const handleOpenDir = async (kind: DirectoryKind) => {
    try {
      await launcherApi.openDirectory(kind);
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const handleOpenUninstaller = async () => {
    try {
      await launcherApi.openUninstaller();
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const handleCopyLogs = async () => {
    const filtered = logs.filter((l) => logFilter === "ALL" || l.level === logFilter);
    const text = filtered
      .map((l) => `[${l.timestamp}] [${l.level}] [${l.source}] ${l.message}`)
      .join("\n");
    await navigator.clipboard.writeText(text);
    onNotify("success", dict.notices.logsCopied);
  };

  const handleExportLogs = async () => {
    try {
      const path = await launcherApi.exportLogs();
      onNotify("success", fill(dict.notices.exported, { path }));
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const handleCreateManualBackup = async () => {
    const targetId = config.activeProfileId ?? profiles[0]?.id;
    if (!targetId) return;
    try {
      const info = await launcherApi.backupProfileSave(targetId);
      onNotify("success", fill(dict.notices.backupSaved, { name: info.fileName }));
      await loadAdvancedData();
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const handleConfirmRestore = async () => {
    if (!restoreTarget || !restoreProfileId) return;
    try {
      await launcherApi.restoreSaveBackup(restoreProfileId, restoreTarget.id);
      onNotify("success", fill(dict.notices.restored, { name: restoreTarget.fileName }));
      setRestoreTarget(null);
      await onRefreshProfiles();
    } catch (err) {
      onNotify("error", describeError(err, dict));
    }
  };

  const mutableProfiles = profiles.filter((p) => !p.isProtected);
  const restoreInto = mutableProfiles.find((p) => p.id === restoreProfileId);

  if (!mounted) return null;

  const navItems: Array<{ id: SettingsSection; label: string }> = [
    { id: "launcher", label: dict.settings.launcherTab },
    { id: "game", label: dict.settings.gameTab },
    { id: "mods", label: dict.settings.modsTab },
    { id: "advanced", label: dict.settings.advancedTab },
    { id: "about", label: dict.settings.aboutTab },
  ];

  const activeTitle =
    navItems.find((item) => item.id === section)?.label ?? dict.settings.title;

  return (
    <div
      onClick={onClose}
      data-closing={closing}
      className="m-backdrop fixed inset-0 z-40 flex items-center justify-center bg-black/70 p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="m-panel flex h-[600px] max-h-[86vh] w-[900px] max-w-[94vw] overflow-hidden rounded-2xl border border-white/10 bg-[#1a1a1d] shadow-2xl"
      >
        {/* GRYPHLINK Left Sidebar */}
        <aside className="flex w-[220px] shrink-0 flex-col border-r border-white/[0.08] bg-[#151518] p-4">
          <div className="mb-4 flex items-center gap-2 px-2 text-sm font-semibold text-white">
            <SettingsIcon className="m-enter-pop h-4 w-4 text-zinc-300 [--m-d:120ms] [--m-r:-140deg]" />
            <span className="truncate">{dict.settings.title}</span>
          </div>

          <SettingsNav items={navItems} section={section} onSelect={setSection} />
        </aside>

        {/* Right Content Area */}
        <div className="flex min-w-0 flex-1 flex-col">
          <header className="flex items-center justify-between border-b border-white/[0.08] px-6 py-4">
            <div className="min-w-0">
              <h2 key={section} className="m-swap truncate text-base font-bold text-white">
                {activeTitle}
              </h2>
              <p className="mt-0.5 truncate text-[11px] text-zinc-400">
                {dict.settings.subtitle}
              </p>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label={dict.common.close}
              className="group m-press flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-zinc-400 hover:bg-white/10 hover:text-white"
            >
              <X className="m-icon m-icon-spin h-4 w-4" />
            </button>
          </header>

          <div
            onWheel={(e) => e.stopPropagation()}
            className="min-h-0 flex-1 space-y-4 overflow-y-auto overflow-x-hidden px-6 py-5 overscroll-contain"
          >
            <div key={section} className="space-y-4">
            {section === "game" && (
              <div className="m-stagger space-y-4 pb-4 [--m-step:70ms] [--m-y:26px]">
                <Card>
                  <CardHeader>
                    <CardTitle>{dict.settings.gameDirLabel}</CardTitle>
                    <CardDescription>{config.gameDir}</CardDescription>
                  </CardHeader>
                  <CardContent className="flex items-center gap-3">
                    <Input
                      defaultValue={config.gameDir}
                      key={config.gameDir}
                      onBlur={(e) => {
                        if (e.target.value !== config.gameDir) {
                          void saveConfig({ gameDir: e.target.value });
                        }
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.currentTarget.blur();
                        }
                      }}
                    />
                    <Button
                      variant="outline"
                      disabled={updatesBusy}
                      onClick={async () => {
                        const dir = await pickDirectory(dict.settings.gameDirLabel);
                        if (dir) {
                          await saveConfig({ gameDir: dir }, dict.notices.gameDirSet);
                        }
                      }}
                    >
                      <FolderOpen className="m-icon m-icon-tilt h-4 w-4" />
                      {dict.settings.browse}
                    </Button>
                    <Button
                      variant="outline"
                      disabled={updatesBusy}
                      onClick={() => void onMoveInstallFolder()}
                    >
                      <FolderSync className="m-icon m-icon-tilt h-4 w-4" />
                      {dict.updater.moveInstallFolder}
                    </Button>
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>{dict.updater.channelsTitle}</CardTitle>
                    <CardDescription>{dict.updater.speedLimitHint}</CardDescription>
                  </CardHeader>
                  <CardContent className="space-y-4">
                    <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                      <div className="space-y-1.5">
                        <Label>{dict.updater.speedLimitLabel}</Label>
                        <div className="flex items-center gap-2">
                          <Input
                            type="number"
                            min={0}
                            max={10000}
                            value={speedLimit}
                            onChange={(e) => setSpeedLimit(e.target.value)}
                          />
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={async () => {
                              const parsed = Math.max(0, Number.parseInt(speedLimit, 10) || 0);
                              setSpeedLimit(String(parsed));
                              await saveConfig(
                                { downloadSpeedLimitMbps: parsed },
                                parsed === 0
                                  ? dict.notices.speedUnlimited
                                  : fill(dict.notices.speedSet, { value: String(parsed) })
                              );
                            }}
                          >
                            {dict.updater.apply}
                          </Button>
                        </div>
                      </div>
                      <div className="space-y-1.5">
                        <Label>{dict.updater.workersLabel}</Label>
                        <div className="flex items-center gap-2">
                          <Input
                            type="number"
                            min={1}
                            max={16}
                            value={workers}
                            onChange={(e) => setWorkers(e.target.value)}
                          />
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={async () => {
                              const parsed = Math.min(16, Math.max(1, Number.parseInt(workers, 10) || 6));
                              setWorkers(String(parsed));
                              await saveConfig(
                                { downloadConcurrency: parsed },
                                fill(dict.notices.workersSet, { value: String(parsed) })
                              );
                            }}
                          >
                            {dict.updater.apply}
                          </Button>
                        </div>
                      </div>
                    </div>
                    <div className="flex flex-wrap items-center gap-2 text-xs">
                      <Badge variant="default">Launcher v{versions.launcherVersion}</Badge>
                      <Badge variant="secondary">Game {versions.gameVersion ?? "—"}</Badge>
                      <Badge variant="success">Backend {versions.backendVersion ?? "—"}</Badge>
                    </div>
                    <div className="flex flex-wrap gap-2">
                      <Button size="sm" variant="outline" disabled={updatesBusy} onClick={() => void onCheckGameUpdate()}>
                        <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
                        {dict.updater.checkGameUpdate}
                      </Button>
                      <Button size="sm" variant="outline" disabled={updatesBusy} onClick={() => void onVerifyRepairSha256()}>
                        <ShieldAlert className="m-icon m-icon-pop h-3.5 w-3.5 text-[#F5E400]" />
                        {dict.updater.verifyRepairSha256}
                      </Button>
                      <Button size="sm" variant="outline" disabled={updatesBusy} onClick={() => void onCheckUpdateBackend()}>
                        <Server className="m-icon m-icon-pop h-3.5 w-3.5 text-emerald-400" />
                        {dict.updater.checkUpdateBackend}
                      </Button>
                      <Button size="sm" variant="outline" onClick={() => void onCheckLauncherUpdate()}>
                        <Download className="m-icon m-icon-drop h-3.5 w-3.5 text-zinc-200" />
                        {dict.updater.checkLauncherUpdate}
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => void openExternal(LAUNCHER_RELEASES)}
                      >
                        <ExternalLink className="h-3.5 w-3.5" />
                        Launcher: {dict.updates.releasesOnGithub}
                      </Button>
                    </div>
                  </CardContent>
                </Card>
                <BackendVersionsCard
                  installedVersion={versions.backendVersion}
                  disabled={updatesBusy}
                  progress={updateProgress}
                  language={config.language}
                  dict={dict}
                  onNotify={onNotify}
                  onSwitched={onBackendSwitched}
                  onRecheck={onRecheckUpdates}
                />
                <GameVersionsCard
                  installedVersion={versions.gameVersion}
                  disabled={updatesBusy}
                  progress={updateProgress}
                  language={config.language}
                  dict={dict}
                  onNotify={onNotify}
                  onSwitched={onGameSwitched}
                />
              </div>
            )}

            {section === "mods" && (
              <div className="m-stagger space-y-4 pb-4 [--m-step:70ms] [--m-y:26px]">
                <ModsCard
                  playing={launcherState === "playing" || launcherState === "starting_backend"}
                  dict={dict}
                  onNotify={onNotify}
                />
              </div>
            )}

            {section === "launcher" && (
              <div className="m-stagger space-y-4 pb-4 [--m-step:70ms] [--m-y:26px]">
                <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                  <Card>
                    <CardHeader>
                      <CardTitle>{dict.settings.playBehaviorLabel}</CardTitle>
                      {config.lowMemoryMode && (
                        <CardDescription>{dict.settings.saverPlay}</CardDescription>
                      )}
                    </CardHeader>
                    <CardContent>
                      <Select
                        value={config.playBehavior}
                        disabled={config.lowMemoryMode === true}
                        onValueChange={(v) =>
                          void saveConfig({
                            playBehavior: v as PlayBehavior,
                          })
                        }
                      >
                        <SelectTrigger>
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="minimize_window">
                            {dict.settings.playMinimizeWindow}
                          </SelectItem>
                          <SelectItem value="keep_open">
                            {dict.settings.playKeepOpen}
                          </SelectItem>
                        </SelectContent>
                      </Select>
                    </CardContent>
                  </Card>

                  <Card>
                    <CardHeader>
                      <CardTitle>{dict.settings.languageLabel}</CardTitle>
                    </CardHeader>
                    <CardContent>
                      <Select
                        value={config.language}
                        onValueChange={(v) =>
                          void saveConfig({
                            language: v as UiLanguage,
                          })
                        }
                      >
                        <SelectTrigger>
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="vi">Tiếng Việt</SelectItem>
                          <SelectItem value="en">English</SelectItem>
                        </SelectContent>
                      </Select>
                    </CardContent>
                  </Card>
                </div>

                <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                  <Card>
                    <CardHeader>
                      <CardTitle>{dict.settings.backgroundLabel}</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-3">
                      <Select
                        value={config.backgroundMode}
                        onValueChange={(v) =>
                          void saveConfig({
                            backgroundMode: v as BackgroundMode,
                          })
                        }
                      >
                        <SelectTrigger>
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="default_key_art">
                            {dict.settings.bgDefault}
                          </SelectItem>
                          <SelectItem value="gradient_fallback">
                            {dict.settings.bgGradient}
                          </SelectItem>
                          <SelectItem value="custom_image">
                            {dict.settings.bgCustom}
                          </SelectItem>
                        </SelectContent>
                      </Select>
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={() => void pickBackgroundImage()}
                      >
                        <ImageIcon className="m-icon m-icon-tilt h-3.5 w-3.5" />
                        {dict.settings.chooseImage}
                      </Button>
                    </CardContent>
                  </Card>

                  <Card>
                    <CardHeader>
                      <CardTitle>{dict.settings.autoCheckUpdates}</CardTitle>
                      <CardDescription>{dict.settings.autoCheckUpdatesDesc}</CardDescription>
                    </CardHeader>
                    <CardContent className="flex items-center justify-between">
                      <span className="text-xs text-zinc-300">
                        {config.autoCheckBackendUpdates ? dict.common.on : dict.common.off}
                      </span>
                      <Switch
                        checked={config.autoCheckBackendUpdates}
                        onCheckedChange={(checked) =>
                          void saveConfig({
                            autoCheckBackendUpdates: checked,
                          })
                        }
                      />
                    </CardContent>
                  </Card>
                </div>

                <Card>
                  <CardContent className="space-y-3 p-5">
                    <div className="flex items-center justify-between gap-6">
                      <div className="space-y-1">
                        <CardTitle>{dict.settings.saverTitle}</CardTitle>
                        <CardDescription>{dict.settings.saverDesc}</CardDescription>
                      </div>
                      <Switch
                        aria-label={dict.settings.saverTitle}
                        checked={config.lowMemoryMode === true}
                        onCheckedChange={(checked) => void saveConfig({ lowMemoryMode: checked })}
                      />
                    </div>
                    {(config.lowMemoryMode === true) !== saverAtStart && (
                      <div className="flex items-center justify-between gap-6 border-t border-white/[0.08] pt-3">
                        <p className="text-xs text-zinc-300">{dict.settings.saverRestart}</p>
                        <Button
                          variant="outline"
                          size="sm"
                          className="shrink-0"
                          disabled={updatesBusy && launcherState !== "playing"}
                          onClick={() => void launcherApi.reopenWindow()}
                        >
                          <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
                          {dict.settings.saverReopen}
                        </Button>
                      </div>
                    )}
                  </CardContent>
                </Card>

                <Card>
                  <CardContent className="flex items-center justify-between gap-6 p-5">
                    <div className="space-y-1">
                      <CardTitle>{dict.settings.uninstallTitle}</CardTitle>
                      <CardDescription>{dict.settings.uninstallDesc}</CardDescription>
                    </div>
                    <Button
                      variant="outline"
                      size="sm"
                      className="shrink-0"
                      onClick={() => void handleOpenUninstaller()}
                    >
                      <Trash2 className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      {dict.settings.uninstallOpen}
                    </Button>
                  </CardContent>
                </Card>
              </div>
            )}

            {section === "about" && (
              <div className="m-stagger space-y-4 pb-4 [--m-step:70ms] [--m-y:26px]">
                <Card>
                  <CardContent className="flex flex-col items-start gap-4 p-6">
                    <div className="flex items-center gap-3 text-white">
                      <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-white/10 bg-[#151518]">
                        <OverFieldCoreLogo
                          state={coreState}
                          progress={coreProgress}
                          className="h-9 w-9"
                        />
                      </div>
                      <div>
                        <h3 className="m-enter text-lg font-extrabold [--m-d:120ms] tracking-tight text-white">
                          Aiorila-LHLauncher
                        </h3>
                        <p className="text-xs text-zinc-400">
                          OverField Native Preservation Edition
                        </p>
                      </div>
                    </div>

                    <p className="text-xs leading-relaxed text-zinc-300">
                      {dict.settings.aboutDesc}
                    </p>

                    <div className="flex flex-wrap items-center gap-2">
                      <Badge className="border-transparent bg-[#F5E400] text-[#141416]">
                        <Sparkles className="h-3 w-3" />
                        Launcher v{versions.launcherVersion}
                      </Badge>
                      <Badge variant="secondary">
                        Game {versions.gameVersion ?? "—"}
                      </Badge>
                      <Badge variant="success">
                        Backend {versions.backendVersion ?? "—"}
                      </Badge>
                    </div>

                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void onCheckLauncherUpdate()}
                    >
                      <Download className="m-icon m-icon-drop h-3.5 w-3.5" />
                      {dict.updater.checkLauncherUpdate}
                    </Button>
                  </CardContent>
                </Card>
              </div>
            )}

            {section === "advanced" && (
              <div className="m-stagger space-y-4 pb-4 [--m-step:70ms] [--m-y:26px]">
                <Card>
                  <CardContent className="flex items-center justify-between gap-4 p-5">
                    <div>
                      <p className="text-sm font-semibold text-white">
                        {dict.settings.advancedToggle}
                      </p>
                      <p className="mt-0.5 text-xs text-zinc-400">
                        {dict.settings.advancedToggleDesc}
                      </p>
                    </div>
                    <Switch
                      checked={config.advancedModeEnabled}
                      onCheckedChange={(checked) =>
                        void saveConfig({ advancedModeEnabled: checked })
                      }
                    />
                  </CardContent>
                </Card>

                {config.advancedModeEnabled && (
                  <div className="m-stagger space-y-4 [--m-step:70ms] [--m-y:26px]">
              {/* 1. Dry-Run & 8-State Simulator + Manual Backend Control */}
              <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                <Card>
                  <CardHeader>
                    <div className="flex items-center justify-between">
                      <CardTitle className="flex items-center gap-2">
                        <Server className="m-icon m-icon-pop h-4 w-4 text-sky-400" />
                        {dict.settings.advManualBackendTitle}
                      </CardTitle>
                      <Badge
                        key={String(backendStatus.running)}
                        variant={backendStatus.running ? "success" : "secondary"}
                        className="m-enter-pop shrink-0 whitespace-nowrap"
                      >
                        {backendStatus.running
                          ? dict.settings.backendRunning
                          : dict.settings.backendStopped}
                      </Badge>
                    </div>
                    <CardDescription>{dict.settings.dryRunDesc}</CardDescription>
                  </CardHeader>
                  <CardContent className="space-y-4">
                    <div className="flex items-center justify-between gap-3 rounded-xl bg-white/5 px-3 py-2.5">
                      <Label>{dict.settings.dryRunLabel}</Label>
                      <Switch
                        checked={config.dryRunMode}
                        onCheckedChange={(checked) =>
                          void saveConfig({ dryRunMode: checked })
                        }
                      />
                    </div>
                    <div className="flex flex-wrap gap-2">
                      <Button
                        size="sm"
                        disabled={backendStatus.running}
                        onClick={async () => {
                          try {
                            const status = await launcherApi.startBackendManual();
                            onBackendStatusChange?.(status);
                            onNotify("success", dict.notices.serverStarted);
                          } catch (err) {
                            onNotify(
                              "error",
                              describeError(err, dict)
                            );
                          }
                        }}
                      >
                        <Play className="m-icon m-icon-go h-3.5 w-3.5" />
                        {dict.settings.startBackend}
                      </Button>
                      <Button
                        size="sm"
                        variant="destructive"
                        disabled={!backendStatus.running}
                        onClick={async () => {
                          try {
                            const status = await launcherApi.stopBackendManual();
                            onBackendStatusChange?.(status);
                            onNotify("info", dict.notices.serverStopped);
                          } catch (err) {
                            onNotify(
                              "error",
                              describeError(err, dict)
                            );
                          }
                        }}
                      >
                        <Square className="m-icon m-icon-pop h-3.5 w-3.5" />
                        {dict.settings.stopBackend}
                      </Button>
                    </div>
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>{dict.settings.advSimulatorTitle}</CardTitle>
                    <CardDescription>
                      Active state: <span className="font-mono text-sky-300">{launcherState}</span>
                    </CardDescription>
                  </CardHeader>
                  <CardContent className="flex flex-wrap gap-1.5">
                    {ALL_STATES.map((st) => (
                      <Button
                        key={st}
                        size="sm"
                        variant={launcherState === st ? "default" : "outline"}
                        onClick={() => void launcherApi.simulateLauncherState(st)}
                        className="font-mono text-[11px]"
                      >
                        {st}
                      </Button>
                    ))}
                  </CardContent>
                </Card>
              </div>

              {/* 2. Ports, Import Game & Quick Open Folders */}
              <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                <Card>
                  <CardHeader>
                    <CardTitle>{dict.settings.advPortsTitle}</CardTitle>
                  </CardHeader>
                  <CardContent className="space-y-3">
                    <div className="grid grid-cols-2 gap-2.5">
                      <div className="space-y-1">
                        <Label>{dict.settings.httpPort}</Label>
                        <Input
                          value={httpPort}
                          onChange={(e) => setHttpPort(e.target.value)}
                        />
                      </div>
                      <div className="space-y-1">
                        <Label>{dict.settings.tcpPort}</Label>
                        <Input
                          value={tcpPort}
                          onChange={(e) => setTcpPort(e.target.value)}
                        />
                      </div>
                    </div>
                    <p className="text-xs text-zinc-400">
                      {dict.settings.portsHint}
                      {backendStatus.running &&
                        ` ${fill(dict.settings.portsRunning, {
                          http: String(backendStatus.httpPort),
                          tcp: String(backendStatus.tcpPort),
                        })}`}
                    </p>
                    <Button size="sm" onClick={() => void handleApplyPorts()}>
                      {dict.settings.applyPorts}
                    </Button>
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>{dict.settings.advImportTitle}</CardTitle>
                  </CardHeader>
                  <CardContent className="space-y-2.5">
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleImportGameFolder()}
                    >
                      <HardDrive className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      {dict.settings.importDirBtn}
                    </Button>
                    {importReport && (
                      <div
                        key={importReport.message}
                        className={cn(
                          "m-enter rounded-lg border px-2.5 py-2 text-[11px]",
                          importReport.valid
                            ? "border-emerald-400/30 bg-emerald-500/10 text-emerald-200"
                            : "border-rose-400/30 bg-rose-500/10 text-rose-200"
                        )}
                      >
                        {importReport.valid
                          ? dict.notices.filesOk
                          : dict.notices.filesMissing}
                      </div>
                    )}
                  </CardContent>
                </Card>

                <Card className="lg:col-span-2">
                  <CardHeader>
                    <CardTitle>{dict.settings.advFoldersTitle}</CardTitle>
                  </CardHeader>
                  <CardContent className="grid grid-cols-2 gap-2 lg:grid-cols-4">
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleOpenDir("game")}
                    >
                      <FolderOpen className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      {dict.settings.openGameDir}
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleOpenDir("backend")}
                    >
                      <FolderOpen className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      {dict.settings.openBackendDir}
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleOpenDir("saves")}
                    >
                      <FolderOpen className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      {dict.settings.openSavesDir}
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleOpenDir("logs")}
                    >
                      <FolderOpen className="m-icon m-icon-tilt h-3.5 w-3.5" />
                      {dict.settings.openLogsDir}
                    </Button>
                  </CardContent>
                </Card>
              </div>

              {/* 3. Backend Binary Versions & Backup/Restore */}
              <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                <Card>
                  <CardHeader className="flex flex-row items-center justify-between space-y-0">
                    <CardTitle>{dict.settings.advBinariesTitle}</CardTitle>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => void loadAdvancedData()}
                    >
                      <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
                    </Button>
                  </CardHeader>
                  <CardContent className="m-stagger space-y-2 [--m-x:-16px] [--m-y:0px]">
                    {binaries.map((bin) => (
                      <div
                        key={bin.path}
                        className="flex items-center justify-between gap-2 rounded-xl border border-white/10 bg-white/5 px-3 py-2 text-xs"
                      >
                        <div className="min-w-0">
                          <p className="truncate font-semibold text-white">
                            {bin.name}
                          </p>
                          <p className="font-mono text-[11px] text-slate-400">
                            SHA256 {bin.sha256Short} ·{" "}
                            {new Date(bin.modifiedAt).toLocaleDateString()}
                          </p>
                        </div>
                        <Button
                          size="sm"
                          variant={bin.isSelected ? "secondary" : "outline"}
                          disabled={bin.isSelected || updatesBusy}
                          onClick={async () => {
                            try {
                              await launcherApi.selectBackendBinary(bin.path);
                              await onBackendSwitched();
                              await loadAdvancedData();
                              onNotify("success", fill(dict.notices.selected, { name: bin.name }));
                            } catch (err) {
                              onNotify("error", describeError(err, dict));
                            }
                          }}
                        >
                          {bin.isSelected ? (
                            <>
                              <CheckCircle2 className="h-3.5 w-3.5" />
                              {dict.common.selected}
                            </>
                          ) : (
                            dict.common.select
                          )}
                        </Button>
                      </div>
                    ))}
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader className="flex flex-row flex-wrap items-center justify-between gap-2 space-y-0">
                    <CardTitle>{dict.settings.advBackupsTitle}</CardTitle>
                    <div className="flex flex-wrap items-center gap-2">
                      <Button size="sm" variant="outline" onClick={onOpenImportSave}>
                        <FileUp className="m-icon m-icon-rise h-3.5 w-3.5" />
                        {dict.accounts.importButton}
                      </Button>
                      <Button size="sm" onClick={() => void handleCreateManualBackup()}>
                        <Archive className="m-icon m-icon-drop h-3.5 w-3.5" />
                        {dict.settings.createManualBackup}
                      </Button>
                    </div>
                  </CardHeader>
                  <CardContent className="m-stagger space-y-2 [--m-x:-16px] [--m-y:0px]">
                    {backups.length === 0 ? (
                      <p className="text-xs text-slate-400">{dict.settings.noBackups}</p>
                    ) : (
                      backups.slice(0, 6).map((bk) => (
                        <div
                          key={bk.id}
                          className="flex items-center justify-between gap-2 rounded-xl border border-white/10 bg-white/5 px-3 py-2 text-xs"
                        >
                          <div className="min-w-0">
                            <p className="truncate font-semibold text-white">
                              {bk.profileName}
                            </p>
                            <p className="truncate font-mono text-[10px] text-slate-400">
                              {bk.fileName} ({bk.sizeBytes} B)
                            </p>
                          </div>
                          <Button
                            size="sm"
                            variant="outline"
                            disabled={
                              mutableProfiles.length === 0 ||
                              backendStatus.running ||
                              launcherState === "playing" ||
                              launcherState === "starting_backend"
                            }
                            onClick={() => {
                              setRestoreTarget(bk);
                              // Match the backup's original profile only if it still exists;
                              // otherwise require explicit user choice rather than pre-selecting another save.
                              const preferred =
                                mutableProfiles.find((p) => p.id === bk.profileId)
                                  ?.id ?? "";
                              setRestoreProfileId(preferred);
                            }}
                          >
                            <RotateCcw className="m-icon m-icon-spin h-3.5 w-3.5" />
                            {dict.settings.restoreBackup}
                          </Button>
                        </div>
                      ))
                    )}
                  </CardContent>
                </Card>
              </div>

              {/* 4. TUF Channel URLs (+ Hidden Dev-Only SHA-256 Toggle) */}
              <Card>
                <CardHeader>
                  <CardTitle>{dict.updater.channelsTitle}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-3">
                  <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
                    <div className="space-y-1">
                      <Label>{dict.updater.gameChannelLabel}</Label>
                      <Input
                        key={config.gameChannelUrl ?? ""}
                        defaultValue={config.gameChannelUrl ?? ""}
                        onBlur={(e) => {
                          if (e.target.value !== (config.gameChannelUrl ?? "")) {
                            void saveConfig({
                              gameChannelUrl: e.target.value,
                            });
                          }
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") e.currentTarget.blur();
                        }}
                        className="font-mono text-xs"
                      />
                    </div>
                    <div className="space-y-1">
                      <Label>{dict.updater.backendChannelLabel}</Label>
                      <Input
                        key={config.backendChannelUrl ?? ""}
                        defaultValue={config.backendChannelUrl ?? ""}
                        onBlur={(e) => {
                          if (e.target.value !== (config.backendChannelUrl ?? "")) {
                            void saveConfig({
                              backendChannelUrl: e.target.value,
                            });
                          }
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") e.currentTarget.blur();
                        }}
                        className="font-mono text-xs"
                      />
                    </div>
                    <div className="space-y-1">
                      <Label>{dict.updater.launcherChannelLabel}</Label>
                      <Input
                        key={config.launcherChannelUrl ?? ""}
                        defaultValue={config.launcherChannelUrl ?? ""}
                        onBlur={(e) => {
                          if (e.target.value !== (config.launcherChannelUrl ?? "")) {
                            void saveConfig({
                              launcherChannelUrl: e.target.value,
                            });
                          }
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") e.currentTarget.blur();
                        }}
                        className="font-mono text-xs"
                      />
                    </div>
                  </div>
                  {shaPolicy.toggleVisible && (
                    <div className="flex items-center justify-between rounded-xl border border-rose-400/30 bg-rose-500/10 px-3 py-2.5">
                      <div>
                        <p className="text-xs font-semibold text-rose-200">
                          {dict.updater.devShaBypassTitle}
                        </p>
                        <p className="text-[11px] text-rose-200/75">
                          {dict.updater.devShaBypassDesc}
                        </p>
                      </div>
                      <Switch
                        checked={Boolean(config.devDisableSha256)}
                        onCheckedChange={(checked) =>
                          void saveConfig({
                            devDisableSha256: checked,
                          })
                        }
                      />
                    </div>
                  )}
                </CardContent>
              </Card>

              {/* 5. Realtime Backend Console & Logs */}
              <Card>
                <CardHeader className="flex flex-row flex-wrap items-center justify-between gap-2 space-y-0">
                  <CardTitle className="flex items-center gap-2">
                    <Terminal className="h-4 w-4 text-sky-400" />
                    {dict.settings.advConsoleTitle}
                  </CardTitle>
                  <div className="flex flex-wrap items-center gap-1.5">
                    {(["ALL", "INFO", "WARN", "ERROR"] as const).map((lvl) => (
                      <Button
                        key={lvl}
                        size="sm"
                        variant={logFilter === lvl ? "default" : "ghost"}
                        onClick={() => setLogFilter(lvl)}
                        className="h-7 px-2.5 text-[11px]"
                      >
                        {lvl}
                      </Button>
                    ))}
                    <Button
                      size="sm"
                      variant="outline"
                      className="h-7"
                      onClick={() => void handleCopyLogs()}
                    >
                      <Copy className="m-icon m-icon-tilt h-3 w-3" />
                      {dict.settings.copyLogs}
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      className="h-7"
                      onClick={() => void handleExportLogs()}
                    >
                      <Download className="m-icon m-icon-drop h-3 w-3" />
                      {dict.settings.exportLogs}
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      className="h-7"
                      onClick={() => void launcherApi.clearLogs()}
                    >
                      <Trash2 className="m-icon m-icon-tilt h-3 w-3" />
                      {dict.settings.clearLogs}
                    </Button>
                  </div>
                </CardHeader>
                <CardContent>
                  <LogConsole logs={logs} filter={logFilter} emptyText={dict.settings.noLogs} />
                </CardContent>
              </Card>
                  </div>
                )}
              </div>
            )}
            </div>
          </div>
        </div>
      </div>

      {/* Restore Confirmation Dialog */}
      <Dialog
        open={Boolean(restoreTarget)}
        onOpenChange={(open) => {
          if (!open) setRestoreTarget(null);
        }}
      >
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>{dict.settings.restoreConfirmTitle}</DialogTitle>
            <DialogDescription>{dict.settings.restoreConfirmDesc}</DialogDescription>
          </DialogHeader>
          <div className="space-y-2">
            {restoreTarget && (
              <p className="rounded-lg border border-amber-400/20 bg-amber-500/10 px-2.5 py-2 text-[11px] text-amber-200">
                {fill(dict.settings.restoreFrom, { name: restoreTarget.profileName })}
                {restoreInto &&
                  ` ${fill(dict.settings.restoreInto, {
                    name: restoreInto.displayName,
                    uid: String(restoreInto.uid),
                  })}`}
              </p>
            )}
            <Label>{dict.settings.restoreTargetLabel}</Label>
            <Select value={restoreProfileId} onValueChange={setRestoreProfileId}>
              <SelectTrigger>
                <SelectValue placeholder={dict.settings.restorePick} />
              </SelectTrigger>
              <SelectContent>
                {mutableProfiles.map((p) => (
                  <SelectItem key={p.id} value={p.id}>
                    {p.displayName} (UID {p.uid})
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setRestoreTarget(null)}>
              {dict.accounts.cancel}
            </Button>
            <Button
              variant="destructive"
              disabled={
                !restoreProfileId ||
                backendStatus.running ||
                launcherState === "playing" ||
                launcherState === "starting_backend"
              }
              onClick={() => void handleConfirmRestore()}
            >
              {dict.settings.restoreBackup}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
