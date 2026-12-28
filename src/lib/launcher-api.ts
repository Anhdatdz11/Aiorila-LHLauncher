import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type LauncherState =
  | "not_installed"
  | "downloading"
  | "installing"
  | "update_available"
  | "ready"
  | "starting_backend"
  | "playing"
  | "corrupted";

export type PlayBehavior = "minimize_to_tray" | "minimize_window" | "keep_open";
export type UiLanguage = "vi" | "en";
export type BackgroundMode = "default_key_art" | "gradient_fallback" | "custom_image";
export type SaveStatus = "healthy" | "empty" | "missing" | "protected";
export type LogLevel = "INFO" | "WARN" | "ERROR";
export type DirectoryKind = "game" | "backend" | "saves" | "logs";

export interface LaunchAuthContext {
  profileId: string;
  displayName: string;
  autoLogin: boolean;
}

export interface StateChangedPayload {
  previousState: LauncherState;
  state: LauncherState;
  reason: string | null;
  timestamp: string;
}

export interface ProgressPayload {
  state: LauncherState;
  stepIndex: number | null;
  totalSteps: number | null;
  stepLabel: string;
  percent: number;
  speedMbps: number | null;
  etaSeconds: number | null;
}

export interface LogLinePayload {
  id: number;
  timestamp: string;
  level: LogLevel;
  source: string;
  message: string;
}

export interface LauncherConfig {
  gameDir: string;
  backendBinaryPath: string;
  /** A server program the player picked; it runs instead of the installed one. */
  customBackendPath?: string | null;
  backendDir: string;
  localplayDir?: string;
  catalogDir?: string;
  httpPort: number;
  tcpPort: number;
  brokerPort?: number;
  playBehavior: PlayBehavior;
  /** Missing in configurations written before 1.1.1. */
  lowMemoryMode?: boolean;
  language: UiLanguage;
  autoCheckBackendUpdates: boolean;
  backgroundMode: BackgroundMode;
  customBackgroundPath: string | null;
  advancedModeEnabled: boolean;
  dryRunMode: boolean;
  activeProfileId: string | null;
  autoLogin: boolean;
  installRoot?: string | null;
  firstRunCompleted?: boolean;
  launcherChannelUrl?: string;
  gameChannelUrl?: string;
  backendChannelUrl?: string;
  downloadSpeedLimitMbps?: number;
  downloadConcurrency?: number;
  pinnedBackendVersion?: string | null;
  pinnedGameVersion?: string | null;
  devDisableSha256?: boolean;
}

export type UpdatePhase =
  | "idle"
  | "checking"
  | "downloading"
  | "verifying"
  | "applying"
  | "paused"
  | "ready"
  | "error";

export interface UpdateProgressPayload {
  phase: UpdatePhase;
  filesDone: number;
  totalFiles: number;
  bytesDone: number;
  totalBytes: number;
  percent: number;
  speedMbps: number;
  etaSeconds: number | null;
  currentFile: string | null;
  paused: boolean;
}

export interface GameUpdateCheckResult {
  installedVersion: string | null;
  latestVersion: string;
  updateAvailable: boolean;
  deltaFileCount: number;
  deltaBytes: number;
  totalManifestFiles: number;
  releaseNotes: string | null;
  manifestUrl: string;
}

export interface GameUpdateOutcome {
  version: string;
  appliedFiles: number;
  downloadedBytes: number;
  mode: "fast_size_and_exists" | "full_sha256";
  message: string;
}

/** One short line per change, in both interface languages. */
export interface Changelog {
  vi: string[];
  en: string[];
}

export interface LauncherUpdateInfo {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  releaseNotes: string | null;
  channelManifest?: { changelog?: Changelog | null } | null;
  totalBytes: number;
  channelPublished?: boolean;
}

export interface ShaPolicyStatus {
  devBypassCompiled: boolean;
  toggleVisible: boolean;
  sha256Enforced: boolean;
}

export interface VersionSummary {
  launcherVersion: string;
  gameVersion: string | null;
  backendVersion: string | null;
}

export interface BackendUpdateCheckResult {
  installedVersion: string | null;
  installedSha256: string | null;
  latestVersion: string;
  updateAvailable: boolean;
  binaryExists: boolean;
  filename: string;
  size: number;
  sha256: string;
  releaseNotes: string | null;
  changelog?: Changelog | null;
  publishedAt?: string | null;
  installedRevoked?: boolean;
  channelPublished?: boolean;
}

export interface UpdateOverview {
  launcher: LauncherUpdateInfo | null;
  backend: BackendUpdateCheckResult | null;
  pinnedBackendVersion: string | null;
  installedChangelog: Changelog | null;
  offline: boolean;
  signatureError: string | null;
}

export interface BackendUpdatePrompt {
  update: BackendUpdateCheckResult | null;
  signatureError: string | null;
}

export interface VersionInfo {
  version: string;
  publishedAt: string | null;
  changelog: Changelog | null;
  size: number;
  installed: boolean;
  latest: boolean;
  onDisk: boolean;
  revoked: boolean;
  /** Neither on this PC nor on the server any more. */
  retired?: boolean;
}

export interface VersionList {
  pinned: string | null;
  /** Path of the server program the player picked, when it is used instead of these. */
  customPath?: string | null;
  versions: VersionInfo[];
  offline: boolean;
}

export interface SaveSwitchPlan {
  profileId: string;
  profileName: string;
  status: "compatible" | "downgrade" | "blocked";
  backup: SaveBackupInfo | null;
}

export interface BackendSwitchPlan {
  version: string;
  onDisk: boolean;
  downloadBytes: number;
  saves: SaveSwitchPlan[];
}

export interface GameSwitchPlan {
  version: string;
  fileCount: number;
  downloadBytes: number;
}

export interface BackendUpdateOutcome {
  version: string;
  binaryPath: string;
  sha256: string;
  downloaded: boolean;
  message: string;
}

export interface AccountProfile {
  id: string;
  uid: number;
  displayName: string;
  avatarId: string;
  saveStatus: SaveStatus;
  savePath: string;
  lastPlayed: string | null;
  createdAt: string;
  isProtected: boolean;
  protectionTag: string | null;
  playerLabel?: number | null;
  sdkUid?: string | null;
  accountType?: number | null;
  schemaVersion?: number | null;
}

export type CreateSaveMode =
  | { mode: "new_save" }
  | { mode: "clone_save"; sourceProfileId: string };

export interface CreateProfileRequest {
  displayName: string;
  avatarId: string;
  saveMode: CreateSaveMode;
}

export interface ImportSaveRequest {
  sourcePath: string;
  displayName: string;
  avatarId: string;
}

export type SmartRepairOutcome =
  | "already_valid"
  | "auto_selected"
  | "needs_selection"
  | "not_found";

export interface ClientCandidate {
  path: string;
  score: number;
  fromHint: boolean;
  isNativeStageClient: boolean;
  modifiedEpochSecs: number;
  modifiedAt: string;
  reason: string;
}

export interface SmartRepairReport {
  outcome: SmartRepairOutcome;
  selectedPath: string | null;
  candidates: ClientCandidate[];
  message: string;
}

export interface SaveBackupInfo {
  id: string;
  profileId: string;
  profileName: string;
  fileName: string;
  filePath: string;
  sizeBytes: number;
  createdAt: string;
}

export interface BackendStatus {
  running: boolean;
  dryRun: boolean;
  pid: number | null;
  httpPort: number;
  tcpPort: number;
  binaryPath: string;
  lastLaunchContext: LaunchAuthContext | null;
  activeProfileId?: string | null;
  autoLogin?: boolean | null;
}

export interface BackendBinaryInfo {
  name: string;
  path: string;
  sha256Short: string;
  sha256Full: string;
  sizeBytes: number;
  modifiedAt: string;
  isSelected: boolean;
}

export interface GameImportValidation {
  valid: boolean;
  path: string;
  detectedExecutable: string | null;
  missingItems: string[];
  message: string;
}

export interface InstallLayoutSummary {
  root: string;
  version: string;
  exeName: string;
  versionDir: string;
  everythingToolsDir: string;
  cacheDir: string;
  logsDir: string;
  backendDir: string;
  savesDir: string;
  gamesDir: string;
  defaultGameDir: string;
  suggestedDriveFreeBytes?: number | null;
}

export interface InitializeInstallRootResult {
  config: LauncherConfig;
  pathValid: boolean;
  layout: InstallLayoutSummary;
}

export type DiscoveryStage =
  | "checking_existing_everything"
  | "downloading_everything"
  | "indexing"
  | "querying"
  | "scanning_fallback"
  | "verifying"
  | "complete"
  | "needs_selection"
  | "not_found"
  | "needs_tool"
  | "tool_failed"
  | "cancelled";

export interface DiscoveryProgressPayload {
  stage: DiscoveryStage;
  message: string;
  percent: number | null;
  usingExistingEverything: boolean;
  selectedPath: string | null;
  candidates: ClientCandidate[];
}

export type FeedbackCategory =
  | "bug"
  | "crash"
  | "performance"
  | "gameplay"
  | "suggestion"
  | "other";

export interface FeedbackVersions {
  launcherVersion: string;
  gameVersion: string;
  backendVersion: string;
  releaseChannel: string;
  uiLanguage: string;
}

export interface FeedbackSystemInfo {
  osFamily: string;
  osArch: string;
  osVersion: string;
  cpuLogicalCores: number;
  memoryTotalMb: number | null;
  memoryAvailableMb: number | null;
  dryRunMode: boolean;
}

export interface FeedbackDiagnosticPreview {
  versions: FeedbackVersions;
  launcherLog: string | null;
  launcherLogBytes: number;
  backendLog: string | null;
  backendLogBytes: number;
  systemInfo: FeedbackSystemInfo | null;
}

export interface FeedbackAttachmentInput {
  base64Data: string;
}

export interface FeedbackSubmitRequest {
  submissionId: string;
  category: FeedbackCategory;
  title: string;
  description: string;
  stepsToReproduce: string | null;
  expectedResult: string | null;
  attachments: FeedbackAttachmentInput[];
  includeLauncherLog: boolean;
  includeBackendLog: boolean;
  includeSystemInfo: boolean;
  previousFeedbackId?: string | null;
}

export type ReportState =
  | "received"
  | "confirmed"
  | "fixed_here"
  | "update_needed"
  | "need_info"
  | "not_a_bug";

export type FixedComponent = "launcher" | "backend" | "game";

export interface FixedIn {
  component: FixedComponent;
  version: string;
}

export interface LocalizedText {
  vi: string;
  en: string;
}

export interface MyReport {
  feedbackId: string;
  title: string;
  description: string;
  category: FeedbackCategory | null;
  submittedAt: string;
  launcherVersion: string | null;
  backendVersion: string | null;
  previousFeedbackId: string | null;
  state: ReportState;
  issueTitle: LocalizedText | null;
  issueDescription: LocalizedText | null;
  fixedIn: FixedIn | null;
}

export interface KnownIssue {
  id: string;
  title: LocalizedText;
  description: LocalizedText;
  state: ReportState;
  fixedIn: FixedIn | null;
  /** This player reported it too. */
  mine: boolean;
}

export interface KnownIssues {
  issues: KnownIssue[];
  offline: boolean;
  signatureError: boolean;
}

export interface MyReports {
  reports: MyReport[];
  offline: boolean;
  signatureError: boolean;
}

export interface ModInfo {
  id: string;
  name: string;
  version: string;
  author: string;
  description: string;
  size: number;
  enabled: boolean;
  /** False when the installed game does not have the files this mod replaces. */
  compatible: boolean;
  /** Names of enabled mods that replace the same files. */
  conflicts: string[];
}

export interface FeedbackSubmitResult {
  feedbackId: string;
  submissionId: string;
  storageStatus: string;
  dispatchStatus: string;
  issueCreated: boolean;
  issueUrl: string | null;
  deduplicated: boolean;
  retryable: boolean;
  message: string;
}

export interface FeedbackUploadProgressPayload {
  submissionId: string;
  phase: string;
  bytesSent: number;
  totalBytes: number;
  percent: number;
}

export interface LauncherSnapshot {
  state: LauncherState;
  progress: ProgressPayload | null;
  config: LauncherConfig;
  profiles: AccountProfile[];
  backendStatus: BackendStatus;
  logs: LogLinePayload[];
  versions?: VersionSummary;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function safeInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    return browserMockInvoke<T>(cmd, args);
  }
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    // The player sees a plain sentence, so the exact text goes to the launcher log.
    void invoke("log_ui_error", { command: cmd, message: String(err) }).catch(() => undefined);
    throw err;
  }
}

export const launcherApi = {
  getSnapshot: () => safeInvoke<LauncherSnapshot>("get_launcher_snapshot"),
  triggerPrimaryAction: () => safeInvoke<LaunchAuthContext | null>("trigger_primary_action"),
  stopGameSession: () => safeInvoke<void>("stop_game_session"),
  stopGameAndQuit: () => safeInvoke<void>("stop_game_and_quit"),
  verifyGameFiles: () => safeInvoke<GameImportValidation>("verify_game_files"),
  smartRepairGameClient: () => safeInvoke<SmartRepairReport>("smart_repair_game_client"),
  applyRepairedGameDir: (path: string) =>
    safeInvoke<LauncherConfig>("apply_repaired_game_dir", { path }),
  getInstallLayoutPreview: (rootPath?: string | null) =>
    safeInvoke<InstallLayoutSummary>("get_install_layout_preview", {
      rootPath: rootPath ?? null,
    }),
  initializeInstallRoot: (rootPath: string) =>
    safeInvoke<InitializeInstallRootResult>("initialize_install_root", { rootPath }),
  checkGamePathHealth: () =>
    safeInvoke<GameImportValidation>("check_game_path_health"),
  startAutoPathDiscovery: (allowDownload: boolean) =>
    safeInvoke<void>("start_auto_path_discovery", { allowDownload }),
  cancelPathDiscovery: () => safeInvoke<void>("cancel_path_discovery"),
  submitManualGamePath: (path: string) =>
    safeInvoke<LauncherConfig>("submit_manual_game_path", { path }),
  simulateLauncherState: (targetState: LauncherState) =>
    safeInvoke<LauncherState>("simulate_launcher_state", { targetState }),

  listProfiles: () => safeInvoke<AccountProfile[]>("list_profiles"),
  createProfile: (request: CreateProfileRequest) =>
    safeInvoke<AccountProfile>("create_profile", { request }),
  importProfileSave: (request: ImportSaveRequest) =>
    safeInvoke<AccountProfile>("import_profile_save", { request }),
  renameProfile: (profileId: string, newDisplayName: string) =>
    safeInvoke<AccountProfile>("rename_profile", { profileId, newDisplayName }),
  deleteProfile: (profileId: string) =>
    safeInvoke<void>("delete_profile", { profileId }),
  setActiveProfile: (profileId: string) =>
    safeInvoke<LauncherConfig>("set_active_profile", { profileId }),
  setAutoLogin: (autoLogin: boolean) =>
    safeInvoke<LauncherConfig>("set_auto_login", { autoLogin }),
  backupProfileSave: (profileId: string) =>
    safeInvoke<SaveBackupInfo>("backup_profile_save", { profileId }),
  listSaveBackups: (profileId?: string) =>
    safeInvoke<SaveBackupInfo[]>("list_save_backups", { profileId: profileId ?? null }),
  restoreSaveBackup: (profileId: string, backupId: string) =>
    safeInvoke<AccountProfile>("restore_save_backup", { profileId, backupId }),

  getConfig: () => safeInvoke<LauncherConfig>("get_config"),
  updateConfig: (config: Partial<LauncherConfig>) =>
    safeInvoke<LauncherConfig>("update_config", { config }),
  getShaPolicyStatus: () => safeInvoke<ShaPolicyStatus>("get_sha_policy_status"),
  checkGameUpdate: () => safeInvoke<GameUpdateCheckResult>("check_game_update"),
  startGameUpdate: (mode: "update" | "verify_repair") =>
    safeInvoke<GameUpdateOutcome>("start_game_update", { mode }),
  pauseGameUpdate: () => safeInvoke<void>("pause_game_update"),
  resumeGameUpdate: () => safeInvoke<void>("resume_game_update"),
  cancelGameUpdate: () => safeInvoke<void>("cancel_game_update"),
  moveInstallDirectory: (destinationDir: string) =>
    safeInvoke<LauncherConfig>("move_install_directory", { destinationDir }),
  checkLauncherUpdate: () => safeInvoke<LauncherUpdateInfo>("check_launcher_update"),
  applyLauncherUpdate: () => safeInvoke<void>("apply_launcher_update"),
  checkBackendUpdate: () => safeInvoke<BackendUpdateCheckResult>("check_backend_update"),
  updateBackendNow: () => safeInvoke<BackendUpdateOutcome>("update_backend_now"),
  checkUpdates: (force: boolean) =>
    safeInvoke<UpdateOverview>("check_updates", { force }),
  getBackendUpdatePrompt: () =>
    safeInvoke<BackendUpdatePrompt>("get_backend_update_prompt"),
  skipBackendVersion: (version: string) =>
    safeInvoke<void>("skip_backend_version", { version }),
  listBackendVersions: () =>
    safeInvoke<VersionList>("list_backend_versions"),
  planBackendSwitch: (version: string) =>
    safeInvoke<BackendSwitchPlan>("plan_backend_switch", { version }),
  switchBackendVersion: (version: string, acceptBlocked: boolean) =>
    safeInvoke<BackendUpdateOutcome>("switch_backend_version", {
      version,
      acceptBlocked,
    }),
  listGameVersions: () => safeInvoke<VersionList>("list_game_versions"),
  planGameSwitch: (version: string) =>
    safeInvoke<GameSwitchPlan>("plan_game_switch", { version }),
  switchGameVersion: (version: string) =>
    safeInvoke<GameUpdateOutcome>("switch_game_version", { version }),
  listMods: () => safeInvoke<ModInfo[]>("list_mods"),
  installMod: (path: string) => safeInvoke<ModInfo[]>("install_mod", { path }),
  setModEnabled: (id: string, enabled: boolean) =>
    safeInvoke<ModInfo[]>("set_mod_enabled", { id, enabled }),
  removeMod: (id: string) => safeInvoke<ModInfo[]>("remove_mod", { id }),
  readImageDataUrl: (path: string) =>
    safeInvoke<string>("read_image_data_url", { path }),

  startBackendManual: () => safeInvoke<BackendStatus>("start_backend_manual"),
  stopBackendManual: () => safeInvoke<BackendStatus>("stop_backend_manual"),
  getBackendStatus: () => safeInvoke<BackendStatus>("get_backend_status"),
  listBackendBinaries: () => safeInvoke<BackendBinaryInfo[]>("list_backend_binaries"),
  /** Checks a file before it is used as the server. */
  inspectBackendFile: (path: string) =>
    safeInvoke<BackendBinaryInfo>("inspect_backend_file", { path }),
  /** `null` goes back to the installed server. */
  selectBackendBinary: (binaryPath: string | null) =>
    safeInvoke<LauncherConfig>("select_backend_binary", { binaryPath }),
  importGameDirectory: (path: string) =>
    safeInvoke<GameImportValidation>("import_game_directory", { path }),
  openDirectory: (kind: DirectoryKind) =>
    safeInvoke<string>("open_directory", { kind }),
  openUninstaller: () => safeInvoke<void>("open_uninstaller"),
  reopenWindow: () => safeInvoke<void>("reopen_window"),
  takeCloseQuestion: () => safeInvoke<boolean>("take_close_question"),
  getLogs: () => safeInvoke<LogLinePayload[]>("get_logs"),
  clearLogs: () => safeInvoke<void>("clear_logs"),
  exportLogs: () => safeInvoke<string>("export_logs"),
  prepareFeedbackDiagnostics: (opts: {
    includeLauncherLog: boolean;
    includeBackendLog: boolean;
    includeSystemInfo: boolean;
  }) =>
    safeInvoke<FeedbackDiagnosticPreview>("prepare_feedback_diagnostics", {
      includeLauncherLog: opts.includeLauncherLog,
      includeBackendLog: opts.includeBackendLog,
      includeSystemInfo: opts.includeSystemInfo,
    }),
  submitBetaFeedback: (request: FeedbackSubmitRequest) =>
    safeInvoke<FeedbackSubmitResult>("submit_beta_feedback", { request }),
  cancelBetaFeedback: () => safeInvoke<void>("cancel_beta_feedback"),
  listKnownIssues: () => safeInvoke<KnownIssues>("list_known_issues"),
  listMyReports: () => safeInvoke<MyReports>("list_my_reports"),
  addFeedbackCode: (code: string) =>
    safeInvoke<MyReports>("add_feedback_code", { code }),
};

export async function subscribeLauncherEvents(handlers: {
  onStateChanged: (payload: StateChangedPayload) => void;
  onProgress: (payload: ProgressPayload) => void;
  onLogLine: (payload: LogLinePayload) => void;
  onUpdateProgress?: (payload: UpdateProgressPayload) => void;
  onLauncherUpdate?: (payload: LauncherUpdateInfo) => void;
  onDiscoveryProgress?: (payload: DiscoveryProgressPayload) => void;
  onFeedbackUploadProgress?: (payload: FeedbackUploadProgressPayload) => void;
  onCloseRequested?: () => void;
}): Promise<UnlistenFn[]> {
  if (!isTauriRuntime()) {
    return [];
  }
  const u1 = await listen<StateChangedPayload>("launcher://state-changed", (e) =>
    handlers.onStateChanged(e.payload)
  );
  const u2 = await listen<ProgressPayload>("launcher://progress", (e) =>
    handlers.onProgress(e.payload)
  );
  const u3 = await listen<LogLinePayload>("launcher://log-line", (e) =>
    handlers.onLogLine(e.payload)
  );
  const u4 = await listen<UpdateProgressPayload>("launcher://update-progress", (e) =>
    handlers.onUpdateProgress?.(e.payload)
  );
  const u5 = await listen<LauncherUpdateInfo>("launcher://self-update-available", (e) =>
    handlers.onLauncherUpdate?.(e.payload)
  );
  const u6 = await listen<DiscoveryProgressPayload>(
    "launcher://discovery-progress",
    (e) => handlers.onDiscoveryProgress?.(e.payload)
  );
  const u7 = await listen<FeedbackUploadProgressPayload>(
    "launcher://feedback-upload-progress",
    (e) => handlers.onFeedbackUploadProgress?.(e.payload)
  );
  const u8 = await listen("launcher://close-requested", () => handlers.onCloseRequested?.());
  return [u1, u2, u3, u4, u5, u6, u7, u8];
}

// Lightweight preview fallback when inspecting via plain browser (`npm run dev`)
const mockConfig: LauncherConfig = {
  gameDir: "C:\\Aiorila\\OverField-LH\\games\\OverField",
  backendBinaryPath: "C:\\Aiorila\\OverField-LH\\Backend\\lh-server.exe",
  backendDir: "C:\\Aiorila\\OverField-LH\\Backend",
  localplayDir: "",
  catalogDir: "C:\\Aiorila\\OverField-LH\\games\\OverField\\catalog",
  httpPort: 18881,
  tcpPort: 11033,
  brokerPort: 18889,
  playBehavior: "minimize_window",
  lowMemoryMode: false,
  language: "vi",
  autoCheckBackendUpdates: true,
  backgroundMode: "default_key_art",
  customBackgroundPath: null,
  advancedModeEnabled: false,
  dryRunMode: true,
  activeProfileId: null,
  autoLogin: true,
  installRoot: "C:\\Aiorila\\OverField-LH",
  firstRunCompleted: true,
};

let mockState: LauncherState = "ready";
const mockProfiles: AccountProfile[] = [];

const MOCK_VERSIONS = [
  {
    version: "W5.0-BetaTest-1.1",
    publishedAt: "2026-12-21T00:00:00Z",
    size: 48_000_000,
    changelog: {
      vi: ["Sửa lỗi cửa hàng báo hết hàng sai", "Nhiệm vụ ngày làm mới đúng giờ"],
      en: ["Fixed the shop showing sold out by mistake", "Daily quests now reset on time"],
    },
  },
  {
    version: "W5.0-BetaTest-1.0",
    publishedAt: "2026-12-19T00:00:00Z",
    size: 47_000_000,
    changelog: { vi: ["Bản thử nghiệm đầu tiên"], en: ["First beta release"] },
  },
  {
    version: "W5.0-BetaTest-0.9",
    publishedAt: "2026-12-10T00:00:00Z",
    size: 46_000_000,
    changelog: null,
  },
];
let mockInstalled = MOCK_VERSIONS[1].version;
let mockPinned: string | null = null;
let mockAsked = false;
let mockGame = MOCK_VERSIONS[0].version;
const mockMod = (id: string, name: string, more: Partial<ModInfo> = {}): ModInfo => ({
  id,
  name,
  version: "0.1",
  author: "Aiorila",
  description: "Dịch chữ trong game sang tiếng Việt.",
  size: 12_100_000,
  enabled: false,
  compatible: true,
  conflicts: [],
  ...more,
});
let mockMods: ModInfo[] = [
  mockMod("viet-hoa", "Việt hoá OverField", { enabled: true }),
  mockMod("english", "English text", { conflicts: ["Việt hoá OverField"] }),
  mockMod("old-outfit", "Trang phục mùa đông", { compatible: false, description: "" }),
];

function mockBackendUpdate(): BackendUpdateCheckResult {
  const latest = MOCK_VERSIONS[0];
  return {
    installedVersion: mockInstalled,
    installedSha256: null,
    latestVersion: latest.version,
    updateAvailable: mockInstalled !== latest.version,
    binaryExists: true,
    filename: "lh-server.exe",
    size: latest.size,
    sha256: "",
    releaseNotes: null,
    changelog: latest.changelog,
    publishedAt: latest.publishedAt,
  };
}

function mockReport(
  n: number,
  title: string,
  state: ReportState,
  issueTitle: string | null,
  fixedIn: MyReport["fixedIn"] = null
): MyReport {
  return {
    feedbackId: `fb-2026122${n}-080000-00000000000${n}`,
    title,
    description: "vào shop bấm mua thì nó báo hết hàng hoài luôn, thoát ra vào lại vẫn vậy",
    category: "bug",
    submittedAt: `2026-12-2${n}T08:00:00Z`,
    launcherVersion: "1.0.0",
    backendVersion: "W5.0-BetaTest-1.0",
    previousFeedbackId: null,
    state,
    issueTitle: issueTitle ? { vi: issueTitle, en: issueTitle } : null,
    issueDescription: issueTitle
      ? { vi: "Diễn giải của tác giả về lỗi này.", en: "The author's explanation of this issue." }
      : null,
    fixedIn,
  };
}

let mockReports: MyReport[] = [
  mockReport(1, "shop bị gì á", "update_needed", "Cửa hàng báo hết hàng sai", {
    component: "backend",
    version: "W5.0-BetaTest-1.1",
  }),
  mockReport(0, "lỗi đăng nhập", "received", null),
  mockReport(2, "launcher tự tắt", "fixed_here", "Launcher thoát khi đổi thư mục", {
    component: "launcher",
    version: "1.2.1",
  }),
  mockReport(3, "không thấy nhân vật", "need_info", "Danh sách nhân vật trống"),
];

async function browserMockInvoke<T>(
  cmd: string,
  args?: Record<string, unknown>
): Promise<T> {
  switch (cmd) {
    case "get_launcher_snapshot":
      return {
        state: mockState,
        progress: null,
        config: { ...mockConfig },
        profiles: [...mockProfiles],
        backendStatus: {
          running: false,
          dryRun: mockConfig.dryRunMode,
          pid: null,
          httpPort: mockConfig.httpPort,
          tcpPort: mockConfig.tcpPort,
          binaryPath: mockConfig.backendBinaryPath,
          lastLaunchContext: null,
        },
        logs: [
          {
            id: 1,
            timestamp: "14:00:00.000",
            level: "INFO",
            source: "preview",
            message: "Browser preview mock active (run via `cargo tauri dev` for full Rust backend).",
          },
        ],
      } as T;
    case "set_active_profile":
      mockConfig.activeProfileId = String(args?.profileId ?? "");
      return { ...mockConfig } as T;
    case "set_auto_login":
      mockConfig.autoLogin = Boolean(args?.autoLogin);
      return { ...mockConfig } as T;
    case "simulate_launcher_state":
      mockState = (args?.targetState as LauncherState) ?? "ready";
      return mockState as T;
    case "update_config":
      Object.assign(mockConfig, args?.config ?? {});
      return { ...mockConfig } as T;
    case "get_config":
      return { ...mockConfig } as T;
    case "create_profile": {
      const { displayName, avatarId } = args?.request as CreateProfileRequest;
      const profile: AccountProfile = {
        id: `preview-${mockProfiles.length + 1}`,
        uid: 2_000_001 + mockProfiles.length,
        displayName,
        avatarId,
        saveStatus: "healthy",
        savePath: "",
        lastPlayed: null,
        createdAt: new Date().toISOString(),
        isProtected: false,
        protectionTag: null,
      };
      mockProfiles.push(profile);
      mockConfig.activeProfileId = profile.id;
      return profile as T;
    }
    case "get_backend_status":
      return {
        running: false,
        dryRun: true,
        pid: null,
        httpPort: mockConfig.httpPort,
        tcpPort: mockConfig.tcpPort,
        binaryPath: mockConfig.backendBinaryPath,
        lastLaunchContext: null,
      } as T;
    case "list_profiles":
      return [...mockProfiles] as T;
    case "smart_repair_game_client":
      mockState = "ready";
      return {
        outcome: "auto_selected",
        selectedPath: mockConfig.gameDir,
        candidates: [],
        message: `Smart Repair auto-selected client: ${mockConfig.gameDir}`,
      } as T;
    case "apply_repaired_game_dir":
      mockConfig.gameDir = String(args?.path ?? mockConfig.gameDir);
      mockState = "ready";
      return { ...mockConfig } as T;
    case "get_install_layout_preview": {
      const root = String(args?.rootPath ?? mockConfig.installRoot ?? "C:\\Aiorila\\OverField-LH");
      return {
        root,
        version: "1.2.1",
        exeName: "AiorilaLH.exe",
        versionDir: `${root}\\1.2.1`,
        everythingToolsDir: `${root}\\1.2.1\\tools\\everything`,
        cacheDir: `${root}\\Cache`,
        logsDir: `${root}\\Logs`,
        backendDir: `${root}\\Backend`,
        savesDir: `${root}\\Saves`,
        gamesDir: `${root}\\games`,
        defaultGameDir: `${root}\\games\\OverField`,
        suggestedDriveFreeBytes: 256 * 1024 * 1024 * 1024,
      } as T;
    }
    case "initialize_install_root": {
      const root = String(args?.rootPath ?? "C:\\Aiorila\\OverField-LH");
      mockConfig.installRoot = root;
      mockConfig.firstRunCompleted = true;
      return {
        config: { ...mockConfig },
        pathValid: true,
        layout: {
          root,
          version: "1.2.1",
          exeName: "AiorilaLH.exe",
          versionDir: `${root}\\1.2.1`,
          everythingToolsDir: `${root}\\1.2.1\\tools\\everything`,
          cacheDir: `${root}\\Cache`,
          logsDir: `${root}\\Logs`,
          backendDir: `${root}\\Backend`,
          savesDir: `${root}\\Saves`,
          gamesDir: `${root}\\games`,
          defaultGameDir: `${root}\\games\\OverField`,
        },
      } as T;
    }
    case "check_game_path_health":
      return {
        valid: true,
        path: mockConfig.gameDir,
        detectedExecutable: "launcher.exe",
        missingItems: [],
        message: "Verified OverField client signature",
      } as T;
    case "submit_manual_game_path":
      mockConfig.gameDir = String(args?.path ?? mockConfig.gameDir);
      mockState = "ready";
      return { ...mockConfig } as T;
    case "start_auto_path_discovery":
    case "cancel_path_discovery":
      return undefined as T;
    case "list_save_backups":
      return [] as T;
    case "get_sha_policy_status":
      return {
        devBypassCompiled: false,
        toggleVisible: false,
        sha256Enforced: true,
      } as T;
    case "check_game_update":
      return {
        installedVersion: "W5.0-BetaTest-1.0",
        latestVersion: "W5.0-BetaTest-1.0",
        updateAvailable: false,
        deltaFileCount: 0,
        deltaBytes: 0,
        totalManifestFiles: 0,
        releaseNotes: null,
        manifestUrl: "https://oflh-cdn.aiorila.xyz/W5.0-BetaTest-1.0/manifest.json",
      } as T;
    case "check_launcher_update":
      return {
        currentVersion: "1.2.1",
        latestVersion: "1.2.1",
        updateAvailable: false,
        releaseNotes: null,
        totalBytes: 0,
      } as T;
    case "check_backend_update":
      return mockBackendUpdate() as T;
    case "check_updates":
      return {
        launcher: null,
        backend: mockBackendUpdate(),
        pinnedBackendVersion: mockPinned,
        installedChangelog: MOCK_VERSIONS.find((v) => v.version === mockInstalled)?.changelog ?? null,
        offline: false,
        signatureError: null,
      } as T;
    case "get_backend_update_prompt": {
      const update = mockBackendUpdate();
      const ask = update.updateAvailable && !mockPinned && !mockAsked;
      mockAsked = true;
      return { update: ask ? update : null, signatureError: null } as T;
    }
    case "skip_backend_version":
      return undefined as T;
    case "update_backend_now":
      mockInstalled = MOCK_VERSIONS[0].version;
      mockPinned = null;
      return { version: mockInstalled, message: `Updated backend to ${mockInstalled}` } as T;
    case "inspect_backend_file":
      return {
        name: String(args?.path).split(/[\\/]/).pop() ?? "",
        path: String(args?.path),
        sha256Short: "2f6adba4a4f0",
        sha256Full: "2f6adba4a4f06c3a3f8aea46e32ba6816aecd5875c6e766ff29ab2389c64ac13",
        sizeBytes: 24_459_776,
        modifiedAt: new Date().toISOString(),
        isSelected: false,
      } as T;
    case "select_backend_binary":
      mockConfig.customBackendPath = (args?.binaryPath as string | null) ?? null;
      return { ...mockConfig } as T;
    case "list_backend_versions":
      return {
        pinned: mockPinned,
        customPath: mockConfig.customBackendPath ?? null,
        offline: false,
        versions: MOCK_VERSIONS.map((v, i) => ({
          ...v,
          installed: v.version === mockInstalled,
          latest: i === 0,
          onDisk: i < 2,
          revoked: false,
          retired: i === 2 && v.version !== mockInstalled,
        })),
      } as T;
    case "plan_backend_switch":
      return {
        version: String(args?.version),
        onDisk: args?.version !== MOCK_VERSIONS[0].version,
        downloadBytes: args?.version === MOCK_VERSIONS[0].version ? 48_000_000 : 0,
        saves: [
          { profileId: "a", profileName: "Aiorilaa", status: "compatible", backup: null },
          { profileId: "b", profileName: "Save phụ", status: "downgrade", backup: null },
          {
            profileId: "c",
            profileName: "Save thử nghiệm",
            status: "blocked",
            backup: { createdAt: "2026-12-18T09:00:00Z" },
          },
          { profileId: "d", profileName: "Save rất mới", status: "blocked", backup: null },
        ],
      } as T;
    case "switch_backend_version":
      mockInstalled = String(args?.version);
      mockPinned = mockInstalled === MOCK_VERSIONS[0].version ? null : mockInstalled;
      return { version: mockInstalled, message: `Switched to backend ${mockInstalled}` } as T;
    case "list_game_versions":
      return {
        pinned: mockGame === MOCK_VERSIONS[0].version ? null : mockGame,
        offline: false,
        versions: MOCK_VERSIONS.map((v, i) => ({
          ...v,
          size: 0,
          installed: v.version === mockGame,
          latest: i === 0,
          onDisk: v.version === mockGame,
          revoked: i === 2,
        })),
      } as T;
    case "plan_game_switch":
      return { version: String(args?.version), fileCount: 42, downloadBytes: 734_000_000 } as T;
    case "switch_game_version":
      mockGame = String(args?.version);
      return { version: mockGame, message: `Updated to ${mockGame}` } as T;
    case "list_mods":
      return [...mockMods] as T;
    case "install_mod":
      mockMods = [...mockMods, mockMod(`mod-${mockMods.length}`, "Mod", { enabled: true })];
      return [...mockMods] as T;
    case "set_mod_enabled":
      mockMods = mockMods.map((m) =>
        m.id === args?.id ? { ...m, enabled: Boolean(args?.enabled) } : m
      );
      return [...mockMods] as T;
    case "remove_mod":
      mockMods = mockMods.filter((m) => m.id !== args?.id);
      return [...mockMods] as T;
    case "list_known_issues":
      return {
        offline: false,
        signatureError: false,
        issues: [
          ...mockReports.filter((r) => r.issueTitle),
          mockReport(4, "", "confirmed", "Nhạc nền tắt sau khi đổi bản đồ"),
        ].map((r, i, all) => ({
          id: r.feedbackId,
          title: r.issueTitle,
          description: r.issueDescription,
          state: r.state,
          fixedIn: r.fixedIn,
          mine: i < all.length - 1,
        })),
      } as T;
    case "list_my_reports":
      return { reports: [...mockReports], offline: false, signatureError: false } as T;
    case "add_feedback_code":
      mockReports = [
        {
          ...mockReports[1],
          feedbackId: String(args?.code),
          title: "",
          description: "",
          category: null,
          launcherVersion: null,
          backendVersion: null,
          state: "received",
          issueTitle: null,
          issueDescription: null,
          fixedIn: null,
        },
        ...mockReports,
      ];
      return { reports: [...mockReports], offline: false, signatureError: false } as T;
    case "list_backend_binaries":
      return [
        {
          name: "lh-server.exe (dry-run)",
          path: mockConfig.backendBinaryPath,
          sha256Short: "2f6adba4a4f0",
          sha256Full: "2f6adba4a4f06c3a3f8aea46e32ba6816aecd5875c6e766ff29ab2389c64ac13",
          sizeBytes: 0,
          modifiedAt: new Date().toISOString(),
          isSelected: true,
        },
      ] as T;
    case "prepare_feedback_diagnostics":
      return {
        versions: {
          launcherVersion: "1.2.1",
          gameVersion: "W5.0-BetaTest-1.0",
          backendVersion: "local",
          releaseChannel: "stable",
          uiLanguage: mockConfig.language,
        },
        launcherLog: args?.includeLauncherLog
          ? "[14:00:00.000] [INFO] [preview] Browser preview launcher log (redacted)."
          : null,
        launcherLogBytes: args?.includeLauncherLog ? 69 : 0,
        backendLog: args?.includeBackendLog
          ? "[14:00:01.000] [INFO] [backend] Browser preview backend log (redacted)."
          : null,
        backendLogBytes: args?.includeBackendLog ? 68 : 0,
        systemInfo: args?.includeSystemInfo
          ? {
              osFamily: "windows",
              osArch: "x86_64",
              osVersion: "Windows (browser preview)",
              cpuLogicalCores: 8,
              memoryTotalMb: 16384,
              memoryAvailableMb: 8192,
              dryRunMode: true,
            }
          : null,
      } as T;
    case "submit_beta_feedback":
      return {
        feedbackId: "fb-20261219-000000-000000000001",
        submissionId: String(
          (args?.request as { submissionId?: string } | undefined)?.submissionId ?? "preview"
        ),
        storageStatus: "saved",
        dispatchStatus: "pending_dispatch",
        issueCreated: false,
        issueUrl: null,
        deduplicated: false,
        retryable: true,
        message: "Browser preview: feedback not uploaded to live server.",
      } as T;
    case "cancel_beta_feedback":
      return undefined as T;
    default:
      return undefined as T;
  }
}
