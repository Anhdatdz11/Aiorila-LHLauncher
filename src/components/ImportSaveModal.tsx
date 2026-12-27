import { useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FileUp, ShieldCheck } from "lucide-react";

import { Button } from "@/components/ui/button";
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
import { describeError } from "@/lib/errors";
import { AVATAR_OPTIONS } from "@/lib/assets";
import type { Dictionary } from "@/lib/i18n";
import {
  isTauriRuntime,
  type AccountProfile,
  type ImportSaveRequest,
} from "@/lib/launcher-api";
import { cn } from "@/lib/utils";

interface ImportSaveModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  profiles: AccountProfile[];
  dict: Dictionary;
  onImport: (request: ImportSaveRequest) => Promise<void>;
}

function suggestNameFromPath(filePath: string): string {
  const base = filePath.split(/[\\/]/).pop() ?? "";
  const stem = base.replace(/\.(sqlite3|sqlite|db)$/i, "");
  const cleaned = stem
    .replace(/^state_v\d+_/i, "")
    .replace(/^state_/i, "")
    .replace(/[_-]+/g, " ")
    .trim();
  if (!cleaned) return "";
  return cleaned
    .split(/\s+/)
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join(" ")
    .slice(0, 32);
}

export function ImportSaveModal({
  open,
  onOpenChange,
  profiles,
  dict,
  onImport,
}: ImportSaveModalProps) {
  const [sourcePath, setSourcePath] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [avatarId, setAvatarId] = useState(AVATAR_OPTIONS[3].id);
  const [errorText, setErrorText] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const trimmedName = displayName.trim();
  const trimmedPath = sourcePath.trim();
  const duplicate = profiles.some(
    (p) => p.displayName.toLowerCase() === trimmedName.toLowerCase()
  );

  const handleBrowseFile = async () => {
    if (!isTauriRuntime()) return;
    const selected = await openDialog({
      directory: false,
      multiple: false,
      title: dict.accounts.importModalTitle,
      filters: [{ name: "Save", extensions: ["sqlite3", "sqlite", "db"] }],
    });
    if (typeof selected === "string") {
      setSourcePath(selected);
      setErrorText(null);
      if (!displayName.trim()) {
        const suggested = suggestNameFromPath(selected);
        if (suggested) setDisplayName(suggested);
      }
    }
  };

  const validateLocal = (): string | null => {
    if (!trimmedPath) {
      return dict.accounts.pickSave;
    }
    if (trimmedName.length < 2 || trimmedName.length > 32) {
      return dict.errors.nameLength;
    }
    if (/[\\/:*?"<>|]/.test(trimmedName)) {
      return dict.errors.nameChars;
    }
    if (duplicate) {
      return dict.errors.nameTaken;
    }
    return null;
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const issue = validateLocal();
    if (issue) {
      setErrorText(issue);
      return;
    }

    setSubmitting(true);
    setErrorText(null);
    try {
      await onImport({
        sourcePath: trimmedPath,
        displayName: trimmedName,
        avatarId,
      });
      setSourcePath("");
      setDisplayName("");
      onOpenChange(false);
    } catch (err) {
      setErrorText(describeError(err, dict));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{dict.accounts.importModalTitle}</DialogTitle>
          <DialogDescription>{dict.accounts.importModalDesc}</DialogDescription>
        </DialogHeader>

        <form onSubmit={handleSubmit} className="m-stagger space-y-4 [--m-base:90ms]">
          <div className="space-y-1.5">
            <Label htmlFor="import-sqlite-path">{dict.accounts.sourceFileLabel}</Label>
            <div className="flex items-center gap-2">
              <Input
                id="import-sqlite-path"
                value={sourcePath}
                onChange={(e) => {
                  const val = e.target.value;
                  setSourcePath(val);
                  setErrorText(null);
                }}
                placeholder={dict.accounts.sourceFilePlaceholder}
                className="h-9 font-mono text-xs"
              />
              <Button
                type="button"
                variant="outline"
                onClick={() => void handleBrowseFile()}
                className="h-9 shrink-0 gap-1.5"
              >
                <FileUp className="m-icon m-icon-rise h-3.5 w-3.5" />
                {dict.accounts.chooseFile}
              </Button>
            </div>
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="import-profile-name">{dict.accounts.displayNameLabel}</Label>
            <Input
              id="import-profile-name"
              value={displayName}
              onChange={(e) => {
                setDisplayName(e.target.value);
                setErrorText(null);
              }}
              placeholder={dict.accounts.displayNamePlaceholder}
              maxLength={32}
            />
          </div>

          <div className="space-y-2">
            <Label>{dict.accounts.chooseAvatar}</Label>
            <div className="m-stagger grid grid-cols-4 gap-2 [--m-base:160ms] [--m-s:0.7] [--m-step:32ms]">
              {AVATAR_OPTIONS.map((item) => {
                const selected = avatarId === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => setAvatarId(item.id)}
                    className={cn(
                      "group m-press m-lift flex flex-col items-center gap-1 rounded-xl border p-1.5",
                      selected
                        ? "border-[#F5E400] bg-[#F5E400]/15 shadow-[0_0_12px_rgba(245,228,0,0.2)]"
                        : "border-white/10 bg-white/5 hover:border-white/25 hover:bg-white/10"
                    )}
                  >
                    <img
                      src={item.src}
                      alt={item.label}
                      className={cn(
                        "m-icon m-icon-pop h-11 w-11 rounded-lg object-cover",
                        selected && "scale-105"
                      )}
                    />
                    <span className="text-[10px] text-slate-300">{item.label}</span>
                  </button>
                );
              })}
            </div>
          </div>

          <div className="flex items-start gap-2 rounded-xl border border-emerald-400/25 bg-emerald-500/10 px-3 py-2 text-[11px] leading-snug text-emerald-200">
            <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-300" />
            <span>{dict.accounts.importSafeNote}</span>
          </div>

          {errorText && (
            <p
              key={errorText}
              role="alert"
              className="m-shake rounded-lg border border-rose-400/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-200"
            >
              {errorText}
            </p>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              onClick={() => onOpenChange(false)}
            >
              {dict.accounts.cancel}
            </Button>
            <Button type="submit" disabled={submitting}>
              {dict.accounts.importConfirm}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
