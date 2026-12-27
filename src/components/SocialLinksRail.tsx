import { Globe, Monitor, Server } from "lucide-react";

import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { Dictionary } from "@/lib/i18n";
import { openExternal } from "@/lib/links";

interface SocialLinksRailProps {
  dict: Dictionary;
}

function FacebookIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      className={className}
    >
      <path d="M13.5 21.5v-8.1h2.7l.4-3.2h-3.1V8.2c0-.9.3-1.6 1.6-1.6h1.7V3.7c-.3 0-1.3-.1-2.5-.1-2.5 0-4.2 1.5-4.2 4.3v2.3H7.3v3.2h2.8v8.1h3.4z" />
    </svg>
  );
}

function GithubIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      className={className}
    >
      <path d="M12 2.2a9.8 9.8 0 0 0-3.1 19.1c.5.1.7-.2.7-.5v-1.8c-2.7.6-3.3-1.2-3.3-1.2-.5-1.1-1.1-1.4-1.1-1.4-.9-.6.1-.6.1-.6 1 .1 1.5 1 1.5 1 .9 1.5 2.3 1.1 2.9.8.1-.6.3-1.1.6-1.3-2.2-.2-4.5-1.1-4.5-4.9 0-1.1.4-2 1-2.7-.1-.2-.4-1.2.1-2.6 0 0 .8-.3 2.7 1a9.4 9.4 0 0 1 4.9 0c1.9-1.3 2.7-1 2.7-1 .5 1.4.2 2.4.1 2.6.6.7 1 1.6 1 2.7 0 3.8-2.3 4.7-4.5 4.9.4.3.7.9.7 1.9v2.8c0 .3.2.6.7.5A9.8 9.8 0 0 0 12 2.2z" />
    </svg>
  );
}

function DiscordIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      className={className}
    >
      <path d="M19.3 5.3A16 16 0 0 0 15.4 4l-.2.4a11 11 0 0 1 3.4 1.3 12.6 12.6 0 0 0-13.2 0A11 11 0 0 1 8.8 4.4L8.6 4a16 16 0 0 0-3.9 1.3C2.2 9 1.5 12.6 1.8 16.1a16.2 16.2 0 0 0 4.8 2.4l1-1.6a10 10 0 0 1-1.6-.8l.4-.3a11.3 11.3 0 0 0 11.2 0l.4.3a10 10 0 0 1-1.6.8l1 1.6a16.2 16.2 0 0 0 4.8-2.4c.4-4.1-.7-7.7-2.9-10.8zM8.7 13.9c-.9 0-1.7-.9-1.7-1.9s.7-1.9 1.7-1.9c.9 0 1.7.9 1.7 1.9s-.8 1.9-1.7 1.9zm6.6 0c-.9 0-1.7-.9-1.7-1.9s.7-1.9 1.7-1.9c.9 0 1.7.9 1.7 1.9s-.8 1.9-1.7 1.9z" />
    </svg>
  );
}

interface SocialItem {
  id: string;
  label: string;
  url: string;
  renderIcon: () => JSX.Element;
}

export function SocialLinksRail({ dict }: SocialLinksRailProps) {
  const items: SocialItem[] = [
    {
      id: "website",
      label: dict.home.socialWebsite,
      url: "http://aiorila.com/",
      renderIcon: () => <Globe className="h-[18px] w-[18px]" />,
    },
    {
      id: "facebook",
      label: dict.home.socialFacebook,
      url: "https://www.facebook.com/groups/671854258762685",
      renderIcon: () => <FacebookIcon className="h-[18px] w-[18px]" />,
    },
    {
      id: "github-backend",
      label: dict.home.socialGithubBackend,
      url: "https://github.com/Anhdatdz11/OverField-LH",
      renderIcon: () => (
        <span className="relative flex items-center justify-center">
          <GithubIcon className="h-[18px] w-[18px]" />
          <span className="absolute -bottom-1 -right-1.5 flex h-3 w-3 items-center justify-center rounded-full bg-slate-900 ring-1 ring-white/25">
            <Server className="h-[7px] w-[7px] text-emerald-300" />
          </span>
        </span>
      ),
    },
    {
      id: "github-launcher",
      label: dict.home.socialGithubLauncher,
      url: "https://github.com/Anhdatdz11/Aiorila-LHLauncher",
      renderIcon: () => (
        <span className="relative flex items-center justify-center">
          <GithubIcon className="h-[18px] w-[18px]" />
          <span className="absolute -bottom-1 -right-1.5 flex h-3 w-3 items-center justify-center rounded-full bg-slate-900 ring-1 ring-white/25">
            <Monitor className="h-[7px] w-[7px] text-sky-300" />
          </span>
        </span>
      ),
    },
    {
      id: "discord",
      label: dict.home.socialDiscord,
      url: "https://discord.gg/5VGK3t5MJ",
      renderIcon: () => <DiscordIcon className="h-[19px] w-[19px]" />,
    },
  ];

  return (
    <aside
      aria-label={dict.common.links}
      className="m-enter pointer-events-auto absolute right-3.5 top-[48%] [@media(max-height:720px)]:top-[41%] z-20 -translate-y-1/2 rounded-2xl border border-white/15 bg-[#18181b]/80 p-1.5 shadow-xl [--m-d:420ms] [--m-x:64px] [--m-y:0px]"
    >
      <div className="m-stagger flex flex-col items-center gap-1 [--m-base:560ms] [--m-s:0.5] [--m-x:18px] [--m-y:0px]">
      {items.map((item) => (
        <Tooltip key={item.id}>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={() => void openExternal(item.url)}
              aria-label={item.label}
              className="group flex h-9 w-9 items-center justify-center rounded-xl text-white/85 m-press m-nudge m-grow [--m-grow:1.14] [--m-nudge:-4px] hover:bg-white/15 hover:text-white"
            >
              {item.renderIcon()}
            </button>
          </TooltipTrigger>
          <TooltipContent side="left" className="text-xs font-medium">
            {item.label}
          </TooltipContent>
        </Tooltip>
      ))}
      </div>
    </aside>
  );
}
