"""Regression tests for scripts/package_backend_release.py freshness metadata & provenance."""

from __future__ import annotations

from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parent / "package_backend_release.py"


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def make_inputs(root: Path) -> dict[str, Path]:
    server = root / "lh-server.exe"
    server.write_bytes(b"FAKE_STATIC_SERVER_BINARY")

    localplay = root / "localplay"
    (localplay / "broker").mkdir(parents=True)
    for name in ("lhcore_guest_backend.py", "observe_dispatch.py", "launcher_profile_tool.py"):
        (localplay / "broker" / name).write_text(f"# {name}\n", encoding="utf-8")
    (localplay / "sdk_dll").mkdir(parents=True)
    (localplay / "sdk_dll" / "PCGameSDK.dll").write_bytes(b"FAKE_SDK_DLL")

    workbench = root / "workbench"
    (workbench / "runtime").mkdir(parents=True)
    (workbench / "runtime" / "python.exe").write_bytes(b"FAKE_PY")
    cp = workbench / "control_plane" / "overfield_control"
    cp.mkdir(parents=True)
    for name in ("__init__.py", "dispatch_service.py", "pathguard.py"):
        (cp / name).write_text(f"# {name}\n", encoding="utf-8")

    index = root / "cn-resource-index.json"
    index.write_text(
        json.dumps(
            {
                "program_version": "1.1.12.0",
                "profiles": {"2026-11-25-19-54-31": {"files": {}}},
            }
        ),
        encoding="utf-8",
    )

    core = root / "core"
    core.mkdir()
    (core / "LICENSE").write_text("MIT", encoding="utf-8")
    (core / "NOTICE.md").write_text("Notice", encoding="utf-8")
    migrations = core / "crates" / "lh-store-sqlite" / "migrations"
    migrations.mkdir(parents=True)
    for name in ("0001_init.sql", "0035_schema_compatibility.sql"):
        (migrations / name).write_text("", encoding="utf-8")

    return {
        "server": server,
        "localplay": localplay,
        "workbench": workbench,
        "index": index,
        "core": core,
    }


class PackageBackendReleaseTests(unittest.TestCase):
    def test_u01_explicit_freshness_fields_and_provenance_report(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inp = make_inputs(root)
            out_dir = root / "out"
            prov = root / "provenance.json"
            proc = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "--version",
                    "1.2.3",
                    "--server",
                    str(inp["server"]),
                    "--localplay",
                    str(inp["localplay"]),
                    "--workbench",
                    str(inp["workbench"]),
                    "--index",
                    str(inp["index"]),
                    "--core",
                    str(inp["core"]),
                    "--release-sequence",
                    "42",
                    "--expires-days",
                    "60",
                    "--min-launcher-version",
                    "1.0.0",
                    "--out-dir",
                    str(out_dir),
                    "--provenance-report",
                    str(prov),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr + proc.stdout)

            manifest_path = out_dir / "channels" / "backend-stable.json"
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(manifest["schema_version"], 1)
            self.assertEqual(manifest["release_sequence"], 42)
            self.assertEqual(manifest["min_launcher_version"], "1.0.0")
            exp = datetime.strptime(manifest["expires_at"], "%Y-%m-%dT%H:%M:%SZ").replace(
                tzinfo=timezone.utc
            )
            self.assertGreater(exp, datetime.now(timezone.utc))

            server_out = out_dir / "releases" / "backend" / "1.2.3" / "lh-server.exe"
            rt_out = out_dir / "releases" / "backend" / "1.2.3" / "backend-runtime.zip"
            self.assertEqual(manifest["sha256"], sha256(server_out))
            self.assertEqual(manifest["runtime"]["sha256"], sha256(rt_out))

            report = json.loads(prov.read_text(encoding="utf-8"))
            self.assertEqual(report["version"], "1.2.3")
            self.assertEqual(report["inputs"]["server_sha256"], sha256(inp["server"]))
            self.assertEqual(report["outputs"]["runtime_zip_sha256"], sha256(rt_out))
            self.assertEqual(report["outputs"]["channel_manifest_sha256"], sha256(manifest_path))

    def test_u01_default_invocation_emits_release_sequence_and_expires_at(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inp = make_inputs(root)
            out_dir = root / "out"
            proc = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "--version",
                    "1.2.4",
                    "--server",
                    str(inp["server"]),
                    "--localplay",
                    str(inp["localplay"]),
                    "--workbench",
                    str(inp["workbench"]),
                    "--index",
                    str(inp["index"]),
                    "--core",
                    str(inp["core"]),
                    "--out-dir",
                    str(out_dir),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr + proc.stdout)
            manifest = json.loads(
                (out_dir / "channels" / "backend-stable.json").read_text(encoding="utf-8")
            )
            self.assertIsInstance(manifest.get("release_sequence"), int)
            self.assertGreater(manifest["release_sequence"], 0)
            exp = datetime.strptime(manifest["expires_at"], "%Y-%m-%dT%H:%M:%SZ").replace(
                tzinfo=timezone.utc
            )
            self.assertGreater(exp, datetime.now(timezone.utc))
            self.assertNotIn("min_launcher_version", manifest)
            self.assertEqual(manifest["save_migration"], 35)

    def test_earlier_releases_stay_listed_and_changes_are_bilingual(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inp = make_inputs(root)
            previous = root / "previous.json"
            previous.write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "version": "1.1",
                        "release_notes": "notes",
                        "sha256": "b",
                        "history": [{"version": "1.0", "sha256": "a"}],
                        "revoked_versions": ["0.9"],
                    }
                ),
                encoding="utf-8",
            )
            changelog = root / "changelog.json"

            def run(version: str, changes: dict) -> subprocess.CompletedProcess:
                changelog.write_text(json.dumps(changes), encoding="utf-8")
                args = [sys.executable, str(SCRIPT), "--version", version]
                for name, path in inp.items():
                    args += [f"--{name}", str(path)]
                args += ["--previous-channel", str(previous), "--changelog", str(changelog)]
                args += ["--out-dir", str(root / "out")]
                return subprocess.run(args, capture_output=True, text=True)

            changes = {"vi": ["Sửa"], "en": ["Fixed"]}
            self.assertNotEqual(run("1.2", {"vi": ["Sửa"]}).returncode, 0)
            for used in ("1.1", "1.0", "0.9"):
                self.assertNotEqual(run(used, changes).returncode, 0)
            proc = run("1.2", changes)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            path = root / "out" / "channels" / "backend-stable.json"
            manifest = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(manifest["changelog"], changes)
            self.assertEqual(
                manifest["history"],
                [{"version": "1.1", "sha256": "b"}, {"version": "1.0", "sha256": "a"}],
            )
            self.assertEqual(manifest["revoked_versions"], ["0.9"])


if __name__ == "__main__":
    unittest.main()
