//! Removal tests. Everything happens inside a temporary folder that imitates a PC: user folders,
//! an install root, a game and unrelated files. Each test compares the whole tree before and
//! after, so a single file too many or too few fails it.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use lh_tuf_core::ownership::*;
use tempfile::TempDir;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::engine::{execute, prepare, report_text, Refused, Report, Request, Status};
use crate::inventory::{mask, scan, Component, Component::*, Env, Inventory};
use crate::process::{self, Kind};
use crate::safefs::{Protected, Reason};
use crate::shell::APPS_ENTRY_NAME;

const FULL: [Component; 15] = Component::ALL;
const LAUNCHER: [Component; 5] = [Launcher, Backend, Cache, Temp, Shortcuts];
const LAUNCHER_AND_DATA: [Component; 10] = [
    Launcher, Backend, Cache, Temp, Shortcuts, Config, Profiles, Saves, Snapshots, Logs,
];
const SDK: &str = "launcher_Data/Plugins/x86_64/PCGameSDK.dll";

struct Lab {
    _tmp: TempDir,
    base: PathBuf,
    root: PathBuf,
    app: PathBuf,
    game: PathBuf,
    env: Env,
}

fn put(path: impl AsRef<Path>, body: impl AsRef<[u8]>) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn tree(root: &Path) -> BTreeSet<String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                walk(root, &p, out);
            } else {
                // The content is part of the entry, so an altered file counts as a difference.
                let body = fs::read(&p)
                    .map(|b| lh_tuf_core::compute_bytes_sha256(&b))
                    .unwrap_or_default();
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(format!("{rel} {}", &body[..body.len().min(8)]));
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

fn names(set: &BTreeSet<String>) -> Vec<String> {
    set.iter()
        .map(|s| s.rsplit_once(' ').unwrap().0.to_string())
        .collect()
}

impl Lab {
    /// A complete installation made by the current launcher, plus files that are none of its business.
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let base = fs::canonicalize(tmp.path()).unwrap();
        let base = PathBuf::from(base.to_string_lossy().trim_start_matches(r"\\?\"));
        let home = base.join("home");
        let root = base.join("Ổ chơi game").join("OverField LH");
        let app = home.join("Roaming/xyz.aiorila.lhlauncher".replace('/', "\\"));
        let local = home.join("Local");
        let game = root.join("games").join("OverField");
        for d in ["Desktop", "Documents", "Downloads"] {
            fs::create_dir_all(home.join(d)).unwrap();
        }
        let test_key = format!(
            "Software\\AiorilaLH-UninstallTest-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let env = Env {
            app_data: app.clone(),
            legacy_app_data: home.join("Roaming").join("com.overfield.launcher"),
            legacy_local_data: local.join("com.overfield.launcher"),
            game_data: home.join("LocalLow").join("Inutan").join("开放空间"),
            game_key: format!("{test_key}\\Inutan\\开放空间"),
            local_data: vec![local.join("xyz.aiorila.lhlauncher")],
            temp: local.join("Temp"),
            desktop: Some(home.join("Desktop")),
            self_exe: Some(root.join("0.9.1").join("Uninstaller.exe")),
            protected: Protected::new(
                [
                    "",
                    "Roaming",
                    "Local",
                    "LocalLow",
                    "Desktop",
                    "Documents",
                    "Downloads",
                ]
                .map(|d| home.join(d)),
                [base.join("Windows")],
            ),
            apps_key: test_key.clone(),
        };
        let lab = Self {
            _tmp: tmp,
            base,
            root,
            app,
            game,
            env,
        };
        lab.install_launcher();
        lab.install_backend();
        lab.install_game(OwnershipOrigin::Installed);
        lab.add_player_data();
        lab.add_game_data(&["LOCAL_TEST_ONLY"]);
        lab.add_legacy_data();
        lab.add_foreign_files();
        lab
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel.replace('/', "\\"))
    }

    fn install_launcher(&self) {
        put(self.path("AiorilaLH.exe"), "launcher program");
        put(self.path("0.9.1/Updater.exe"), "updater program");
        put(self.path("0.9.1/Uninstaller.exe"), "uninstaller program");
        put(
            self.path("README-BetaTest.txt"),
            "Aiorila-LHLauncher v0.9.1 - Beta Test",
        );
        put(
            self.path("THIRD-PARTY-NOTICES.txt"),
            "Aiorila-LHLauncher third-party notices",
        );
        put(self.path("0.9.1/tools/everything/es.exe"), "es");
        put(self.path("0.9.1/tools/everything/Everything.ini"), "ini");
        refresh_launcher_record(&self.root, "0.9.1").unwrap();
        put(self.path("updater.log"), "log");
        put(
            self.path("Cache/installer-staging/0.9.1/AiorilaLH.exe"),
            "partial",
        );
        put(self.path("Cache/installer-backup/tx/AiorilaLH.exe"), "old");
        put(self.path("Logs/launcher-logs-20261219-101010.log"), "log");
        put(
            self.env.local_data[0].join("EBWebView/Default/Cache/data_0".replace('/', "\\")),
            "web cache",
        );
        put(
            self.env.local_data[0].join(r"light\EBWebView\Default\Cache\data_0"),
            "web cache of the memory-saving mode",
        );
        // The same bytes a real shortcut starts with, and the target path in UTF-16.
        let mut link = vec![0x4C, 0, 0, 0, 1];
        link.extend(
            self.path("AiorilaLH.exe")
                .to_string_lossy()
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        put(
            self.env
                .desktop
                .as_ref()
                .unwrap()
                .join("Aiorila-LHLauncher.lnk"),
            link,
        );
    }

    fn install_backend(&self) {
        let dir = self.path("Backend");
        let files = [
            "lh-server.exe",
            "runtime/python.exe",
            "runtime/python311.zip",
            "broker/observe_dispatch.py",
        ];
        for f in files {
            put(dir.join(f.replace('/', "\\")), format!("backend {f}"));
        }
        let entries: Vec<_> = files
            .iter()
            .map(|f| hashed_entry(&dir, f).unwrap())
            .collect();
        let listed: Vec<_> = entries[1..]
            .iter()
            .map(|e| serde_json::json!({"path": e.path, "size": e.size, "sha256": e.sha256}))
            .collect();
        put(
            dir.join(".lh-backend-installed.json"),
            serde_json::json!({
                "version": "W5", "filename": "lh-server.exe", "sha256": entries[0].sha256,
                "updated_at": "x", "runtime": {"sha256": "y", "files": listed}
            })
            .to_string(),
        );
        record_written_files(&dir, OwnedComponent::Backend, "W5", entries).unwrap();
        put(
            dir.join(".lh-staging")
                .join("backend")
                .join("lh-server.exe.part"),
            "partial download",
        );
        let run = dir
            .join("runs")
            .join("launcher-20261219-112712-292-e3a7bba1");
        put(run.join("lh-server.log"), "server log");
        put(run.join("lhcore").join("state_v3.sqlite3"), "working copy");
    }

    fn install_game(&self, origin: OwnershipOrigin) {
        let catalog = self.game.join("catalog");
        let files = [
            "launcher.exe",
            "GameAssembly.dll",
            "launcher_Data/data.unity3d",
            SDK,
        ];
        for f in files {
            put(self.game.join(f.replace('/', "\\")), format!("game {f}"));
        }
        put(catalog.join("index.json"), "catalog");
        put(
            self.game.join(".lh-installed.json"),
            r#"{"version":"1","updated_at":"x","manifest_sha256":"z"}"#,
        );
        let save = |dir: &Path, component, rels: &[&str]| {
            let mut r = OwnershipRecord::new(component, origin, dir, "1");
            if origin != OwnershipOrigin::External {
                r.merge(rels.iter().map(|f| hashed_entry(dir, f).unwrap()));
            }
            r.save(dir).unwrap();
        };
        save(&self.game, OwnedComponent::GameClient, &files);
        save(&catalog, OwnedComponent::GameCatalog, &["index.json"]);
        put(
            self.game.join(".lh-staging").join("2").join("big.bin.part"),
            "half a download",
        );
    }

    fn add_player_data(&self) {
        let text = |p: &Path| p.to_string_lossy().to_string();
        put(
            self.app.join("launcher-config.json"),
            serde_json::json!({
                "installRoot": text(&self.root), "gameDir": text(&self.game),
                "catalogDir": text(&self.game.join("catalog")), "backendDir": text(&self.path("Backend")),
                "language": "en"
            })
            .to_string(),
        );
        let protected = self.path("Saves/AnhDat_Canonical/state_v3.sqlite3");
        put(&protected, "protected save");
        put(
            self.app.join("profiles.json"),
            serde_json::json!({"profiles": [{"isProtected": true, "savePath": text(&protected)}]})
                .to_string(),
        );
        put(self.path("Saves/me/state_v3.sqlite3"), "my save");
        put(self.path("Saves/me/state_v3.sqlite3-wal"), "wal");
        put(
            self.app.join("saves").join("me").join("state.sqlite3"),
            "local save",
        );
        put(
            self.app
                .join("backups")
                .join("me_20261218-080331-338.sqlite3"),
            "snapshot",
        );
        put(
            self.app.join("logs").join("overfield_local_sdk.log"),
            "sdk log",
        );
        put(
            self.app
                .join(".lh-launcher-update")
                .join("staging")
                .join("0.9.2")
                .join("x"),
            "update",
        );
        remember_roots(
            &self.app,
            [
                (OwnedComponent::Launcher, self.root.clone()),
                (OwnedComponent::Backend, self.path("Backend")),
                (OwnedComponent::GameClient, self.game.clone()),
                (OwnedComponent::GameCatalog, self.game.join("catalog")),
            ],
        )
        .unwrap();
    }

    /// The client's own folder and settings key, as left by clients that used the given analytics ids.
    fn add_game_data(&self, ids: &[&str]) {
        let dir = &self.env.game_data;
        put(dir.join("Player.log"), "unity log");
        put(
            dir.join("ClientLog").join("2026-12-18-21_22_53.txt"),
            "client log",
        );
        put(
            dir.join("Save").join("Mobile").join("LOCAL").join("x"),
            "options",
        );
        put(dir.join("Screenshot").join("a.jpg"), "picture");
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&self.env.game_key)
            .unwrap();
        key.set_value("Screenmanager Resolution Width_h182942802", &1920_u32)
            .unwrap();
        for id in ids {
            key.set_value(format!("{id}_#distinct_id_h987348702"), &"x")
                .unwrap();
        }
    }

    fn add_legacy_data(&self) {
        let dir = &self.env.legacy_app_data;
        put(dir.join("launcher-config.json"), "{}");
        put(dir.join("profiles.json"), "{}");
        put(
            dir.join("saves").join("old").join("state.sqlite3"),
            "old save",
        );
        put(
            dir.join("backups").join("old_20261218-080331-338.sqlite3"),
            "old snapshot",
        );
        put(
            self.env
                .legacy_local_data
                .join("EBWebView")
                .join("Local State"),
            "old web data",
        );
    }

    fn has_key(&self, key: &str) -> bool {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).is_ok()
    }

    fn add_foreign_files(&self) {
        let home = self.base.join("home");
        put(home.join("Documents").join("thesis.docx"), "years of work");
        put(home.join("Desktop").join("Other Game.lnk"), "L other");
        put(
            home.join("Roaming").join("OtherApp").join("settings.json"),
            "other app",
        );
        put(
            home.join("LocalLow")
                .join("Inutan")
                .join("OverField")
                .join("Player.log"),
            "official game",
        );
        put(
            home.join("Local")
                .join("OtherApp")
                .join("EBWebView")
                .join("x"),
            "other web data",
        );
        put(
            self.base
                .join("Ổ chơi game")
                .join("Another Game")
                .join("game.exe"),
            "another game",
        );
        put(self.path("my notes.txt"), "mine");
        put(
            self.path("Saves/me/my export.sqlite3"),
            "copied here by hand",
        );
        put(self.app.join("backups").join("keep me.txt"), "mine");
    }

    fn scan(&self) -> Inventory {
        scan(&self.env, &|_| {})
    }

    fn run_on(&self, inv: &Inventory, components: &[Component]) -> Report {
        let req = Request {
            components: components.to_vec(),
            confirm_data_loss: true,
            stop_game: false,
        };
        execute(&self.env, inv, &req, &AtomicBool::new(false), &|_| {}).expect("not refused")
    }

    /// Runs the removal and returns the report plus exactly which files disappeared.
    fn remove(&self, components: &[Component]) -> (Report, Vec<String>) {
        let before = tree(&self.base);
        let report = self.run_on(&self.scan(), components);
        let after = tree(&self.base);
        let added: Vec<_> = after
            .difference(&before)
            .filter(|n| !n.contains(OWNERSHIP_FILE) && !n.contains(ROOTS_FILE))
            .collect();
        assert!(added.is_empty(), "files were added or altered: {added:?}");
        (report, names(&before.difference(&after).cloned().collect()))
    }

    fn assert_foreign_files_intact(&self) {
        let home = self.base.join("home");
        for (path, body) in [
            (home.join("Documents").join("thesis.docx"), "years of work"),
            (home.join("Desktop").join("Other Game.lnk"), "L other"),
            (
                home.join("Roaming").join("OtherApp").join("settings.json"),
                "other app",
            ),
            (
                home.join("LocalLow")
                    .join("Inutan")
                    .join("OverField")
                    .join("Player.log"),
                "official game",
            ),
            (
                home.join("Local")
                    .join("OtherApp")
                    .join("EBWebView")
                    .join("x"),
                "other web data",
            ),
            (
                self.base
                    .join("Ổ chơi game")
                    .join("Another Game")
                    .join("game.exe"),
                "another game",
            ),
            (self.path("my notes.txt"), "mine"),
            (
                self.path("Saves/me/my export.sqlite3"),
                "copied here by hand",
            ),
            (self.app.join("backups").join("keep me.txt"), "mine"),
            (
                self.path("Saves/AnhDat_Canonical/state_v3.sqlite3"),
                "protected save",
            ),
        ] {
            assert_eq!(
                fs::read_to_string(&path).ok().as_deref(),
                Some(body),
                "{}",
                path.display()
            );
        }
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.env.apps_key);
    }
}

fn status(report: &Report, c: Component) -> Status {
    report
        .results
        .iter()
        .find(|r| r.component == c)
        .unwrap()
        .status
}

fn has(list: &[String], part: &str) -> bool {
    list.iter().any(|n| n.contains(part))
}

#[test]
fn full_removes_everything_of_ours_and_nothing_else() {
    let lab = Lab::new();
    let inv = lab.scan();
    let expected: u64 = inv.groups().iter().map(|g| g.2).sum();
    let before = tree(&lab.base);
    let report = lab.run_on(&inv, &FULL);
    let after = names(&tree(&lab.base));

    let mut left: Vec<_> = after.clone();
    left.sort();
    let root = "Ổ chơi game/OverField LH";
    let mut want = vec![
        "home/Desktop/Other Game.lnk".to_string(),
        "home/Documents/thesis.docx".into(),
        "home/Local/OtherApp/EBWebView/x".into(),
        "home/LocalLow/Inutan/OverField/Player.log".into(),
        "home/Roaming/OtherApp/settings.json".into(),
        "home/Roaming/xyz.aiorila.lhlauncher/backups/keep me.txt".into(),
        "Ổ chơi game/Another Game/game.exe".into(),
        format!("{root}/0.9.1/Uninstaller.exe"),
        format!("{root}/Saves/AnhDat_Canonical/state_v3.sqlite3"),
        format!("{root}/Saves/me/my export.sqlite3"),
        format!("{root}/my notes.txt"),
    ];
    want.sort();
    assert_eq!(left, want);
    lab.assert_foreign_files_intact();

    // This program cannot delete itself while it runs; a helper does that when it closes.
    assert!(report.self_pending && report.is_clean(), "{report:?}");
    let own = "uninstaller program".len() as u64;
    assert_eq!(
        report.freed_bytes + own,
        expected,
        "preview and result must agree"
    );
    assert!(before.len() > 35);
    assert!(
        !lab.env.game_data.exists()
            && !lab.env.legacy_app_data.exists()
            && !lab.env.legacy_local_data.exists()
    );
    assert!(!lab.has_key(&lab.env.game_key));
    for gone in ["games", "Backend", "Cache", "Logs"] {
        assert!(
            !lab.path(gone).exists(),
            "{gone} should be gone with its last file"
        );
    }
    assert_eq!(status(&report, Game), Status::Removed);
    assert!(report
        .kept
        .iter()
        .any(|k| k.reason == Reason::ProtectedProfile));
    assert!(report
        .kept
        .iter()
        .any(|k| k.path.ends_with("my notes.txt") && k.reason == Reason::NotOwned));
}

#[test]
fn launcher_preset_keeps_game_profiles_saves_snapshots_settings_and_logs() {
    let lab = Lab::new();
    let (report, gone) = lab.remove(&LAUNCHER);
    assert!(report.is_clean());
    for part in [
        "AiorilaLH.exe",
        "Updater.exe",
        "Everything.ini",
        "README-BetaTest.txt",
        "Backend/lh-server.exe",
        "Aiorila-LHLauncher.lnk",
        "EBWebView/Default",
        "big.bin.part",
        "installer-backup",
    ] {
        assert!(has(&gone, part), "{part} should be removed: {gone:#?}");
    }
    for part in [
        "launcher.exe",
        "GameAssembly",
        "catalog/index.json",
        "launcher-config",
        "profiles.json",
        "sqlite3",
        ".log",
        "OverField/.lh-installed",
        "OverField/.lh-ownership",
    ] {
        assert!(!has(&gone, part), "{part} must stay: {gone:#?}");
    }
    lab.assert_foreign_files_intact();
    // The game can still be found and removed by a later run.
    assert!(load_known_roots(&lab.app)
        .iter()
        .any(|r| r.component == OwnedComponent::GameClient));
}

#[test]
fn launcher_and_user_data_keeps_the_game_and_catalog() {
    let lab = Lab::new();
    let game_before = tree(&lab.game);
    let (report, gone) = lab.remove(&LAUNCHER_AND_DATA);
    assert!(report.is_clean(), "{report:?}");
    for part in [
        "launcher-config.json",
        "profiles.json",
        "me/state_v3.sqlite3",
        "saves/me/state.sqlite3",
        "me_20261218",
        "sdk.log",
        "lh-server.log",
        "lhcore/state_v3",
    ] {
        assert!(has(&gone, part), "{part} should be removed: {gone:#?}");
    }
    let game_after = tree(&lab.game);
    let lost = names(&game_before.difference(&game_after).cloned().collect());
    assert_eq!(
        lost,
        [".lh-staging/2/big.bin.part"],
        "only the unfinished download may go"
    );
    assert!(
        lab.env.game_data.join("Screenshot").join("a.jpg").is_file()
            && lab.has_key(&lab.env.game_key)
    );
    assert!(lab.env.legacy_app_data.join("profiles.json").is_file());
    lab.assert_foreign_files_intact();
}

#[test]
fn legacy_launcher_data_goes_alone_and_keeps_what_it_does_not_know() {
    let lab = Lab::new();
    let odd = lab
        .env
        .legacy_app_data
        .join("saves")
        .join("old")
        .join("notes.txt");
    put(&odd, "mine");
    let (report, gone) = lab.remove(&[Legacy]);
    assert!(report.is_clean() && status(&report, Legacy) == Status::Removed);
    assert_eq!(
        gone,
        [
            "home/Local/com.overfield.launcher/EBWebView/Local State",
            "home/Roaming/com.overfield.launcher/backups/old_20261218-080331-338.sqlite3",
            "home/Roaming/com.overfield.launcher/launcher-config.json",
            "home/Roaming/com.overfield.launcher/profiles.json",
            "home/Roaming/com.overfield.launcher/saves/old/state.sqlite3",
        ]
    );
    assert!(odd.is_file() && report.kept.iter().any(|k| k.reason == Reason::NotOwned));
    lab.assert_foreign_files_intact();
}

#[test]
fn game_data_is_removed_only_when_the_official_game_never_used_it() {
    const OFFICIAL: &str = "3e9b196609224f889fbc769234200511";
    for (ids, reason) in [
        (vec![], Reason::Unproven),
        (vec![OFFICIAL], Reason::OfficialGame),
        (vec!["LOCAL_TEST_ONLY", OFFICIAL], Reason::OfficialGame),
    ] {
        let lab = Lab::new();
        RegKey::predef(HKEY_CURRENT_USER)
            .delete_subkey(&lab.env.game_key)
            .unwrap();
        lab.add_game_data(&ids);
        let (report, gone) = lab.remove(&[GameData, GameRegistry]);
        assert!(
            gone.is_empty() && lab.has_key(&lab.env.game_key),
            "{ids:?}: {gone:?}"
        );
        for c in [GameData, GameRegistry] {
            assert_eq!(status(&report, c), Status::Skipped);
            assert!(
                report
                    .kept
                    .iter()
                    .any(|k| k.reason == reason && k.components == [c]),
                "{ids:?}"
            );
        }
    }

    // The folder alone, with no key to prove anything.
    let lab = Lab::new();
    RegKey::predef(HKEY_CURRENT_USER)
        .delete_subkey(&lab.env.game_key)
        .unwrap();
    assert!(lab.remove(&[GameData]).1.is_empty());

    // The official game ran between the preview and the removal.
    let lab = Lab::new();
    let inv = lab.scan();
    lab.add_game_data(&[OFFICIAL]);
    let report = lab.run_on(&inv, &[GameRegistry]);
    assert!(lab.has_key(&lab.env.game_key) && status(&report, GameRegistry) == Status::Skipped);

    // Something else keeps a subkey there.
    let lab = Lab::new();
    let sub = format!("{}\\Other", lab.env.game_key);
    RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(&sub)
        .unwrap();
    lab.remove(&[GameRegistry]);
    assert!(lab.has_key(&sub));
}

#[test]
fn the_game_folder_can_still_go_after_its_registry_key() {
    let lab = Lab::new();
    let data = lab.env.game_data.clone();
    put(data.join("Screenshot2").join("mine.jpg"), "unknown folder");
    let other = format!("{}\\Inutan\\OverField", lab.env.apps_key);
    RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(&other)
        .unwrap();

    let (report, gone) = lab.remove(&[GameRegistry]);
    assert_eq!(status(&report, GameRegistry), Status::Removed);
    assert!(gone.is_empty() && !lab.has_key(&lab.env.game_key) && lab.has_key(&other));

    let (report, _) = lab.remove(&[GameData]);
    assert!(
        report.is_clean() && status(&report, GameData) == Status::Removed,
        "{report:?}"
    );
    assert_eq!(names(&tree(&data)), ["Screenshot2/mine.jpg"]);
    lab.assert_foreign_files_intact();
}

#[test]
fn advanced_single_components_leave_the_rest_alone() {
    for (component, wanted) in [
        (
            Cache,
            vec![
                "home/Roaming/xyz.aiorila.lhlauncher/.lh-launcher-update/staging/0.9.2/x",
                "ROOT/Backend/.lh-staging/backend/lh-server.exe.part",
                "ROOT/Cache/installer-staging/0.9.1/AiorilaLH.exe",
                "ROOT/games/OverField/.lh-staging/2/big.bin.part",
            ],
        ),
        (
            Logs,
            vec![
                "home/Roaming/xyz.aiorila.lhlauncher/logs/overfield_local_sdk.log",
                "ROOT/Backend/runs/launcher-20261219-112712-292-e3a7bba1/lh-server.log",
                "ROOT/Logs/launcher-logs-20261219-101010.log",
                "ROOT/updater.log",
            ],
        ),
        (
            Snapshots,
            vec!["home/Roaming/xyz.aiorila.lhlauncher/backups/me_20261218-080331-338.sqlite3"],
        ),
        (
            Config,
            vec!["home/Roaming/xyz.aiorila.lhlauncher/launcher-config.json"],
        ),
        (Shortcuts, vec!["home/Desktop/Aiorila-LHLauncher.lnk"]),
        (
            Catalog,
            vec![
                "ROOT/games/OverField/catalog/.lh-ownership.json",
                "ROOT/games/OverField/catalog/index.json",
            ],
        ),
    ] {
        let lab = Lab::new();
        let (report, gone) = lab.remove(&[component]);
        // install-ownership.json is rewritten when a folder drops off the list.
        let gone: Vec<_> = gone
            .into_iter()
            .filter(|n| !n.ends_with(ROOTS_FILE))
            .collect();
        let wanted: Vec<_> = wanted
            .iter()
            .map(|w| w.replace("ROOT", "Ổ chơi game/OverField LH"))
            .collect();
        assert_eq!(gone, wanted, "{component:?}");
        assert_eq!(status(&report, component), Status::Removed);
        assert!(lab.path("AiorilaLH.exe").is_file() && !report.self_pending);
        lab.assert_foreign_files_intact();
    }
}

#[test]
fn leftovers_of_an_interrupted_uninstaller_are_temporary_files() {
    let lab = Lab::new();
    let temp = &lab.env.temp;
    let copy = "AiorilaLH-Uninstall-91efca3c24a447eba182af8bb01d104e.exe";
    put(
        temp.join("AiorilaLH-Uninstaller-4100")
            .join("EBWebView")
            .join("Local State"),
        b"{}",
    );
    put(temp.join(copy), b"MZ");
    let mine = format!("AiorilaLH-Uninstaller-{}", std::process::id());
    let others = [
        "AiorilaLH-Uninstaller-notes",
        "AiorilaLH-Uninstaller-041",
        "other-app",
        mine.as_str(),
    ];
    for name in others {
        put(temp.join(name).join("EBWebView").join("keep.txt"), b"keep");
    }
    put(temp.join("AiorilaLH-Uninstall-mine.exe"), b"keep");
    let (report, _) = lab.remove(&[Temp]);
    assert_eq!(status(&report, Temp), Status::Removed);
    assert!(!temp.join("AiorilaLH-Uninstaller-4100").exists() && !temp.join(copy).exists());
    assert!(others
        .iter()
        .all(|n| temp.join(n).join("EBWebView").join("keep.txt").is_file()));
    assert!(temp.join("AiorilaLH-Uninstall-mine.exe").is_file());
    lab.assert_foreign_files_intact();
}

#[test]
fn backend_only_leaves_a_working_launcher() {
    let lab = Lab::new();
    let (report, gone) = lab.remove(&[Backend]);
    assert!(report.is_clean());
    assert_eq!(
        gone.iter()
            .filter(|n| !n.ends_with(ROOTS_FILE) && !n.contains("/Backend/"))
            .count(),
        0,
        "{gone:#?}"
    );
    assert!(
        !lab.path("Backend/lh-server.exe").exists()
            && !lab.path("Backend/.lh-backend-installed.json").exists()
    );
    // Session logs and the save copy belong to other components.
    assert!(lab
        .path("Backend/runs/launcher-20261219-112712-292-e3a7bba1/lh-server.log")
        .is_file());
    assert!(lab.path("Saves/me/state_v3.sqlite3").is_file() && lab.path("AiorilaLH.exe").is_file());
    assert!(lab.app.join("launcher-config.json").is_file());
}

#[test]
fn game_only_keeps_mods_edits_and_foreign_files() {
    let lab = Lab::new();
    put(lab.game.join("mods").join("outfit.pak"), "a mod");
    put(lab.game.join("version.dll"), "mod loader");
    // Same length as the original, so only the content gives it away.
    let data = lab.game.join("launcher_Data").join("data.unity3d");
    let original = fs::read(&data).unwrap();
    fs::write(&data, vec![b'M'; original.len()]).unwrap();

    let inv = lab.scan();
    let kept = |reason| {
        inv.kept
            .iter()
            .filter(|k| k.reason == reason && k.components == [Game])
            .map(|k| k.path.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(Reason::Modified).len(), 1);
    assert_eq!(kept(Reason::NotOwned).len(), 2);

    let (report, gone) = lab.remove(&[Game]);
    assert_eq!(status(&report, Game), Status::Removed);
    assert!(
        has(&gone, "OverField/launcher.exe")
            && has(&gone, "GameAssembly.dll")
            && has(&gone, "PCGameSDK.dll")
    );
    assert!(
        lab.game.join("mods").join("outfit.pak").is_file()
            && lab.game.join("version.dll").is_file()
    );
    assert_eq!(fs::read(&data).unwrap(), vec![b'M'; original.len()]);
    assert!(
        lab.game.join("catalog").join("index.json").is_file(),
        "the catalog is its own choice"
    );
    assert!(
        !lab.game.join(".lh-installed.json").exists(),
        "the launcher must not think it is installed"
    );
    // The empty list is the launcher's cue to show "not installed" rather than "damaged".
    let note = OwnershipRecord::load(&lab.game, OwnedComponent::GameClient).unwrap();
    assert!(note.files.is_empty() && note.origin == OwnershipOrigin::Installed);
    lab.assert_foreign_files_intact();

    // Asking again removes nothing more and says why.
    let (again, gone) = lab.remove(&[Game]);
    assert!(gone.is_empty(), "{gone:?}");
    assert_eq!(status(&again, Game), Status::Skipped);
    // A later full removal also clears that note.
    lab.remove(&FULL);
    assert!(!lab.game.join(OWNERSHIP_FILE).exists() && lab.game.join("version.dll").is_file());
}

#[test]
fn customised_preset_does_exactly_what_is_ticked() {
    let lab = Lab::new();
    // Launcher, without the backend, plus the logs.
    let (report, gone) = lab.remove(&[Launcher, Cache, Temp, Shortcuts, Logs]);
    assert!(report.is_clean());
    assert!(!has(&gone, "Backend/lh-server.exe") && !has(&gone, "python"));
    assert!(has(&gone, "AiorilaLH.exe") && has(&gone, "lh-server.log") && !has(&gone, "sqlite3"));
}

#[test]
fn players_own_game_folder_is_never_emptied() {
    let lab = Lab::new();
    let own = lab.base.join("My Games").join("OverField");
    for f in [
        "launcher.exe",
        "GameAssembly.dll",
        "launcher_Data/data.unity3d",
    ] {
        put(own.join(f.replace('/', "\\")), "the player's copy");
    }
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(lab.app.join("launcher-config.json")).unwrap())
            .unwrap();
    config["gameDir"] = own.to_string_lossy().to_string().into();
    fs::write(lab.app.join("launcher-config.json"), config.to_string()).unwrap();

    // Both without any record, and with the launcher's "this is the player's" note.
    for noted in [false, true] {
        if noted {
            put(own.join(".lh-staging").join("2").join("p.part"), "download");
            put(own.join(".lh-installed.json"), "{}");
            OwnershipRecord::new(
                OwnedComponent::GameClient,
                OwnershipOrigin::External,
                &own,
                "1",
            )
            .save(&own)
            .unwrap();
        }
        let inv = lab.scan();
        let line = inv
            .kept
            .iter()
            .find(|k| k.reason == Reason::ExternalGame)
            .expect("shown as kept");
        assert_eq!(
            (line.files, line.path.as_str()),
            (3, own.to_string_lossy().as_ref())
        );
        lab.run_on(&inv, &FULL);
        assert_eq!(names(&tree(&own)).len(), 3, "noted={noted}");
        lab.add_player_data();
        fs::write(lab.app.join("launcher-config.json"), config.to_string()).unwrap();
    }
}

#[test]
fn old_installs_without_lists_use_only_reliable_evidence() {
    let lab = Lab::new();
    for d in [
        lab.root.clone(),
        lab.path("Backend"),
        lab.game.clone(),
        lab.game.join("catalog"),
    ] {
        fs::remove_file(d.join(OWNERSHIP_FILE)).unwrap();
    }
    fs::remove_file(lab.app.join(ROOTS_FILE)).unwrap();
    put(lab.path("Backend/runtime/my_plugin.py"), "added by hand");
    let game_before = tree(&lab.game.join("launcher_Data"));

    let inv = lab.scan();
    assert!(
        inv.kept
            .iter()
            .any(|k| k.reason == Reason::NoRecord && k.components == [Game]),
        "{:?}",
        inv.kept
    );
    let report = lab.run_on(&inv, &FULL);
    // The backend kept its own complete list, and the launcher's file names are fixed.
    assert!(!lab.path("Backend/lh-server.exe").exists() && !lab.path("AiorilaLH.exe").exists());
    assert!(lab.path("Backend/runtime/my_plugin.py").is_file());
    // Nothing says which game files are ours, so all stay and the report says so.
    assert_eq!(status(&report, Game), Status::Skipped);
    assert!(
        lab.game.join("launcher.exe").is_file() && lab.game.join(".lh-installed.json").is_file()
    );
    assert_eq!(tree(&lab.game.join("launcher_Data")), game_before);
    lab.assert_foreign_files_intact();
}

#[test]
fn hostile_settings_and_lists_cannot_reach_other_files() {
    let lab = Lab::new();
    let docs = lab.base.join("home").join("Documents");
    let outside = lab.base.join("outside.txt");
    put(&outside, "precious");
    let sha = lh_tuf_core::compute_file_sha256(&outside).unwrap();

    // A list that names files outside its folder, with correct size and hash.
    for (dir, component) in [
        (lab.game.clone(), OwnedComponent::GameClient),
        (lab.path("Backend"), OwnedComponent::Backend),
    ] {
        let mut record = OwnershipRecord::load(&dir, component).unwrap();
        for path in [
            "../../../../outside.txt",
            r"..\..\..\outside.txt",
            r"..\..\..\..\outside.txt",
            outside.to_str().unwrap(),
            r"\outside.txt",
            "C:outside.txt",
        ] {
            record.files.push(OwnedFile {
                path: path.into(),
                size: 8,
                sha256: sha.clone(),
                modified: None,
            });
        }
        fs::write(
            dir.join(OWNERSHIP_FILE),
            serde_json::to_string(&record).unwrap(),
        )
        .unwrap();
    }
    // Settings that point at personal, system and root folders.
    fs::create_dir_all(lab.base.join("Windows").join("System32")).unwrap();
    put(
        lab.base.join("Windows").join("System32").join("kernel.dll"),
        "windows",
    );
    for bad in [
        docs.clone(),
        lab.base.join("Windows").join("System32"),
        PathBuf::from(r"C:\"),
        lab.base.join("home"),
        lab.path("..").join("Another Game"),
    ] {
        let text = bad.to_string_lossy().to_string();
        put(
            lab.app.join("launcher-config.json"),
            serde_json::json!({"installRoot": text, "gameDir": text, "catalogDir": text, "backendDir": text}).to_string(),
        );
        let inv = lab.scan();
        let mine = lab.base.to_string_lossy().to_lowercase();
        for item in &inv.items {
            let p = inv.roots[item.root]
                .join(&item.rel)
                .to_string_lossy()
                .to_lowercase();
            assert!(p.trim_start_matches(r"\\?\").starts_with(&mine), "{p}");
            assert!(
                !p.contains("documents") && !p.contains("system32") && !p.contains("another game"),
                "{p}"
            );
        }
        assert!(
            inv.kept
                .iter()
                .any(|k| matches!(k.reason, Reason::ProtectedFolder | Reason::UnsafePath)),
            "{text}"
        );
    }
    lab.remove(&FULL);
    assert_eq!(fs::read_to_string(&outside).unwrap(), "precious");
    assert!(lab
        .base
        .join("Windows")
        .join("System32")
        .join("kernel.dll")
        .is_file());
    lab.assert_foreign_files_intact();
}

#[test]
fn links_inside_our_folders_are_reported_and_their_targets_survive() {
    let lab = Lab::new();
    let photos = lab.base.join("Photos");
    put(photos.join("state.sqlite3"), "not a save");
    put(photos.join("data_0"), "a photo");
    let link = |at: PathBuf| {
        let ok = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&at)
            .arg(&photos)
            .output()
            .unwrap();
        assert!(ok.status.success());
        at
    };
    let links = [
        link(lab.app.join("saves").join("linked")),
        link(lab.env.local_data[0].join("EBWebView").join("linked")),
        link(lab.game.join("launcher_Data").join("linked")),
        link(lab.path("Cache/installer-staging/linked")),
    ];
    let inv = lab.scan();
    assert!(
        inv.kept.iter().filter(|k| k.reason == Reason::Link).count() >= 4,
        "{:?}",
        inv.kept
    );
    lab.run_on(&inv, &FULL);
    assert_eq!(names(&tree(&photos)), ["data_0", "state.sqlite3"]);
    for l in links {
        assert!(l.exists(), "{}", l.display());
    }

    // A whole component folder replaced by a link is refused.
    let lab = Lab::new();
    fs::rename(lab.path("Backend"), lab.base.join("moved-backend")).unwrap();
    let ok = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(lab.path("Backend"))
        .arg(lab.base.join("moved-backend"))
        .output()
        .unwrap();
    assert!(ok.status.success());
    let before = tree(&lab.base.join("moved-backend"));
    let (report, _) = lab.remove(&[Backend]);
    assert_eq!(status(&report, Backend), Status::Skipped);
    assert_eq!(tree(&lab.base.join("moved-backend")), before);
}

#[test]
fn a_locked_file_is_reported_and_a_retry_finishes_the_job() {
    let lab = Lab::new();
    let busy = lab.path("Backend/runtime/python311.zip");
    let hold = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&busy)
        .unwrap();
    let (report, gone) = lab.remove(&[Backend, Game]);
    assert!(!report.is_clean());
    assert_eq!(status(&report, Backend), Status::Failed);
    assert_eq!(
        status(&report, Game),
        Status::Removed,
        "one locked file does not stop the others"
    );
    assert_eq!(report.problems.len(), 1);
    assert_eq!(
        (report.problems[0].path.as_str(), report.problems[0].reason),
        (busy.to_str().unwrap(), Reason::Locked)
    );
    assert!(has(&gone, "Backend/lh-server.exe") && busy.is_file());
    // The list survives and now names only what is left.
    let record = OwnershipRecord::load(&lab.path("Backend"), OwnedComponent::Backend).unwrap();
    assert_eq!(
        record
            .files
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        ["runtime/python311.zip"]
    );
    let text = report_text(&report, "0.9.1", "now");
    assert!(
        text.contains("[locked]") && text.contains("python311.zip"),
        "{text}"
    );

    drop(hold);
    let (retry, gone) = lab.remove(&[Backend, Game]);
    assert!(retry.is_clean());
    assert_eq!(status(&retry, Backend), Status::Removed);
    assert_eq!(status(&retry, Game), Status::AlreadyAbsent);
    assert!(
        has(&gone, "python311.zip") && !lab.path("Backend/.lh-backend-installed.json").exists()
    );
}

#[test]
fn the_uninstaller_stays_until_nothing_is_left_to_retry() {
    let lab = Lab::new();
    let busy = lab.path("0.9.1/Updater.exe");
    let hold = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&busy)
        .unwrap();
    let (report, _) = lab.remove(&LAUNCHER);
    assert!(report.self_kept && !report.self_pending && !report.is_clean());
    assert!(OwnershipRecord::load(&lab.root, OwnedComponent::Launcher).is_some());
    drop(hold);
    let (retry, gone) = lab.remove(&LAUNCHER);
    assert!(
        retry.self_pending && !retry.self_kept && retry.is_clean(),
        "{retry:?}"
    );
    assert!(has(&gone, "Updater.exe") && has(&gone, OWNERSHIP_FILE));
}

#[test]
fn cancelling_stops_between_files_and_the_rest_can_be_removed_later() {
    let lab = Lab::new();
    let inv = lab.scan();
    let cancel = AtomicBool::new(false);
    let seen = RefCell::new(0);
    let req = Request {
        components: vec![Backend, Game],
        confirm_data_loss: false,
        stop_game: false,
    };
    let report = execute(&lab.env, &inv, &req, &cancel, &|_| {
        *seen.borrow_mut() += 1;
        if *seen.borrow() == 3 {
            cancel.store(true, Ordering::SeqCst);
        }
    })
    .unwrap();
    assert!(report.cancelled && !report.is_clean());
    let removed: u64 = report.results.iter().map(|r| r.removed_files).sum();
    assert_eq!(removed, 3);
    assert_eq!(status(&report, Game), Status::Skipped);
    assert!(report.results.iter().all(|r| r.left_files > 0));
    let (again, _) = lab.remove(&[Backend, Game]);
    assert!(again.is_clean(), "{again:?}");
    assert!(!lab.game.join("launcher.exe").exists() && !lab.path("Backend/lh-server.exe").exists());
}

#[test]
fn nothing_happens_without_a_choice_or_without_the_data_loss_confirmation() {
    let lab = Lab::new();
    let inv = lab.scan();
    let before = tree(&lab.base);
    let go = |components: &[Component], confirm| {
        let req = Request {
            components: components.to_vec(),
            confirm_data_loss: confirm,
            stop_game: false,
        };
        prepare(&inv, &req)
            .and_then(|()| execute(&lab.env, &inv, &req, &AtomicBool::new(false), &|_| {}))
            .unwrap_err()
    };
    assert!(matches!(go(&[], true), Refused::NothingSelected));
    for c in [Saves, Profiles, Snapshots] {
        assert!(
            matches!(go(&[Cache, c], false), Refused::DataLossNotConfirmed),
            "{c:?}"
        );
    }
    assert_eq!(tree(&lab.base), before);
}

#[test]
fn overlapping_components_are_counted_once() {
    let lab = Lab::new();
    let inv = lab.scan();
    let sum = |wanted: &[Component]| -> u64 {
        let bits = crate::inventory::mask(wanted);
        inv.groups()
            .iter()
            .filter(|g| g.0 & bits != 0)
            .map(|g| g.2)
            .sum()
    };
    let part = "partial download".len() as u64;
    // The unfinished backend download belongs to both the cache and the backend.
    assert!(sum(&[Cache]) + sum(&[Backend]) == sum(&[Cache, Backend]) + part);
    let everything: u64 = inv.items.iter().map(|i| i.stamp.size).sum();
    assert_eq!(sum(&FULL), everything);
    let report = lab.run_on(&inv, &[Cache, Backend]);
    assert_eq!(report.freed_bytes, sum(&[Cache, Backend]));
}

#[test]
fn a_file_replaced_after_the_preview_is_left_alone() {
    let lab = Lab::new();
    let inv = lab.scan();
    fs::write(
        lab.game.join("GameAssembly.dll"),
        "put here after the preview",
    )
    .unwrap();
    let report = lab.run_on(&inv, &[Game]);
    assert_eq!(status(&report, Game), Status::Skipped);
    assert_eq!(report.problems[0].reason, Reason::ChangedSincePreview);
    assert!(lab.game.join("GameAssembly.dll").is_file());
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs a copy of Windows' own `ping.exe` under the given name as a stand-in program.
fn start(at: &Path) -> Running {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::copy(r"C:\Windows\System32\PING.EXE", at).unwrap();
    let child = Command::new(at)
        .args(["-n", "120", "127.0.0.1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Running(child)
}

#[test]
fn running_programs_are_found_by_path_and_the_game_needs_consent() {
    let lab = Lab::new();
    let mut server = start(&lab.path("Backend/lh-server.exe"));
    let mut game = start(&lab.game.join("launcher.exe"));
    // Same names elsewhere: not ours, must never be stopped.
    let mut other_server = start(&lab.base.join("elsewhere").join("lh-server.exe"));
    let mut other_game = start(&lab.base.join("elsewhere").join("launcher.exe"));

    let inv = lab.scan();
    let kinds: Vec<Kind> = process::find(&inv).iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [Kind::Backend, Kind::Game]);

    let mut req = Request {
        components: vec![Backend],
        confirm_data_loss: false,
        stop_game: false,
    };
    match prepare(&inv, &req) {
        Err(Refused::GameRunning(list)) => assert_eq!(list[0].pid, game.0.id()),
        other => panic!("expected the game to block: {other:?}"),
    }
    assert!(
        server.0.try_wait().unwrap().is_none(),
        "nothing may be stopped before the user agrees"
    );

    req.stop_game = true;
    prepare(&inv, &req).unwrap();
    assert!(server.0.try_wait().unwrap().is_some() && game.0.try_wait().unwrap().is_some());
    assert!(
        other_server.0.try_wait().unwrap().is_none() && other_game.0.try_wait().unwrap().is_none()
    );
}

#[test]
fn programs_stay_open_unless_they_are_in_the_way() {
    let lab = Lab::new();
    let mut launcher = start(&lab.path("AiorilaLH.exe"));
    let inv = lab.scan();
    let kinds = |inv: &Inventory, c: &[Component]| -> Vec<Kind> {
        process::to_close(inv, mask(c))
            .iter()
            .map(|r| r.kind)
            .collect()
    };
    for c in [
        Cache,
        Logs,
        Temp,
        Snapshots,
        Shortcuts,
        Legacy,
        GameData,
        GameRegistry,
    ] {
        assert_eq!(kinds(&inv, &[c]), [], "{c:?}");
    }
    for c in [Launcher, Backend, Game, Catalog, Config, Profiles, Saves] {
        assert_eq!(kinds(&inv, &[c]), [Kind::Launcher], "{c:?}");
    }

    // A download in progress, and a log that some program is writing.
    let transfer = lh_tuf_core::activity::Transfer::begin();
    assert_eq!(kinds(&inv, &[Cache]), [Kind::Launcher]);
    assert_eq!(kinds(&inv, &[Logs]), []);
    drop(transfer);
    let log = lab.app.join("logs").join("overfield_local_sdk.log");
    let writing = fs::OpenOptions::new().append(true).open(log).unwrap();
    assert_eq!(kinds(&inv, &[Cache, Logs]), [Kind::Launcher]);
    drop(writing);

    // The game writes its own data on exit. Nothing else has to close for it.
    let mut game = start(&lab.game.join("launcher.exe"));
    assert_eq!(kinds(&inv, &[GameData, Logs]), [Kind::Game]);
    assert_eq!(kinds(&inv, &[Cache, Logs]), []);

    let req = Request {
        components: vec![Cache, Logs],
        confirm_data_loss: false,
        stop_game: false,
    };
    prepare(&inv, &req).unwrap();
    let report = lab.run_on(&inv, &req.components);
    assert!(report.is_clean(), "{report:?}");
    let req = Request {
        components: vec![GameRegistry],
        confirm_data_loss: false,
        stop_game: true,
    };
    prepare(&inv, &req).unwrap();
    assert!(game.0.try_wait().unwrap().is_some() && launcher.0.try_wait().unwrap().is_none());
}

#[test]
fn a_running_program_that_was_not_stopped_counts_as_a_failure() {
    let lab = Lab::new();
    let _server = start(&lab.path("Backend/lh-server.exe"));
    let inv = lab.scan();
    let report = lab.run_on(&inv, &[Backend]);
    assert_eq!(status(&report, Backend), Status::Failed);
    assert_eq!(report.problems[0].reason, Reason::AccessDenied);
}

#[test]
fn only_our_own_shortcut_and_windows_entry_are_removed() {
    let lab = Lab::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = format!("{}\\{APPS_ENTRY_NAME}", lab.env.apps_key);
    let other = format!("{}\\SomethingElse", lab.env.apps_key);
    let set = |key: &str, dir: &Path| {
        let (k, _) = hkcu.create_subkey(key).unwrap();
        k.set_value("InstallLocation", &dir.to_string_lossy().to_string())
            .unwrap();
    };

    // Registered for another folder: a portable copy must leave it alone.
    set(&key, &lab.base.join("elsewhere"));
    set(&other, &lab.root);
    let link = lab
        .env
        .desktop
        .as_ref()
        .unwrap()
        .join("Aiorila-LHLauncher.lnk");
    let mine = fs::read(&link).unwrap();
    let mut foreign = vec![0x4C, 0, 0, 0];
    foreign.extend(
        r"D:\Elsewhere\AiorilaLH.exe"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    fs::write(&link, &foreign).unwrap();
    let inv = lab.scan();
    assert!(inv.apps_entry.is_none());
    let report = lab.run_on(&inv, &[Shortcuts]);
    assert_eq!(status(&report, Shortcuts), Status::AlreadyAbsent);
    assert!(link.is_file() && hkcu.open_subkey(&key).is_ok());

    set(&key, &lab.root);
    fs::write(&link, mine).unwrap();
    let report = lab.run_on(&lab.scan(), &[Shortcuts]);
    assert_eq!(status(&report, Shortcuts), Status::Removed);
    assert!(!link.exists() && hkcu.open_subkey(&key).is_err() && hkcu.open_subkey(&other).is_ok());
}

#[test]
fn works_with_damaged_settings_and_a_moved_launcher_folder() {
    let lab = Lab::new();
    put(lab.app.join("launcher-config.json"), "{ this is not json");
    let moved = lab.base.join("Moved here");
    fs::rename(&lab.root, &moved).unwrap();
    let mut lab = lab;
    lab.root = moved.clone();
    lab.game = moved.join("games").join("OverField");
    lab.env.self_exe = Some(moved.join("0.9.1").join("Uninstaller.exe"));
    let report = lab.run_on(&lab.scan(), &[Launcher, Backend, Game, Catalog]);
    assert!(report.is_clean(), "{report:?}");
    for c in [Launcher, Backend, Game, Catalog] {
        assert_eq!(status(&report, c), Status::Removed, "{c:?}");
    }
    assert!(!lab.game.exists());
    lab.assert_foreign_files_intact();
}
