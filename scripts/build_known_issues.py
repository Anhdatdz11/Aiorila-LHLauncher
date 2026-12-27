"""Build channels/known-issues.json, the list behind the "My reports" and "Known issues" tabs.

Every player sees every title and description in it, whoever reported the issue.

The input is a private file that you write by hand and never publish:

  {"issues": [{
      "id": "shop-sold-out",
      "title": {"vi": "Cửa hàng báo hết hàng sai", "en": "Shop shows sold out by mistake"},
      "description": {"vi": "...", "en": "..."},
      "status": "fixed",
      "fixed_in": {"component": "backend", "version": "W5.1.0"},
      "feedback_ids": ["fb-20261219-120000-0123456789ab"]
  }]}

status: received, confirmed, fixed (needs fixed_in), need_info, not_a_bug.
component: launcher, backend, game.

The output names feedback only by SHA-256, so nobody can see who reported what. It is unsigned;
sign it with scripts/sign-r2-channels.ps1.
"""

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import sys

STATUSES = {"received", "confirmed", "fixed", "need_info", "not_a_bug"}
COMPONENTS = {"launcher", "backend", "game"}
FEEDBACK_ID = re.compile(r"fb-\d{8}-\d{6}-[0-9a-f]{12}")
FIELDS = {"id", "title", "description", "status", "fixed_in", "feedback_ids"}


def report_hash(feedback_id: str) -> str:
    """Must stay equal to `report_hash` in src-tauri/src/known_issues.rs."""
    return hashlib.sha256(f"overfield-feedback:{feedback_id}".encode("utf-8")).hexdigest()


def build(source: dict) -> dict:
    issues, seen_ids, seen_reports = [], set(), set()
    for issue in source["issues"]:
        name = issue.get("id") or "(issue without id)"
        if unknown := set(issue) - FIELDS:
            raise SystemExit(f"{name}: unknown field {', '.join(sorted(unknown))}")
        if name in seen_ids or not issue.get("id"):
            raise SystemExit(f"{name}: id is missing or used twice")
        seen_ids.add(name)
        if issue.get("status") not in STATUSES:
            raise SystemExit(f"{name}: status must be one of {', '.join(sorted(STATUSES))}")
        if not all(issue.get("title", {}).get(lang) for lang in ("vi", "en")):
            raise SystemExit(f"{name}: title needs both vi and en")
        out = {
            "id": name,
            "title": {lang: issue["title"][lang] for lang in ("vi", "en")},
            "description": {
                lang: issue.get("description", {}).get(lang, "") for lang in ("vi", "en")
            },
            "status": issue["status"],
        }
        fixed_in = issue.get("fixed_in")
        if issue["status"] == "fixed":
            if not fixed_in or fixed_in.get("component") not in COMPONENTS or not fixed_in.get("version"):
                raise SystemExit(f"{name}: a fixed issue needs fixed_in with component and version")
            out["fixed_in"] = {key: fixed_in[key] for key in ("component", "version")}
        # A public text that repeats a feedback id would undo the hashing.
        if FEEDBACK_ID.search(json.dumps(out, ensure_ascii=False)):
            raise SystemExit(f"{name}: the public text contains a feedback id")
        out["reports"] = []
        for feedback_id in issue.get("feedback_ids", []):
            if not FEEDBACK_ID.fullmatch(feedback_id):
                raise SystemExit(f"{name}: malformed feedback id {feedback_id!r}")
            if feedback_id in seen_reports:
                raise SystemExit(f"{name}: {feedback_id} already belongs to another issue")
            seen_reports.add(feedback_id)
            out["reports"].append(report_hash(feedback_id))
        issues.append(out)
    return {
        "schema_version": 1,
        "published_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "issues": issues,
    }


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")  # Vietnamese text breaks the Windows default
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--source", required=True, type=Path, help="your private issue list")
    parser.add_argument("--out", required=True, type=Path, help="channels/known-issues.json")
    args = parser.parse_args()
    doc = build(json.loads(args.source.read_text(encoding="utf-8-sig")))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes((json.dumps(doc, indent=2, ensure_ascii=False) + "\n").encode("utf-8"))
    print(f"{len(doc['issues'])} issue(s), {sum(len(i['reports']) for i in doc['issues'])} report(s)")


if __name__ == "__main__":
    main()
