//! Works out, without changing anything, which files belong to the launcher and which must stay.
//!
//! Paths from settings files are only hints about where to look. A file is listed for removal when
//! it is on an ownership record, or has a fixed name the launcher writes inside its own folders.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use lh_tuf_core::compute_file_sha256;
use lh_tuf_core::ownership::{
    is_version_dir_name, known_launcher_files, load_known_roots, path_key, OwnedComponent,
    OwnershipOrigin, OwnershipRecord, GAME_STATE_FILE, LAUNCHER_EXE, OWNERSHIP_FILE, ROOTS_FILE,
};
use serde::{Deserialize, Serialize};

use crate::gamedata::{self, Origin};
use crate::safefs::{clean_rel, display_path, list, Listing, Protected, Reason, SafeRoot, Stamp};
use crate::selfclean;
use crate::shell;

pub const BACKEND_STATE_FILE: &str = ".lh-backend-installed.json";
pub const SHORTCUT_NAME: &str = "Aiorila-LHLauncher.lnk";
const LIST_LIMIT: usize = 200_000;
const PROGRAM_LIST_LIMIT: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    Cache,
    Temp,
    Backend,
    Catalog,
    Game,
    Logs,
    Snapshots,
    Saves,
    Profiles,
    Config,
    Shortcuts,
    GameRegistry,
    GameData,
    Legacy,
    Launcher,
}

impl Component {
    /// Also the removal order: the launcher goes last, so an interrupted run can be continued.
    pub const ALL: [Self; 15] = [
        Self::Cache,
        Self::Temp,
        Self::Backend,
        Self::Catalog,
        Self::Game,
        Self::Logs,
        Self::Snapshots,
        Self::Saves,
        Self::Profiles,
        Self::Config,
        Self::Shortcuts,
        Self::GameRegistry,
        Self::GameData,
        Self::Legacy,
        Self::Launcher,
    ];

    pub fn bit(self) -> u16 {
        1 << (self as u16)
    }

    pub fn is_player_data(self) -> bool {
        matches!(
            self,
            Self::Profiles | Self::Saves | Self::Snapshots | Self::GameData | Self::Legacy
        )
    }

    pub fn of(bits: u16) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|c| c.bit() & bits != 0)
            .collect()
    }
}

pub fn mask(components: &[Component]) -> u16 {
    components.iter().fold(0, |m, c| m | c.bit())
}

/// Every location the scan depends on. Built from Windows known folders, never from settings.
pub struct Env {
    pub app_data: PathBuf,
    pub legacy_app_data: PathBuf,
    pub legacy_local_data: PathBuf,
    /// `LocalLow` folder of the game client.
    pub game_data: PathBuf,
    /// `HKCU` key of the game client's settings.
    pub game_key: String,
    pub local_data: Vec<PathBuf>,
    /// The Windows temp folder. Only entries with the uninstaller's own names are looked at.
    pub temp: PathBuf,
    pub desktop: Option<PathBuf>,
    pub self_exe: Option<PathBuf>,
    pub protected: Protected,
    /// `HKCU` key that lists installed programs.
    pub apps_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum When {
    /// Makes a half-finished removal look "not installed" instead of "ready".
    First,
    Normal,
    /// Lists and state files, kept while anything they describe is still there.
    Record,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub root: usize,
    pub rel: PathBuf,
    pub stamp: Stamp,
    /// Components this file belongs to. It is removed, and counted, once.
    pub owners: u16,
    pub when: When,
    /// Logs and databases may grow between preview and removal; program files may not change.
    pub exact: bool,
    pub is_self: bool,
}

#[derive(Debug, Clone)]
pub struct EmptyDir {
    pub root: usize,
    /// Empty for the root folder itself.
    pub rel: PathBuf,
    pub owners: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    pub reason: Reason,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub component: Component,
    pub path: String,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct RecordRef {
    pub root: usize,
    pub component: OwnedComponent,
    pub owner: Component,
}

#[derive(Default)]
pub struct Inventory {
    pub roots: Vec<SafeRoot>,
    pub items: Vec<Item>,
    pub dirs: Vec<EmptyDir>,
    pub kept: Vec<Kept>,
    pub locations: Vec<Location>,
    pub records: Vec<RecordRef>,
    /// `HKCU` key of our entry in "Installed apps", when there is one for this launcher folder.
    pub apps_entry: Option<String>,
    /// `HKCU` key of the game's settings, when it was only ever used with this launcher.
    pub game_key: Option<String>,
    /// Folders whose programs count as ours when looking for running processes.
    pub launcher_roots: Vec<PathBuf>,
    pub backend_roots: Vec<PathBuf>,
    pub game_roots: Vec<PathBuf>,
    /// Language from the launcher's settings.
    pub language: Option<String>,
}

#[derive(Debug, Default)]
struct ConfigHints {
    game_dir: Option<String>,
    catalog_dir: Option<String>,
    backend_dir: Option<String>,
    install_root: Option<String>,
    language: Option<String>,
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()
}

/// Reads settings field by field, so one damaged value does not hide the others.
fn read_hints(app_data: &Path) -> ConfigHints {
    let Some(value) = read_json(&app_data.join("launcher-config.json")) else {
        return ConfigHints::default();
    };
    let text = |key: &str| {
        let s = value.get(key)?.as_str()?.trim();
        (!s.is_empty()).then(|| s.to_string())
    };
    ConfigHints {
        game_dir: text("gameDir"),
        catalog_dir: text("catalogDir"),
        backend_dir: text("backendDir"),
        install_root: text("installRoot"),
        language: text("language"),
    }
}

/// The launcher folder for an `Uninstaller.exe` at `<root>\<version>\` or `<root>\`.
pub fn program_root_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let versioned = dir
        .file_name()
        .is_some_and(|n| is_version_dir_name(&n.to_string_lossy()));
    let root = if versioned { dir.parent()? } else { dir };
    let is_launcher = versioned
        || root.join(LAUNCHER_EXE).is_file()
        || OwnershipRecord::load(root, OwnedComponent::Launcher).is_some();
    is_launcher.then(|| root.to_path_buf())
}

fn digits(text: &str, groups: &[usize]) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == groups.len()
        && parts
            .iter()
            .zip(groups)
            .all(|(p, n)| p.len() == *n && p.bytes().all(|b| b.is_ascii_digit()))
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `launcher-20261219-112712-292-e3a7bba1`
fn is_run_dir(name: &str) -> bool {
    name.strip_prefix("launcher-")
        .and_then(|r| r.rsplit_once('-'))
        .is_some_and(|(stamp, id)| digits(stamp, &[8, 6, 3]) && is_hex(id, 8))
}

fn strip_sqlite_suffix(name: &str) -> Option<&str> {
    let name = ["-wal", "-shm", "-journal"]
        .iter()
        .find_map(|s| name.strip_suffix(s))
        .unwrap_or(name);
    name.strip_suffix(".sqlite3")
}

/// Leftovers of the save tools, such as `.clone-<32 hex digits>.sqlite3`.
fn is_tool_temp(name: &str) -> bool {
    strip_sqlite_suffix(name.strip_suffix(".tmp").unwrap_or(name)).is_some_and(|base| {
        [
            ".init-slot-",
            ".seed-",
            ".clone-",
            ".restore-",
            ".import-",
            ".bak-",
        ]
        .iter()
        .any(|p| base.strip_prefix(p).is_some_and(|id| is_hex(id, 32)))
    })
}

/// `<profile>_20261218-080331-338.sqlite3`
fn is_snapshot(name: &str) -> bool {
    strip_sqlite_suffix(name)
        .and_then(|b| b.rsplit_once('_'))
        .is_some_and(|(id, stamp)| !id.is_empty() && digits(stamp, &[8, 6, 3]))
        || is_tool_temp(name)
}

fn is_save_file(name: &str) -> bool {
    matches!(strip_sqlite_suffix(name), Some("state" | "state_v3")) || is_tool_temp(name)
}

fn is_log_file(name: &str) -> bool {
    let stamped = |prefix: &str| {
        name.strip_prefix(prefix)
            .and_then(|r| r.strip_suffix(".log"))
            .is_some_and(|s| digits(s, &[8, 6]))
    };
    name == "overfield_local_sdk.log" || stamped("launcher-logs-") || stamped("uninstall-")
}

/// Folders of the saves the launcher marks as protected.
fn protected_saves(app_data: &Path) -> HashSet<String> {
    let Some(value) = read_json(&app_data.join("profiles.json")) else {
        return HashSet::new();
    };
    let profiles = value
        .get("profiles")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    profiles
        .iter()
        .filter(|p| p.get("isProtected").and_then(|v| v.as_bool()) == Some(true))
        .filter_map(|p| Path::new(p.get("savePath")?.as_str()?).parent())
        .map(|dir| path_key(&dir.to_string_lossy()))
        .collect()
}

fn rel_key(rel: &Path) -> String {
    path_key(&rel.to_string_lossy())
}

fn file_name(rel: &Path) -> String {
    rel.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn total(listing: &Listing) -> (u64, u64) {
    (
        listing.files.len() as u64,
        listing.files.iter().map(|f| f.stamp.size).sum(),
    )
}

/// Files listed by `.lh-backend-installed.json`, which launchers before 1.0.0 already wrote.
fn legacy_backend_files(dir: &Path) -> Option<Vec<String>> {
    let state = read_json(&dir.join(BACKEND_STATE_FILE))?;
    let mut files = vec![state.get("filename")?.as_str()?.to_string()];
    let runtime = state.pointer("/runtime/files").and_then(|v| v.as_array());
    files.extend(
        runtime
            .into_iter()
            .flatten()
            .filter_map(|f| f.get("path")?.as_str().map(str::to_string)),
    );
    Some(files)
}

struct Area {
    root: usize,
    listing: Listing,
    owner: Component,
    /// The whole area stays, shown as one line.
    whole: Option<Reason>,
}

struct Scan<'a> {
    env: &'a Env,
    inv: Inventory,
    claimed: HashMap<String, usize>,
    dirs: BTreeMap<(usize, PathBuf), u16>,
    areas: Vec<Area>,
    /// Folders that are handled as areas of their own, so an enclosing area skips them.
    separate: HashSet<String>,
    modified: Vec<Kept>,
    progress: &'a dyn Fn(u64),
    hashed: u64,
}

impl Scan<'_> {
    /// Approves a folder, or records why it is off limits. Missing folders give `None`.
    fn root(&mut self, path: &Path, owner: Component) -> Option<usize> {
        match SafeRoot::open(path, &self.env.protected) {
            Ok(Some(root)) => {
                let key = root.key();
                if let Some(i) = self.inv.roots.iter().position(|r| r.key() == key) {
                    return Some(i);
                }
                self.inv.roots.push(root);
                Some(self.inv.roots.len() - 1)
            }
            Ok(None) => None,
            Err(reason) => {
                self.keep(display_path(path), 0, 0, reason, owner);
                None
            }
        }
    }

    fn keep(&mut self, path: String, files: u64, bytes: u64, reason: Reason, owner: Component) {
        let key = path_key(&path);
        if let Some(known) = self
            .inv
            .kept
            .iter_mut()
            .find(|k| path_key(&k.path) == key && k.reason == reason)
        {
            if !known.components.contains(&owner) {
                known.components.push(owner);
            }
            return;
        }
        self.inv.kept.push(Kept {
            path,
            files,
            bytes,
            reason,
            components: vec![owner],
        });
    }

    fn base(&self, root: usize) -> PathBuf {
        self.inv.roots[root].path().to_path_buf()
    }

    fn full_key(&self, root: usize, rel: &Path) -> String {
        path_key(&self.inv.roots[root].join(rel).to_string_lossy())
    }

    fn add_area(&mut self, root: usize, owner: Component, limit: usize) {
        if !self.areas.iter().any(|a| a.root == root) {
            let listing = self.list(root, limit);
            self.areas.push(Area {
                root,
                listing,
                owner,
                whole: None,
            });
        }
    }

    fn list(&self, root: usize, limit: usize) -> Listing {
        let skip = |rel: &Path| self.separate.contains(&self.full_key(root, rel));
        list(&self.inv.roots[root], Path::new(""), limit, &skip)
    }

    fn dir(&mut self, root: usize, rel: impl Into<PathBuf>, owners: &[Component]) {
        *self.dirs.entry((root, rel.into())).or_default() |= mask(owners);
    }

    fn claim(
        &mut self,
        root: usize,
        rel: &Path,
        stamp: Stamp,
        owners: &[Component],
        when: When,
        exact: bool,
    ) {
        let Some(rel) = clean_rel(rel) else { return };
        let key = self.full_key(root, &rel);
        let bits = mask(owners);
        for dir in rel
            .ancestors()
            .skip(1)
            .filter(|d| !d.as_os_str().is_empty())
        {
            *self.dirs.entry((root, dir.to_path_buf())).or_default() |= bits;
        }
        if let Some(&i) = self.claimed.get(&key) {
            self.inv.items[i].owners |= bits;
            return;
        }
        let is_self = self
            .env
            .self_exe
            .as_ref()
            .is_some_and(|e| path_key(&e.to_string_lossy()) == key);
        self.claimed.insert(key, self.inv.items.len());
        self.inv.items.push(Item {
            root,
            rel,
            stamp,
            owners: bits,
            when,
            exact,
            is_self,
        });
    }

    /// What an uninstaller that was cut short left in the Windows temp folder.
    fn scan_old_runs(&mut self) {
        let Ok(Some(temp)) = SafeRoot::open_shared(&self.env.temp) else {
            return;
        };
        let Ok(entries) = fs::read_dir(temp.path()) else {
            return;
        };
        let mut copies = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(text) = name.to_str() else { continue };
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() && selfclean::is_old_web_data(text) {
                if let Some(root) = self.root(&entry.path(), Component::Temp) {
                    self.claim_tree(root, "EBWebView", &[Component::Temp]);
                    self.dir(root, "", &[Component::Temp]);
                }
            } else if meta.is_file() && selfclean::is_copy_name(text) {
                copies.push((
                    PathBuf::from(&name),
                    Stamp {
                        size: meta.len(),
                        modified: lh_tuf_core::ownership::modified_stamp(&meta),
                    },
                ));
            }
        }
        if !copies.is_empty() {
            self.inv.roots.push(temp);
            let root = self.inv.roots.len() - 1;
            for (rel, stamp) in copies {
                self.claim(root, &rel, stamp, &[Component::Temp], When::Normal, true);
            }
        }
    }

    /// Claims everything under a folder only the launcher uses, such as `.lh-staging`.
    fn claim_tree(&mut self, root: usize, sub: &str, owners: &[Component]) {
        let sub: PathBuf = sub.split('/').collect();
        let listing = list(&self.inv.roots[root], &sub, LIST_LIMIT, &|_| false);
        for dir in listing.dirs {
            self.dir(root, dir, owners);
        }
        for f in listing.files {
            self.claim(root, &f.rel, f.stamp, owners, When::Normal, false);
        }
        for link in listing.links {
            let path = display_path(&self.inv.roots[root].join(&link));
            self.keep(path, 0, 0, Reason::Link, owners[0]);
        }
    }

    /// Claims files directly inside `sub` whose lower-case name passes `test`.
    fn claim_where(
        &mut self,
        root: usize,
        sub: &str,
        owner: Component,
        when: When,
        test: &dyn Fn(&str) -> bool,
    ) {
        let listing = list(&self.inv.roots[root], Path::new(sub), 50_000, &|_| true);
        for f in listing.files {
            if test(&file_name(&f.rel)) {
                self.claim(root, &f.rel, f.stamp, &[owner], when, false);
            }
        }
    }

    fn hash_matches(&mut self, path: &Path, size: u64, sha256: &str) -> bool {
        let ok = compute_file_sha256(path).is_ok_and(|h| h.eq_ignore_ascii_case(sha256));
        self.hashed += size;
        (self.progress)(self.hashed);
        ok
    }

    fn note_modified(&mut self, path: &Path, bytes: u64, owner: Component) {
        self.modified.push(Kept {
            path: display_path(path),
            files: 1,
            bytes,
            reason: Reason::Modified,
            components: vec![owner],
        });
    }

    fn scan_backend(&mut self, path: &Path, managed: bool) {
        use Component::{Backend, Cache, Logs, Saves, Temp};
        let Some(root) = self.root(path, Backend) else {
            return;
        };
        if self.areas.iter().any(|a| a.root == root) {
            return;
        }
        let dir = self.base(root);
        let listed: Option<Vec<String>> = match OwnershipRecord::load(&dir, OwnedComponent::Backend)
        {
            Some(r) if r.origin != OwnershipOrigin::External => {
                Some(r.files.into_iter().map(|f| f.path).collect())
            }
            // The older list only counts in the folder the launcher creates for itself.
            None if managed => legacy_backend_files(&dir),
            _ => None,
        };
        let listing = self.list(root, LIST_LIMIT);
        if listed.is_none() && !managed {
            // For example a developer's own build that the settings point at.
            if !listing.files.is_empty() {
                let (files, bytes) = total(&listing);
                self.keep(display_path(&dir), files, bytes, Reason::NotOwned, Backend);
            }
            return;
        }
        self.inv.backend_roots.push(dir);
        let present: HashMap<String, (PathBuf, Stamp)> = listing
            .files
            .iter()
            .map(|f| (rel_key(&f.rel), (f.rel.clone(), f.stamp)))
            .collect();
        for rel in listed.iter().flatten() {
            let Some(clean) = clean_rel(Path::new(rel)) else {
                continue;
            };
            // Listed program files go even when damaged: they sit exactly where we put them.
            if let Some((rel, stamp)) = present.get(&rel_key(&clean)) {
                let when = if file_name(rel) == "lh-server.exe" {
                    When::First
                } else {
                    When::Normal
                };
                self.claim(root, rel, *stamp, &[Backend], when, true);
            }
        }
        if listed.is_some() {
            self.claim_where(root, "", Backend, When::Record, &|n| {
                n == BACKEND_STATE_FILE || n == OWNERSHIP_FILE
            });
            self.inv.records.push(RecordRef {
                root,
                component: OwnedComponent::Backend,
                owner: Backend,
            });
        }
        self.claim_tree(root, ".lh-staging", &[Cache, Backend]);
        self.claim_tree(root, ".lh-backup", &[Temp, Backend]);
        // One folder per play session: server logs, plus a working copy of a protected save.
        let runs: Vec<PathBuf> = listing
            .dirs
            .iter()
            .filter(|d| d.parent() == Some(Path::new("runs")) && is_run_dir(&file_name(d)))
            .cloned()
            .collect();
        for run in runs {
            let saves = run.join("lhcore");
            let owner_of = |rel: &Path| if rel.starts_with(&saves) { Saves } else { Logs };
            let inside = list(&self.inv.roots[root], &run, LIST_LIMIT, &|_| false);
            for d in &inside.dirs {
                self.dir(root, d.clone(), &[owner_of(d)]);
            }
            for f in &inside.files {
                self.claim(
                    root,
                    &f.rel,
                    f.stamp,
                    &[owner_of(&f.rel)],
                    When::Normal,
                    false,
                );
            }
        }
        self.dir(root, "runs", &[Backend, Logs]);
        self.dir(root, "", &[Backend]);
        self.areas.push(Area {
            root,
            listing,
            owner: Backend,
            whole: None,
        });
    }

    fn scan_game(&mut self, path: &Path, component: OwnedComponent, owner: Component) {
        use Component::{Cache, Temp};
        let Some(root) = self.root(path, owner) else {
            return;
        };
        if self.areas.iter().any(|a| a.root == root) {
            return;
        }
        let dir = self.base(root);
        if owner == Component::Game {
            self.inv.game_roots.push(dir.clone());
        }
        let listing = self.list(root, LIST_LIMIT);
        self.claim_tree(root, ".lh-staging", &[Cache, owner]);
        self.claim_tree(root, ".lh-backup", &[Temp, owner]);

        let is_state = |n: &str| n == GAME_STATE_FILE || n == ".lh-installed.json.tmp";
        let whole = match OwnershipRecord::load(&dir, component) {
            // Left behind next to foreign files after an earlier removal, as a note to the launcher.
            Some(record)
                if record.origin != OwnershipOrigin::External && record.files.is_empty() =>
            {
                self.claim_where(root, "", Component::Launcher, When::Record, &|n| {
                    n == OWNERSHIP_FILE
                });
                None
            }
            Some(record) if record.origin != OwnershipOrigin::External => {
                self.claim_verified(root, &record, &listing, owner);
                self.claim_where(root, "", owner, When::First, &is_state);
                self.claim_where(root, "", owner, When::Record, &|n| n == OWNERSHIP_FILE);
                self.inv.records.push(RecordRef {
                    root,
                    component,
                    owner,
                });
                self.dir(root, "", &[owner]);
                None
            }
            Some(_) => {
                // Only our own notes may go; the game itself is the player's.
                self.claim_where(root, "", owner, When::Record, &|n| {
                    is_state(n) || n == OWNERSHIP_FILE
                });
                Some(Reason::ExternalGame)
            }
            // The state file is the only trace of what is installed, so it stays as well.
            None if dir.join(GAME_STATE_FILE).is_file() => Some(Reason::NoRecord),
            None => Some(Reason::ExternalGame),
        };
        self.areas.push(Area {
            root,
            listing,
            owner,
            whole,
        });
    }

    /// Claims recorded files whose content is still what the launcher installed.
    fn claim_verified(
        &mut self,
        root: usize,
        record: &OwnershipRecord,
        listing: &Listing,
        owner: Component,
    ) {
        let base = self.base(root);
        // A record that names another folder was moved or copied here: check content, not dates.
        let trust_dates = record.matches_root(&base);
        let wanted: HashMap<String, _> = record
            .files
            .iter()
            .filter_map(|f| Some((rel_key(&clean_rel(Path::new(&f.path))?), f)))
            .collect();
        for found in &listing.files {
            let Some(file) = wanted.get(&rel_key(&found.rel)) else {
                continue;
            };
            let full = base.join(&found.rel);
            let same_date = file.modified.is_some() && file.modified == found.stamp.modified;
            let unchanged = found.stamp.size == file.size
                && ((trust_dates && same_date)
                    || self.hash_matches(&full, file.size, &file.sha256));
            if unchanged {
                let when = if rel_key(&found.rel) == "launcher.exe" {
                    When::First
                } else {
                    When::Normal
                };
                self.claim(root, &found.rel, found.stamp, &[owner], when, true);
            } else {
                self.note_modified(&full, found.stamp.size, owner);
            }
        }
    }

    fn scan_launcher(&mut self, path: &Path) {
        use Component::{Launcher, Logs};
        let Some(root) = self.root(path, Launcher) else {
            return;
        };
        let dir = self.base(root);
        self.inv.launcher_roots.push(dir.clone());
        let record = OwnershipRecord::load(&dir, OwnedComponent::Launcher);
        let mut names = known_launcher_files(&dir);
        names.extend(record.iter().flat_map(|r| &r.files).map(|f| f.path.clone()));
        if let Some(exe) = &self.env.self_exe {
            let prefix = format!("{}\\", self.inv.roots[root].key());
            names.extend(
                path_key(&exe.to_string_lossy())
                    .strip_prefix(&prefix)
                    .map(str::to_string),
            );
        }
        let listing = self.list(root, PROGRAM_LIST_LIMIT);
        let present: HashMap<String, (PathBuf, Stamp)> = listing
            .files
            .iter()
            .map(|f| (rel_key(&f.rel), (f.rel.clone(), f.stamp)))
            .collect();
        let mut seen = HashSet::new();
        for name in names {
            let Some(clean) = clean_rel(Path::new(&name)) else {
                continue;
            };
            let key = rel_key(&clean);
            let Some((rel, stamp)) = present.get(&key).cloned() else {
                continue;
            };
            if !seen.insert(key.clone()) {
                continue;
            }
            // Our program names are unique. Anything else must still have the recorded content.
            let ours_by_name = rel.components().count() <= 2
                && matches!(
                    file_name(&rel).as_str(),
                    "aiorilalh.exe" | "updater.exe" | "uninstaller.exe"
                );
            let recorded = record
                .iter()
                .flat_map(|r| &r.files)
                .find(|f| rel_key(Path::new(&f.path)) == key);
            let full = dir.join(&rel);
            let ok = ours_by_name
                // Without an entry the name came from known_launcher_files, which read its heading.
                || recorded.is_none_or(|f| f.size == stamp.size && self.hash_matches(&full, f.size, &f.sha256));
            if ok {
                self.claim(root, &rel, stamp, &[Launcher], When::Normal, true);
            } else {
                self.note_modified(&full, stamp.size, Launcher);
            }
        }
        if record.is_some() {
            self.claim_where(root, "", Launcher, When::Record, &|n| n == OWNERSHIP_FILE);
            self.inv.records.push(RecordRef {
                root,
                component: OwnedComponent::Launcher,
                owner: Launcher,
            });
        }
        self.claim_where(root, "", Logs, When::Normal, &|n| n == "updater.log");
        self.dir(root, "", &[Launcher]);
        self.areas.push(Area {
            root,
            listing,
            owner: Launcher,
            whole: None,
        });
    }

    /// Folders the launcher creates inside the install root chosen on first run.
    fn scan_layout(&mut self, path: &Path) {
        use Component::{Backend, Cache, Catalog, Game, Launcher, Logs, Temp};
        if let Some(root) = self.root(&path.join("Cache"), Cache) {
            self.claim_tree(root, "installer-staging", &[Cache]);
            self.claim_tree(root, "installer-backup", &[Temp]);
            self.dir(root, "", &[Cache, Launcher]);
            self.add_area(root, Cache, LIST_LIMIT);
        }
        if let Some(root) = self.root(&path.join("Logs"), Logs) {
            self.claim_where(root, "", Logs, When::Normal, &is_log_file);
            self.dir(root, "", &[Logs, Launcher]);
            self.add_area(root, Logs, LIST_LIMIT);
        }
        self.scan_saves(&path.join("Saves"));

        let Some(root) = self.root(path, Launcher) else {
            return;
        };
        for rel in ["games/OverField", "games"] {
            self.dir(
                root,
                rel.split('/').collect::<PathBuf>(),
                &[Game, Catalog, Launcher],
            );
        }
        self.dir(root, "Backend", &[Backend, Launcher]);
        self.dir(root, "", &[Launcher]);
        let names = fs::read_dir(self.inv.roots[root].path())
            .into_iter()
            .flatten()
            .flatten();
        let versions: Vec<String> = names
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| is_version_dir_name(n))
            .collect();
        for version in versions {
            // Filled only by the launcher: the search helper it downloads on demand.
            self.claim_tree(root, &format!("{version}/tools/everything"), &[Launcher]);
            self.dir(root, Path::new(&version).join("tools"), &[Launcher]);
            self.dir(root, version, &[Launcher]);
        }
    }

    fn scan_saves(&mut self, path: &Path) {
        use Component::{Launcher, Saves};
        let Some(root) = self.root(path, Saves) else {
            return;
        };
        if self.areas.iter().any(|a| a.root == root) {
            return;
        }
        let guarded = protected_saves(&self.env.app_data);
        let listing = self.list(root, LIST_LIMIT);
        let base = self.base(root);
        for f in listing
            .files
            .iter()
            .filter(|f| f.rel.components().count() == 2)
        {
            let folder = f.rel.parent().unwrap_or(Path::new(""));
            let full = base.join(folder);
            if file_name(folder).contains("anhdat_canonical")
                || guarded.contains(&path_key(&full.to_string_lossy()))
            {
                self.modified.push(Kept {
                    path: display_path(&base.join(&f.rel)),
                    files: 1,
                    bytes: f.stamp.size,
                    reason: Reason::ProtectedProfile,
                    components: vec![Saves],
                });
            } else if is_save_file(&file_name(&f.rel)) {
                self.claim(root, &f.rel, f.stamp, &[Saves], When::Normal, false);
            }
        }
        for d in listing.dirs.iter().filter(|d| d.components().count() == 1) {
            self.dir(root, d.clone(), &[Saves]);
        }
        self.dir(root, "", &[Saves, Launcher]);
        self.areas.push(Area {
            root,
            listing,
            owner: Saves,
            whole: None,
        });
    }

    fn scan_app_data(&mut self) {
        use Component::{Cache, Config, Launcher, Logs, Profiles, Snapshots, Temp};
        let dir = self.env.app_data.clone();
        self.scan_saves(&dir.join("saves"));
        let Some(root) = self.root(&dir, Config) else {
            return;
        };
        self.claim_where(root, "", Config, When::Normal, &|n| {
            n == "launcher-config.json" || n == "launcher-config.json.tmp"
        });
        self.claim_where(root, "", Profiles, When::Normal, &|n| {
            n == "profiles.json" || n == "profiles.json.tmp"
        });
        self.claim_where(root, "logs", Logs, When::Normal, &is_log_file);
        self.claim_where(root, "backups", Snapshots, When::Normal, &is_snapshot);
        self.claim_tree(root, ".lh-launcher-update/staging", &[Cache]);
        self.claim_tree(root, ".lh-launcher-update/backup", &[Temp]);
        self.dir(root, ".lh-launcher-update", &[Cache, Temp]);
        self.dir(root, "logs", &[Logs, Launcher]);
        self.dir(root, "backups", &[Snapshots, Launcher]);
        self.dir(root, "", &[Config, Launcher]);
        self.add_area(root, Config, LIST_LIMIT);
    }

    /// Profiles, saves and settings of the launcher generation before this one.
    fn scan_legacy(&mut self) {
        use Component::Legacy;
        let local = self.env.legacy_local_data.clone();
        if let Some(root) = self.root(&local, Legacy) {
            self.claim_tree(root, "EBWebView", &[Legacy]);
            self.dir(root, "", &[Legacy]);
            self.add_area(root, Legacy, LIST_LIMIT);
        }
        let dir = self.env.legacy_app_data.clone();
        let Some(root) = self.root(&dir, Legacy) else {
            return;
        };
        self.claim_where(root, "", Legacy, When::Normal, &|n| {
            matches!(
                n.strip_suffix(".tmp").unwrap_or(n),
                "launcher-config.json" | "profiles.json"
            )
        });
        self.claim_where(root, "logs", Legacy, When::Normal, &is_log_file);
        self.claim_where(root, "backups", Legacy, When::Normal, &is_snapshot);
        let guarded = protected_saves(&dir);
        let base = self.base(root);
        let saves = list(
            &self.inv.roots[root],
            Path::new("saves"),
            LIST_LIMIT,
            &|_| false,
        );
        for f in saves
            .files
            .iter()
            .filter(|f| f.rel.components().count() == 3 && is_save_file(&file_name(&f.rel)))
        {
            let folder = f.rel.parent().unwrap_or(Path::new(""));
            if guarded.contains(&path_key(&base.join(folder).to_string_lossy())) {
                self.modified.push(Kept {
                    path: display_path(&base.join(&f.rel)),
                    files: 1,
                    bytes: f.stamp.size,
                    reason: Reason::ProtectedProfile,
                    components: vec![Legacy],
                });
            } else {
                self.claim(root, &f.rel, f.stamp, &[Legacy], When::Normal, false);
            }
        }
        for d in saves.dirs.iter().filter(|d| d.components().count() == 2) {
            self.dir(root, d.clone(), &[Legacy]);
        }
        for d in ["saves", "backups", "logs", ""] {
            self.dir(root, d, &[Legacy]);
        }
        self.add_area(root, Legacy, LIST_LIMIT);
    }

    /// What the game client wrote by itself, if it can be told apart from the official game's data.
    fn scan_game_data(&mut self) {
        use Component::{GameData, GameRegistry};
        let origin = gamedata::registry_origin(&self.env.game_key);
        let key = format!("HKCU\\{}", self.env.game_key);
        let doubt = if origin == Origin::Shared {
            Reason::OfficialGame
        } else {
            Reason::Unproven
        };
        match origin {
            Origin::Ours => self.inv.game_key = Some(self.env.game_key.clone()),
            Origin::Shared | Origin::Unknown => self.keep(key, 0, 0, doubt, GameRegistry),
            Origin::Absent => {}
        }

        let dir = self.env.game_data.clone();
        let Some(root) = self.root(&dir, GameData) else {
            return;
        };
        // Left by an earlier run that removed the registry key but not this folder.
        let noted = || {
            OwnershipRecord::load(&dir, OwnedComponent::GameData)
                .is_some_and(|r| r.origin == OwnershipOrigin::Installed && r.matches_root(&dir))
        };
        if !(origin == Origin::Ours || origin == Origin::Absent && noted()) {
            let (files, bytes) = total(&self.list(root, LIST_LIMIT));
            if files > 0 {
                self.keep(display_path(&dir), files, bytes, doubt, GameData);
            }
            return;
        }
        for folder in gamedata::FOLDERS {
            self.claim_tree(root, folder, &[GameData]);
            self.dir(root, *folder, &[GameData]);
        }
        self.claim_where(root, "", GameData, When::Normal, &|n| {
            gamedata::FILES.contains(&n)
        });
        self.claim_where(root, "", GameData, When::Record, &|n| n == OWNERSHIP_FILE);
        self.inv.records.push(RecordRef {
            root,
            component: OwnedComponent::GameData,
            owner: GameData,
        });
        self.dir(root, "", &[GameData]);
        self.add_area(root, GameData, LIST_LIMIT);
        // The company folder goes only if it ends up empty.
        if let Some(company) = dir.parent().and_then(|p| self.root(p, GameData)) {
            self.dir(company, "", &[GameData]);
        }
    }

    fn finish(mut self) -> Inventory {
        let mut explained: HashSet<String> =
            self.modified.iter().map(|k| path_key(&k.path)).collect();
        explained.extend(self.claimed.keys().cloned());
        for area in std::mem::take(&mut self.areas) {
            let base = self.base(area.root);
            let mut groups: BTreeMap<PathBuf, (u64, u64)> = BTreeMap::new();
            for f in &area.listing.files {
                let is_note = matches!(file_name(&f.rel).as_str(), OWNERSHIP_FILE | ROOTS_FILE);
                if is_note || explained.contains(&path_key(&base.join(&f.rel).to_string_lossy())) {
                    continue;
                }
                let top = match area.whole {
                    Some(_) => PathBuf::new(),
                    None => f.rel.components().take(1).collect(),
                };
                let slot = groups.entry(top).or_default();
                slot.0 += 1;
                slot.1 += f.stamp.size;
            }
            for (top, (files, bytes)) in groups {
                let path = if top.as_os_str().is_empty() {
                    base.clone()
                } else {
                    base.join(top)
                };
                let reason = area.whole.unwrap_or(Reason::NotOwned);
                self.keep(display_path(&path), files, bytes, reason, area.owner);
            }
            for link in &area.listing.links {
                self.keep(
                    display_path(&base.join(link)),
                    0,
                    0,
                    Reason::Link,
                    area.owner,
                );
            }
        }
        let modified = std::mem::take(&mut self.modified);
        self.inv.kept.extend(modified);

        for ((root, rel), owners) in std::mem::take(&mut self.dirs) {
            self.inv.dirs.push(EmptyDir { root, rel, owners });
        }
        // Deepest first, so a parent is tried after its children are gone.
        let roots = &self.inv.roots;
        self.inv.dirs.sort_by_key(|d| {
            std::cmp::Reverse(
                roots[d.root].path().components().count() + d.rel.components().count(),
            )
        });
        self.inv.items.sort_by_key(|i| i.when);
        self.inv.locations = self.locations();
        self.inv
    }

    /// Per component: the folders or single files involved, with their share of files and bytes.
    fn locations(&self) -> Vec<Location> {
        let mut sums: BTreeMap<(Component, String), (u64, u64)> = BTreeMap::new();
        for item in &self.inv.items {
            let root = &self.inv.roots[item.root];
            for c in Component::of(item.owners) {
                let depth = item.rel.components().count();
                let top: PathBuf = item.rel.components().take(1).collect();
                let path = match c {
                    Component::Backend | Component::Game | Component::Catalog => {
                        root.path().to_path_buf()
                    }
                    Component::Cache | Component::Temp => root.join(&top),
                    Component::Config | Component::Profiles | Component::Shortcuts => {
                        root.join(&item.rel)
                    }
                    Component::Launcher if depth <= 2 => root.join(&item.rel),
                    Component::Launcher => root.join(item.rel.parent().unwrap_or(&top)),
                    // Logs, saves and snapshots: the folder that holds them.
                    _ if depth == 1 || top != Path::new("runs") && c == Component::Saves => {
                        root.path().to_path_buf()
                    }
                    _ => root.join(&top),
                };
                let slot = sums.entry((c, display_path(&path))).or_default();
                slot.0 += 1;
                slot.1 += item.stamp.size;
            }
        }
        let keys = [
            (Component::Shortcuts, &self.inv.apps_entry),
            (Component::GameRegistry, &self.inv.game_key),
        ];
        let entry = keys.into_iter().filter_map(|(component, key)| {
            let path = format!("HKCU\\{}", key.as_ref()?);
            Some(Location {
                component,
                path,
                files: 0,
                bytes: 0,
            })
        });
        sums.into_iter()
            .map(|((component, path), (files, bytes))| Location {
                component,
                path,
                files,
                bytes,
            })
            .chain(entry)
            .collect()
    }
}

/// Builds the full inventory. `progress` receives the number of bytes hashed so far.
pub fn scan(env: &Env, progress: &dyn Fn(u64)) -> Inventory {
    let hints = read_hints(&env.app_data);
    let known = load_known_roots(&env.app_data);
    let known_of = |c: OwnedComponent| {
        known
            .iter()
            .filter(move |r| r.component == c)
            .map(|r| PathBuf::from(&r.root))
    };
    let same =
        |a: &Path, b: &Path| path_key(&a.to_string_lossy()) == path_key(&b.to_string_lossy());

    let install_root = hints.install_root.as_ref().map(PathBuf::from);
    // Without a launcher next to this program, fall back to the one the settings point at.
    let program = env
        .self_exe
        .as_deref()
        .and_then(program_root_of)
        .or_else(|| {
            install_root
                .clone()
                .filter(|r| r.join(LAUNCHER_EXE).is_file())
        });
    let mut layouts: Vec<PathBuf> = install_root.iter().cloned().collect();
    if let Some(p) = &program {
        if !layouts.iter().any(|l| same(l, p)) {
            layouts.push(p.clone());
        }
    }

    // `true` marks folders the launcher creates itself.
    let mut backends: Vec<(PathBuf, bool)> =
        layouts.iter().map(|l| (l.join("Backend"), true)).collect();
    backends.push((env.app_data.join("backend"), true));
    backends.extend(hints.backend_dir.iter().map(|p| (PathBuf::from(p), false)));
    backends.extend(known_of(OwnedComponent::Backend).map(|p| (p, false)));
    let mut games: Vec<PathBuf> = hints.game_dir.iter().map(PathBuf::from).collect();
    games.extend(layouts.iter().map(|l| l.join("games").join("OverField")));
    games.extend(known_of(OwnedComponent::GameClient));
    let mut catalogs: Vec<PathBuf> = hints.catalog_dir.iter().map(PathBuf::from).collect();
    catalogs.extend(known_of(OwnedComponent::GameCatalog));
    catalogs.extend(
        games
            .iter()
            .map(|g| g.join("catalog"))
            .filter(|c| OwnershipRecord::load(c, OwnedComponent::GameCatalog).is_some()),
    );

    let mut separate: HashSet<String> = HashSet::new();
    let mut own_areas: Vec<PathBuf> = backends.iter().map(|(p, _)| p.clone()).collect();
    own_areas.extend(games.iter().chain(&catalogs).cloned());
    own_areas.extend(
        layouts
            .iter()
            .flat_map(|l| ["Cache", "Logs", "Saves"].map(|n| l.join(n))),
    );
    own_areas.extend([env.app_data.clone(), env.app_data.join("saves")]);
    for p in &own_areas {
        separate.insert(path_key(&p.to_string_lossy()));
        if let Ok(real) = fs::canonicalize(p) {
            separate.insert(path_key(&real.to_string_lossy()));
        }
    }

    let mut s = Scan {
        env,
        inv: Inventory {
            language: hints.language.clone(),
            ..Inventory::default()
        },
        claimed: HashMap::new(),
        dirs: BTreeMap::new(),
        areas: Vec::new(),
        separate,
        modified: Vec::new(),
        progress,
        hashed: 0,
    };
    for (path, managed) in &backends {
        s.scan_backend(path, *managed);
    }
    for path in &catalogs {
        s.scan_game(path, OwnedComponent::GameCatalog, Component::Catalog);
    }
    for path in &games {
        s.scan_game(path, OwnedComponent::GameClient, Component::Game);
    }
    for layout in &layouts {
        s.scan_layout(layout);
    }
    if let Some(p) = &program {
        s.scan_launcher(p);
    }
    s.scan_app_data();
    for dir in &env.local_data {
        if let Some(root) = s.root(dir, Component::Temp) {
            s.claim_tree(root, "EBWebView", &[Component::Temp]);
            // Memory-saving mode keeps its browser data apart.
            s.claim_tree(root, "light/EBWebView", &[Component::Temp]);
            s.dir(root, "light", &[Component::Temp]);
            s.dir(root, "", &[Component::Temp]);
            s.add_area(root, Component::Temp, LIST_LIMIT);
        }
    }

    s.scan_old_runs();
    s.scan_legacy();
    s.scan_game_data();

    // Only a shortcut or Windows entry that points at this launcher folder is ours.
    if let Some(p) = &program {
        let real =
            fs::canonicalize(p).map_or_else(|_| p.clone(), |r| PathBuf::from(display_path(&r)));
        if let Some(Ok(Some(root))) = env.desktop.as_deref().map(SafeRoot::open_shared) {
            let exes = [p.join(LAUNCHER_EXE), real.join(LAUNCHER_EXE)];
            if let Some(stamp) = shell::shortcut_to(&root.join(Path::new(SHORTCUT_NAME)), &exes) {
                s.inv.roots.push(root);
                let i = s.inv.roots.len() - 1;
                s.claim(
                    i,
                    Path::new(SHORTCUT_NAME),
                    stamp,
                    &[Component::Shortcuts],
                    When::Normal,
                    true,
                );
            }
        }
        let key = format!("{}\\{}", env.apps_key, shell::APPS_ENTRY_NAME);
        let location = shell::apps_entry_location(&key).map(PathBuf::from);
        if location.is_some_and(|l| same(&l, p) || same(&l, &real)) {
            s.inv.apps_entry = Some(key);
        }
    }

    for other in known_of(OwnedComponent::Launcher).chain(install_root) {
        let is_this = program.as_deref().is_some_and(|p| same(p, &other));
        let exe = other.join(LAUNCHER_EXE);
        if !is_this && exe.is_file() {
            let size = fs::metadata(&exe).map_or(0, |m| m.len());
            s.keep(
                display_path(&exe),
                1,
                size,
                Reason::OtherInstall,
                Component::Launcher,
            );
        }
    }
    s.finish()
}

impl Inventory {
    /// Files and bytes per set of owning components. Summing the sets that touch a selection
    /// gives the space to be freed with nothing counted twice.
    pub fn groups(&self) -> Vec<(u16, u64, u64)> {
        let mut sums: BTreeMap<u16, (u64, u64)> = BTreeMap::new();
        for item in &self.items {
            let slot = sums.entry(item.owners).or_default();
            slot.0 += 1;
            slot.1 += item.stamp.size;
        }
        sums.into_iter()
            .map(|(bits, (files, bytes))| (bits, files, bytes))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_patterns_match_only_what_the_launcher_writes() {
        assert!(is_run_dir("launcher-20261219-112712-292-e3a7bba1"));
        for other in [
            "launcher-old",
            "my-run",
            "launcher-20261219-112712-292-zzzzzzzz",
        ] {
            assert!(!is_run_dir(other), "{other}");
        }
        assert!(is_snapshot("aiorilaa_20261218-080331-338.sqlite3"));
        assert!(is_snapshot(&format!(".bak-{}.sqlite3", "a".repeat(32))));
        for other in [
            "important.sqlite3",
            "x_20261218.sqlite3",
            "notes.txt",
            "_20261218-080331-338.sqlite3",
        ] {
            assert!(!is_snapshot(other), "{other}");
        }
        assert!(is_save_file("state.sqlite3") && is_save_file("state_v3.sqlite3-wal"));
        assert!(!is_save_file("state_v3.sqlite3.bak") && !is_save_file("other.sqlite3"));
        assert!(is_log_file("launcher-logs-20261219-101010.log") && !is_log_file("diary.log"));
    }
}
