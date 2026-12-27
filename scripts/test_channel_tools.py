"""Tests for build_known_issues.py, revoke_release.py and add_game_release.py."""

import unittest

from add_game_release import add_release
from build_known_issues import build, report_hash
from revoke_release import as_release, keep_recent, revoke, still_offered

FEEDBACK = "fb-20261219-120000-0123456789ab"


def issue(**changes) -> dict:
    return {
        "id": "shop",
        "title": {"vi": "Cửa hàng", "en": "Shop"},
        "status": "confirmed",
        "feedback_ids": [FEEDBACK],
        **changes,
    }


class KnownIssuesTests(unittest.TestCase):
    def test_hash_matches_the_launcher(self) -> None:
        # Same value as in src-tauri/src/known_issues.rs.
        self.assertEqual(
            report_hash("FB-TEST-000001"),
            "d24b8c49712211ab0949a68691dcd225dc98ea88c579c56f146b34858aae48ca",
        )

    def test_output_never_holds_a_feedback_id(self) -> None:
        doc = build({"issues": [issue()]})
        self.assertNotIn(FEEDBACK, str(doc))
        self.assertEqual(doc["issues"][0]["reports"], [report_hash(FEEDBACK)])

    def test_mistakes_are_refused(self) -> None:
        for bad in (
            issue(status="done"),
            issue(status="fixed"),
            issue(title={"vi": "Chỉ một ngôn ngữ"}),
            issue(feedback_ids=["fb-1"]),
            issue(description={"vi": f"xem {FEEDBACK}", "en": ""}),
            issue(reporter="someone"),
        ):
            with self.subTest(bad), self.assertRaises(SystemExit):
                build({"issues": [bad]})
        with self.assertRaises(SystemExit):
            build({"issues": [issue(), issue(id="other")]})


class RevokeTests(unittest.TestCase):
    def setUp(self) -> None:
        old = {"version": "1.0", "sha256": "a", "urls": ["u0"]}
        self.channel = {
            "schema_version": 1,
            "version": "1.1",
            "release_sequence": 7,
            "min_launcher_version": "1.1.0",
            "release_notes": "n",
            "sha256": "b",
            "urls": ["u1"],
            "save_migration": 35,
            "history": [old],
        }

    def test_newest_release_gives_way_to_the_one_before_it(self) -> None:
        out = revoke(self.channel, "1.1")
        self.assertEqual((out["version"], out["sha256"]), ("1.0", "a"))
        self.assertEqual((out["history"], out["revoked_versions"]), ([], ["1.1"]))
        for leaked in ("release_sequence", "min_launcher_version", "release_notes", "save_migration"):
            self.assertNotIn(leaked, out)
        with self.assertRaises(SystemExit):
            revoke(out, "1.0")

    def test_older_release_is_dropped(self) -> None:
        out = revoke(self.channel, "1.0")
        self.assertEqual((out["version"], out["history"]), ("1.1", []))
        self.assertEqual(out["revoked_versions"], ["1.0"])
        with self.assertRaises(SystemExit):
            revoke(self.channel, "9.9")

    def test_release_entry_leaves_channel_fields_out(self) -> None:
        self.assertEqual(
            set(as_release(self.channel)),
            {"version", "release_sequence", "min_launcher_version", "sha256", "urls", "save_migration"},
        )


class GameReleaseTests(unittest.TestCase):
    def test_earlier_game_stays_selectable_until_withdrawn(self) -> None:
        first = {
            "schema_version": 1,
            "channel": "stable",
            "version": "1.0",
            "published_at": "p0",
            "release_notes": "n",
            "manifest_url": "https://cdn/1.0/manifest.json",
            "fallback_base_urls": [],
            "min_launcher_version": "0.9.0",
        }
        new = {
            "version": "1.1",
            "published_at": "p1",
            "manifest_url": "https://cdn/1.1/manifest.json",
            "min_launcher_version": None,
        }
        channel = add_release(first, new)
        self.assertEqual(channel["version"], "1.1")
        self.assertNotIn("min_launcher_version", channel)
        self.assertNotIn("release_notes", channel)
        self.assertEqual(channel["history"][0]["manifest_url"], first["manifest_url"])
        with self.assertRaises(SystemExit):
            add_release(channel, {**new, "version": "1.0"})

        back = revoke(channel, "1.1")
        for key in ("version", "published_at", "manifest_url", "min_launcher_version"):
            self.assertEqual(back[key], first[key])
        self.assertEqual((back["history"], back["revoked_versions"]), ([], ["1.1"]))


class KeepRecentTests(unittest.TestCase):
    def test_ten_versions_stay_selectable(self) -> None:
        history = [{"version": f"1.{n}"} for n in range(11, 0, -1)]
        kept, dropped = keep_recent(history)
        self.assertEqual((len(kept), kept[0]["version"]), (9, "1.11"))
        self.assertEqual(dropped, ["1.2", "1.1"])
        self.assertEqual(keep_recent(history[:9]), (history[:9], []))

    def test_backends_before_w6_are_not_offered(self) -> None:
        names = ("W6.1.0", "W6.0.0", "W5.2.0", "W5.0-BetaTest-1.0", "W10.0.0", "1.1")
        offered = [name for name in names if still_offered({"version": name})]
        self.assertEqual(offered, ["W6.1.0", "W6.0.0", "W10.0.0", "1.1"])


if __name__ == "__main__":
    unittest.main()
