import { openUrl } from "@tauri-apps/plugin-opener";

import { isTauriRuntime } from "@/lib/launcher-api";

/** Versions too old for the launcher's own list. */
export const BACKEND_RELEASES = "https://github.com/Anhdatdz11/OverField-LH/releases";
export const LAUNCHER_RELEASES = "https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases";

/** Opens a web page in the player's own browser. */
export async function openExternal(url: string): Promise<void> {
  try {
    if (isTauriRuntime()) {
      await openUrl(url);
      return;
    }
  } catch {
    // Fall back to the web view.
  }
  window.open(url, "_blank", "noopener,noreferrer");
}
