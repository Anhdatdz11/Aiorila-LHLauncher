//! Carries out a removal that was previewed, one verified file at a time.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lh_tuf_core::ownership::{
    load_known_roots, path_key, save_known_roots, OwnedComponent, OwnershipOrigin, OwnershipRecord,
    ROOTS_FILE,
};
use serde::{Deserialize, Serialize};

use crate::gamedata;
use crate::inventory::{mask, Component, Env, Inventory, Item, Kept, When};
use crate::process::{self, Kind, Running};
use crate::safefs::{
    delete_file, display_path, remove_empty_dir, remove_empty_root, Deleted, Reason, SafeRoot,
};
use crate::shell;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub components: Vec<Component>,
    /// The user separately accepted losing profiles, saves or snapshots.
    #[serde(default)]
    pub confirm_data_loss: bool,
    /// The user separately agreed to close a running game.
    #[serde(default)]
    pub stop_game: bool,
}

/// Why nothing was touched.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "code", content = "processes")]
pub enum Refused {
    NothingSelected,
    DataLossNotConfirmed,
    GameRunning(Vec<Running>),
    StillRunning(Vec<Running>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Removed,
    Skipped,
    Failed,
    AlreadyAbsent,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub component: Component,
    pub path: String,
    pub reason: Reason,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentResult {
    pub component: Component,
    pub status: Status,
    pub removed_files: u64,
    pub removed_bytes: u64,
    /// Files that should have gone but are still there.
    pub left_files: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub results: Vec<ComponentResult>,
    pub problems: Vec<Problem>,
    /// Files left alone on purpose, for the selected components.
    pub kept: Vec<Kept>,
    pub freed_bytes: u64,
    pub cancelled: bool,
    /// This program removes itself once its window closes.
    pub self_pending: bool,
    /// This program stays although it was selected, because the removal has to be retried.
    pub self_kept: bool,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        !self.cancelled && self.results.iter().all(|r| r.left_files == 0)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub component: Component,
    pub path: String,
    pub done_files: u64,
    pub total_files: u64,
    pub freed_bytes: u64,
    pub problems: u64,
}

#[derive(Default, Clone)]
struct Tally {
    removed_files: u64,
    removed_bytes: u64,
    absent: u64,
    failed: u64,
    skipped: u64,
}

fn check(req: &Request) -> Result<u16, Refused> {
    let selected = mask(&req.components);
    if selected == 0 {
        return Err(Refused::NothingSelected);
    }
    if !req.confirm_data_loss && req.components.iter().any(|c| c.is_player_data()) {
        return Err(Refused::DataLossNotConfirmed);
    }
    Ok(selected)
}

/// Closes our own programs. Nothing may be deleted until this succeeds.
pub fn prepare(inv: &Inventory, req: &Request) -> Result<(), Refused> {
    let selected = check(req)?;
    let running = process::to_close(inv, selected);
    let games: Vec<Running> = running
        .iter()
        .filter(|r| r.kind == Kind::Game)
        .cloned()
        .collect();
    if !games.is_empty() && !req.stop_game {
        return Err(Refused::GameRunning(games));
    }
    let left = process::stop_for(inv, selected);
    if left.is_empty() {
        Ok(())
    } else {
        Err(Refused::StillRunning(left))
    }
}

/// Retries briefly: antivirus scans and the launcher's closing web view hold files for a moment.
fn delete_patiently(
    root: &SafeRoot,
    item: &Item,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Deleted {
    let expect = item.exact.then_some(item.stamp);
    loop {
        let result = delete_file(root, &item.rel, expect);
        let worth_waiting = matches!(
            result,
            Deleted::Failed(Reason::Locked | Reason::AccessDenied)
        );
        if !worth_waiting || Instant::now() >= deadline || cancel.load(Ordering::SeqCst) {
            return result;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Deletes the previewed files of the selected components. Call [`prepare`] first.
pub fn execute(
    env: &Env,
    inv: &Inventory,
    req: &Request,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(Progress),
) -> Result<Report, Refused> {
    let selected = check(req)?;
    let chosen = Component::of(selected);
    // Each file is handled once, for the first selected component it belongs to.
    let owner_of = |item: &Item| chosen.iter().copied().find(|c| c.bit() & item.owners != 0);

    let mut work: Vec<(Component, &Item)> = inv
        .items
        .iter()
        .filter_map(|i| Some((owner_of(i)?, i)))
        .collect();
    // This program itself comes after everything that can fail, and before the lists.
    work.sort_by_key(|(c, i)| (i.when == When::Record, i.is_self, *c, i.when));
    let total_files = work.len() as u64;

    let mut tally: BTreeMap<Component, Tally> =
        chosen.iter().map(|&c| (c, Tally::default())).collect();
    let mut problems = Vec::new();
    let mut removed: HashSet<String> = HashSet::new();
    let mut unfinished: HashSet<(usize, u16)> = HashSet::new();
    let mut freed_bytes = 0;
    let mut self_pending = false;
    let mut self_kept = false;
    let mut failures = 0;
    let mut cancelled = false;
    // Shared by all files, so many locked files cannot stall the removal for minutes.
    let mut patience = Duration::from_secs(12);

    let registry_goes =
        selected & Component::GameRegistry.bit() != 0 && !cancel.load(Ordering::SeqCst);
    if let Some(key) = inv.game_key.as_ref().filter(|_| registry_goes) {
        let slot = tally
            .get_mut(&Component::GameRegistry)
            .expect("the game registry is selected");
        let reason = match gamedata::delete_registry(key) {
            Ok(()) => {
                slot.removed_files += 1;
                None
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                slot.absent += 1;
                None
            }
            // The official game was started after the preview.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                slot.skipped += 1;
                Some(Reason::ChangedSincePreview)
            }
            Err(_) => {
                slot.failed += 1;
                failures += 1;
                Some(Reason::AccessDenied)
            }
        };
        problems.extend(reason.map(|reason| Problem {
            component: Component::GameRegistry,
            path: format!("HKCU\\{key}"),
            reason,
        }));
    }

    for (done, (component, item)) in work.into_iter().enumerate() {
        let slot = tally
            .get_mut(&component)
            .expect("every chosen component has a tally");
        let root = &inv.roots[item.root];
        let full = root.join(&item.rel);
        if !cancelled && cancel.load(Ordering::SeqCst) {
            cancelled = true;
        }
        if item.is_self {
            if cancelled || failures > 0 {
                self_kept = true;
                slot.skipped += 1;
                unfinished.extend(
                    Component::of(item.owners)
                        .iter()
                        .map(|c| (item.root, c.bit())),
                );
            } else {
                self_pending = true;
            }
            continue;
        }
        if item.when == When::Record
            && (cancelled
                || inv
                    .records
                    .iter()
                    .any(|r| r.root == item.root && unfinished.contains(&(r.root, r.owner.bit()))))
        {
            // The list is still needed to finish the job later; it is rewritten below.
            slot.skipped += u64::from(cancelled);
            continue;
        }
        if cancelled {
            slot.skipped += 1;
            unfinished.extend(
                Component::of(item.owners)
                    .iter()
                    .map(|c| (item.root, c.bit())),
            );
            continue;
        }
        on_progress(Progress {
            component,
            path: display_path(&full),
            done_files: done as u64,
            total_files,
            freed_bytes,
            problems: problems.len() as u64,
        });
        let started = Instant::now();
        let wait = patience.min(Duration::from_millis(1500));
        let result = delete_patiently(root, item, started + wait, cancel);
        if matches!(result, Deleted::Failed(_)) {
            patience = patience.saturating_sub(started.elapsed());
        }
        match result {
            Deleted::Yes(bytes) => {
                slot.removed_files += 1;
                slot.removed_bytes += bytes;
                freed_bytes += bytes;
                removed.insert(path_key(&full.to_string_lossy()));
            }
            Deleted::Absent => {
                slot.absent += 1;
                removed.insert(path_key(&full.to_string_lossy()));
            }
            Deleted::Kept(reason) | Deleted::Failed(reason) => {
                if matches!(result, Deleted::Failed(_)) {
                    slot.failed += 1;
                    failures += 1;
                } else {
                    slot.skipped += 1;
                }
                unfinished.extend(
                    Component::of(item.owners)
                        .iter()
                        .map(|c| (item.root, c.bit())),
                );
                problems.push(Problem {
                    component,
                    path: display_path(&full),
                    reason,
                });
            }
        }
    }

    if !cancelled && selected & Component::Shortcuts.bit() != 0 {
        if let Some(key) = &inv.apps_entry {
            let slot = tally
                .get_mut(&Component::Shortcuts)
                .expect("shortcuts are selected");
            match shell::delete_apps_entry(key) {
                Ok(()) => slot.removed_files += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => slot.absent += 1,
                Err(_) => {
                    slot.failed += 1;
                    problems.push(Problem {
                        component: Component::Shortcuts,
                        path: format!("HKCU\\{key}"),
                        reason: Reason::AccessDenied,
                    });
                }
            }
        }
    }

    if cancelled {
        // Registry entries that were not reached are still there.
        for (component, key) in [
            (Component::Shortcuts, &inv.apps_entry),
            (Component::GameRegistry, &inv.game_key),
        ] {
            if let Some(slot) = tally
                .get_mut(&component)
                .filter(|t| key.is_some() && t.removed_files + t.failed + t.absent == 0)
            {
                slot.skipped += 1;
            }
        }
    }
    keep_game_data_proof(inv, &removed);

    let launcher_goes = selected & Component::Launcher.bit() != 0;
    if cancelled {
        unfinished.extend(inv.records.iter().map(|r| (r.root, r.owner.bit())));
    }
    update_records(inv, selected, launcher_goes, &unfinished, &removed);
    update_known_roots(env, inv, selected, launcher_goes);
    if !cancelled {
        remove_empty_folders(env, inv, selected);
    }

    let kept: Vec<Kept> = inv
        .kept
        .iter()
        .filter(|k| mask(&k.components) & selected != 0)
        .cloned()
        .collect();
    let results = chosen
        .iter()
        .map(|&component| {
            let t = &tally[&component];
            let has_self = component == Component::Launcher && self_pending;
            let status = if t.failed > 0 {
                Status::Failed
            } else if t.skipped > 0 {
                Status::Skipped
            } else if t.removed_files > 0 || has_self {
                Status::Removed
            } else if kept.iter().any(|k| k.components.contains(&component)) {
                Status::Skipped
            } else {
                Status::AlreadyAbsent
            };
            ComponentResult {
                component,
                status,
                removed_files: t.removed_files,
                removed_bytes: t.removed_bytes,
                left_files: t.failed + t.skipped,
            }
        })
        .collect();
    Ok(Report {
        results,
        problems,
        kept,
        freed_bytes,
        cancelled,
        self_pending,
        self_kept,
    })
}

/// The registry key is what proves that the game's `LocalLow` folder is ours. When the key goes and
/// the folder stays, a note in the folder takes over.
fn keep_game_data_proof(inv: &Inventory, removed: &HashSet<String>) {
    let bit = Component::GameData.bit();
    let Some(key) = &inv.game_key else { return };
    let left = inv.items.iter().find(|i| {
        let path = inv.roots[i.root].join(&i.rel);
        i.owners & bit != 0
            && i.when != When::Record
            && !removed.contains(&path_key(&path.to_string_lossy()))
    });
    if let Some(item) = left.filter(|_| gamedata::registry_origin(key) == gamedata::Origin::Absent)
    {
        let dir = inv.roots[item.root].path();
        let _ = OwnershipRecord::new(
            OwnedComponent::GameData,
            OwnershipOrigin::Installed,
            dir,
            "",
        )
        .save(dir);
    }
}

/// Keeps the ownership lists truthful, so a later run knows exactly what is left.
fn update_records(
    inv: &Inventory,
    selected: u16,
    launcher_goes: bool,
    unfinished: &HashSet<(usize, u16)>,
    removed: &HashSet<String>,
) {
    for r in inv.records.iter().filter(|r| r.owner.bit() & selected != 0) {
        let base = inv.roots[r.root].path();
        let is_gone = |rel: &str| removed.contains(&path_key(&base.join(rel).to_string_lossy()));
        if unfinished.contains(&(r.root, r.owner.bit())) {
            if let Some(mut record) = OwnershipRecord::load(base, r.component) {
                record.files.retain(|f| !is_gone(&f.path));
                let _ = record.save(base);
            }
            continue;
        }
        // Mods or other foreign files remain. An empty list tells the launcher that the game was
        // uninstalled here, so it offers to install it again instead of reporting damage.
        let is_game = matches!(
            r.component,
            OwnedComponent::GameClient | OwnedComponent::GameCatalog
        );
        let not_empty = std::fs::read_dir(base).is_ok_and(|d| {
            d.flatten()
                .any(|e| !e.path().is_dir() || holds_files(&e.path()))
        });
        if is_game && !launcher_goes && not_empty && is_gone(lh_tuf_core::ownership::OWNERSHIP_FILE)
        {
            let _ =
                OwnershipRecord::new(r.component, OwnershipOrigin::Installed, base, "").save(base);
        }
    }
}

fn holds_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|d| {
        d.flatten().any(|e| match e.file_type() {
            Ok(t) if t.is_dir() => holds_files(&e.path()),
            _ => true,
        })
    })
}

fn update_known_roots(env: &Env, inv: &Inventory, selected: u16, launcher_goes: bool) {
    let before = load_known_roots(&env.app_data);
    if before.is_empty() {
        return;
    }
    let component_of = |c: OwnedComponent| match c {
        OwnedComponent::Launcher => Component::Launcher,
        OwnedComponent::Backend => Component::Backend,
        OwnedComponent::GameClient => Component::Game,
        OwnedComponent::GameCatalog => Component::Catalog,
        OwnedComponent::GameData => Component::GameData,
    };
    let mut after = before.clone();
    after.retain(|r| {
        let record = OwnershipRecord::load(Path::new(&r.root), r.component);
        let files_left = record
            .as_ref()
            .is_some_and(|r| r.origin != OwnershipOrigin::External && !r.files.is_empty());
        let touched = component_of(r.component).bit() & selected != 0;
        files_left || !(touched || launcher_goes)
    });
    if after.len() == before.len() {
        return;
    }
    if !after.is_empty() {
        let _ = save_known_roots(&env.app_data, after);
    } else if let Some(root) = inv
        .roots
        .iter()
        .find(|r| r.key() == real_key(&env.app_data))
    {
        delete_file(root, Path::new(ROOTS_FILE), None);
    }
}

fn real_key(path: &Path) -> String {
    std::fs::canonicalize(path).map_or_else(
        |_| path_key(&path.to_string_lossy()),
        |p| path_key(&p.to_string_lossy()),
    )
}

fn remove_empty_folders(env: &Env, inv: &Inventory, selected: u16) {
    for dir in inv.dirs.iter().filter(|d| d.owners & selected != 0) {
        let root = &inv.roots[dir.root];
        if !dir.rel.as_os_str().is_empty() {
            remove_empty_dir(root, &dir.rel);
        } else if remove_empty_root(root, &env.protected) {
            remove_default_parent(env, root.path());
        }
    }
}

/// The suggested install folder is `<drive>\Aiorila\OverField-LH`. The outer folder is ours too
/// if nothing else is in it.
pub fn remove_default_parent(env: &Env, removed_root: &Path) {
    let is = |p: Option<&Path>, name: &str| {
        p.and_then(Path::file_name)
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    let parent = removed_root.parent();
    let at_drive = parent
        .and_then(Path::parent)
        .is_some_and(|d| d.parent().is_none());
    if is(Some(removed_root), "OverField-LH") && is(parent, "Aiorila") && at_drive {
        if let Some(Ok(Some(root))) = parent.map(|p| SafeRoot::open(p, &env.protected)) {
            remove_empty_root(&root, &env.protected);
        }
    }
}

/// Plain-text report. Holds paths, counts and results only, never file contents.
pub fn report_text(report: &Report, version: &str, stamp: &str) -> String {
    let mut out = format!("Aiorila-LHLauncher Uninstaller {version}\r\n{stamp}\r\n\r\n");
    for r in &report.results {
        let _ = write!(
            out,
            "{:<12} {:<15} removed {} file(s), {} bytes; still present {}\r\n",
            name(&r.component),
            name(&r.status),
            r.removed_files,
            r.removed_bytes,
            r.left_files
        );
    }
    let _ = write!(
        out,
        "\r\nFreed: {} bytes\r\nCancelled: {}\r\n",
        report.freed_bytes, report.cancelled
    );
    if report.self_pending {
        out.push_str("Uninstaller.exe removes itself after its window closes.\r\n");
    }
    if report.self_kept {
        out.push_str("Uninstaller.exe was kept so that the removal can be retried.\r\n");
    }
    if !report.problems.is_empty() {
        out.push_str("\r\nNot removed:\r\n");
        for p in &report.problems {
            let _ = write!(out, "  [{}] {}\r\n", name(&p.reason), p.path);
        }
    }
    if !report.kept.is_empty() {
        out.push_str("\r\nLeft in place on purpose:\r\n");
        for k in &report.kept {
            let _ = write!(
                out,
                "  [{}] {} ({} file(s), {} bytes)\r\n",
                name(&k.reason),
                k.path,
                k.files,
                k.bytes
            );
        }
    }
    out
}

/// The snake_case name a value has in JSON.
fn name<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}
