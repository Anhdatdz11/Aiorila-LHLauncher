import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Bug,
  CheckCircle2,
  ChevronDown,
  CircleHelp,
  Gamepad2,
  Gauge,
  ImagePlus,
  Lightbulb,
  Loader2,
  MessageSquarePlus,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Unplug,
} from "lucide-react";

import { KnownIssuesList } from "@/components/KnownIssuesList";
import { MyReportsList } from "@/components/MyReportsList";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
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
import { Progress } from "@/components/ui/progress";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { describeError, rawError } from "@/lib/errors";
import { fill, type Dictionary } from "@/lib/i18n";
import {
  launcherApi,
  type FeedbackCategory,
  type FeedbackDiagnosticPreview,
  type FeedbackSubmitResult,
  type FeedbackUploadProgressPayload,
  type FixedComponent,
  type MyReport,
  type VersionSummary,
} from "@/lib/launcher-api";
import { Collapse, RollingNumber } from "@/lib/motion";
import { cn } from "@/lib/utils";

const CATEGORIES = [
  ["bug", Bug],
  ["crash", Unplug],
  ["performance", Gauge],
  ["gameplay", Gamepad2],
  ["suggestion", Lightbulb],
  ["other", CircleHelp],
] as const;

const MAX_IMAGES = 3;
const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
const MAX_TOTAL_BYTES = 20 * 1024 * 1024;
const MAX_TITLE_CHARS = 150;
const MAX_DESC_CHARS = 10_000;

interface SelectedImage {
  id: string;
  /** Points at `file`, so the picture is not kept a second time as text. */
  previewUrl: string;
  file: Blob;
  size: number;
  label: string;
}

type FeedbackTab = "new" | "mine" | "known";

interface FeedbackModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  versions: VersionSummary;
  language: "vi" | "en";
  releaseChannel: string;
  uploadProgress: FeedbackUploadProgressPayload | null;
  /** Images dropped anywhere on the launcher window. */
  droppedImages: File[] | null;
  onDroppedImagesTaken: () => void;
  /** An image is being held over the window right now. */
  imageOverWindow: boolean;
  dict: Dictionary;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
  onUpdateComponent: (component: FixedComponent) => void;
}

function generateSubmissionId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `sub-${Date.now()}-${Math.random().toString(16).slice(2, 14)}`;
}

function verifyImageMagicBytes(bytes: Uint8Array): "image/png" | "image/jpeg" | "image/webp" | null {
  if (bytes.length < 12) return null;
  if (
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47 &&
    bytes[4] === 0x0d &&
    bytes[5] === 0x0a &&
    bytes[6] === 0x1a &&
    bytes[7] === 0x0a
  ) {
    return "image/png";
  }
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    const m = bytes[3];
    if ((m >= 0xe0 && m <= 0xef) || m === 0xdb || m === 0xc0 || m === 0xc2 || m === 0xc4 || m === 0xfe) {
      return "image/jpeg";
    }
  }
  if (
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return "image/webp";
  }
  return null;
}

function readDataUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error ?? new Error("The image could not be read"));
    reader.readAsDataURL(file);
  });
}

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
  }
  return `${Math.max(1, Math.round(bytes / 1024))} KiB`;
}

export function FeedbackModal({
  open,
  onOpenChange,
  versions,
  language,
  releaseChannel,
  uploadProgress,
  droppedImages,
  onDroppedImagesTaken,
  imageOverWindow,
  dict,
  onNotify,
  onUpdateComponent,
}: FeedbackModalProps) {
  const [category, setCategory] = useState<FeedbackCategory | null>(null);
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [steps, setSteps] = useState("");
  const [expected, setExpected] = useState("");
  const [images, setImages] = useState<SelectedImage[]>([]);
  const [includeLauncherLog, setIncludeLauncherLog] = useState(false);
  const [includeBackendLog, setIncludeBackendLog] = useState(false);
  const [includeSystemInfo, setIncludeSystemInfo] = useState(false);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewData, setPreviewData] = useState<FeedbackDiagnosticPreview | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [errorText, setErrorText] = useState<string | null>(null);
  const [result, setResult] = useState<FeedbackSubmitResult | null>(null);
  const [submissionId, setSubmissionId] = useState<string>(() => generateSubmissionId());
  const [tab, setTab] = useState<FeedbackTab>("new");
  const [followUpId, setFollowUpId] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  // Names the earlier report for the author. Added on send, so it never counts as the player's text.
  const followUpLine = followUpId
    ? `${fill(dict.feedback.mine.followUpLine, { id: followUpId })}\n`
    : "";
  const maxDescription = MAX_DESC_CHARS - followUpLine.length;

  // Steps and an expected result only make sense for something that went wrong.
  const reportsProblem = category !== "suggestion" && category !== "other";

  // Release pictures that are no longer attached.
  const liveUrls = useRef<Set<string>>(new Set());
  useEffect(() => {
    const kept = new Set(images.map((img) => img.previewUrl));
    for (const url of liveUrls.current) if (!kept.has(url)) URL.revokeObjectURL(url);
    liveUrls.current = kept;
  }, [images]);

  const resetForm = useCallback(() => {
    setCategory(null);
    setTitle("");
    setDescription("");
    setSteps("");
    setExpected("");
    setImages([]);
    setIncludeLauncherLog(false);
    setIncludeBackendLog(false);
    setIncludeSystemInfo(false);
    setPreviewOpen(false);
    setPreviewData(null);
    setErrorText(null);
    setResult(null);
    setFollowUpId(null);
    setSubmissionId(generateSubmissionId());
  }, []);

  // A sent report is finished: opening the window again starts a new one.
  const sent = result !== null && result.dispatchStatus !== "pending_dispatch";
  useLayoutEffect(() => {
    if (open && sent) resetForm();
    // Only on opening: the player must still see the confirmation after sending.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const startFollowUp = (report: MyReport) => {
    resetForm();
    setCategory(report.category ?? null);
    setTitle(report.title || report.issueTitle?.[language] || "");
    setFollowUpId(report.feedbackId);
    setTab("new");
  };

  const addImageFiles = useCallback(
    async (fileList: File[], attached: SelectedImage[] = images) => {
      if (fileList.length === 0) return;
      setErrorText(null);

      let currentCount = attached.length;
      let currentBytes = attached.reduce((acc, item) => acc + item.size, 0);
      const nextAdded: SelectedImage[] = [];

      for (const file of fileList) {
        if (currentCount >= MAX_IMAGES) {
          setErrorText(dict.feedback.errorTooManyImages);
          break;
        }
        if (file.size <= 0 || file.size > MAX_IMAGE_BYTES) {
          setErrorText(dict.feedback.errorImageTooLarge);
          continue;
        }
        const buf = await file.arrayBuffer();
        const mime = verifyImageMagicBytes(new Uint8Array(buf));
        if (!mime) {
          setErrorText(dict.feedback.errorInvalidImage);
          continue;
        }
        if (currentBytes + buf.byteLength > MAX_TOTAL_BYTES) {
          setErrorText(dict.feedback.errorTotalTooLarge);
          break;
        }
        // A copy: the file on disk may change or disappear before the report is sent.
        const copy = new Blob([buf], { type: mime });
        nextAdded.push({
          id: `${Date.now()}-${Math.random().toString(16).slice(2)}`,
          previewUrl: URL.createObjectURL(copy),
          file: copy,
          size: buf.byteLength,
          label: `screenshot-${String(currentCount + 1).padStart(2, "0")}.${mime === "image/jpeg" ? "jpg" : mime === "image/webp" ? "webp" : "png"}`,
        });
        currentCount += 1;
        currentBytes += buf.byteLength;
      }

      if (nextAdded.length > 0) {
        setImages((prev) => [...prev, ...nextAdded]);
      }
    },
    [dict.feedback, images]
  );

  // Support Ctrl+V image pasting while the dialog is open.
  useEffect(() => {
    if (!open || submitting || result || tab !== "new") return;
    const onPaste = (e: ClipboardEvent) => {
      const items = e.clipboardData?.items;
      if (!items) return;
      const files: File[] = [];
      for (const item of Array.from(items)) {
        if (item.kind === "file") {
          const f = item.getAsFile();
          if (f) files.push(f);
        }
      }
      if (files.length > 0) {
        e.preventDefault();
        void addImageFiles(files);
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [open, submitting, result, tab, addImageFiles]);

  // Images dropped on the window go into the form that is being written, or into a new one.
  useEffect(() => {
    if (!open || !droppedImages) return;
    onDroppedImagesTaken();
    if (submitting) return;
    setTab("new");
    if (result) resetForm();
    void addImageFiles(droppedImages, result ? [] : images);
  }, [open, droppedImages, onDroppedImagesTaken, submitting, result, resetForm, addImageFiles, images]);

  // Refresh diagnostic preview whenever toggled open or checkboxes change.
  useEffect(() => {
    if (!open || !previewOpen) return;
    let alive = true;
    setPreviewLoading(true);
    void launcherApi
      .prepareFeedbackDiagnostics({
        includeLauncherLog,
        includeBackendLog,
        includeSystemInfo,
      })
      .then((data) => {
        if (alive) setPreviewData(data);
      })
      .catch(() => {
        if (alive) setPreviewData(null);
      })
      .finally(() => {
        if (alive) setPreviewLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [open, previewOpen, includeLauncherLog, includeBackendLog, includeSystemInfo]);

  const handleSubmit = async (e?: React.FormEvent) => {
    e?.preventDefault();
    // Spaces or punctuation alone tell the author nothing.
    const written = /[\p{L}\p{N}]/u.test(description);
    if (!category) return;
    if (!title.trim() || !written) {
      setErrorText(
        followUpId && !written ? dict.feedback.mine.followUpRequired : dict.feedback.errorRequired
      );
      return;
    }

    setSubmitting(true);
    setErrorText(null);
    try {
      const res = await launcherApi.submitBetaFeedback({
        submissionId,
        category,
        title: title.trim(),
        description: followUpLine + description.trim(),
        stepsToReproduce: (reportsProblem && steps.trim()) || null,
        expectedResult: (reportsProblem && expected.trim()) || null,
        attachments: await Promise.all(
          images.map(async (img) => ({ base64Data: await readDataUrl(img.file) }))
        ),
        includeLauncherLog,
        includeBackendLog,
        includeSystemInfo,
        previousFeedbackId: followUpId,
      });
      setResult(res);
      if (
        res.dispatchStatus === "awaiting_issue" ||
        res.dispatchStatus === "dispatched" ||
        res.dispatchStatus === "issue_created"
      ) {
        onNotify("success", dict.feedback.savedDispatchedTitle);
      } else {
        onNotify("info", dict.feedback.savedPendingTitle);
      }
    } catch (err) {
      const cancelled = rawError(err).toLowerCase().includes("cancel");
      setErrorText(cancelled ? dict.feedback.errorCancelled : describeError(err, dict));
    } finally {
      setSubmitting(false);
    }
  };

  const handleCancelClick = async () => {
    if (submitting) {
      await launcherApi.cancelBetaFeedback();
      return;
    }
    onOpenChange(false);
  };

  const totalAttachmentBytes = images.reduce((sum, img) => sum + img.size, 0);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && submitting) {
          void launcherApi.cancelBetaFeedback();
          return;
        }
        onOpenChange(next);
      }}
    >
      <DialogContent className="flex max-h-[86vh] w-[680px] max-w-[92vw] flex-col gap-0 overflow-hidden border-white/12 bg-[#161619] p-0 text-zinc-100">
        <DialogHeader className="shrink-0 border-b border-white/[0.08] px-6 py-4 pr-12">
          <DialogTitle className="flex items-center gap-2 text-base font-bold text-white">
            <MessageSquarePlus className="m-enter-pop h-4 w-4 shrink-0 text-[#F5E400] [--m-d:180ms] [--m-r:-60deg]" />
            <span>{dict.feedback.modalTitle}</span>
          </DialogTitle>
          <DialogDescription className="text-xs leading-relaxed text-zinc-400">
            {dict.feedback.modalDesc}
          </DialogDescription>
          <Tabs value={tab} onValueChange={(v) => setTab(v as FeedbackTab)} className="pt-1.5">
            <TabsList>
              <TabsTrigger value="new" disabled={submitting}>
                {dict.feedback.mine.newTab}
              </TabsTrigger>
              <TabsTrigger value="mine" disabled={submitting}>
                {dict.feedback.mine.listTab}
              </TabsTrigger>
              <TabsTrigger value="known" disabled={submitting}>
                {dict.feedback.mine.knownTab}
              </TabsTrigger>
            </TabsList>
          </Tabs>
        </DialogHeader>

        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5 [scrollbar-gutter:stable]">
          {tab === "mine" && (
            <MyReportsList
              language={language}
              dict={dict}
              onStillHappening={startFollowUp}
              onUpdate={(component) => {
                onOpenChange(false);
                onUpdateComponent(component);
              }}
            />
          )}
          {tab === "known" && (
            <KnownIssuesList
              language={language}
              dict={dict}
              onUpdate={(component) => {
                onOpenChange(false);
                onUpdateComponent(component);
              }}
            />
          )}
          {/* Hidden rather than removed, so a half-written report survives a look at the list. */}
          <form
            id="beta-feedback-form"
            onSubmit={(e) => void handleSubmit(e)}
            className={cn("m-stagger space-y-4 [--m-base:100ms]", tab !== "new" && "hidden")}
          >
            {followUpId && !result && (
              <p className="rounded-lg border border-white/10 bg-white/[0.05] px-3 py-2 text-xs text-zinc-200">
                {fill(dict.feedback.mine.followUp, { id: followUpId })}
              </p>
            )}
            {/* Result banner (saved & dispatched vs saved & pending_dispatch) */}
            {result && (
              <div
                className={cn(
                  "space-y-2 rounded-xl border p-3.5 text-xs",
                  result.dispatchStatus === "pending_dispatch" ||
                    result.dispatchStatus === "exhausted"
                    ? "border-amber-400/35 bg-amber-500/10 text-amber-100"
                    : "border-emerald-400/35 bg-emerald-500/10 text-emerald-100"
                )}
              >
                <div className="flex items-center gap-2 font-semibold">
                  {result.dispatchStatus === "pending_dispatch" ||
                  result.dispatchStatus === "exhausted" ? (
                    <AlertTriangle className="m-enter-pop h-4 w-4 text-amber-300 [--m-d:140ms]" />
                  ) : (
                    <CheckCircle2 className="m-enter-pop h-4 w-4 text-emerald-300 [--m-d:140ms]" />
                  )}
                  <span>
                    {result.dispatchStatus === "pending_dispatch" ||
                    result.dispatchStatus === "exhausted"
                      ? dict.feedback.savedPendingTitle
                      : dict.feedback.savedDispatchedTitle}
                  </span>
                </div>
                <p className="leading-relaxed opacity-90">
                  {result.dispatchStatus === "pending_dispatch" ||
                  result.dispatchStatus === "exhausted"
                    ? dict.feedback.savedPendingDesc
                    : dict.feedback.savedDispatchedDesc}
                </p>
                <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                  <span className="font-mono text-[11px] opacity-90">
                    {dict.feedback.feedbackIdLabel}: {result.feedbackId}
                  </span>
                  {result.dispatchStatus === "pending_dispatch" && (
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      disabled={submitting}
                      onClick={() => void handleSubmit()}
                      className="h-7 gap-1.5 text-[11px]"
                    >
                      <RefreshCw className="h-3 w-3" />
                      {dict.feedback.retryDispatchButton}
                    </Button>
                  )}
                </div>
              </div>
            )}

            {!result && (
              <fieldset disabled={submitting} className="space-y-2">
                <legend className="mb-2 text-xs font-medium text-zinc-300">
                  {dict.feedback.categoryLabel}
                </legend>
                {/* Nothing is chosen in advance, so the type is always the player's own choice. */}
                <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                  {CATEGORIES.map(([value, Icon]) => (
                    <label
                      key={value}
                      className={cn(
                        "group flex cursor-pointer items-center gap-2.5 rounded-xl border px-3 py-2.5 transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-[#F5E400]/40",
                        category === value
                          ? "border-[#F5E400]/70 bg-[#F5E400]/10"
                          : "border-white/12 bg-black/25 hover:border-white/25"
                      )}
                    >
                      <input
                        type="radio"
                        name="fb-category"
                        value={value}
                        checked={category === value}
                        onChange={() => {
                          setCategory(value);
                          setErrorText(null);
                        }}
                        className="sr-only"
                      />
                      <Icon
                        className={cn(
                          "h-4 w-4 shrink-0",
                          category === value ? "text-[#F5E400]" : "text-zinc-400"
                        )}
                      />
                      <span className="min-w-0">
                        <span className="block text-xs font-semibold text-zinc-100">
                          {dict.feedback.categories[value]}
                        </span>
                        <span className="block text-[11px] leading-snug text-zinc-400">
                          {dict.feedback.categoryHints[value]}
                        </span>
                      </span>
                    </label>
                  ))}
                </div>
                {!category && (
                  <p className="pt-1 text-xs text-zinc-400">
                    {images.length > 0
                      ? fill(dict.feedback.imagesWaiting, { count: String(images.length) })
                      : dict.feedback.categoryFirst}
                  </p>
                )}
              </fieldset>
            )}

            {/* Hidden once saved: nothing typed here could be sent any more. */}
            {!result && category && (
              <>
                {/* Title */}
                <div className="space-y-1.5">
                  <div className="flex h-4 items-center justify-between gap-2">
                    <Label htmlFor="fb-title" className="text-xs font-medium text-zinc-300">
                      {dict.feedback.titleLabel}
                    </Label>
                    <span className="font-mono text-[10px] text-zinc-500">
                      {title.length}/{MAX_TITLE_CHARS}
                    </span>
                  </div>
                  <Input
                    id="fb-title"
                    value={title}
                    onChange={(e) => {
                      setTitle(e.target.value);
                      setErrorText(null);
                    }}
                    maxLength={MAX_TITLE_CHARS}
                    placeholder={dict.feedback.titlePlaceholder}
                    disabled={submitting}
                    className="h-10 rounded-lg border-white/12 bg-black/35 text-xs text-zinc-100 focus-visible:border-[#F5E400]/60 focus-visible:ring-[#F5E400]/40"
                  />
                </div>

                {/* Description */}
                <div className="space-y-1.5">
                  <div className="flex h-4 items-center justify-between gap-2">
                    <Label htmlFor="fb-desc" className="text-xs font-medium text-zinc-300">
                      {dict.feedback.descriptionLabel}
                    </Label>
                    <span className="font-mono text-[10px] text-zinc-500">
                      {description.length}/{maxDescription}
                    </span>
                  </div>
                  <textarea
                    id="fb-desc"
                    value={description}
                    onChange={(e) => {
                      setDescription(e.target.value);
                      setErrorText(null);
                    }}
                    maxLength={maxDescription}
                    rows={3}
                    disabled={submitting}
                    placeholder={
                      followUpId
                        ? dict.feedback.mine.followUpHint
                        : category === "other"
                          ? dict.feedback.questionPlaceholder
                          : category === "suggestion"
                            ? dict.feedback.suggestionPlaceholder
                            : dict.feedback.descriptionPlaceholder
                    }
                    className="m-field w-full resize-y rounded-lg border hover:border-white/25 border-white/12 bg-black/35 px-3 py-2 text-xs leading-relaxed text-zinc-100 placeholder:text-zinc-500 focus:border-[#F5E400]/60 focus:outline-none focus:ring-2 focus:ring-[#F5E400]/25"
                  />
                </div>

                {/* Optional Steps & Expected Result */}
                {reportsProblem && (
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <div className="space-y-1.5">
                      <div className="flex h-4 items-center">
                        <Label htmlFor="fb-steps" className="text-xs font-medium text-zinc-300">
                          {dict.feedback.stepsLabel}
                        </Label>
                      </div>
                      <textarea
                        id="fb-steps"
                        value={steps}
                        onChange={(e) => setSteps(e.target.value)}
                        maxLength={5000}
                        rows={2}
                        disabled={submitting}
                        placeholder={dict.feedback.stepsPlaceholder}
                        className="m-field w-full resize-y rounded-lg border hover:border-white/25 border-white/12 bg-black/35 px-3 py-2 text-xs leading-relaxed text-zinc-100 placeholder:text-zinc-500 focus:border-[#F5E400]/60 focus:outline-none focus:ring-2 focus:ring-[#F5E400]/25"
                      />
                    </div>
                    <div className="space-y-1.5">
                      <div className="flex h-4 items-center">
                        <Label htmlFor="fb-expected" className="text-xs font-medium text-zinc-300">
                          {dict.feedback.expectedLabel}
                        </Label>
                      </div>
                      <textarea
                        id="fb-expected"
                        value={expected}
                        onChange={(e) => setExpected(e.target.value)}
                        maxLength={5000}
                        rows={2}
                        disabled={submitting}
                        placeholder={dict.feedback.expectedPlaceholder}
                        className="m-field w-full resize-y rounded-lg border hover:border-white/25 border-white/12 bg-black/35 px-3 py-2 text-xs leading-relaxed text-zinc-100 placeholder:text-zinc-500 focus:border-[#F5E400]/60 focus:outline-none focus:ring-2 focus:ring-[#F5E400]/25"
                      />
                    </div>
                  </div>
                )}

                {/* Attachments Dropzone + Ctrl+V + Picker */}
                <div className="space-y-2">
                  <div className="flex h-4 items-center justify-between gap-2">
                    <Label className="text-xs font-medium text-zinc-300">
                      {dict.feedback.attachmentsLabel}
                    </Label>
                    <span className="font-mono text-[10px] text-zinc-400">
                      {images.length}/{MAX_IMAGES} · {formatBytes(totalAttachmentBytes)}
                    </span>
                  </div>
                  {/* The whole launcher window takes dropped images; this shows where they go. */}
                  <div
                    className={cn(
                      "flex flex-col items-center justify-center gap-1.5 group rounded-xl border border-dashed px-4 py-3.5 text-center [transition:scale_460ms_var(--e-pop),border-color_180ms,background-color_180ms]",
                      imageOverWindow
                        ? "border-[#F5E400] bg-[#F5E400]/10 [scale:1.015]"
                        : "border-white/15 bg-black/25 hover:border-white/25"
                    )}
                  >
                    <ImagePlus className={cn("m-icon m-icon-rise h-5 w-5 text-zinc-400", imageOverWindow && "text-[#F5E400] [scale:1.3]")} />
                    <p className="text-xs text-zinc-200">{dict.feedback.dropzoneHint}</p>
                    <p className="text-[10px] text-zinc-500">{dict.feedback.dropzoneSub}</p>
                    <input
                      ref={fileInputRef}
                      type="file"
                      accept="image/png,image/jpeg,image/webp"
                      multiple
                      className="hidden"
                      onChange={(e) => {
                        const files = e.target.files ? Array.from(e.target.files) : [];
                        void addImageFiles(files);
                        e.target.value = "";
                      }}
                    />
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      disabled={submitting || images.length >= MAX_IMAGES}
                      onClick={() => fileInputRef.current?.click()}
                      className="mt-1 h-7 border border-white/15 bg-white/[0.07] px-3 text-[11px] text-zinc-100 hover:bg-white/[0.14]"
                    >
                      {dict.feedback.pickImages}
                    </Button>
                  </div>

                  {images.length > 0 && (
                    <div className="grid grid-cols-3 gap-2.5 pt-1">
                      {images.map((img) => (
                        <div
                          key={img.id}
                          className="group m-enter-pop relative overflow-hidden rounded-lg border border-white/12 bg-black/40"
                        >
                          <img
                            src={img.previewUrl}
                            alt={img.label}
                            className="m-zoom h-24 w-full object-cover"
                          />
                          <div className="flex items-center justify-between bg-black/75 px-2 py-1 text-[10px] text-zinc-300">
                            <span className="truncate">{img.label}</span>
                            <span>{formatBytes(img.size)}</span>
                          </div>
                          <button
                            type="button"
                            aria-label={dict.feedback.removeImage}
                            disabled={submitting}
                            onClick={() =>
                              setImages((prev) => prev.filter((item) => item.id !== img.id))
                            }
                            className="absolute right-1.5 top-1.5 flex h-6 w-6 items-center justify-center rounded-md bg-black/75 text-rose-300 m-press hover:bg-rose-600 hover:text-white"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* Auto-attached versions */}
                <div className="rounded-xl border border-white/[0.08] bg-black/25 p-3">
                  <p className="mb-2 text-[11px] font-medium text-zinc-300">
                    {dict.feedback.versionsTitle}
                  </p>
                  <div className="flex flex-wrap gap-1.5 text-[10px] text-zinc-300">
                    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5">
                      {dict.feedback.labelLauncher}: v{versions.launcherVersion}
                    </span>
                    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5">
                      {dict.feedback.labelGame}: {versions.gameVersion ?? "unknown"}
                    </span>
                    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5">
                      {dict.feedback.labelBackend}: {versions.backendVersion ?? "local"}
                    </span>
                    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5">
                      {dict.feedback.labelChannel}: {releaseChannel}
                    </span>
                    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5">
                      {dict.feedback.labelLanguage}: {language.toUpperCase()}
                    </span>
                  </div>
                </div>

                {/* Optional diagnostic checkboxes (ALL OFF by default) */}
                <div className="space-y-2.5 rounded-xl border border-white/[0.08] bg-black/25 p-3.5">
                  <p className="text-xs font-medium text-zinc-200">
                    {dict.feedback.diagnosticsTitle}
                  </p>

                  <label className="flex cursor-pointer items-center gap-2.5 text-xs text-zinc-300">
                    <Checkbox
                      checked={includeLauncherLog}
                      onCheckedChange={(v) => setIncludeLauncherLog(Boolean(v))}
                      disabled={submitting}
                    />
                    <span>{dict.feedback.includeLauncherLog}</span>
                  </label>

                  <label className="flex cursor-pointer items-center gap-2.5 text-xs text-zinc-300">
                    <Checkbox
                      checked={includeBackendLog}
                      onCheckedChange={(v) => setIncludeBackendLog(Boolean(v))}
                      disabled={submitting}
                    />
                    <span>{dict.feedback.includeBackendLog}</span>
                  </label>

                  <label className="flex cursor-pointer items-center gap-2.5 text-xs text-zinc-300">
                    <Checkbox
                      checked={includeSystemInfo}
                      onCheckedChange={(v) => setIncludeSystemInfo(Boolean(v))}
                      disabled={submitting}
                    />
                    <span>{dict.feedback.includeSystemInfo}</span>
                  </label>

                  <div className="flex items-start gap-2 rounded-lg border border-emerald-400/20 bg-emerald-500/5 px-2.5 py-2 text-[11px] text-emerald-200/90">
                    <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
                    <span>{dict.feedback.privacyNote}</span>
                  </div>

                  <button
                    type="button"
                    onClick={() => setPreviewOpen((v) => !v)}
                    className="flex items-center gap-1.5 text-[11px] font-medium text-[#F5E400] hover:underline"
                  >
                    <ChevronDown
                      className={cn(
                        "h-3.5 w-3.5 [transition:rotate_420ms_var(--e-snap)]",
                        previewOpen && "[rotate:-180deg]"
                      )}
                    />
                    {previewOpen ? dict.feedback.previewToggleHide : dict.feedback.previewToggleShow}
                  </button>

                  <Collapse open={previewOpen}>
                    <div className="rounded-lg border border-white/10 bg-[#0d0d10] p-2.5 font-mono text-[10px] text-zinc-300">
                      {previewLoading ? (
                        <span className="flex items-center gap-1.5 text-zinc-400">
                          <Loader2 className="h-3 w-3 animate-spin" />
                          {dict.feedback.previewLoading}
                        </span>
                      ) : !previewData ||
                        (!previewData.launcherLog &&
                          !previewData.backendLog &&
                          !previewData.systemInfo) ? (
                        <span className="text-zinc-500">{dict.feedback.previewEmpty}</span>
                      ) : (
                        <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-all">
                          {JSON.stringify(previewData, null, 2)}
                        </pre>
                      )}
                    </div>
                  </Collapse>
                </div>
              </>
            )}

            {submitting && (
              <div className="space-y-1.5 rounded-xl border border-white/10 bg-black/30 p-3">
                <div className="flex items-center justify-between text-xs text-zinc-300">
                  <span className="flex items-center gap-2">
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-[#F5E400]" />
                    {dict.feedback.uploadingLabel}
                  </span>
                  <RollingNumber value={Math.round(uploadProgress?.percent ?? 0)} suffix="%" />
                </div>
                <Progress value={uploadProgress?.percent ?? 0} className="h-2" />
              </div>
            )}

            {errorText && (
              <p
                key={errorText}
                role="alert"
                className="m-shake rounded-lg border border-rose-400/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-200"
              >
                {errorText}
              </p>
            )}
          </form>
        </div>

        <DialogFooter className="shrink-0 border-t border-white/[0.08] bg-[#131316]/80 px-6 py-3.5">
          {tab !== "new" ? (
            <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
              {dict.feedback.closeButton}
            </Button>
          ) : result ? (
            <>
              <Button type="button" variant="ghost" disabled={submitting} onClick={resetForm}>
                {dict.feedback.sendAnotherButton}
              </Button>
              <Button
                type="button"
                onClick={() => void handleCancelClick()}
                className="bg-[#F5E400] text-black hover:bg-[#e5d500]"
              >
                {submitting ? dict.feedback.cancelButton : dict.feedback.closeButton}
              </Button>
            </>
          ) : (
            <>
              <Button
                type="button"
                variant="ghost"
                onClick={() => void handleCancelClick()}
              >
                {dict.feedback.cancelButton}
              </Button>
              <Button
                type="submit"
                form="beta-feedback-form"
                disabled={submitting || !category}
                className="bg-[#F5E400] font-semibold text-black hover:bg-[#e5d500]"
              >
                {submitting && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />}
                {dict.feedback.submitButton}
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
