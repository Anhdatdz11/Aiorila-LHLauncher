//! Keeps the ownership lists in step with what the updaters put on disk (see
//! `lh_tuf_core::ownership`). The uninstaller removes only what these lists name, so a list that
//! could not be written costs nothing but leftover files; it never fails an update.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use lh_tuf_core::ownership::{
    hashed_entry, path_key, refresh_launcher_record, remember_roots, verified_entry,
    OwnedComponent, OwnedFile, OwnershipOrigin, OwnershipRecord, GAME_STATE_FILE, LAUNCHER_EXE,
    OWNERSHIP_FILE,
};
use lh_tuf_core::{
    apps_entry, compute_file_sha256, validate_manifest_rel_path, BackendInstalledStateRecord,
    GameBuildManifest, ManifestComponent, ManifestFileEntry,
};

use crate::backend_updater::{
    list_archived_backends, BACKEND_ARCHIVE_DIR, BACKEND_INSTALLED_STATE_FILE,
};
use crate::settings::LauncherConfig;

/// True when `dir` is the folder this launcher itself creates, not one the player picked.
fn is_own_layout(dir: &Path, below_root: &str) -> bool {
    let depth = below_root.split('\\').count();
    dir.ancestors().nth(depth).is_some_and(|root| {
        let expected = root.join(below_root);
        path_key(&expected.to_string_lossy()) == path_key(&dir.to_string_lossy())
            && root.join(LAUNCHER_EXE).is_file()
    })
}

fn unverified(f: &ManifestFileEntry) -> OwnedFile {
    OwnedFile {
        path: f.path.clone(),
        size: f.size,
        sha256: f.sha256.to_ascii_lowercase(),
        modified: None,
    }
}

/// One game folder during an update.
pub struct GameOwnership {
    root: PathBuf,
    before: Option<OwnershipRecord>,
    record: OwnershipRecord,
    wanted: Vec<ManifestFileEntry>,
}

impl GameOwnership {
    /// Decides who the folder belongs to. Call before any game file is written.
    /// `None` when the manifest has nothing for this component.
    pub fn begin(
        root: &Path,
        game_dir: &Path,
        component: ManifestComponent,
        manifest: &GameBuildManifest,
    ) -> Option<Self> {
        let wanted: Vec<_> = manifest
            .files
            .iter()
            .filter(|f| f.component == component)
            .cloned()
            .collect();
        if wanted.is_empty() {
            return None;
        }
        let (owned, layout) = if component == ManifestComponent::Catalog {
            (OwnedComponent::GameCatalog, r"games\OverField\catalog")
        } else {
            (OwnedComponent::GameClient, r"games\OverField")
        };
        let before = OwnershipRecord::load(root, owned);
        let record = before.clone().unwrap_or_else(|| {
            let origin = if !wanted.iter().any(|f| root.join(&f.path).exists()) {
                OwnershipOrigin::Installed
            } else if is_own_layout(root, layout) && game_dir.join(GAME_STATE_FILE).is_file() {
                OwnershipOrigin::Adopted
            } else {
                OwnershipOrigin::External
            };
            OwnershipRecord::new(owned, origin, root, &manifest.version)
        });
        Some(Self {
            root: root.to_path_buf(),
            before,
            record,
            wanted,
        })
    }

    fn is_external(&self) -> bool {
        self.record.origin == OwnershipOrigin::External
    }

    /// Notes the files about to be written, so a crash halfway cannot orphan them. They carry no
    /// date yet, which makes the uninstaller compare their content first.
    pub fn plan(&self, incoming: &[ManifestFileEntry]) {
        if self.is_external() || incoming.is_empty() {
            return;
        }
        let mut planned = self.record.clone();
        planned.merge(incoming.iter().map(unverified));
        let _ = planned.save(&self.root);
    }

    /// Restores the previous list after the files were rolled back.
    pub fn undo(&self) {
        match &self.before {
            Some(before) => {
                let _ = before.clone().save(&self.root);
            }
            None => {
                let _ = std::fs::remove_file(self.root.join(OWNERSHIP_FILE));
            }
        }
    }

    /// Deletes files this launcher installed that the new version does not have. A file the player
    /// changed, or one that cannot be deleted, stays on disk and on the list.
    fn remove_leftovers(&mut self) {
        let wanted: HashSet<_> = self.wanted.iter().map(|f| path_key(&f.path)).collect();
        let root = &self.root;
        self.record.files.retain(|f| {
            if wanted.contains(&path_key(&f.path)) {
                return true;
            }
            let Ok(rel) = validate_manifest_rel_path(&f.path, root) else {
                return true;
            };
            let path = root.join(rel);
            if !path.exists() {
                return false;
            }
            let unchanged =
                compute_file_sha256(&path).is_ok_and(|sha| sha.eq_ignore_ascii_case(&f.sha256));
            if !unchanged || std::fs::remove_file(&path).is_err() {
                return true;
            }
            for dir in path.ancestors().skip(1).take_while(|d| *d != root) {
                if std::fs::remove_dir(dir).is_err() {
                    break; // Not empty.
                }
            }
            false
        });
    }

    /// Saves the final list. `written` were replaced in this run, and hashed if `written_checked`.
    /// `others_checked` says the same about all remaining files.
    pub fn finish(
        mut self,
        version: &str,
        written: &[ManifestFileEntry],
        written_checked: bool,
        others_checked: bool,
    ) {
        if !self.is_external() {
            if self.record.version != version {
                self.remove_leftovers();
            }
            let written: HashSet<_> = written.iter().map(|f| path_key(&f.path)).collect();
            let listed: HashMap<_, _> = self
                .record
                .files
                .iter()
                .map(|f| (path_key(&f.path), f.sha256.as_str()))
                .collect();
            let adopts = self.record.origin == OwnershipOrigin::Adopted;
            let mut updates = Vec::new();
            for f in &self.wanted {
                let key = path_key(&f.path);
                let checked = if written.contains(&key) {
                    written_checked
                } else if listed
                    .get(&key)
                    .is_some_and(|sha| sha.eq_ignore_ascii_case(&f.sha256))
                {
                    if !others_checked {
                        continue; // The entry already says this, perhaps with a date.
                    }
                    true
                } else if adopts {
                    others_checked
                } else {
                    continue; // It was already there and is not on our list: the player's file.
                };
                updates.push(if checked {
                    verified_entry(&self.root, &f.path, f.size, &f.sha256)
                } else {
                    unverified(f)
                });
            }
            self.record.merge(updates);
        }
        self.record.version = version.to_string();
        let _ = self.record.save(&self.root);
    }
}

/// Lists a complete game that an older launcher installed. Does nothing once a list exists.
pub fn adopt_game(game_dir: &Path, catalog_dir: &Path, manifest: &GameBuildManifest) {
    for (root, component) in [
        (game_dir, ManifestComponent::Client),
        (catalog_dir, ManifestComponent::Catalog),
    ] {
        if let Some(o) = GameOwnership::begin(root, game_dir, component, manifest) {
            if o.before.is_none() && o.record.origin == OwnershipOrigin::Adopted {
                o.finish(&manifest.version, &[], false, false);
            }
        }
    }
}

/// The launcher replaced a listed game file with its own build of it.
pub fn note_replaced_game_file(game_dir: &Path, rel: &str) {
    let Some(mut record) = OwnershipRecord::load(game_dir, OwnedComponent::GameClient) else {
        return;
    };
    let key = path_key(rel);
    if record.files.iter().any(|f| path_key(&f.path) == key) {
        if let Some(entry) = hashed_entry(game_dir, rel) {
            record.merge([entry]);
            let _ = record.save(game_dir);
        }
    }
}

/// The game folder moved, so its lists must name the new place.
pub fn note_moved_game(to: &Path) {
    for (root, component) in [
        (to.to_path_buf(), OwnedComponent::GameClient),
        (to.join("catalog"), OwnedComponent::GameCatalog),
    ] {
        if let Some(mut record) = OwnershipRecord::load(&root, component) {
            let _ = record.save(&root);
        }
    }
}

/// Lists the local server and its runtime. `wrote_*` say which parts this run put on disk; the
/// rest only counts if it was listed before or lies in the launcher's own `Backend` folder.
pub fn record_backend(
    dir: &Path,
    state: &BackendInstalledStateRecord,
    server_size: u64,
    wrote_server: bool,
    wrote_runtime: bool,
) {
    let before = OwnershipRecord::load(dir, OwnedComponent::Backend);
    let own_layout = is_own_layout(dir, "Backend");
    let listed = |path: &str| {
        let key = path_key(path);
        before
            .as_ref()
            .is_some_and(|r| r.files.iter().any(|f| path_key(&f.path) == key))
    };
    let mut files = Vec::new();
    if wrote_server || own_layout || listed(&state.filename) {
        files.push(verified_entry(
            dir,
            &state.filename,
            server_size,
            &state.sha256,
        ));
    }
    for f in state.runtime.iter().flat_map(|r| &r.files) {
        if wrote_runtime || own_layout || listed(&f.path) {
            files.push(OwnedFile {
                path: f.path.clone(),
                size: f.size,
                sha256: f.sha256.clone(),
                modified: None,
            });
        }
    }
    if files.is_empty() {
        return;
    }
    let mut record = before.unwrap_or_else(|| {
        OwnershipRecord::new(
            OwnedComponent::Backend,
            OwnershipOrigin::Installed,
            dir,
            &state.version,
        )
    });
    record.version = state.version.clone();
    record.merge(files);
    // A name dropped by a newer package is no longer ours if something else takes it later.
    record.files.retain(|f| dir.join(&f.path).is_file());
    let _ = record.save(dir);
}

/// Lists the files of the earlier versions kept by the updater, so the uninstaller removes them too.
pub fn record_backend_archives(dir: &Path) {
    let Some(mut record) = OwnershipRecord::load(dir, OwnedComponent::Backend) else {
        return;
    };
    let mut files = Vec::new();
    for state in list_archived_backends(dir) {
        let base = format!("{BACKEND_ARCHIVE_DIR}/{}", state.version);
        files.extend(hashed_entry(dir, &format!("{base}/{}", state.filename)));
        files.extend(hashed_entry(
            dir,
            &format!("{base}/{BACKEND_INSTALLED_STATE_FILE}"),
        ));
        for f in state.runtime.iter().flat_map(|r| &r.files) {
            files.push(OwnedFile {
                path: format!("{base}/{}", f.path),
                size: f.size,
                sha256: f.sha256.clone(),
                modified: None,
            });
        }
    }
    record.merge(files);
    record.files.retain(|f| dir.join(&f.path).is_file());
    let _ = record.save(dir);
}

/// Keeps the list of folders that hold our files, for when the settings change or are lost.
pub fn remember_install_roots(app_data_dir: &Path, cfg: &LauncherConfig) {
    let game = PathBuf::from(&cfg.game_dir);
    let mut roots = vec![
        (OwnedComponent::Backend, PathBuf::from(&cfg.backend_dir)),
        (OwnedComponent::GameCatalog, PathBuf::from(&cfg.catalog_dir)),
        (OwnedComponent::GameCatalog, game.join("catalog")),
        (OwnedComponent::GameClient, game),
    ];
    if let Some(dir) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
    {
        roots.push((OwnedComponent::Launcher, dir.to_path_buf()));
    }
    roots.retain(|(component, root)| {
        root.is_absolute()
            && OwnershipRecord::load(root, *component)
                .is_some_and(|r| r.origin != OwnershipOrigin::External)
    });
    let _ = remember_roots(app_data_dir, roots);
}

/// Startup work: list this launcher's own files and follow version changes.
pub fn refresh_at_startup(app_data_dir: PathBuf, cfg: LauncherConfig) {
    std::thread::spawn(move || {
        let exe = std::env::current_exe().unwrap_or_default();
        let is_packaged = exe
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(LAUNCHER_EXE));
        if let Some(dir) = exe.parent().filter(|_| is_packaged) {
            let version = env!("CARGO_PKG_VERSION");
            let _ = refresh_launcher_record(dir, version);
            let _ = apps_entry::refresh(apps_entry::APPS_KEY, dir, version);
        }
        remember_install_roots(&app_data_dir, &cfg);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use lh_tuf_core::compute_bytes_sha256;
    use std::fs;
    use tempfile::TempDir;

    fn put(path: PathBuf, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn manifest(files: &[(&str, &str)]) -> GameBuildManifest {
        let files: Vec<_> = files
            .iter()
            .map(|(p, body)| {
                serde_json::json!({"component": "client", "path": p, "size": body.len(),
                    "sha256": compute_bytes_sha256(body.as_bytes())})
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "schema_version": 1, "version": "1.0.0", "published_at": "", "base_url": "https://x.test/1.0.0",
            "fallback_base_urls": [], "files": files
        }))
        .unwrap()
    }

    fn client(root: &Path) -> Option<OwnershipRecord> {
        OwnershipRecord::load(root, OwnedComponent::GameClient)
    }

    fn begin(dir: &Path, m: &GameBuildManifest) -> GameOwnership {
        GameOwnership::begin(dir, dir, ManifestComponent::Client, m).unwrap()
    }

    #[test]
    fn a_game_the_player_already_had_is_never_claimed() {
        let tmp = TempDir::new().unwrap();
        let m = manifest(&[("launcher.exe", "a"), ("data.bin", "bb")]);
        put(tmp.path().join("launcher.exe"), "a");
        let o = begin(tmp.path(), &m);
        o.plan(&m.files[1..]);
        assert!(client(tmp.path()).is_none());
        put(tmp.path().join("data.bin"), "bb");
        o.finish("1.0.0", &m.files[1..], true, true);
        // The decision sticks, even when every file is later replaced by an update.
        begin(tmp.path(), &m).finish("1.0.1", &m.files, true, true);
        let r = client(tmp.path()).unwrap();
        assert!(r.origin == OwnershipOrigin::External && r.files.is_empty());
    }

    #[test]
    fn a_fresh_download_lists_its_files_but_not_ones_that_were_there() {
        let tmp = TempDir::new().unwrap();
        let m = manifest(&[("launcher.exe", "a"), ("data.bin", "bb")]);
        put(tmp.path().join("mods").join("m.pak"), "mod");
        let o = begin(tmp.path(), &m);
        o.plan(&m.files);
        assert!(client(tmp.path())
            .unwrap()
            .files
            .iter()
            .all(|f| f.modified.is_none()));
        o.undo();
        assert!(
            client(tmp.path()).is_none(),
            "a rolled back install leaves no claim"
        );
        put(tmp.path().join("launcher.exe"), "a");
        put(tmp.path().join("data.bin"), "bb");
        o.finish("1.0.0", &m.files, true, false);
        let r = client(tmp.path()).unwrap();
        assert!(r.origin == OwnershipOrigin::Installed && r.files.len() == 2);
        assert!(r.files.iter().all(|f| f.modified.is_some()));

        // The next version adds a file the player had put there already.
        put(tmp.path().join("extra.txt"), "same");
        let m2 = manifest(&[
            ("launcher.exe", "a"),
            ("data.bin", "bb"),
            ("extra.txt", "same"),
        ]);
        begin(tmp.path(), &m2).finish("1.0.1", &[], true, true);
        assert_eq!(client(tmp.path()).unwrap().files.len(), 2);

        // The launcher's own replacement of a listed file is followed.
        put(tmp.path().join("data.bin"), "our build");
        note_replaced_game_file(tmp.path(), "data.bin");
        note_replaced_game_file(tmp.path(), "extra.txt");
        let r = client(tmp.path()).unwrap();
        assert_eq!(
            r.files.iter().find(|f| f.path == "data.bin").unwrap().size,
            9
        );
        assert_eq!(r.files.len(), 2);
    }

    #[test]
    fn an_older_install_is_adopted_only_in_the_launchers_own_folder() {
        let tmp = TempDir::new().unwrap();
        let m = manifest(&[("launcher.exe", "a")]);
        let own = tmp.path().join("root").join("games").join("OverField");
        let picked = tmp.path().join("picked").join("games").join("OverField");
        put(tmp.path().join("root").join(LAUNCHER_EXE), "x");
        for d in [&own, &picked] {
            put(d.join("launcher.exe"), "a");
            put(d.join(GAME_STATE_FILE), "{}");
            adopt_game(d, &d.join("catalog"), &m);
        }
        let r = client(&own).unwrap();
        assert!(r.origin == OwnershipOrigin::Adopted && r.files.len() == 1);
        assert!(
            r.files[0].modified.is_none(),
            "unchecked content must be compared before removal"
        );
        assert!(client(&picked).is_none());
    }

    #[test]
    fn a_server_that_was_already_there_is_not_claimed() {
        let tmp = TempDir::new().unwrap();
        let state = BackendInstalledStateRecord {
            version: "1".into(),
            filename: "lh-server.exe".into(),
            sha256: compute_bytes_sha256(b"srv"),
            updated_at: String::new(),
            release_sequence: None,
            published_at: None,
            runtime: None,
            ..Default::default()
        };
        let picked = tmp.path().join("my server");
        let own = tmp.path().join("root").join("Backend");
        put(tmp.path().join("root").join(LAUNCHER_EXE), "x");
        for d in [&picked, &own] {
            put(d.join("lh-server.exe"), "srv");
            record_backend(d, &state, 3, false, false);
        }
        let load = |d: &Path| OwnershipRecord::load(d, OwnedComponent::Backend);
        assert!(load(&picked).is_none());
        assert_eq!(load(&own).unwrap().files.len(), 1);
        record_backend(&picked, &state, 3, true, false);
        assert_eq!(load(&picked).unwrap().files.len(), 1);
    }
}
