"""Build the local backend release that the launcher downloads from backend-stable.json.

Output in --out-dir:
  releases/backend/<version>/lh-server.exe
  releases/backend/<version>/backend-runtime.zip   Python, broker, dispatch data, SDK DLL
  channels/backend-stable.json                     unsigned; sign with lh-signer

Build lh-server.exe with `-C target-feature=+crt-static` and `--remap-path-prefix` for the cargo
home, target and source folders: a plain `cargo build` needs the VC++ runtime on the player's PC
and embeds local paths. This script refuses a file that does either.

Never upload over an existing releases/backend/<version>/ folder: publish a new version instead.
"""

import argparse
from datetime import datetime, timedelta, timezone
import hashlib
import json
from pathlib import Path
import re
import shutil
import sys
import zipfile

from revoke_release import as_release, keep_recent, still_offered

BASE_URL = "https://launcher.aiorila.xyz"
RUNTIME_ZIP = "backend-runtime.zip"
BROKER = ("lhcore_guest_backend.py", "observe_dispatch.py", "launcher_profile_tool.py")
CONTROL_PLANE = ("__init__.py", "dispatch_service.py", "pathguard.py")
# Python runs isolated from any Python installed on the PC.
PYTHON_PTH = b"python311.zip\n.\n"
FORBIDDEN = re.compile(
    rb"[A-Za-z]:(?:\\\\|\\|/)(?:Users|AI Agent|OverField)"
    rb"|BEGIN [A-Z ]*PRIVATE KEY|gh[pousr]_[A-Za-z0-9]{20}|github_pat_|SQLite format 3\0\x10"
)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read_changelog(path: Path) -> dict:
    """{"vi": [...], "en": [...]}, one short line per change. Players read it before updating."""
    doc = json.loads(path.read_text(encoding="utf-8-sig"))
    for lang in ("vi", "en"):
        lines = doc.get(lang)
        if not lines or not all(isinstance(line, str) and line.strip() for line in lines):
            raise SystemExit(f"{path}: '{lang}' must be a list of non-empty lines")
    return {lang: [line.strip() for line in doc[lang]] for lang in ("vi", "en")}


def newest_migration(core: Path) -> int:
    names = (core / "crates" / "lh-store-sqlite" / "migrations").glob("[0-9]*_*.sql")
    versions = [int(path.name.split("_")[0]) for path in names]
    if not versions:
        raise SystemExit("No save migrations found in --core; pass --save-migration")
    return max(versions)


def dispatch_index(source: Path, patch: str) -> bytes:
    """Keep only the served patch; the full index records paths on the research machine."""
    doc = json.loads(source.read_text(encoding="utf-8"))
    out = {
        "program_version": doc["program_version"],
        "selected_patch": patch,
        "profiles": {patch: doc["profiles"][patch]},
    }
    return json.dumps(out, sort_keys=True, separators=(",", ":")).encode("utf-8")


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")  # Vietnamese text breaks the Windows default
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", required=True)
    parser.add_argument("--server", required=True, type=Path)
    parser.add_argument("--localplay", required=True, type=Path)
    parser.add_argument("--workbench", required=True, type=Path, help="folder with runtime/ and control_plane/")
    parser.add_argument("--index", required=True, type=Path, help="cn-resource-index.json")
    parser.add_argument("--core", required=True, type=Path, help="OverField-LH-Core checkout, for LICENSE and NOTICE.md")
    parser.add_argument("--patch", default="2026-11-25-19-54-31")
    parser.add_argument("--notes", default="")
    parser.add_argument(
        "--release-sequence",
        type=int,
        default=None,
        help="Monotonic release sequence integer (defaults to current UTC epoch seconds)",
    )
    parser.add_argument(
        "--expires-days",
        type=int,
        default=90,
        help="Days until channel metadata expires (ignored if --expires-at is set)",
    )
    parser.add_argument(
        "--expires-at",
        default=None,
        help="Optional explicit RFC-3339 UTC expiry timestamp (e.g. 2027-03-20T00:00:00Z)",
    )
    parser.add_argument(
        "--min-launcher-version",
        default=None,
        help="Optional minimum Launcher version required for this backend release",
    )
    parser.add_argument(
        "--changelog", type=Path, default=None, help='JSON file {"vi": [...], "en": [...]} shown to players'
    )
    parser.add_argument(
        "--save-migration",
        type=int,
        default=None,
        help="Newest save migration in this server (defaults to the newest one in --core)",
    )
    parser.add_argument(
        "--previous-channel",
        type=Path,
        default=None,
        help="The published backend-stable.json. Its releases stay available to go back to",
    )
    parser.add_argument("--out-dir", required=True, type=Path)
    parser.add_argument(
        "--provenance-report",
        type=Path,
        default=None,
        help="Optional path to write JSON provenance report with input/output SHA-256 digests",
    )
    args = parser.parse_args()
    changelog = read_changelog(args.changelog) if args.changelog else None
    dropped: list[str] = []
    save_migration = args.save_migration if args.save_migration is not None else newest_migration(args.core)
    previous = json.loads(args.previous_channel.read_text(encoding="utf-8")) if args.previous_channel else None
    if previous:
        used = [previous["version"], *(old["version"] for old in previous.get("history", []))]
        if args.version in [*used, *previous.get("revoked_versions", [])]:
            raise SystemExit(f"{args.version} was already published; use a new version")

    files: dict[str, bytes] = {}
    for path in sorted((args.workbench / "runtime").iterdir()):
        if path.is_file():  # site-packages belongs to the Workbench UI and is not used here
            files[f"runtime/{path.name}"] = path.read_bytes()
    files["runtime/python311._pth"] = PYTHON_PTH
    for name in BROKER:
        files[f"broker/{name}"] = (args.localplay / "broker" / name).read_bytes()
    for name in CONTROL_PLANE:
        rel = f"control_plane/overfield_control/{name}"
        files[rel] = (args.workbench / rel).read_bytes()
    files["dispatch/cn-resource-index.json"] = dispatch_index(args.index, args.patch)
    files["sdk_dll/PCGameSDK.dll"] = (args.localplay / "sdk_dll" / "PCGameSDK.dll").read_bytes()
    files["licenses/lh-server-LICENSE.txt"] = (args.core / "LICENSE").read_bytes()
    files["licenses/lh-server-NOTICE.md"] = (args.core / "NOTICE.md").read_bytes()

    server = args.server.read_bytes()
    if b"VCRUNTIME140.dll" in server:
        raise SystemExit("lh-server.exe needs the VC++ runtime; build it with +crt-static")
    for name, data in {"lh-server.exe": server, **files}.items():
        if found := FORBIDDEN.search(data):
            raise SystemExit(f"{name} contains {found.group(0)!r}")

    release = args.out_dir / "releases" / "backend" / args.version
    channels = args.out_dir / "channels"
    release.mkdir(parents=True)  # fails if this version was already built here
    channels.mkdir(parents=True, exist_ok=True)

    shutil.copyfile(args.server, release / "lh-server.exe")
    with zipfile.ZipFile(release / RUNTIME_ZIP, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for name in sorted(files):
            zf.writestr(zipfile.ZipInfo(name), files[name], zipfile.ZIP_DEFLATED, 9)
    archive = (release / RUNTIME_ZIP).read_bytes()

    def entry(name: str, data: bytes) -> dict:
        return {
            "filename": name,
            "size": len(data),
            "sha256": sha256(data),
            "urls": [f"{BASE_URL}/releases/backend/{args.version}/{name}"],
        }

    now_utc = datetime.now(timezone.utc)
    published_at = now_utc.strftime("%Y-%m-%dT%H:%M:%SZ")
    release_sequence = (
        int(args.release_sequence) if args.release_sequence is not None else int(now_utc.timestamp())
    )
    if args.expires_at is not None:
        expires_at = args.expires_at
    else:
        if args.expires_days <= 0:
            raise SystemExit("--expires-days must be positive")
        expires_at = (now_utc + timedelta(days=args.expires_days)).strftime("%Y-%m-%dT%H:%M:%SZ")

    manifest = {
        "schema_version": 1,
        "channel": "stable",
        "version": args.version,
        "release_sequence": release_sequence,
        "published_at": published_at,
        "expires_at": expires_at,
        "release_notes": args.notes or None,
        **entry("lh-server.exe", server),
        "runtime": {**entry(RUNTIME_ZIP, archive), "unpacked_size": sum(map(len, files.values()))},
        "save_migration": save_migration,
    }
    if changelog:
        manifest["changelog"] = changelog
    if previous:
        earlier = [as_release(previous), *previous.get("history", [])]
        manifest["history"], dropped = keep_recent([r for r in earlier if still_offered(r)])
        dropped += [r["version"] for r in earlier if not still_offered(r)]
        manifest["revoked_versions"] = previous.get("revoked_versions", [])
    if args.min_launcher_version:
        manifest["min_launcher_version"] = args.min_launcher_version
    text = json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"
    (channels / "backend-stable.json").write_bytes(text.encode("utf-8"))
    if args.provenance_report is not None:
        import platform as _platform
        report = {
            "version": args.version,
            "patch": args.patch,
            "generated_at": manifest["published_at"],
            "python_version": _platform.python_version(),
            "platform": _platform.platform(),
            "inputs": {
                "server_sha256": sha256(server),
                "server_size": len(server),
                "index_sha256": sha256(args.index.read_bytes()),
                "files": {name: {"size": len(files[name]), "sha256": sha256(files[name])} for name in sorted(files)},
            },
            "outputs": {
                "runtime_zip_sha256": sha256(archive),
                "runtime_zip_size": len(archive),
                "channel_manifest_sha256": sha256(text.encode("utf-8")),
            },
        }
        args.provenance_report.parent.mkdir(parents=True, exist_ok=True)
        args.provenance_report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(text)
    for name in sorted(files):
        print(f"{len(files[name]):>9}  {sha256(files[name])}  {name}")
    for version in dropped:
        print(
            f"No longer selectable: {version}. Put it on GitHub Releases, publish this channel, "
            f"then delete releases/backend/{version}/ from Cloudflare."
        )


if __name__ == "__main__":
    main()
