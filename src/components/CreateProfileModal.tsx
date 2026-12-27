import { useState } from "react";
import { Copy, KeyRound } from "lucide-react";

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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { describeError } from "@/lib/errors";
import { AVATAR_OPTIONS } from "@/lib/assets";
import type { Dictionary } from "@/lib/i18n";
import type { AccountProfile, CreateProfileRequest } from "@/lib/launcher-api";
import { cn } from "@/lib/utils";

interface CreateProfileModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  profiles: AccountProfile[];
  dict: Dictionary;
  onCreate: (request: CreateProfileRequest) => Promise<void>;
}

export function CreateProfileModal({
  open,
  onOpenChange,
  profiles,
  dict,
  onCreate,
}: CreateProfileModalProps) {
  const [displayName, setDisplayName] = useState("");
  const [avatarId, setAvatarId] = useState(AVATAR_OPTIONS[2].id);
  const [mode, setMode] = useState<"new_save" | "clone_save">("new_save");
  const [sourceProfileId, setSourceProfileId] = useState<string>(
    profiles[0]?.id ?? ""
  );
  const [errorText, setErrorText] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const trimmed = displayName.trim();
  const duplicate = profiles.some(
    (p) => p.displayName.toLowerCase() === trimmed.toLowerCase()
  );

  const validateLocal = (): string | null => {
    if (trimmed.length < 2 || trimmed.length > 32) {
      return dict.errors.nameLength;
    }
    if (/[\\/:*?"<>|]/.test(trimmed)) {
      return dict.errors.nameChars;
    }
    if (duplicate) {
      return dict.errors.nameTaken;
    }
    if (mode === "clone_save" && !sourceProfileId) {
      return dict.accounts.pickSource;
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
      await onCreate({
        displayName: trimmed,
        avatarId,
        saveMode:
          mode === "new_save"
            ? { mode: "new_save" }
            : {
                mode: "clone_save",
                sourceProfileId: sourceProfileId || profiles[0]?.id || "",
              },
      });
      setDisplayName("");
      setMode("new_save");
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
          <DialogTitle>{dict.accounts.createModalTitle}</DialogTitle>
          <DialogDescription>{dict.accounts.createModalDesc}</DialogDescription>
        </DialogHeader>

        <form onSubmit={handleSubmit} className="m-stagger space-y-4 [--m-base:90ms]">
          <div className="space-y-1.5">
            <Label htmlFor="profile-name">{dict.accounts.displayNameLabel}</Label>
            <Input
              id="profile-name"
              value={displayName}
              onChange={(e) => {
                setDisplayName(e.target.value);
                setErrorText(null);
              }}
              placeholder={dict.accounts.displayNamePlaceholder}
              maxLength={32}
              autoFocus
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

          <div className="space-y-2">
            <Label>{dict.accounts.saveInitMode}</Label>
            <div className="grid grid-cols-2 gap-2.5">
              <button
                type="button"
                onClick={() => setMode("new_save")}
                className={cn(
                  "group m-press m-lift flex flex-col items-start gap-1 rounded-xl border p-3 text-left [--m-press:0.97]",
                  mode === "new_save"
                    ? "border-[#F5E400] bg-[#F5E400]/10"
                    : "border-white/10 bg-white/5 hover:bg-white/10"
                )}
              >
                <div className="flex items-center gap-1.5 text-xs font-semibold text-white">
                  <KeyRound className="m-icon m-icon-tilt h-3.5 w-3.5 text-[#F5E400]" />
                  {dict.accounts.newSave}
                </div>
                <p className="text-[11px] leading-snug text-slate-400">
                  {dict.accounts.newSaveDesc}
                </p>
              </button>

              <button
                type="button"
                disabled={profiles.length === 0}
                onClick={() => {
                  setMode("clone_save");
                  if (!sourceProfileId && profiles[0]) {
                    setSourceProfileId(profiles[0].id);
                  }
                }}
                className={cn(
                  "group m-press m-lift flex flex-col items-start gap-1 rounded-xl border p-3 text-left [--m-press:0.97] disabled:pointer-events-none disabled:opacity-45",
                  mode === "clone_save"
                    ? "border-[#F5E400] bg-[#F5E400]/10"
                    : "border-white/10 bg-white/5 hover:bg-white/10"
                )}
              >
                <div className="flex items-center gap-1.5 text-xs font-semibold text-white">
                  <Copy className="m-icon m-icon-tilt h-3.5 w-3.5 text-[#F5E400]" />
                  {dict.accounts.cloneSave}
                </div>
                <p className="text-[11px] leading-snug text-slate-400">
                  {dict.accounts.cloneSaveDesc}
                </p>
              </button>
            </div>
          </div>

          {mode === "clone_save" && (
            <div className="space-y-1.5">
              <Label>{dict.accounts.cloneSourceLabel}</Label>
              <Select
                value={sourceProfileId || profiles[0]?.id || ""}
                onValueChange={setSourceProfileId}
              >
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {profiles.map((profile) => (
                    <SelectItem key={profile.id} value={profile.id}>
                      {profile.displayName}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}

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
              {dict.accounts.createConfirm}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
