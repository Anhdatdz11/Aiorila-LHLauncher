import { CheckCircle2, FolderCheck } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { ScrollArea } from "@/components/ui/scroll-area";
import type { Dictionary } from "@/lib/i18n";
import type { ClientCandidate } from "@/lib/launcher-api";

interface SmartRepairModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  candidates: ClientCandidate[];
  dict: Dictionary;
  onSelectCandidate: (path: string) => Promise<void>;
}

export function SmartRepairModal({
  open,
  onOpenChange,
  candidates,
  dict,
  onSelectCandidate,
}: SmartRepairModalProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <FolderCheck className="h-5 w-5 text-sky-400" />
            {dict.repair.modalTitle}
          </DialogTitle>
          <DialogDescription>{dict.repair.modalDesc}</DialogDescription>
        </DialogHeader>

        <ScrollArea className="max-h-72 pr-2">
          <div className="m-stagger space-y-2.5 [--m-base:120ms]">
            {candidates.map((candidate) => (
              <div
                key={candidate.path}
                className="flex items-center justify-between gap-3 rounded-xl border border-white/10 bg-white/5 p-3 transition-colors hover:bg-white/[0.08]"
              >
                <div className="min-w-0 flex-1 space-y-1">
                  <p className="truncate font-mono text-xs font-semibold text-white">
                    {candidate.path}
                  </p>
                </div>

                <Button
                  size="sm"
                  onClick={() => void onSelectCandidate(candidate.path)}
                  className="shrink-0 gap-1"
                >
                  <CheckCircle2 className="h-3.5 w-3.5" />
                  {dict.repair.selectBtn}
                </Button>
              </div>
            ))}
          </div>
        </ScrollArea>

        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {dict.accounts.cancel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
