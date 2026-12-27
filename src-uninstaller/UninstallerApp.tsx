import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  Check,
  CircleCheck,
  CircleDashed,
  CircleMinus,
  CircleX,
  Minus,
  ShieldCheck,
  X,
} from "lucide-react";

import { OverFieldCoreLogo } from "@/components/OverFieldCoreLogo";
import { useAmbientMotion } from "@/lib/motion";
import { cn } from "@/lib/utils";

import { COPY } from "./copy";
import {
  COMPONENTS,
  PLAYER_DATA,
  PRESETS,
  formatBytes,
  isCustomized,
  totals,
  type Component,
  type ComponentResult,
  type Inventory,
  type Lang,
  type Outcome,
  type Preset,
  type Progress,
  type Running,
} from "./model";

type Screen = "scanning" | "choose" | "removing" | "result" | "error";
type Dialog =
  | { kind: "data" }
  | { kind: "game"; processes: Running[] }
  | { kind: "still"; processes: Running[] };

const MAX_ROWS = 60;

const STATUS_STYLE: Record<ComponentResult["status"], [typeof CircleCheck, string]> = {
  removed: [CircleCheck, "text-emerald-300"],
  skipped: [CircleMinus, "text-amber-300"],
  failed: [CircleX, "text-rose-300"],
  already_absent: [CircleDashed, "text-zinc-400"],
};

function Tick({ on, danger }: { on: boolean; danger?: boolean }) {
  return (
    <span
      className={cn(
        "flex h-4 w-4 shrink-0 items-center justify-center rounded border transition-colors",
        on
          ? danger
            ? "border-rose-400 bg-rose-400 text-[#141416]"
            : "border-[#F5E400] bg-[#F5E400] text-[#141416]"
          : "border-white/30 bg-black/40"
      )}
    >
      {on && <Check className="m-tick h-3 w-3 stroke-[3]" />}
    </span>
  );
}

function PrimaryButton({
  danger,
  className,
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement> & { danger?: boolean }) {
  return (
    <button
      type="button"
      {...props}
      className={cn(
        "m-press m-lift h-10 shrink-0 rounded-full px-6 text-xs font-extrabold tracking-wide shadow-lg disabled:cursor-not-allowed disabled:opacity-40",
        danger
          ? "bg-rose-500 text-white hover:bg-rose-400"
          : "bg-[#F5E400] text-[#141416] hover:bg-[#ffe91a]",
        className
      )}
    />
  );
}

function QuietButton({ className, ...props }: React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      {...props}
      className={cn(
        "m-press h-10 shrink-0 rounded-full border border-white/15 bg-white/[0.06] px-5 text-xs font-semibold text-zinc-100 hover:bg-white/[0.12] disabled:cursor-not-allowed disabled:opacity-40",
        className
      )}
    />
  );
}

/** One path with a detail beside it. The end of a long path matters most, so it wraps. */
function PathRow({ path, detail, tone }: { path: string; detail?: ReactNode; tone?: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3 py-0.5">
      <span className="min-w-0 select-text break-all font-mono text-[11px] leading-snug text-zinc-300">
        {path}
      </span>
      {detail && <span className={cn("shrink-0 text-[11px] text-zinc-400", tone)}>{detail}</span>}
    </div>
  );
}

function Modal({
  title,
  children,
  actions,
  onDismiss,
}: {
  title: string;
  children: ReactNode;
  actions: ReactNode;
  onDismiss: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const dismiss = useRef(onDismiss);
  dismiss.current = onDismiss;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    box.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") dismiss.current();
      if (e.key !== "Tab" || !box.current) return;
      const items = box.current.querySelectorAll<HTMLElement>("button:not(:disabled)");
      const edge = e.shiftKey ? items[0] : items[items.length - 1];
      if (document.activeElement === edge || document.activeElement === box.current) {
        e.preventDefault();
        (e.shiftKey ? items[items.length - 1] : items[0])?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      before?.focus();
    };
  }, []);
  return (
    <div className="m-backdrop absolute inset-0 z-30 flex items-center justify-center rounded-[14px] bg-black/70 p-8">
      <div
        ref={box}
        tabIndex={-1}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="dialog-title"
        className="m-panel w-full max-w-[460px] rounded-2xl border border-white/12 bg-[#1c1c21] p-6 shadow-2xl outline-none"
      >
        <div className="flex items-center gap-3">
          <AlertTriangle className="h-5 w-5 shrink-0 text-rose-300" />
          <h2 id="dialog-title" className="text-base font-bold text-white">
            {title}
          </h2>
        </div>
        <div className="mt-3 space-y-3 text-[13px] leading-relaxed text-zinc-300">{children}</div>
        <div className="mt-5 flex justify-end gap-2.5">{actions}</div>
      </div>
    </div>
  );
}

export function UninstallerApp() {
  const [lang, setLang] = useState<Lang>("vi");
  const [screen, setScreen] = useState<Screen>("scanning");
  const [inv, setInv] = useState<Inventory | null>(null);
  const [hashed, setHashed] = useState(0);
  const [preset, setPreset] = useState<Preset>("launcher");
  const [selected, setSelected] = useState<ReadonlySet<Component>>(new Set(PRESETS.launcher));
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [acknowledged, setAcknowledged] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [blocking, setBlocking] = useState<Running[]>([]);
  /** What the user already agreed to for the current selection; a retry does not ask again. */
  const consent = useRef({ data: false, game: false });

  const t = COPY[lang];
  useAmbientMotion(false);

  const chooseLang = (next: Lang) => {
    setLang(next);
    document.documentElement.lang = next;
    void invoke("set_language", { language: next });
  };

  const scan = useCallback(async () => {
    setHashed(0);
    const found = await invoke<Inventory>("load_inventory");
    setInv(found);
    return found;
  }, []);

  useEffect(() => {
    const stops = [
      listen<number>("uninstall://scan", (e) => setHashed(e.payload)),
      listen<Progress>("uninstall://progress", (e) => setProgress(e.payload)),
    ];
    scan()
      .then((found) => {
        const next: Lang = found.language === "en" ? "en" : "vi";
        setLang(next);
        document.documentElement.lang = next;
        setScreen("choose");
      })
      .catch((e) => {
        setFailure(String(e));
        setScreen("error");
      });
    return () => stops.forEach((s) => void s.then((stop) => stop()));
  }, [scan]);

  // Most files can go while the launcher stays open, so this depends on the selection.
  useEffect(() => {
    if (!inv || screen !== "choose") return;
    let current = true;
    void invoke<Running[]>("programs_to_close", { components: [...selected] }).then((found) => {
      if (current) setBlocking(found);
    });
    return () => {
      current = false;
    };
  }, [inv, selected, screen]);

  const total = useMemo(
    () => (inv ? totals(inv, selected) : { files: 0, bytes: 0 }),
    [inv, selected]
  );
  const ownSize = (c: Component) => (inv ? totals(inv, new Set([c])) : { files: 0, bytes: 0 });
  const hasEntry = (c: Component) => inv?.locations.some((l) => l.component === c) ?? false;
  const kept = inv?.kept.filter((k) => k.components.some((c) => selected.has(c))) ?? [];
  const canStart = COMPONENTS.some((c) => selected.has(c) && hasEntry(c));
  const customized = isCustomized(preset, selected);
  const closing = [
    ...new Set(blocking.filter((r) => r.kind !== "game").map((r) => t.kinds[r.kind])),
  ];

  const pickPreset = (next: Preset) => {
    setPreset(next);
    setSelected(new Set(PRESETS[next]));
  };
  const toggle = (c: Component) => {
    const next = new Set(selected);
    if (!next.delete(c)) next.add(c);
    setSelected(next);
  };

  const run = async (rescan: boolean) => {
    setDialog(null);
    setProgress(null);
    setCancelling(false);
    setScreen("removing");
    try {
      if (rescan) await scan();
      const result = await invoke<Outcome>("start_uninstall", {
        request: {
          components: [...selected],
          confirmDataLoss: consent.current.data,
          stopGame: consent.current.game,
        },
      });
      const refused = result.refused;
      if (refused) {
        setScreen("choose");
        if (refused.code === "game_running") {
          setDialog({ kind: "game", processes: refused.processes });
        } else if (refused.code === "still_running") {
          setDialog({ kind: "still", processes: refused.processes });
        }
        return;
      }
      setOutcome(result);
      setScreen("result");
    } catch (e) {
      setFailure(String(e));
      setScreen("error");
    }
  };

  /** Asks whatever still needs an answer, then starts. Nothing is deleted before that. */
  const begin = async () => {
    const losing = PLAYER_DATA.some((c) => selected.has(c) && hasEntry(c));
    if (losing && !consent.current.data) {
      setAcknowledged(false);
      setDialog({ kind: "data" });
      return;
    }
    // Nothing found to lose, so there is nothing to ask about.
    consent.current.data = true;
    if (!consent.current.game) {
      const found = await invoke<Running[]>("programs_to_close", { components: [...selected] });
      const games = found.filter((r) => r.kind === "game");
      if (games.length > 0) {
        setDialog({ kind: "game", processes: games });
        return;
      }
    }
    await run(false);
  };

  const start = () => {
    consent.current = { data: false, game: false };
    void begin();
  };

  const closeWindow = () => void getCurrentWindow().close();
  const cancelRun = () => {
    setCancelling(true);
    void invoke("cancel_uninstall");
  };

  const saveReport = async () => {
    const path = await saveDialog({
      defaultPath: "Aiorila-LHLauncher-uninstall.txt",
      filters: [{ name: "Text", extensions: ["txt"] }],
    });
    if (path) await invoke("save_report", { path }).catch((e) => setFailure(String(e)));
  };

  const report = outcome?.report ?? null;
  const unfinished = report?.results.some((r) => r.leftFiles > 0) ?? false;
  const percent = progress?.totalFiles ? (progress.doneFiles / progress.totalFiles) * 100 : 0;
  const removesLauncher = selected.has("launcher");

  return (
    <div className="relative flex h-full w-full flex-col overflow-hidden rounded-[14px] border border-white/[0.08] bg-[#141417] text-zinc-100">
      <svg
        aria-hidden="true"
        viewBox="0 0 960 660"
        preserveAspectRatio="xMidYMid slice"
        className="pointer-events-none absolute inset-0 h-full w-full"
      >
        <rect width="960" height="660" fill="#151518" />
        <polygon points="0,0 360,0 220,360 0,260" fill="#fff" fillOpacity="0.018" />
        <polygon points="960,0 600,0 740,370 960,250" fill="#000" fillOpacity="0.12" />
        <polygon points="960,660 640,430 480,660" fill="#fff" fillOpacity="0.014" />
      </svg>

      <header
        data-tauri-drag-region
        className="relative z-10 flex h-14 shrink-0 items-center justify-between pl-5 pr-4"
      >
        <div data-tauri-drag-region className="flex items-center gap-3">
          <OverFieldCoreLogo
            state={screen === "error" || unfinished ? "error" : "healthy"}
            className="pointer-events-none h-8 w-8"
          />
          <h1 data-tauri-drag-region className="text-sm font-bold text-white">
            {t.title}
          </h1>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => chooseLang(lang === "vi" ? "en" : "vi")}
            aria-label={lang === "vi" ? "Switch to English" : "Chuyển sang tiếng Việt"}
            className="m-press mr-1 rounded-full border border-white/10 bg-[#1e1e23] px-2.5 py-1 text-[10px] font-bold tracking-wider text-zinc-300 hover:bg-white/15 hover:text-white"
          >
            {lang.toUpperCase()}
          </button>
          <button
            type="button"
            onClick={() => void getCurrentWindow().minimize()}
            aria-label={t.minimize}
            className="group m-press flex h-8 w-8 items-center justify-center rounded-full border border-white/12 bg-[#1c1c21] text-zinc-200 hover:bg-[#2a2a31] hover:text-white"
          >
            <Minus className="m-icon m-icon-drop h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={screen === "removing" ? cancelRun : closeWindow}
            aria-label={screen === "removing" ? t.cancel : t.close}
            className="group m-press flex h-8 w-8 items-center justify-center rounded-full border border-white/12 bg-[#1c1c21] text-zinc-200 hover:border-rose-400/50 hover:bg-rose-500/85 hover:text-white"
          >
            <X className="m-icon m-icon-spin h-4 w-4" />
          </button>
        </div>
      </header>

      {screen === "scanning" && (
        <main className="relative z-10 flex flex-1 flex-col items-center justify-center gap-4 pb-14">
          <OverFieldCoreLogo state="transitioning" className="h-24 w-24" />
          <p className="text-sm font-semibold text-white">{t.scanning}</p>
          {hashed > 0 && (
            <p className="text-xs text-zinc-400">{t.scanningHint(formatBytes(hashed, lang))}</p>
          )}
        </main>
      )}

      {screen === "choose" && inv && (
        <main className="relative z-10 flex min-h-0 flex-1 flex-col px-5 pb-5">
          <div role="radiogroup" aria-label={t.title} className="grid grid-cols-4 gap-2.5">
            {(Object.keys(PRESETS) as Preset[]).map((p) => (
              <button
                key={p}
                type="button"
                role="radio"
                aria-checked={preset === p}
                onClick={() => pickPreset(p)}
                className={cn(
                  "m-press rounded-xl border px-3.5 py-2.5 text-left [--m-press:0.98]",
                  preset === p
                    ? "border-[#F5E400]/70 bg-[#F5E400]/[0.09]"
                    : "border-white/[0.09] bg-[#1a1a1f] hover:border-white/20 hover:bg-[#202026]"
                )}
              >
                <span className="block text-[13px] font-bold text-white">
                  {t.presets[p].name}
                  {preset === p && customized && (
                    <span className="ml-1.5 font-semibold text-[#F5E400]">{t.customized}</span>
                  )}
                </span>
                <span className="mt-0.5 block text-[11px] leading-snug text-zinc-400">
                  {t.presets[p].hint}
                </span>
              </button>
            ))}
          </div>

          <div className="mt-3 grid min-h-0 flex-1 grid-cols-[400px_1fr] gap-3">
            <section
              aria-label={t.chooseHeading}
              className="flex min-h-0 flex-col overflow-y-auto rounded-xl border border-white/[0.09] bg-[#1a1a1f] py-1"
            >
              {COMPONENTS.map((c) => {
                const size = ownSize(c);
                const on = selected.has(c);
                const found = hasEntry(c);
                return (
                  <button
                    key={c}
                    type="button"
                    role="checkbox"
                    aria-checked={on}
                    onClick={() => toggle(c)}
                    className="flex flex-1 items-center gap-3 px-4 py-px text-left hover:bg-white/[0.05]"
                  >
                    <Tick on={on} danger={PLAYER_DATA.includes(c)} />
                    <span className="min-w-0 flex-1">
                      <span
                        className={cn(
                          "block text-[12.5px] font-semibold leading-tight",
                          on ? "text-white" : "text-zinc-300"
                        )}
                      >
                        {t.components[c].name}
                      </span>
                      <span className="block truncate text-[11px] leading-tight text-zinc-400">
                        {t.components[c].hint}
                      </span>
                    </span>
                    <span
                      className={cn(
                        "shrink-0 text-right text-[11px] tabular-nums",
                        found ? "text-zinc-300" : "text-zinc-500"
                      )}
                    >
                      {found && size.files > 0
                        ? formatBytes(size.bytes, lang)
                        : found
                          ? t.registry
                          : t.nothingFound}
                    </span>
                  </button>
                );
              })}
            </section>

            <section
              aria-label={t.previewHeading}
              className="flex min-h-0 flex-col rounded-xl border border-white/[0.09] bg-[#1a1a1f]"
            >
              <div className="flex items-end justify-between border-b border-white/[0.08] px-4 pb-3 pt-3.5">
                <div>
                  <p className="text-[11px] text-zinc-400">{t.willFree}</p>
                  <p aria-live="polite" className="text-2xl font-bold tabular-nums leading-tight text-white">
                    {formatBytes(total.bytes, lang)}
                  </p>
                </div>
                <p className="pb-0.5 text-xs tabular-nums text-zinc-300">{t.files(total.files)}</p>
              </div>
              <div className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-3">
                {!canStart && (
                  <p className="text-xs text-zinc-400">
                    {selected.size === 0 ? t.pickSomething : t.nothingToRemove}
                  </p>
                )}
                {COMPONENTS.filter((c) => selected.has(c) && hasEntry(c)).map((c) => {
                  const rows = inv.locations.filter((l) => l.component === c);
                  return (
                    <div key={c}>
                      <h3 className="text-xs font-bold text-white">{t.components[c].name}</h3>
                      {rows.slice(0, MAX_ROWS).map((l) => (
                        <PathRow
                          key={l.path}
                          path={l.path}
                          detail={
                            l.files > 0
                              ? `${t.files(l.files)}, ${formatBytes(l.bytes, lang)}`
                              : t.registry
                          }
                        />
                      ))}
                      {rows.length > MAX_ROWS && (
                        <p className="text-[11px] text-zinc-400">{t.more(rows.length - MAX_ROWS)}</p>
                      )}
                    </div>
                  );
                })}
                {kept.length > 0 && (
                  <div className="border-t border-white/[0.08] pt-3">
                    <h3 className="flex items-center gap-1.5 text-xs font-bold text-emerald-300">
                      <ShieldCheck className="h-3.5 w-3.5" />
                      {t.keptHeading}
                    </h3>
                    <p className="mb-1 text-[11px] text-zinc-400">{t.keptHint}</p>
                    {kept.slice(0, MAX_ROWS).map((k) => (
                      <PathRow key={k.path + k.reason} path={k.path} detail={t.reasons[k.reason]} />
                    ))}
                    {kept.length > MAX_ROWS && (
                      <p className="text-[11px] text-zinc-400">{t.more(kept.length - MAX_ROWS)}</p>
                    )}
                  </div>
                )}
              </div>
            </section>
          </div>

          <footer className="mt-3 flex items-center justify-between gap-4">
            <p className="min-w-0 text-[11px] leading-snug text-zinc-400">
              {closing.length > 0 && canStart && t.runningNote(closing.join(", "))}
            </p>
            <div className="flex gap-2.5">
              <QuietButton onClick={closeWindow}>{t.cancel}</QuietButton>
              <PrimaryButton disabled={!canStart} onClick={start}>
                {removesLauncher ? t.uninstall : t.clean}
              </PrimaryButton>
            </div>
          </footer>
        </main>
      )}

      {screen === "removing" && (
        <main className="relative z-10 flex flex-1 flex-col items-center justify-between px-6 pb-6">
          <div className="flex flex-1 items-center">
            <OverFieldCoreLogo
              state="transitioning"
              progress={percent}
              className="m-enter-pop h-32 w-32"
            />
          </div>
          <div className="m-enter w-full rounded-2xl border border-white/[0.09] bg-[#1a1a1f] px-5 py-4">
            <div className="flex items-baseline justify-between gap-4">
              <p aria-live="polite" className="text-[13px] font-bold text-white">
                {cancelling
                  ? t.cancelling
                  : progress
                    ? `${t.removing}: ${t.components[progress.component].name}`
                    : t.stopping}
              </p>
              {progress && (
                <p className="text-xs tabular-nums text-zinc-300">
                  {progress.doneFiles.toLocaleString(lang)}/{t.files(progress.totalFiles)} ·{" "}
                  {t.freed(formatBytes(progress.freedBytes, lang))}
                </p>
              )}
            </div>
            <div
              role="progressbar"
              aria-valuenow={Math.round(percent)}
              aria-valuemin={0}
              aria-valuemax={100}
              className="mt-3 h-2.5 overflow-hidden rounded-full bg-white/[0.08]"
            >
              <div
                className="m-progress-fill h-full rounded-full bg-white"
                style={{ transform: `translateX(${percent - 100}%)` }}
              />
            </div>
            <div className="mt-3 flex min-h-10 items-center justify-between gap-4">
              <div className="min-w-0">
                <p className="truncate font-mono text-[11px] text-zinc-400">{progress?.path}</p>
                {progress && progress.problems > 0 && (
                  <p className="mt-0.5 text-[11px] font-semibold text-rose-300">
                    {t.problems(progress.problems)}
                  </p>
                )}
              </div>
              <QuietButton disabled={cancelling} onClick={cancelRun}>
                {t.cancel}
              </QuietButton>
            </div>
          </div>
        </main>
      )}

      {screen === "result" && report && (
        <main className="relative z-10 flex min-h-0 flex-1 flex-col px-5 pb-5">
          <div className="m-enter flex items-center gap-4 pb-4 pl-1">
            {unfinished || report.cancelled ? (
              <AlertTriangle className="h-9 w-9 shrink-0 text-amber-300" />
            ) : (
              <CircleCheck className="h-9 w-9 shrink-0 text-emerald-300" />
            )}
            <div>
              <h2 className="text-lg font-bold text-white">
                {report.cancelled ? t.cancelledTitle : unfinished ? t.partialTitle : t.doneTitle}
                <span className="ml-2.5 text-sm font-semibold text-zinc-300">
                  {t.freed(formatBytes(report.freedBytes, lang))}
                </span>
              </h2>
              <p className="text-xs text-zinc-400">
                {report.cancelled
                  ? t.cancelledNote
                  : unfinished
                    ? t.partialNote
                    : report.selfPending && t.selfPending}
                {report.selfKept && ` ${t.selfKept}`}
              </p>
            </div>
          </div>
          <div className="grid min-h-0 flex-1 grid-cols-[400px_1fr] gap-3">
            <section className="overflow-y-auto rounded-xl border border-white/[0.09] bg-[#1a1a1f] py-1.5">
              {COMPONENTS.map((c) => report.results.find((r) => r.component === c))
                .filter((r) => r !== undefined)
                .map((r) => {
                  const [Icon, tone] = STATUS_STYLE[r.status];
                  const detail = [
                    r.removedFiles > 0 &&
                      r.component !== "game_registry" &&
                      t.removedDetail(t.files(r.removedFiles), formatBytes(r.removedBytes, lang)),
                    r.leftFiles > 0 && t.leftDetail(t.files(r.leftFiles)),
                  ]
                    .filter(Boolean)
                    .join(" · ");
                  return (
                    <div key={r.component} className="flex items-center gap-3 px-4 py-2">
                      <Icon className={cn("h-4 w-4 shrink-0", tone)} />
                      <div className="min-w-0 flex-1">
                        <p className="text-[12.5px] font-semibold leading-tight text-white">
                          {t.components[r.component].name}
                        </p>
                        {detail && <p className="text-[11px] leading-tight text-zinc-400">{detail}</p>}
                      </div>
                      <span className={cn("shrink-0 text-[11px] font-semibold", tone)}>
                        {t.status[r.status]}
                      </span>
                    </div>
                  );
                })}
            </section>
            <section className="space-y-3 overflow-y-auto rounded-xl border border-white/[0.09] bg-[#1a1a1f] px-4 py-3">
              {report.problems.length > 0 && (
                <div>
                  <h3 className="text-xs font-bold text-rose-300">{t.notRemoved}</h3>
                  {report.problems.slice(0, MAX_ROWS).map((p) => (
                    <PathRow
                      key={p.path}
                      path={p.path}
                      detail={t.reasons[p.reason]}
                      tone="text-rose-300"
                    />
                  ))}
                  {report.problems.length > MAX_ROWS && (
                    <p className="text-[11px] text-zinc-400">
                      {t.more(report.problems.length - MAX_ROWS)}
                    </p>
                  )}
                </div>
              )}
              {report.kept.length > 0 && (
                <div>
                  <h3 className="flex items-center gap-1.5 text-xs font-bold text-emerald-300">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    {t.keptDone}
                  </h3>
                  {report.kept.slice(0, MAX_ROWS).map((k) => (
                    <PathRow key={k.path + k.reason} path={k.path} detail={t.reasons[k.reason]} />
                  ))}
                </div>
              )}
              {outcome?.logPath && (
                <div>
                  <h3 className="text-xs font-bold text-white">{t.logSaved}</h3>
                  <PathRow path={outcome.logPath} />
                </div>
              )}
            </section>
          </div>
          <footer className="mt-3 flex items-center justify-between gap-4">
            <p className="min-w-0 truncate text-[11px] text-rose-300">{failure}</p>
            <div className="flex gap-2.5">
              {!outcome?.logPath && (
                <QuietButton onClick={() => void saveReport()}>{t.saveReport}</QuietButton>
              )}
              {!removesLauncher && !outcome?.launcherOpen && inv?.launcherDir && (
                <QuietButton
                  onClick={() => void invoke("open_launcher").catch((e) => setFailure(String(e)))}
                >
                  {t.openLauncher}
                </QuietButton>
              )}
              {unfinished && (
                <PrimaryButton onClick={() => void run(true)}>{t.retry}</PrimaryButton>
              )}
              {unfinished ? (
                <QuietButton onClick={closeWindow}>{t.close}</QuietButton>
              ) : (
                <PrimaryButton onClick={closeWindow}>{t.close}</PrimaryButton>
              )}
            </div>
          </footer>
        </main>
      )}

      {screen === "error" && (
        <main className="relative z-10 flex flex-1 flex-col items-center justify-center gap-4 px-16 pb-14 text-center">
          <OverFieldCoreLogo state="error" className="h-24 w-24" />
          <p className="text-sm font-semibold text-white">{inv ? t.otherError : t.scanFailed}</p>
          <p className="select-text break-all font-mono text-[11px] text-zinc-400">{failure}</p>
          <QuietButton onClick={closeWindow}>{t.close}</QuietButton>
        </main>
      )}

      {dialog?.kind === "data" && (
        <Modal
          title={t.dataTitle}
          onDismiss={() => setDialog(null)}
          actions={
            <>
              <QuietButton onClick={() => setDialog(null)}>{t.back}</QuietButton>
              <PrimaryButton
                danger
                disabled={!acknowledged}
                onClick={() => {
                  consent.current.data = true;
                  setDialog(null);
                  void begin();
                }}
              >
                {t.dataConfirm}
              </PrimaryButton>
            </>
          }
        >
          <p>{t.dataBody}</p>
          <ul className="space-y-1">
            {PLAYER_DATA.filter((c) => selected.has(c) && hasEntry(c)).map((c) => (
              <li key={c} className="flex justify-between rounded-lg bg-black/30 px-3 py-2">
                <span className="font-semibold text-white">{t.components[c].name}</span>
                <span className="tabular-nums text-zinc-300">
                  {t.files(ownSize(c).files)}, {formatBytes(ownSize(c).bytes, lang)}
                </span>
              </li>
            ))}
          </ul>
          <button
            type="button"
            role="checkbox"
            aria-checked={acknowledged}
            onClick={() => setAcknowledged((v) => !v)}
            className="flex items-center gap-2.5 py-1 text-left font-semibold text-white"
          >
            <Tick on={acknowledged} danger />
            {t.dataAck}
          </button>
        </Modal>
      )}

      {(dialog?.kind === "game" || dialog?.kind === "still") && (
        <Modal
          title={dialog.kind === "game" ? t.gameTitle : t.stillRunningTitle}
          onDismiss={() => setDialog(null)}
          actions={
            <>
              <QuietButton onClick={() => setDialog(null)}>{t.back}</QuietButton>
              <PrimaryButton
                danger={dialog.kind === "game"}
                onClick={() => {
                  if (dialog.kind === "game") consent.current.game = true;
                  void run(false);
                }}
              >
                {dialog.kind === "game" ? t.gameStop : t.tryAgain}
              </PrimaryButton>
            </>
          }
        >
          <p>{dialog.kind === "game" ? t.gameBody : t.stillRunningBody}</p>
          <div className="max-h-40 overflow-y-auto rounded-lg bg-black/30 px-3 py-2">
            {dialog.processes.map((p) => (
              <PathRow key={p.pid} path={p.path} detail={t.kinds[p.kind]} />
            ))}
          </div>
        </Modal>
      )}
    </div>
  );
}
