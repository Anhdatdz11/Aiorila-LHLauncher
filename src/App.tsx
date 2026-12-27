import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { open as openDialog } from "@tauri-apps/plugin-dialog";

import { BackendUpdateDialog } from "@/components/BackendUpdateDialog";
import { CloseGameDialog } from "@/components/CloseGameDialog";
import { CreateProfileModal } from "@/components/CreateProfileModal";
import { DropHint } from "@/components/DropHint";
import { FeedbackModal } from "@/components/FeedbackModal";
import { FirstRunSetupModal } from "@/components/FirstRunSetupModal";
import { ImportSaveModal } from "@/components/ImportSaveModal";
import { LauncherUpdateBanner } from "@/components/LauncherUpdateBanner";
import { LeftRail, type OverlayView } from "@/components/LeftRail";
import { OverFieldCoreLogo, type CoreVisualState } from "@/components/OverFieldCoreLogo";
import { PathDiscoveryModal } from "@/components/PathDiscoveryModal";
import { ProfileDrawer } from "@/components/ProfileDrawer";
import ClickSpark from "@/components/reactbits/ClickSpark";
import { SmartRepairModal } from "@/components/SmartRepairModal";
import { TextFieldMenu } from "@/components/TextFieldMenu";
import { TitleBar } from "@/components/TitleBar";
import { ToastBanner, type ToastMessage } from "@/components/ToastBanner";
import { Button } from "@/components/ui/button";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { UpdateStatus } from "@/components/UpdatesPanel";
import { describeError } from "@/lib/errors";
import { useFileDrop } from "@/lib/file-drop";
import { fill, getDictionary } from "@/lib/i18n";
import {
  isTauriRuntime,
  launcherApi,
  subscribeLauncherEvents,
  type AccountProfile,
  type BackendStatus,
  type BackendUpdateCheckResult,
  type ClientCandidate,
  type CreateProfileRequest,
  type DiscoveryProgressPayload,
  type FeedbackUploadProgressPayload,
  type FixedComponent,
  type ImportSaveRequest,
  type LauncherConfig,
  type LauncherState,
  type LauncherUpdateInfo,
  type LogLinePayload,
  type ProgressPayload,
  type ShaPolicyStatus,
  type UpdateProgressPayload,
  type VersionSummary,
} from "@/lib/launcher-api";
import { useAmbientMotion } from "@/lib/motion";
import { AccountsPage } from "@/pages/AccountsPage";
import { HomePage } from "@/pages/HomePage";
import { SettingsPage, type SettingsSection } from "@/pages/SettingsPage";

const TOAST_LIFE_MS = 4200;
/** The server writes many log lines a second; the log page takes them in groups. */
const LOG_FLUSH_MS = 250;
const MAX_LOG_LINES = 1000;
const UPDATE_CHECK_INTERVAL_MS = 4 * 60 * 60 * 1000;

/** Shown until the first progress event arrives. */
const CHECKING: UpdateProgressPayload = {
  phase: "checking",
  filesDone: 0,
  totalFiles: 0,
  bytesDone: 0,
  totalBytes: 0,
  percent: 0,
  speedMbps: 0,
  etaSeconds: null,
  currentFile: null,
  paused: false,
};

export function App() {
  const [overlay, setOverlay] = useState<OverlayView>("none");
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("launcher");
  const [launcherState, setLauncherState] = useState<LauncherState>("ready");
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgressPayload | null>(null);
  const [launcherUpdate, setLauncherUpdate] = useState<LauncherUpdateInfo | null>(null);
  const [shaPolicy, setShaPolicy] = useState<ShaPolicyStatus>({
    devBypassCompiled: false,
    toggleVisible: false,
    sha256Enforced: true,
  });
  const [versions, setVersions] = useState<VersionSummary>({
    launcherVersion: "1.2.0",
    gameVersion: null,
    backendVersion: null,
  });
  const [config, setConfig] = useState<LauncherConfig | null>(null);
  const [profiles, setProfiles] = useState<AccountProfile[]>([]);
  const [backendStatus, setBackendStatus] = useState<BackendStatus | null>(null);
  const [logs, setLogs] = useState<LogLinePayload[]>([]);
  const newLogs = useRef<LogLinePayload[]>([]);
  const [loadError, setLoadError] = useState<unknown>(null);
  const [customBgUrl, setCustomBgUrl] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  /** Images dropped on the window, waiting for the feedback form to take them. */
  const [droppedImages, setDroppedImages] = useState<File[] | null>(null);
  const [feedbackProgress, setFeedbackProgress] =
    useState<FeedbackUploadProgressPayload | null>(null);
  const [repairCandidates] = useState<ClientCandidate[]>([]);
  const [repairModalOpen, setRepairModalOpen] = useState(false);
  const [discoveryOpen, setDiscoveryOpen] = useState(false);
  const [discoveryState, setDiscoveryState] =
    useState<DiscoveryProgressPayload | null>(null);
  const [firstRunOpen, setFirstRunOpen] = useState(false);
  const [startupCheckDone, setStartupCheckDone] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [updateStatus, setUpdateStatus] = useState<UpdateStatus>({
    overview: null,
    checkedAt: null,
    checking: false,
  });
  const [backendPrompt, setBackendPrompt] = useState<{
    update: BackendUpdateCheckResult;
    beforePlay: boolean;
  } | null>(null);
  const [backendUpdating, setBackendUpdating] = useState(false);
  // Play may wait a few seconds for the server; the button shows it and ignores more clicks.
  const [playPending, setPlayPending] = useState(false);
  const [gameUpdating, setGameUpdating] = useState(false);
  const [closeAsked, setCloseAsked] = useState(false);
  const [closing, setClosing] = useState(false);
  const signatureWarned = useRef(false);

  const notify = useCallback(
    (kind: "success" | "error" | "info", text: string) => {
      const id = Date.now() + Math.floor(Math.random() * 1000);
      setToasts((prev) => [...prev.slice(-3), { id, kind, text }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((item) => item.id !== id));
      }, TOAST_LIFE_MS);
    },
    []
  );

  const loadSnapshot = useCallback(async () => {
    const snap = await launcherApi.getSnapshot();
    setLauncherState(snap.state);
    setProgress(snap.progress);
    setConfig(snap.config);
    setProfiles(snap.profiles);
    setBackendStatus(snap.backendStatus);
    newLogs.current = [];
    setLogs(snap.logs);
    if (snap.versions) {
      setVersions(snap.versions);
    }
    const pol = await launcherApi.getShaPolicyStatus();
    setShaPolicy(pol);
  }, []);

  const openLauncher = useCallback(() => {
    setLoadError(null);
    loadSnapshot().catch(setLoadError);
  }, [loadSnapshot]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      // A dialog or select on top already consumed this Escape (Radix marks it defaultPrevented).
      if (e.defaultPrevented) return;
      if (e.key === "Escape" && overlay !== "none" && !createOpen && !importOpen && !repairModalOpen && !feedbackOpen) {
        setOverlay("none");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [overlay, createOpen, importOpen, repairModalOpen, feedbackOpen]);

  useEffect(() => {
    let active = true;
    let unlisteners: Array<() => void> = [];

    void subscribeLauncherEvents({
      onStateChanged: (payload) => {
        if (!active) return;
        setLauncherState(payload.state);
        if (
          payload.state === "ready" ||
          payload.state === "not_installed" ||
          payload.state === "update_available" ||
          payload.state === "corrupted"
        ) {
          setProgress(null);
          // The game ended by itself, so there is nothing left to ask about.
          setCloseAsked(false);
        }
        launcherApi
          .getBackendStatus()
          .then((status) => {
            if (active) setBackendStatus(status);
          })
          .catch(() => {
            // The next state change asks again.
          });
      },
      onProgress: (payload) => {
        if (!active) return;
        setProgress(payload);
      },
      onLogLine: (payload) => {
        if (!active) return;
        const waiting = newLogs.current;
        waiting.push(payload);
        if (waiting.length > 2 * MAX_LOG_LINES) waiting.splice(0, waiting.length - MAX_LOG_LINES);
      },
      onUpdateProgress: (payload) => {
        if (!active) return;
        setUpdateProgress(payload);
      },
      onLauncherUpdate: (payload) => {
        if (!active) return;
        setLauncherUpdate(payload);
      },
      onDiscoveryProgress: (payload) => {
        if (!active) return;
        setDiscoveryState(payload);
        if (payload.stage === "complete" && payload.selectedPath) {
          launcherApi
            .getConfig()
            .then((cfg) => {
              if (active) setConfig(cfg);
            })
            .catch(() => {
              // The game folder is read again with the next snapshot.
            });
        }
      },
      onFeedbackUploadProgress: (payload) => {
        if (!active) return;
        setFeedbackProgress(payload.phase === "done" ? null : payload);
      },
      onCloseRequested: () => {
        if (active) setCloseAsked(true);
      },
    })
      .then((fns) => {
        unlisteners = fns;
        if (!active) for (const fn of fns) fn();
      })
      .catch(() => {
        // Without events the buttons still work and show their own result.
      })
      // Read the state only now, so no change falls between the two.
      .finally(() => {
        if (!active) return;
        openLauncher();
        // "Quit" was chosen in the tray while the window did not exist.
        launcherApi
          .takeCloseQuestion()
          .then((asked) => {
            if (active && asked) setCloseAsked(true);
          })
          .catch(() => {
            // The window simply opens without the question.
          });
      });

    return () => {
      active = false;
      for (const fn of unlisteners) fn();
    };
  }, [openLauncher]);

  // Only the settings show the log. Elsewhere new lines wait, so they do not redraw the launcher.
  const logsVisible = overlay === "settings_modal";
  useEffect(() => {
    if (!logsVisible) return;
    const flush = () => {
      const lines = newLogs.current;
      if (lines.length === 0) return;
      newLogs.current = [];
      setLogs((prev) => {
        const last = prev[prev.length - 1]?.id ?? 0;
        return [...prev, ...lines.filter((line) => line.id > last)].slice(-MAX_LOG_LINES);
      });
    };
    flush();
    const timer = window.setInterval(flush, LOG_FLUSH_MS);
    return () => window.clearInterval(timer);
  }, [logsVisible]);

  // While the window was minimised it was sent no log lines: read them again.
  useEffect(() => {
    const onVisible = () => {
      if (document.hidden) return;
      launcherApi
        .getLogs()
        .then((lines) => {
          newLogs.current = [];
          setLogs(lines);
        })
        .catch(() => {
          // New lines keep arriving; only the missed ones are not shown.
        });
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, []);

  useEffect(() => {
    if (
      config?.backgroundMode === "custom_image" &&
      config.customBackgroundPath &&
      isTauriRuntime()
    ) {
      void launcherApi
        .readImageDataUrl(config.customBackgroundPath)
        .then(setCustomBgUrl)
        .catch(() => setCustomBgUrl(null));
    } else {
      setCustomBgUrl(null);
    }
  }, [config?.backgroundMode, config?.customBackgroundPath]);

  const dict = useMemo(
    () => getDictionary(config?.language ?? "vi"),
    [config?.language]
  );

  const warnSignature = useCallback(() => {
    if (signatureWarned.current) return;
    signatureWarned.current = true;
    notify("error", dict.updates.signatureToast);
  }, [dict, notify]);

  const checkUpdates = useCallback(
    async (force: boolean) => {
      setUpdateStatus((prev) => ({ ...prev, checking: true }));
      try {
        const overview = await launcherApi.checkUpdates(force);
        const unreachable = overview.offline && !overview.backend && !overview.launcher;
        setUpdateStatus((prev) => ({
          // Offline: keep showing what the last successful check found.
          overview:
            unreachable && prev.overview ? { ...prev.overview, offline: true } : overview,
          checkedAt: new Date(),
          checking: false,
        }));
        if (overview.launcher?.updateAvailable) setLauncherUpdate(overview.launcher);
        if (overview.signatureError) warnSignature();
      } catch {
        setUpdateStatus((prev) => ({ ...prev, checking: false }));
      }
    },
    [warnSignature]
  );

  const autoCheck = Boolean(
    config?.autoCheckBackendUpdates && config.firstRunCompleted && config.installRoot
  );
  const checkUpdatesRef = useRef(checkUpdates);
  checkUpdatesRef.current = checkUpdates;
  useEffect(() => {
    if (!autoCheck) return;
    void checkUpdatesRef.current(false);
    const timer = window.setInterval(
      () => void checkUpdatesRef.current(true),
      UPDATE_CHECK_INTERVAL_MS
    );
    return () => window.clearInterval(timer);
  }, [autoCheck]);

  useEffect(() => {
    if (!config || startupCheckDone) return;
    setStartupCheckDone(true);

    if (!config.firstRunCompleted || !config.installRoot) {
      setFirstRunOpen(true);
      return;
    }

    if (!config.dryRunMode && launcherState === "corrupted") {
      void launcherApi
        .checkGamePathHealth()
        .then((res) => {
          if (!res.valid) {
            setDiscoveryOpen(true);
            return launcherApi.startAutoPathDiscovery(false);
          }
        })
        .catch(() => {
          // Ignore startup health probe error gracefully.
        });
    }
  }, [config, launcherState, startupCheckDone]);

  const activeProfile = useMemo(() => {
    if (!config) return profiles[0];
    return (
      profiles.find((p) => p.id === config.activeProfileId) ?? profiles[0]
    );
  }, [config, profiles]);

  const stageCovered =
    overlay !== "none" ||
    createOpen ||
    importOpen ||
    feedbackOpen ||
    repairModalOpen ||
    discoveryOpen ||
    backendPrompt !== null ||
    firstRunOpen;
  const saver = config?.lowMemoryMode === true;
  useAmbientMotion(stageCovered || launcherState === "playing" || saver);
  useEffect(() => {
    document.documentElement.dataset.saver = saver ? "on" : "off";
  }, [saver]);

  // A window that is waiting for an answer must not be covered by the feedback form.
  const dropBlocked =
    !config ||
    createOpen ||
    importOpen ||
    repairModalOpen ||
    discoveryOpen ||
    firstRunOpen ||
    backendPrompt !== null ||
    closeAsked ||
    closing ||
    feedbackProgress !== null;
  const drag = useFileDrop(({ images, zips, others }) => {
    if (dropBlocked) {
      notify("info", dict.drop.busy);
      return;
    }
    if (images.length > 0) {
      setOverlay("none");
      setDroppedImages(images);
      setFeedbackOpen(true);
      if (zips.length + others.length > 0) notify("info", dict.drop.onlyImages);
    } else if (zips.length > 0 && !feedbackOpen) {
      setSettingsSection("mods");
      setOverlay("settings_modal");
      notify("info", dict.drop.modHere);
    } else {
      notify("error", dict.drop.unsupported);
    }
  });
  const dropHint =
    drag === null || (feedbackOpen && drag === "image" && !dropBlocked)
      ? null
      : dropBlocked
        ? dict.drop.busy
        : drag === "image"
          ? dict.drop.image
          : drag === "zip" && !feedbackOpen
            ? dict.drop.zip
            : dict.drop.unsupported;

  if (!config || !backendStatus) {
    return (
      <div className="flex h-screen w-screen items-center justify-center rounded-xl border border-white/10 bg-[#1f1f22]">
        {/* Delayed: a normal start is ready before this would become visible. */}
        <div className="m-enter-pop flex flex-col items-center gap-4 [--m-d:140ms]">
          <OverFieldCoreLogo
            state={loadError ? "error" : "transitioning"}
            className="h-20 w-20"
          />
          {loadError ? (
            <div role="alert" className="flex max-w-md flex-col items-center gap-3 text-center">
              <p className="text-sm font-semibold text-white">{dict.common.loadFailed}</p>
              <p className="text-xs leading-relaxed text-zinc-400 [overflow-wrap:anywhere]">
                {describeError(loadError, dict)}
              </p>
              <Button size="sm" onClick={openLauncher}>
                {dict.common.retry}
              </Button>
            </div>
          ) : (
            <span className="text-xs text-zinc-400">{dict.common.loading}</span>
          )}
        </div>
      </div>
    );
  }

  const reportError = (err: unknown) => {
    const text = describeError(err, dict);
    // Stopping something yourself is not a failure.
    notify(text === dict.errors.cancelled ? "info" : "error", text);
  };

  const refreshProfiles = async () => {
    const nextProfiles = await launcherApi.listProfiles();
    setProfiles(nextProfiles);
  };

  const handleSelectProfile = async (profileId: string) => {
    try {
      setConfig(await launcherApi.setActiveProfile(profileId));
    } catch (err) {
      reportError(err);
    }
  };

  const handleToggleAutoLogin = async (checked: boolean) => {
    try {
      setConfig(await launcherApi.setAutoLogin(checked));
    } catch (err) {
      reportError(err);
    }
  };

  const handleCreateProfile = async (req: CreateProfileRequest) => {
    const created = await launcherApi.createProfile(req);
    await refreshProfiles();
    const nextCfg = await launcherApi.getConfig();
    setConfig(nextCfg);
    notify("success", fill(dict.notices.profileCreated, { name: created.displayName }));
  };

  const handleImportSave = async (req: ImportSaveRequest) => {
    const imported = await launcherApi.importProfileSave(req);
    await refreshProfiles();
    const nextCfg = await launcherApi.getConfig();
    setConfig(nextCfg);
    notify("success", fill(dict.notices.saveImported, { name: imported.displayName }));
  };

  const handleRenameProfile = async (
    profileId: string,
    newDisplayName: string
  ) => {
    try {
      const updated = await launcherApi.renameProfile(profileId, newDisplayName);
      await refreshProfiles();
      notify("success", fill(dict.notices.renamed, { name: updated.displayName }));
    } catch (err) {
      reportError(err);
      throw err;
    }
  };

  const handleDeleteProfile = async (profileId: string) => {
    try {
      await launcherApi.deleteProfile(profileId);
      await refreshProfiles();
      const nextCfg = await launcherApi.getConfig();
      setConfig(nextCfg);
      notify("info", dict.notices.profileDeleted);
    } catch (err) {
      reportError(err);
      throw err;
    }
  };

  const handleBackupProfile = async (profileId: string) => {
    try {
      const info = await launcherApi.backupProfileSave(profileId);
      notify("success", fill(dict.notices.backupSaved, { name: info.fileName }));
    } catch (err) {
      reportError(err);
    }
  };

  const handleUpdateConfig = async (next: Partial<LauncherConfig>) => {
    const saved = await launcherApi.updateConfig(next);
    setConfig(saved);
  };

  const handleQuitWithGame = async () => {
    setClosing(true);
    try {
      await launcherApi.stopGameAndQuit();
    } catch (err) {
      reportError(err);
      setCloseAsked(false);
    } finally {
      setClosing(false);
    }
  };

  const handleCheckGameUpdate = async () => {
    // A game that was never verified is read in full, so show the card from the start.
    setUpdateProgress(CHECKING);
    try {
      const res = await launcherApi.checkGameUpdate();
      if (res.updateAvailable) {
        notify(
          "info",
          fill(dict.notices.gameUpdateFound, {
            version: res.latestVersion,
            count: String(res.deltaFileCount),
          })
        );
      } else if (config.pinnedGameVersion === res.latestVersion) {
        notify("info", fill(dict.updates.pinnedTo, { version: res.latestVersion }));
      } else {
        notify("success", fill(dict.notices.gameLatest, { version: res.latestVersion }));
      }
    } catch (err) {
      reportError(err);
    } finally {
      setUpdateProgress(null);
    }
  };

  const handleStartGameUpdate = async (mode: "update" | "verify_repair") => {
    if (gameUpdating) return;
    setGameUpdating(true);
    setUpdateProgress(CHECKING);
    try {
      const res = await launcherApi.startGameUpdate(mode);
      // Brings the newly installed game version into the version badges.
      await loadSnapshot();
      notify("success", fill(dict.notices.gameReady, { version: res.version }));
    } catch (err) {
      reportError(err);
    } finally {
      setGameUpdating(false);
      setUpdateProgress(null);
    }
  };

  const handleMoveInstallFolder = async () => {
    if (!isTauriRuntime()) return;
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: dict.updater.moveInstallFolder,
    });
    if (typeof selected !== "string") return;
    try {
      const nextCfg = await launcherApi.moveInstallDirectory(selected);
      setConfig(nextCfg);
      notify("success", fill(dict.notices.gameMoved, { path: nextCfg.gameDir ?? "" }));
    } catch (err) {
      reportError(err);
    } finally {
      setUpdateProgress(null);
    }
  };

  const handleCheckLauncherUpdate = async () => {
    try {
      const info = await launcherApi.checkLauncherUpdate();
      if (info.channelPublished === false) {
        notify(
          "info",
          dict.notices.launcherUnpublished
        );
        return;
      }
      setLauncherUpdate(info);
      if (info.updateAvailable) {
        notify("info", `${dict.updater.launcherUpdateReady}: v${info.latestVersion}`);
      } else {
        notify("success", fill(dict.notices.launcherLatest, { version: info.currentVersion }));
      }
    } catch (err) {
      reportError(err);
    }
  };

  const handleApplyLauncherUpdate = async () => {
    try {
      await launcherApi.applyLauncherUpdate();
    } catch (err) {
      reportError(err);
    }
  };

  const handleCheckUpdateBackend = async () => {
    try {
      const check = await launcherApi.checkBackendUpdate();
      if (check.channelPublished === false) {
        notify(
          "info",
          dict.notices.backendUnpublished
        );
        return;
      }
      if (!check.updateAvailable) {
        notify("success", fill(dict.notices.backendLatest, { version: check.latestVersion }));
        return;
      }
      if (check.installedRevoked) {
        openSettings("game");
        return;
      }
      if (check.binaryExists && check.installedVersion !== check.latestVersion) {
        setBackendPrompt({ update: check, beforePlay: false });
        return;
      }
      // Missing or damaged: there is nothing to choose, only to download.
      const outcome = await launcherApi.updateBackendNow();
      await loadSnapshot();
      notify("success", fill(dict.updates.switched, { version: outcome.version }));
    } catch (err) {
      reportError(err);
    } finally {
      setUpdateProgress(null);
    }
  };

  const handleStartDiscovery = async (allowDownload = false) => {
    setDiscoveryState({
      stage: "checking_existing_everything",
      message: "",
      percent: 10,
      usingExistingEverything: false,
      selectedPath: null,
      candidates: [],
    });
    setDiscoveryOpen(true);
    try {
      await launcherApi.startAutoPathDiscovery(allowDownload);
    } catch (err) {
      setDiscoveryOpen(false);
      reportError(err);
    }
  };

  const handleConfirmFirstRun = async (rootPath: string) => {
    const res = await launcherApi.initializeInstallRoot(rootPath);
    setConfig(res.config);
    setFirstRunOpen(false);
    await loadSnapshot();
    notify("success", fill(dict.notices.rootReady, { path: res.layout.root }));
  };

  const handlePrimaryAction = async () => {
    try {
      if (launcherState === "corrupted") {
        await handleStartDiscovery();
        return;
      }

      if (launcherState === "update_available" || launcherState === "not_installed") {
        await handleStartGameUpdate("update");
        return;
      }

      if (launcherState === "ready" && !activeProfile) {
        setCreateOpen(true);
        return;
      }

      if (launcherState === "ready") {
        if (playPending) return;
        setPlayPending(true);
        const prompt = await launcherApi.getBackendUpdatePrompt();
        if (prompt.signatureError) warnSignature();
        if (prompt.update) {
          setBackendPrompt({ update: prompt.update, beforePlay: true });
          return;
        }
        await startGame();
      }
    } catch (err) {
      reportError(err);
    } finally {
      setPlayPending(false);
    }
  };

  const startGame = async () => {
    // Play may download the server first, before the launcher state changes.
    setPlayPending(true);
    try {
      await launcherApi.triggerPrimaryAction();
      await refreshProfiles();
      const status = await launcherApi.getBackendStatus();
      setBackendStatus(status);
    } catch (err) {
      reportError(err);
    } finally {
      setPlayPending(false);
      // Play may have downloaded the local server first; never leave its card on screen.
      setUpdateProgress(null);
    }
  };

  const handleGameSwitched = async () => {
    setUpdateProgress(null);
    await loadSnapshot();
  };

  const handleBackendChanged = async () => {
    setUpdateProgress(null);
    await loadSnapshot();
    await checkUpdates(false);
  };

  const handlePromptUpdate = async () => {
    if (!backendPrompt) return;
    const { beforePlay } = backendPrompt;
    setBackendUpdating(true);
    try {
      const outcome = await launcherApi.updateBackendNow();
      setBackendPrompt(null);
      notify("success", fill(dict.updates.switched, { version: outcome.version }));
      await handleBackendChanged();
      if (beforePlay) await startGame();
    } catch (err) {
      setBackendPrompt(null);
      reportError(err);
    } finally {
      setBackendUpdating(false);
      setUpdateProgress(null);
    }
  };

  const handlePromptSkip = async () => {
    if (!backendPrompt) return;
    const { update, beforePlay } = backendPrompt;
    setBackendPrompt(null);
    try {
      await launcherApi.skipBackendVersion(update.latestVersion);
    } catch (err) {
      reportError(err);
    }
    if (beforePlay) await startGame();
  };

  const handleUpdateComponent = (component: FixedComponent) => {
    if (component === "launcher") void handleCheckLauncherUpdate();
    else if (component === "backend") void handleCheckUpdateBackend();
    else void handleCheckGameUpdate();
  };

  const discoveryActive =
    discoveryOpen &&
    discoveryState !== null &&
    ![
      "complete",
      "needs_selection",
      "not_found",
      "needs_tool",
      "tool_failed",
      "cancelled",
    ].includes(discoveryState.stage);
  const updateActive =
    updateProgress !== null &&
    ["checking", "downloading", "verifying", "applying"].includes(
      updateProgress.phase
    );
  const updatesBusy =
    updateActive ||
    backendUpdating ||
    gameUpdating ||
    playPending ||
    updateProgress?.phase === "paused" ||
    backendStatus.running ||
    ["playing", "starting_backend", "downloading", "installing"].includes(launcherState);
  const isTransitioning =
    discoveryActive ||
    updateActive ||
    launcherState === "downloading" ||
    launcherState === "installing" ||
    launcherState === "starting_backend";
  const isCoreError =
    !isTransitioning &&
    (launcherState === "corrupted" ||
      updateProgress?.phase === "error" ||
      ["not_found", "needs_tool", "tool_failed"].includes(discoveryState?.stage ?? ""));
  const coreVisualState: CoreVisualState = isTransitioning
    ? "transitioning"
    : isCoreError
      ? "error"
      : "healthy";
  const coreProgress: number | null = isTransitioning
    ? (updateProgress?.percent ?? discoveryState?.percent ?? progress?.percent ?? null)
    : null;

  const openSettings = (section: SettingsSection = "launcher") => {
    setSettingsSection(section);
    setOverlay("settings_modal");
  };

  return (
    <TooltipProvider>
      <ClickSpark
        sparkColor={["#F5E400", "#ffffff", "#8cd8b0"]}
        sparkSize={8}
        sparkRadius={18}
        sparkCount={7}
        sparkWidth={1.6}
        duration={340}
        shape="streak"
        glow={0.35}
        disabled={saver}
      >
        <div className="relative flex h-screen w-screen gap-2.5 overflow-hidden rounded-xl border border-white/10 bg-[#1f1f22] p-2.5">
        <LauncherUpdateBanner
          info={launcherUpdate}
          dict={dict}
          disabled={updatesBusy}
          onApply={handleApplyLauncherUpdate}
          onDismiss={() => setLauncherUpdate(null)}
        />
        <ToastBanner
          toasts={toasts}
          dismissLabel={dict.common.dismiss}
          lifeMs={TOAST_LIFE_MS}
          onDismiss={(id) =>
            setToasts((prev) => prev.filter((item) => item.id !== id))
          }
        />

        <LeftRail
          overlay={overlay}
          coreState={coreVisualState}
          coreProgress={coreProgress}
          onSelectHome={() => setOverlay("none")}
          onOpenAccounts={() => setOverlay("accounts_modal")}
          language={config.language}
          onToggleLanguage={() =>
            void handleUpdateConfig({
              language: config.language === "vi" ? "en" : "vi",
            }).catch(reportError)
          }
          dict={dict}
        />

        <main
          data-recede={stageCovered}
          className="m-stage m-enter relative min-w-0 flex-1 overflow-hidden rounded-2xl border border-white/[0.08] bg-[#121214] shadow-2xl [--m-s:0.965] [--m-y:22px]"
        >
          <TitleBar
            activeProfile={activeProfile}
            dict={dict}
            onOpenProfileDrawer={() => setOverlay("profile_drawer")}
            onOpenAccounts={() => setOverlay("accounts_modal")}
            onOpenFeedback={() => setFeedbackOpen(true)}
            onOpenSettings={() => openSettings("launcher")}
          />

          <HomePage
            launcherState={
              playPending && launcherState === "ready"
                ? "starting_backend"
                : gameUpdating && ["not_installed", "update_available"].includes(launcherState)
                  ? "downloading"
                  : launcherState
            }
            progress={progress}
            updateProgress={updateProgress}
            versions={versions}
            updateStatus={updateStatus}
            updatesBusy={updatesBusy}
            onRecheckUpdates={() => void checkUpdates(true)}
            onUpdateBackend={() => {
              const update = updateStatus.overview?.backend;
              if (update) setBackendPrompt({ update, beforePlay: false });
            }}
            onUpdateLauncher={() => void handleApplyLauncherUpdate()}
            config={config}
            activeProfile={activeProfile}
            customBackgroundUrl={customBgUrl}
            dict={dict}
            onPrimaryAction={handlePrimaryAction}
            onStopSession={async () => {
              try {
                await launcherApi.stopGameSession();
                notify("info", dict.notices.stopping);
              } catch (err) {
                reportError(err);
              }
            }}
            onVerifyFiles={async () => {
              try {
                const res = await launcherApi.verifyGameFiles();
                notify(
                  res.valid ? "success" : "error",
                  res.valid ? dict.notices.filesOk : dict.notices.filesMissing
                );
              } catch (err) {
                reportError(err);
              }
            }}
            onVerifyRepairSha256={() => handleStartGameUpdate("verify_repair")}
            onCheckGameUpdate={handleCheckGameUpdate}
            onMoveInstallFolder={handleMoveInstallFolder}
            onPauseUpdate={() => launcherApi.pauseGameUpdate().catch(reportError)}
            onResumeUpdate={() => launcherApi.resumeGameUpdate().catch(reportError)}
            onCancelUpdate={() => launcherApi.cancelGameUpdate().catch(reportError)}
            onOpenGameFolder={async () => {
              await launcherApi.openDirectory("game").catch(reportError);
            }}
            onBackupActiveSave={async () => {
              if (activeProfile) {
                await handleBackupProfile(activeProfile.id);
              }
            }}
            onOpenProfileDrawer={() => setOverlay("profile_drawer")}
            onOpenGameSettings={() => openSettings("game")}
          />
        </main>

        <ProfileDrawer
          open={overlay === "profile_drawer"}
          coreState={coreVisualState}
          coreProgress={coreProgress}
          profiles={profiles}
          activeProfile={activeProfile}
          autoLogin={config.autoLogin}
          disabled={
            launcherState === "playing" ||
            launcherState === "starting_backend" ||
            backendStatus.running
          }
          dict={dict}
          onClose={() => setOverlay("none")}
          onSelectProfile={handleSelectProfile}
          onToggleAutoLogin={handleToggleAutoLogin}
          onOpenCreateProfile={() => setCreateOpen(true)}
          onOpenImportSave={() => setImportOpen(true)}
          onOpenAccountsModal={() => setOverlay("accounts_modal")}
        />

        <AccountsPage
          open={overlay === "accounts_modal"}
          profiles={profiles}
          activeProfileId={activeProfile?.id ?? null}
          launcherState={launcherState}
          backendStatus={backendStatus}
          dict={dict}
          onClose={() => setOverlay("none")}
          onOpenCreateProfile={() => setCreateOpen(true)}
          onOpenImportSave={() => setImportOpen(true)}
          onSetActiveProfile={handleSelectProfile}
          onRenameProfile={handleRenameProfile}
          onDeleteProfile={handleDeleteProfile}
          onBackupProfile={handleBackupProfile}
        />

        <SettingsPage
          open={overlay === "settings_modal"}
          initialSection={settingsSection}
          coreState={coreVisualState}
          coreProgress={coreProgress}
          config={config}
          launcherState={launcherState}
          profiles={profiles}
          backendStatus={backendStatus}
          logs={logs}
          shaPolicy={shaPolicy}
          versions={versions}
          updateProgress={updateProgress}
          updatesBusy={updatesBusy}
          onBackendSwitched={handleBackendChanged}
          onGameSwitched={handleGameSwitched}
          onRecheckUpdates={() => checkUpdates(true)}
          dict={dict}
          onClose={() => setOverlay("none")}
          onUpdateConfig={handleUpdateConfig}
          onNotify={notify}
          onRefreshProfiles={refreshProfiles}
          onOpenImportSave={() => setImportOpen(true)}
          onCheckGameUpdate={handleCheckGameUpdate}
          onVerifyRepairSha256={() => handleStartGameUpdate("verify_repair")}
          onMoveInstallFolder={handleMoveInstallFolder}
          onCheckLauncherUpdate={handleCheckLauncherUpdate}
          onCheckUpdateBackend={handleCheckUpdateBackend}
          onBackendStatusChange={setBackendStatus}
        />

        <CreateProfileModal
          open={createOpen}
          onOpenChange={setCreateOpen}
          profiles={profiles}
          dict={dict}
          onCreate={handleCreateProfile}
        />

        <ImportSaveModal
          open={importOpen}
          onOpenChange={setImportOpen}
          profiles={profiles}
          dict={dict}
          onImport={handleImportSave}
        />

        <FeedbackModal
          open={feedbackOpen}
          onOpenChange={setFeedbackOpen}
          versions={versions}
          language={config.language}
          releaseChannel={
            config.gameChannelUrl?.includes("beta")
              ? "beta"
              : config.gameChannelUrl?.includes("nightly")
                ? "nightly"
                : "stable"
          }
          uploadProgress={feedbackProgress}
          droppedImages={droppedImages}
          onDroppedImagesTaken={() => setDroppedImages(null)}
          imageOverWindow={drag === "image" && !dropBlocked}
          dict={dict}
          onNotify={notify}
          onUpdateComponent={handleUpdateComponent}
        />

        <BackendUpdateDialog
          update={backendPrompt?.update ?? null}
          beforePlay={backendPrompt?.beforePlay ?? false}
          busy={backendUpdating}
          progress={updateProgress}
          language={config.language}
          dict={dict}
          onUpdate={() => void handlePromptUpdate()}
          onPlayCurrent={() => {
            setBackendPrompt(null);
            void startGame();
          }}
          onSkip={() => void handlePromptSkip()}
          onClose={() => setBackendPrompt(null)}
        />

        <CloseGameDialog
          open={closeAsked || closing}
          busy={closing}
          dict={dict}
          onStay={() => setCloseAsked(false)}
          onConfirm={() => void handleQuitWithGame()}
        />

        <SmartRepairModal
          open={repairModalOpen}
          onOpenChange={setRepairModalOpen}
          candidates={repairCandidates}
          dict={dict}
          onSelectCandidate={async (path) => {
            try {
              const nextCfg = await launcherApi.applyRepairedGameDir(path);
              setConfig(nextCfg);
              setRepairModalOpen(false);
              notify("success", `${dict.repair.autoFixedPrefix} ${path}`);
            } catch (err) {
              reportError(err);
            }
          }}
        />

        <FirstRunSetupModal
          open={firstRunOpen}
          dict={dict}
          onConfirm={handleConfirmFirstRun}
        />

        <PathDiscoveryModal
          open={discoveryOpen}
          discovery={discoveryState}
          dict={dict}
          onSubmitManualPath={async (path) => {
            const nextCfg = await launcherApi.submitManualGamePath(path);
            setConfig(nextCfg);
            notify("success", `${dict.repair.autoFixedPrefix} ${path}`);
          }}
          onCancel={async () => {
            setDiscoveryOpen(false);
            await launcherApi.cancelPathDiscovery().catch(reportError);
          }}
          onDownloadGame={() => {
            setDiscoveryOpen(false);
            void handleStartGameUpdate("verify_repair");
          }}
          onRetry={() => handleStartDiscovery()}
          onDownloadTool={() => handleStartDiscovery(true)}
          onAutoCloseComplete={() => setDiscoveryOpen(false)}
        />

        <DropHint text={dropHint} />
        <TextFieldMenu dict={dict} />
        </div>
      </ClickSpark>
    </TooltipProvider>
  );
}

export default App;
