"""Withdraw a release from backend-stable.json or game-stable.json.

The launcher then refuses to install that version and tells players who have it to switch. When the
withdrawn version is the newest one, the release before it becomes the offered version again.

The result is unsigned; sign it with scripts/sign-r2-channels.ps1 and upload it together with the
signature. Keep the files of the other releases in place.
"""

import argparse
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import re
import sys

RELEASE_FIELDS = (
    "version",
    "published_at",
    "release_sequence",
    "min_launcher_version",
    "filename",
    "size",
    "sha256",
    "urls",
    "runtime",
    "manifest_url",
    "fallback_base_urls",
    "changelog",
    "save_migration",
)


# How many versions players can choose between, the newest one included. Older ones leave the server.
MAX_SELECTABLE = 10


def keep_recent(history: list[dict]) -> tuple[list[dict], list[str]]:
    """The earlier releases that stay selectable, and the versions that no longer are."""
    kept = MAX_SELECTABLE - 1
    return history[:kept], [old["version"] for old in history[kept:]]


# Backends before this generation (the number after the leading W) are no longer offered.
FIRST_GENERATION = 6


def still_offered(release: dict) -> bool:
    found = re.match(r"W(\d+)\.", release["version"])
    return found is None or int(found.group(1)) >= FIRST_GENERATION


def as_release(manifest: dict) -> dict:
    """The part of a channel manifest that describes one release."""
    return {key: manifest[key] for key in RELEASE_FIELDS if manifest.get(key) is not None}


def revoke(channel: dict, version: str) -> dict:
    out = dict(channel)
    history = list(channel.get("history", []))
    if version == channel["version"]:
        if not history:
            raise SystemExit(f"{version} is the only release; publish a fixed version instead")
        # Fields of the withdrawn release must not leak into the older one.
        for key in (*RELEASE_FIELDS, "release_notes"):
            out.pop(key, None)
        out.update(history.pop(0))
    elif all(old["version"] != version for old in history):
        raise SystemExit(f"{version} is not in this channel")
    out["history"] = [old for old in history if old["version"] != version]
    out["revoked_versions"] = sorted({*channel.get("revoked_versions", []), version})
    return out


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")  # Vietnamese text breaks the Windows default
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--channel", required=True, type=Path, help="published backend-stable.json or game-stable.json")
    parser.add_argument("--version", required=True, help="version to withdraw")
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--expires-days", type=int, default=90)
    args = parser.parse_args()
    if args.expires_days <= 0:
        raise SystemExit("--expires-days must be positive")

    channel = revoke(json.loads(args.channel.read_text(encoding="utf-8")), args.version)
    if "expires_at" in channel:  # The game channel has no expiry and must not gain one.
        expires = datetime.now(timezone.utc) + timedelta(days=args.expires_days)
        channel["expires_at"] = expires.strftime("%Y-%m-%dT%H:%M:%SZ")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes(
        (json.dumps(channel, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    )
    print(f"Offered version: {channel['version']}; withdrawn: {', '.join(channel['revoked_versions'])}")


if __name__ == "__main__":
    main()
