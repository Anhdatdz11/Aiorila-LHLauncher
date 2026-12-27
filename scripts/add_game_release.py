"""Put a new game version into game-stable.json and keep the earlier ones selectable.

Upload the game files and their signed manifest.json first. The version before this one moves to
`history`, so its folder on the server must stay in place. List a version there only while the
current backend still works with it; use revoke_release.py to withdraw one.

The result is unsigned; sign it with scripts/sign-r2-channels.ps1.
"""

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import sys

from package_backend_release import read_changelog
from revoke_release import as_release


def add_release(channel: dict, new: dict) -> dict:
    used = [channel["version"], *(old["version"] for old in channel.get("history", []))]
    if new["version"] in [*used, *channel.get("revoked_versions", [])]:
        raise SystemExit(f"{new['version']} was already published; use a new version")
    kept = ("schema_version", "channel", "expires_at", "revoked_versions")
    return {
        **{key: channel[key] for key in kept if key in channel},
        **{key: value for key, value in new.items() if value},
        "fallback_base_urls": new.get("fallback_base_urls", []),
        "history": [as_release(channel), *channel.get("history", [])],
    }


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")  # Vietnamese text breaks the Windows default
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--channel", required=True, type=Path, help="published game-stable.json")
    parser.add_argument("--version", required=True)
    parser.add_argument("--manifest-url", required=True)
    parser.add_argument("--changelog", type=Path, help='JSON file {"vi": [...], "en": [...]}')
    parser.add_argument("--notes")
    parser.add_argument("--min-launcher-version")
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    channel = add_release(
        json.loads(args.channel.read_text(encoding="utf-8-sig")),
        {
            "version": args.version,
            "published_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "release_notes": args.notes,
            "manifest_url": args.manifest_url,
            "min_launcher_version": args.min_launcher_version,
            "changelog": read_changelog(args.changelog) if args.changelog else None,
        },
    )
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes(
        (json.dumps(channel, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    )
    older = ", ".join(old["version"] for old in channel["history"])
    print(f"Newest: {channel['version']}; still selectable: {older}")


if __name__ == "__main__":
    main()
