import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  Check,
  Clock,
  FolderOpen,
  Minus,
  RefreshCw,
  X,
  Zap,
} from "lucide-react";

import { OverFieldCoreLogo } from "@/components/OverFieldCoreLogo";
import { RollingNumber, useAmbientMotion } from "@/lib/motion";

interface InitialSetupInfo {
  suggestedInstallDir: string;
  suggestedDriveRoot: string | null;
  suggestedDriveFreeBytes: number | null;
  channelUrl: string;
  launcherVersion: string;
}

type InstallStage =
  | "checking"
  | "downloading"
  | "verifying"
  | "installing"
  | "complete"
  | "cancelled"
  | "error";

interface InstallerProgressPayload {
  stage: InstallStage;
  percent: number;
  bytesDone: number;
  totalBytes: number;
  speedBps: number;
  etaSeconds: number | null;
  currentFile: string | null;
  message: string | null;
}

type Screen = "setup" | "progress" | "error" | "complete";
type Lang = "vi" | "en";

const COPY = {
  vi: {
    subtitle: "Trình tải & cài đặt Aiorila-LHLauncher (không kèm sẵn game)",
    pathLabel: "Thư mục cài đặt",
    freeSpace: (drive: string, gb: string) =>
      `Ổ ${drive} trống ${gb} GB · Tự động chọn ổ còn dư nhiều nhất`,
    browse: "Chọn thư mục",
    shortcut: "Tạo lối tắt Aiorila-LHLauncher trên Desktop",
    note: "Bản cài này chỉ tải Full Launcher. Sau khi mở Launcher, bạn có thể tải game trực tiếp bên trong.",
    startBtn: "Tải & Cài Đặt Launcher",
    stageLabel: {
      checking: "Đang kiểm tra phiên bản...",
      downloading: "Đang tải",
      verifying: "Đang xác minh chữ ký & SHA-256...",
      installing: "Đang cài đặt...",
      complete: "Hoàn tất cài đặt!",
      cancelled: "Đã hủy cài đặt",
      error: "Không thể hoàn tất cài đặt",
    },
    speedUnit: "MB/giây",
    retry: "Thử lại",
    changeFolder: "Đổi thư mục",
    openLauncher: "Mở Launcher",
    errorTitle: "Cài đặt thất bại",
    completeDesc: "Aiorila-LHLauncher đã sẵn sàng. Đang khởi chạy...",
  },
  en: {
    subtitle: "Web downloader for Aiorila-LHLauncher (game downloads inside Launcher)",
    pathLabel: "Install directory",
    freeSpace: (drive: string, gb: string) =>
      `Drive ${drive} · ${gb} GB free · Auto-selected largest drive`,
    browse: "Browse",
    shortcut: "Create Aiorila-LHLauncher shortcut on Desktop",
    note: "This installer downloads the Full Launcher only. You will download the game inside the Launcher.",
    startBtn: "Download & Install Launcher",
    stageLabel: {
      checking: "Checking latest release...",
      downloading: "Downloading",
      verifying: "Verifying signature & SHA-256...",
      installing: "Installing...",
      complete: "Installation complete!",
      cancelled: "Installation cancelled",
      error: "Installation failed",
    },
    speedUnit: "MB/s",
    retry: "Retry",
    changeFolder: "Change folder",
    openLauncher: "Launch now",
    errorTitle: "Installation failed",
    completeDesc: "Aiorila-LHLauncher is ready. Launching...",
  },
} as const;

function formatMb(bytes: number): string {
  const mb = bytes / (1024 * 1024);
  if (mb >= 100) return `${Math.round(mb)} MB`;
  if (mb >= 10) return `${mb.toFixed(1)} MB`;
  return `${mb.toFixed(2)} MB`;
}

function formatGb(bytes: number): string {
  return (bytes / (1024 * 1024 * 1024)).toFixed(1);
}

function formatEta(secs: number | null): string {
  if (secs === null || !Number.isFinite(secs) || secs < 0) return "--:--:--";
  const total = Math.max(0, Math.round(secs));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return [h, m, s].map((v) => String(v).padStart(2, "0")).join(":");
}

function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function InstallerApp() {
  const [lang, setLang] = useState<Lang>("vi");
  const [screen, setScreen] = useState<Screen>("setup");
  const [installDir, setInstallDir] = useState("C:\\Aiorila\\OverField-LH");
  const [driveInfo, setDriveInfo] = useState<{ root: string; freeBytes: number } | null>(null);
  const [createShortcut, setCreateShortcut] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [busyCancel, setBusyCancel] = useState(false);
  const [progress, setProgress] = useState<InstallerProgressPayload>({
    stage: "checking",
    percent: 0,
    bytesDone: 0,
    totalBytes: 0,
    speedBps: 0,
    etaSeconds: null,
    currentFile: null,
    message: null,
  });

  const t = COPY[lang];
  useAmbientMotion(false);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    void invoke<InitialSetupInfo>("get_initial_setup")
      .then((info) => {
        if (!active) return;
        setInstallDir(info.suggestedInstallDir);
        if (info.suggestedDriveRoot && typeof info.suggestedDriveFreeBytes === "number") {
          setDriveInfo({
            root: info.suggestedDriveRoot.replace(/[\\/]+$/, ""),
            freeBytes: info.suggestedDriveFreeBytes,
          });
        }
      })
      .catch(() => {
        // Keep safe default.
      });

    let unlisten: (() => void) | null = null;
    void listen<InstallerProgressPayload>("installer://progress", (event) => {
      if (!active) return;
      const p = event.payload;
      setProgress(p);
      if (p.stage === "complete") {
        setScreen("complete");
      } else if (p.stage === "error") {
        setErrorMsg(p.message ?? t.errorTitle);
        setScreen("error");
      } else if (p.stage === "cancelled") {
        setScreen("setup");
        setBusyCancel(false);
      }
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [t.errorTitle]);

  const handleMinimize = async () => {
    if (!isTauri()) return;
    await getCurrentWindow().minimize();
  };

  const handleClose = async () => {
    if (!isTauri()) return;
    if (screen === "progress" && !busyCancel) {
      setBusyCancel(true);
      await invoke("cancel_install").catch(() => {});
    }
    await getCurrentWindow().close();
  };

  const handleBrowse = async () => {
    if (!isTauri()) return;
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: t.pathLabel,
    });
    if (typeof selected === "string" && selected.trim()) {
      setInstallDir(selected.trim());
    }
  };

  const handleStart = async () => {
    const trimmed = installDir.trim();
    if (!trimmed) return;
    setErrorMsg(null);
    setBusyCancel(false);
    setProgress({
      stage: "checking",
      percent: 0,
      bytesDone: 0,
      totalBytes: 0,
      speedBps: 0,
      etaSeconds: null,
      currentFile: null,
      message: null,
    });
    setScreen("progress");
    if (!isTauri()) return;
    try {
      await invoke("start_install", {
        installDir: trimmed,
        createDesktopShortcut: createShortcut,
        language: lang,
      });
      setScreen("complete");
      window.setTimeout(() => {
        void invoke("launch_installed_launcher", { installDir: trimmed }).then(() =>
          getCurrentWindow().close()
        );
      }, 900);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (msg.toLowerCase().includes("cancel")) {
        setScreen("setup");
      } else {
        setErrorMsg(msg);
        setScreen("error");
      }
    }
  };

  const speedMb = progress.speedBps / (1024 * 1024);
  const clampedPct = Math.max(0, Math.min(100, progress.percent));

  return (
    <div className="relative flex h-full w-full flex-col overflow-hidden rounded-[14px] border border-white/[0.08] bg-[#141417] text-zinc-100">
      {/* Subtle dark faceted geometric background matching GRYPHLINK downloader aesthetic */}
      <svg
        aria-hidden="true"
        viewBox="0 0 780 480"
        preserveAspectRatio="xMidYMid slice"
        className="pointer-events-none absolute inset-0 h-full w-full opacity-90"
      >
        <defs>
          <radialGradient id="inst-glow" cx="50%" cy="46%" r="52%">
            <stop offset="0%" stopColor="#26262d" stopOpacity="0.85" />
            <stop offset="60%" stopColor="#16161a" stopOpacity="0.96" />
            <stop offset="100%" stopColor="#101013" stopOpacity="1" />
          </radialGradient>
          <linearGradient id="facet-a" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor="#ffffff" stopOpacity="0.032" />
            <stop offset="100%" stopColor="#ffffff" stopOpacity="0.0" />
          </linearGradient>
          <linearGradient id="facet-b" x1="1" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#ffffff" stopOpacity="0.025" />
            <stop offset="100%" stopColor="#000000" stopOpacity="0.18" />
          </linearGradient>
        </defs>
        <rect width="780" height="480" fill="url(#inst-glow)" />
        <polygon points="0,0 290,0 180,260 0,190" fill="url(#facet-a)" />
        <polygon points="780,0 490,0 600,270 780,180" fill="url(#facet-b)" />
        <polygon points="390,30 570,220 390,410 210,220" fill="url(#facet-a)" />
        <polygon points="0,480 260,310 390,480" fill="url(#facet-b)" />
        <polygon points="780,480 520,310 390,480" fill="url(#facet-a)" />
        <path
          d="M210,220 L390,30 L570,220 L390,410 Z"
          fill="none"
          stroke="rgba(255,255,255,0.035)"
          strokeWidth="1"
        />
      </svg>

      {/* Top drag strip */}
      <div
        data-tauri-drag-region
        className="relative z-10 flex h-14 shrink-0 items-center justify-between px-5"
      >
        <div data-tauri-drag-region className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setLang((v) => (v === "vi" ? "en" : "vi"))}
            className="m-press m-grow rounded-full border border-white/10 bg-[#1e1e23] px-2.5 py-1 text-[10px] font-bold uppercase tracking-wider text-zinc-300 hover:bg-white/15 hover:text-white"
          >
            <span key={lang} className="m-swap inline-block">
              {lang.toUpperCase()}
            </span>
          </button>
        </div>

        {/* Circular dark glass minimize / close matching reference */}
        <div className="flex items-center gap-2.5">
          <button
            type="button"
            onClick={() => void handleMinimize()}
            aria-label="Minimize"
            className="group m-press m-grow flex h-9 w-9 items-center justify-center rounded-full border border-white/12 bg-[#1c1c21] text-zinc-200 hover:bg-[#2a2a31] hover:text-white"
          >
            <Minus className="m-icon m-icon-drop h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => void handleClose()}
            aria-label="Close"
            className="group m-press m-grow flex h-9 w-9 items-center justify-center rounded-full border border-white/12 bg-[#1c1c21] text-zinc-200 hover:border-rose-400/50 hover:bg-rose-500/85 hover:text-white"
          >
            <X className="m-icon m-icon-spin h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Main Content */}
      {screen === "setup" && (
        <div className="relative z-10 flex flex-1 flex-col items-center justify-between px-7 pb-6 pt-1">
          <div className="m-stagger flex flex-col items-center text-center [--m-step:80ms] [--m-y:22px]">
            <OverFieldCoreLogo state="healthy" className="h-[88px] w-[88px] [--m-s:0.5]" />
            <h1 className="mt-3 text-xl font-bold tracking-tight text-white">
              Aiorila-LHLauncher
            </h1>
            <p className="mt-1 text-xs text-zinc-400">{t.subtitle}</p>
          </div>

          <div className="m-enter w-full space-y-3.5 rounded-2xl border border-white/[0.09] bg-[#1a1a1f]/95 p-5 shadow-2xl [--m-d:160ms] [--m-y:48px]">
            <div className="space-y-1.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label
                  htmlFor="setup-install-dir"
                  className="text-xs font-medium text-zinc-200"
                >
                  {t.pathLabel}
                </label>
                {driveInfo && (
                  <span className="m-enter-pop rounded-full border border-emerald-400/25 bg-emerald-500/10 px-2.5 py-0.5 text-[10px] font-medium text-emerald-300">
                    {t.freeSpace(driveInfo.root, formatGb(driveInfo.freeBytes))}
                  </span>
                )}
              </div>
              <div className="flex items-center gap-2">
                <input
                  id="setup-install-dir"
                  type="text"
                  value={installDir}
                  onChange={(e) => setInstallDir(e.target.value)}
                  className="m-field h-10 min-w-0 flex-1 rounded-lg border border-white/12 bg-black/40 px-3 font-mono text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-[#F5E400]/60 focus:outline-none focus:ring-2 focus:ring-[#F5E400]/25"
                />
                <button
                  type="button"
                  onClick={() => void handleBrowse()}
                  className="group m-press flex h-10 shrink-0 items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.06] px-3.5 text-xs font-medium text-zinc-100 hover:bg-white/[0.12]"
                >
                  <FolderOpen className="m-icon m-icon-tilt h-3.5 w-3.5" />
                  {t.browse}
                </button>
              </div>
            </div>

            <div className="flex items-center justify-between gap-4 pt-0.5">
              <button
                type="button"
                onClick={() => setCreateShortcut((v) => !v)}
                role="checkbox"
                aria-checked={createShortcut}
                className="group m-press flex items-center gap-2 text-xs text-zinc-300 [--m-press:0.97] hover:text-white"
              >
                <span
                  className={`flex h-4 w-4 items-center justify-center rounded border transition-colors ${
                    createShortcut
                      ? "border-[#F5E400] bg-[#F5E400] text-[#141416]"
                      : "border-white/25 bg-black/40"
                  }`}
                >
                  {createShortcut && <Check className="m-tick h-3 w-3 stroke-[3]" />}
                </span>
                <span>{t.shortcut}</span>
              </button>

              <button
                type="button"
                disabled={!installDir.trim()}
                onClick={() => void handleStart()}
                className="m-press m-lift h-10 shrink-0 rounded-full bg-[#F5E400] px-6 text-xs font-extrabold tracking-wide text-[#141416] shadow-lg hover:bg-[#ffe91a] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {t.startBtn}
              </button>
            </div>

            <p className="border-t border-white/[0.07] pt-2.5 text-[11px] text-zinc-400">
              {t.note}
            </p>
          </div>
        </div>
      )}

      {/* Clean GRYPHLINK Progress Screen (exact visual match to reference Image 1) */}
      {(screen === "progress" || screen === "complete") && (
        <div className="relative z-10 flex flex-1 flex-col items-center justify-between px-6 pb-6">
          <div className="flex flex-1 items-center justify-center pb-4">
            <OverFieldCoreLogo
              state="healthy"
              className="m-enter-pop h-[132px] w-[132px]"
            />
          </div>

          <div className="m-enter w-full rounded-2xl border border-white/[0.09] bg-[#19191d]/95 px-5 py-4 shadow-2xl [--m-d:90ms] [--m-y:48px]">
            <div className="mb-3 flex items-center justify-between gap-4 text-[13px]">
              <div className="flex min-w-0 items-baseline gap-2">
                <span key={progress.stage} className="m-swap truncate font-bold text-white">
                  {progress.stage === "downloading" ? (
                    <>
                      {t.stageLabel.downloading}:{" "}
                      <RollingNumber value={Math.round(clampedPct)} suffix="%" />
                    </>
                  ) : (
                    t.stageLabel[progress.stage]
                  )}
                </span>
                {progress.totalBytes > 0 && (
                  <span className="shrink-0 font-mono text-xs text-zinc-400">
                    ({formatMb(progress.bytesDone)}/{formatMb(progress.totalBytes)})
                  </span>
                )}
              </div>

              {screen === "progress" && progress.stage === "downloading" && (
                <div className="flex shrink-0 items-center gap-2.5 font-mono text-xs text-zinc-300">
                  <span className="inline-flex items-center gap-1">
                    <Zap className="h-3.5 w-3.5 text-zinc-400" />
                    {speedMb >= 10 ? speedMb.toFixed(0) : speedMb.toFixed(1)}{" "}
                    {t.speedUnit}
                  </span>
                  <span className="text-zinc-600">|</span>
                  <span className="inline-flex items-center gap-1">
                    <Clock className="h-3.5 w-3.5 text-zinc-400" />
                    {formatEta(progress.etaSeconds)}
                  </span>
                </div>
              )}
            </div>

            {/* Segmented dark track + crisp white pill fill */}
            <div className="installer-progress-track h-2.5 w-full overflow-hidden rounded-full bg-white/[0.07]">
              <div
                className="m-progress-fill h-full rounded-full bg-white"
                style={{
                  transform: `translateX(${
                    (screen === "complete"
                      ? 100
                      : Math.max(clampedPct, progress.stage === "checking" ? 4 : 0)) - 100
                  }%)`,
                }}
              />
            </div>

            {screen === "complete" && (
              <div className="m-enter mt-3 flex items-center justify-between gap-3">
                <span className="text-xs text-emerald-300">{t.completeDesc}</span>
                <button
                  type="button"
                  onClick={() => {
                    if (isTauri()) {
                      void invoke("launch_installed_launcher", {
                        installDir: installDir.trim(),
                      }).then(() => getCurrentWindow().close());
                    }
                  }}
                  className="m-press m-lift rounded-full bg-[#F5E400] px-4 py-1 text-[11px] font-bold text-[#141416] hover:bg-[#ffe91a]"
                >
                  {t.openLauncher}
                </button>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Error Screen */}
      {screen === "error" && (
        <div className="relative z-10 flex flex-1 flex-col items-center justify-between px-6 pb-6">
          <div className="flex flex-1 items-center justify-center">
            <OverFieldCoreLogo state="error" className="m-enter-pop h-[112px] w-[112px]" />
          </div>

          <div role="alert" className="m-shake w-full space-y-3 rounded-2xl border border-rose-400/25 bg-[#1b1719] p-5 shadow-2xl">
            <div className="flex items-start gap-2.5 text-rose-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" />
              <div className="min-w-0">
                <p className="text-xs font-bold text-white">{t.errorTitle}</p>
                <p className="mt-1 break-words text-[11px] leading-relaxed text-rose-200/90">
                  {errorMsg}
                </p>
              </div>
            </div>
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => setScreen("setup")}
                className="m-press h-9 rounded-full border border-white/15 bg-white/[0.06] px-4 text-xs font-medium text-zinc-100 hover:bg-white/[0.12]"
              >
                {t.changeFolder}
              </button>
              <button
                type="button"
                onClick={() => void handleStart()}
                className="group m-press m-lift flex h-9 items-center gap-1.5 rounded-full bg-[#F5E400] px-5 text-xs font-bold text-[#141416] hover:bg-[#ffe91a]"
              >
                <RefreshCw className="m-icon m-icon-spin h-3.5 w-3.5" />
                {t.retry}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
