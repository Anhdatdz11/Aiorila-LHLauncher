import { fill, type Dictionary } from "./i18n";

type ErrorKey = keyof Dictionary["errors"];

export function rawError(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/**
 * Rust sends errors as English text meant for logs. The first matching rule picks the sentence
 * the player sees; `{1}` in that sentence is the rule's first group. Order matters.
 */
const RULES: ReadonlyArray<readonly [RegExp, ErrorKey]> = [
  [/cancell?ed/i, "cancelled"],
  [/os error 112\b|not enough space/i, "diskFull"],
  [/Port .*:(\d+) .*already in use/i, "portBusy"],
  [/\bports? must|Invalid port/i, "portInvalid"],

  [/display name '.*' already exists/i, "nameTaken"],
  [/between 2 and 32 characters/i, "nameLength"],
  [/forbidden filename characters/i, "nameChars"],
  [/reserved for the protected/i, "nameReserved"],
  [/is canonical\/protected/i, "profileProtected"],
  [/^Profile '.*' not found/i, "profileMissing"],
  [/^Backup '.*' not found|Refusing to restore/i, "backupMissing"],

  [/chosen backend file is missing/i, "backendFileMissing"],
  [/Not an OverField backend file/i, "backendFileInvalid"],
  [/game server .*not been published/i, "serverNotPublished"],
  [
    /profile tool is not installed|without launcher_profile_tool|backend is not configured|lh-server.* not found|LocalPlay asset missing/i,
    "serverMissing",
  ],
  [/is empty \(0 bytes\)/i, "saveEmptied"],
  [/Save file missing|SQLite save not found|Save file not found/i, "saveMissing"],
  [/Destination save already exists/i, "saveExists"],
  [
    /valid SQLite3|SQLite3 (header|page)|in DB$|checkpoint\/verify failed|save (inspection|import result)|SQLite file not found/i,
    "saveInvalid",
  ],

  [/^Backend process is already running/i, "serverRunning"],
  [/^Backend process is not running/i, "serverStopped"],
  [
    /conflicting process|running game\/server|close the game|game or backend is running|currently .*(session|running)|currently active|while SQLite WAL/i,
    "closeGame",
  ],
  [
    /already (running|in progress)|while moving|download or update is running|state transition/i,
    "busy",
  ],

  [/cannot open \d+ save/i, "versionSaves"],
  [/was withdrawn/i, "versionWithdrawn"],
  [/cannot be downloaded right now|^Backend .* is not available$/i, "versionUnavailable"],
  [/copy of backend .* (missing|damaged)/i, "versionDamaged"],
  [/(rollback|downgrade|equivocation) rejected|metadata expired|is not newer than/i, "staleChannel"],
  [/requires Launcher|needs a newer launcher/i, "launcherTooOld"],

  [/changes the same files as (.+?)\. Turn/i, "modConflict"],
  [/mod is too large/i, "modTooLarge"],
  [/mod is not installed/i, "modMissing"],
  [/mod\.json|not a mod ZIP|in the mod is damaged|mod is missing/i, "modInvalid"],

  [/feedback submissions.*after (\d+)s/i, "feedbackLimit"],
  [/HTTP 503|Feedback (response|service|upload)/i, "feedbackDown"],
  [/image (file|signature|#)|base64 image|screenshots?\b/i, "imageInvalid"],
  [/feedback payload exceeds/i, "feedbackTooLarge"],
  [/log exceeds/i, "feedbackLogTooLarge"],
  [/^(Title|Description) is required/i, "feedbackRequired"],
  [/feedback code/i, "feedbackCode"],

  [/rollback (incomplete|still blocked)/i, "updateRollback"],
  [/signature/i, "signature"],
  [
    /(size|hash|sha-?256) mismatch|Incomplete download|verification failed|ZIP (archive|entry)|describes .* instead/i,
    "downloadDamaged",
  ],

  [/is not empty/i, "folderNotEmpty"],
  [
    /blocklisted|cannot be inside|traversal|null bytes|is an existing file|directory cannot be empty/i,
    "folderForbidden",
  ],
  // Before every rule that would read "manifest" or "game folder" into these.
  [/CN catalog|Catalog directory not found/i, "gameDataMissing"],
  [/No game executable|Source directory does not exist/i, "gameFolder"],
  [/failed to remove old directory/i, "oldFolderLeft"],

  [/Access is denied|permission denied|os error 5\b/i, "accessDenied"],
  [/used by another process|os error 32\b/i, "fileInUse"],

  [/Closing the game took too long/i, "gameStop"],
  [/launch game client/i, "gameStart"],
  [/BACKEND_READY|readiness|lh-server|broker|dispatch|Loopback|127\.0\.0\.1/i, "serverStart"],
  [/Uninstaller\.exe/i, "uninstallerMissing"],
  [/Updater\.exe|launcher (update )?manifest|self-update/i, "launcherUpdate"],

  [/HTTP 404/i, "notPublished"],
  // The server answered and refused, so blaming the connection would mislead.
  [/\bHTTP 4\d\d/i, "unknown"],
  [
    /network|\bHTTP \d|\bfetch|timed out|timeout|\bdns\b|connection|sending request|stream error|No (download URLs|manifest URL)|Failed to obtain|Failed (to read|parsing) https?:/i,
    "network",
  ],
  [/not writable/i, "accessDenied"],
  // A file on this computer, even when its name says "manifest".
  [/Missing\/invalid items|Missing required game files|Catalog manifest missing/i, "fileMissing"],
  [/channel|manifest|-stable\.json|metadata|package '|SHA-256 hex/i, "badChannel"],
  [/os error [23]\b/i, "fileMissing"],
];

const gigabytes = (bytes: string) => (Number(bytes) / 1024 ** 3).toFixed(1);

/** A sentence a player can act on. The technical text is already in the launcher log. */
export function describeError(err: unknown, dict: Dictionary): string {
  const raw = rawError(err);
  const disk = raw.match(/required (\d+) bytes, available (\d+) bytes/);
  if (disk) {
    return fill(dict.errors.diskSpace, { need: gigabytes(disk[1]), free: gigabytes(disk[2]) });
  }
  for (const [pattern, key] of RULES) {
    const match = raw.match(pattern);
    if (match) return fill(dict.errors[key], { "1": match[1] ?? "" });
  }
  return dict.errors.unknown;
}
