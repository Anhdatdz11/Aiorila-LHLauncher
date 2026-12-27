import { useRef } from "react";

import { Loader2, TriangleAlert } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import type { Dictionary } from "@/lib/i18n";

interface CloseGameDialogProps {
  open: boolean;
  busy: boolean;
  dict: Dictionary;
  onStay: () => void;
  onConfirm: () => void;
}

/** Asks before closing the Launcher while the game runs, because the server closes with it. */
export function CloseGameDialog({ open, busy, dict, onStay, onConfirm }: CloseGameDialogProps) {
  const t = dict.closing;
  const stay = useRef<HTMLButtonElement>(null);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onStay()}>
      <DialogContent
        className="max-w-[440px]"
        // Enter must not end the game by accident.
        onOpenAutoFocus={(e) => {
          e.preventDefault();
          stay.current?.focus();
        }}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <TriangleAlert className="h-5 w-5 shrink-0 text-[#F5E400]" />
            {t.title}
          </DialogTitle>
          <DialogDescription>{t.desc}</DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={onConfirm}>
            {busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            {busy ? t.working : t.confirm}
          </Button>
          <Button ref={stay} disabled={busy} onClick={onStay}>
            {t.stay}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
