import { Badge, type BadgeProps } from "@/components/ui/badge";
import { fill, type Dictionary } from "@/lib/i18n";
import type { FixedComponent, FixedIn, ReportState } from "@/lib/launcher-api";

const TONES: Record<ReportState, BadgeProps["variant"]> = {
  received: "secondary",
  confirmed: "default",
  fixed_here: "success",
  update_needed: "warning",
  need_info: "warning",
  not_a_bug: "secondary",
};

const COMPONENT_NAMES: Record<FixedComponent, string> = {
  launcher: "Launcher",
  backend: "Backend",
  game: "Game",
};

interface IssueStateBadgeProps {
  state: ReportState;
  fixedIn: FixedIn | null;
  dict: Dictionary;
}

export function IssueStateBadge({ state, fixedIn, dict }: IssueStateBadgeProps) {
  return (
    <Badge variant={TONES[state]} className="shrink-0">
      {fill(dict.feedback.mine.states[state], {
        component: fixedIn ? COMPONENT_NAMES[fixedIn.component] : "",
        version: fixedIn?.version ?? "",
      })}
    </Badge>
  );
}
