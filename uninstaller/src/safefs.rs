//! The only module that deletes files. Every deletion opens the object without following links,
//! asks Windows where that open handle really lives, compares it with the approved root, and then
//! deletes through the same handle. What was checked is therefore exactly what gets deleted.

use std::ffi::c_void;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};

use lh_tuf_core::ownership::{modified_stamp, path_key};

const DELETE: u32 = 0x0001_0000;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
const SHARE_ALL: u32 = 7;
const OPEN_EXISTING: u32 = 3;
const FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const ATTR_READONLY: u32 = 0x1;
const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_NORMAL: u32 = 0x80;
pub const ATTR_REPARSE: u32 = 0x400;
const INVALID_HANDLE: *mut c_void = -1_isize as *mut c_void;

/// Folders with these words in their path hold archives that no tool here may touch.
const BLOCKED_WORDS: &[&str] = &[
    "preservationvault",
    "coldbackup",
    "validation-reports",
    "client-backup-delta",
    "playtest_w2_sandbox",
    "save_profiles_v3",
];

#[repr(C)]
struct FileInfo {
    attributes: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    volume: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    index_high: u32,
    index_low: u32,
}

#[repr(C)]
struct BasicInfo {
    creation: i64,
    access: i64,
    write: i64,
    change: i64,
    attributes: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *const c_void,
    ) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetFileInformationByHandle(handle: *mut c_void, info: *mut FileInfo) -> i32;
    fn GetFinalPathNameByHandleW(handle: *mut c_void, buf: *mut u16, len: u32, flags: u32) -> u32;
    fn SetFileInformationByHandle(
        handle: *mut c_void,
        class: i32,
        info: *const c_void,
        size: u32,
    ) -> i32;
}

/// Why a path was left alone. The names are shown translated in the interface and stored in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Drive root, Windows folder, or one of the user's own folders (Documents, AppData, ...).
    ProtectedFolder,
    /// Part of the path is a symlink, junction or other reparse point.
    Link,
    /// Relative path, `..`, network share, or otherwise not a plain local path.
    UnsafePath,
    /// Resolves to somewhere other than the approved folder.
    OutsideRoot,
    /// Content differs from what the launcher installed (a mod, an edit, or damage).
    Modified,
    /// Changed between the preview and the deletion.
    ChangedSincePreview,
    /// Not on the launcher's list.
    NotOwned,
    /// The player's own game copy that was only pointed at.
    ExternalGame,
    /// Installed by an old launcher that kept no file list.
    NoRecord,
    /// A save the launcher marks as protected.
    ProtectedProfile,
    /// Belongs to another copy of the launcher.
    OtherInstall,
    /// The official game stores its data in the same place.
    OfficialGame,
    /// Nothing proves that it was created through this launcher.
    Unproven,
    Locked,
    AccessDenied,
    IoError,
}

pub struct Protected {
    /// Folders that may never be a root, nor contain one of our roots' parents being deleted.
    exact: Vec<String>,
    /// Folders nothing may be deleted from.
    inside: Vec<String>,
}

impl Protected {
    pub fn new(
        exact: impl IntoIterator<Item = PathBuf>,
        inside: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let keys = |paths: &mut dyn Iterator<Item = PathBuf>| {
            let mut out = Vec::new();
            for p in paths.filter(|p| !p.as_os_str().is_empty()) {
                out.push(path_key(&p.to_string_lossy()));
                if let Ok(real) = fs::canonicalize(&p) {
                    out.push(path_key(&real.to_string_lossy()));
                }
            }
            out.sort();
            out.dedup();
            out
        };
        Self {
            exact: keys(&mut exact.into_iter()),
            inside: keys(&mut inside.into_iter()),
        }
    }

    fn refuses(&self, key: &str) -> bool {
        let is_drive_root = key.len() <= 3;
        is_drive_root
            || BLOCKED_WORDS.iter().any(|w| key.contains(w))
            // Equal to, or a parent of, a folder that must survive.
            || self.exact.iter().chain(&self.inside).any(|p| p == key || p.starts_with(&format!("{key}\\")))
            || self.inside.iter().any(|p| key.starts_with(&format!("{p}\\")))
    }
}

#[derive(Debug, Clone)]
pub struct SafeRoot {
    /// Verbatim (`\\?\D:\...`) path as Windows reports it.
    real: PathBuf,
}

pub fn display_path(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string()
}

fn is_reparse(path: &Path) -> std::io::Result<bool> {
    Ok(fs::symlink_metadata(path)?.file_attributes() & ATTR_REPARSE != 0)
}

impl SafeRoot {
    /// Approves an existing folder as the boundary for deletions. `Ok(None)` when it is missing.
    pub fn open(path: &Path, protected: &Protected) -> Result<Option<Self>, Reason> {
        let root = Self::resolve(path)?;
        if let Some(root) = &root {
            if protected.refuses(&path_key(&root.real.to_string_lossy())) {
                return Err(Reason::ProtectedFolder);
            }
        } else if protected.refuses(&path_key(&path.to_string_lossy())) {
            return Err(Reason::ProtectedFolder);
        }
        Ok(root)
    }

    /// For single, fixed file names in a folder shared with others (the Desktop shortcut).
    /// Callers must neither list such a folder nor remove it.
    pub fn open_shared(path: &Path) -> Result<Option<Self>, Reason> {
        Self::resolve(path)
    }

    fn resolve(path: &Path) -> Result<Option<Self>, Reason> {
        let text = path.to_string_lossy();
        if text.contains('\0') || text.trim().is_empty() {
            return Err(Reason::UnsafePath);
        }
        let mut comps = path.components();
        match comps.next() {
            Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => {}
            _ => return Err(Reason::UnsafePath),
        }
        if !matches!(comps.next(), Some(Component::RootDir)) {
            return Err(Reason::UnsafePath);
        }
        // `components()` drops single dots, so look at the raw text as well.
        if comps.any(|c| !matches!(c, Component::Normal(_)))
            || text.split(['/', '\\']).any(|s| s == ".." || s == ".")
        {
            return Err(Reason::UnsafePath);
        }
        for ancestor in path.ancestors().filter(|a| a.parent().is_some()) {
            match is_reparse(ancestor) {
                Ok(true) => return Err(Reason::Link),
                Ok(false) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(Reason::AccessDenied),
            }
        }
        let real = match fs::canonicalize(path) {
            Ok(real) => real,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Reason::AccessDenied),
        };
        let text = real.to_string_lossy();
        if text.starts_with(r"\\?\UNC\") || !text.starts_with(r"\\?\") {
            return Err(Reason::UnsafePath);
        }
        if !real.is_dir() {
            return Err(Reason::UnsafePath);
        }
        Ok(Some(Self { real }))
    }

    pub fn path(&self) -> &Path {
        &self.real
    }

    pub fn key(&self) -> String {
        path_key(&self.real.to_string_lossy())
    }

    pub fn join(&self, rel: &Path) -> PathBuf {
        self.real.join(rel)
    }
}

/// A relative path made only of ordinary names, so joining it can never climb out of a root.
pub fn clean_rel(rel: &Path) -> Option<PathBuf> {
    let text = rel.to_string_lossy();
    if text.is_empty() || text.contains([':', '\0']) || text.starts_with(['/', '\\']) {
        return None;
    }
    let mut out = PathBuf::new();
    for segment in text.split(['/', '\\']) {
        // Windows drops trailing dots and spaces, which would make the checked name differ.
        if segment.is_empty() || segment == ".." || segment == "." || segment.ends_with(['.', ' '])
        {
            return None;
        }
        out.push(segment);
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct Found {
    pub rel: PathBuf,
    pub stamp: Stamp,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub files: Vec<Found>,
    pub dirs: Vec<PathBuf>,
    /// Links are listed but never entered.
    pub links: Vec<PathBuf>,
    pub truncated: bool,
}

/// Lists `sub` (empty for the root itself), skipping folders for which `skip` returns true.
pub fn list(root: &SafeRoot, sub: &Path, limit: usize, skip: &dyn Fn(&Path) -> bool) -> Listing {
    let mut out = Listing::default();
    let start = root.join(sub);
    if !sub.as_os_str().is_empty() {
        match fs::symlink_metadata(&start) {
            Ok(m) if m.file_attributes() & ATTR_REPARSE != 0 => {
                out.links.push(sub.to_path_buf());
                return out;
            }
            Ok(m) if m.is_dir() => out.dirs.push(sub.to_path_buf()),
            _ => return out,
        }
    }
    let mut pending = vec![sub.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(root.join(&dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.files.len() + out.dirs.len() >= limit {
                out.truncated = true;
                return out;
            }
            let rel = dir.join(entry.file_name());
            // On Windows this describes the entry itself, not a link's target.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & ATTR_REPARSE != 0 {
                out.links.push(rel);
            } else if meta.is_dir() {
                if !skip(&rel) {
                    out.dirs.push(rel.clone());
                    pending.push(rel);
                }
            } else {
                out.files.push(Found {
                    rel,
                    stamp: Stamp {
                        size: meta.len(),
                        modified: modified_stamp(&meta),
                    },
                });
            }
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum Deleted {
    Yes(u64),
    Absent,
    /// Left in place on purpose.
    Kept(Reason),
    /// Should have gone, but Windows refused.
    Failed(Reason),
}

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful CreateFileW and is closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

fn os_reason(code: i32) -> Reason {
    match code {
        32 | 33 | 1224 => Reason::Locked,
        // Also what Windows answers for a program that is still running.
        5 => Reason::AccessDenied,
        _ => Reason::IoError,
    }
}

fn last_code() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn open_checked(root: &SafeRoot, rel: &Path) -> Result<(Handle, FileInfo), Deleted> {
    let rel = clean_rel(rel).ok_or(Deleted::Kept(Reason::UnsafePath))?;
    let wanted = root.join(&rel);
    let wide: Vec<u16> = wanted.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; a null security/template is allowed.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
            SHARE_ALL,
            std::ptr::null(),
            OPEN_EXISTING,
            FLAG_BACKUP_SEMANTICS | FLAG_OPEN_REPARSE_POINT,
            std::ptr::null(),
        )
    };
    if raw == INVALID_HANDLE {
        return Err(match last_code() {
            2 | 3 => Deleted::Absent,
            code => Deleted::Failed(os_reason(code)),
        });
    }
    let handle = Handle(raw);
    // SAFETY: FileInfo is plain data that the call fills in; the handle is valid.
    let mut info: FileInfo = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle.0, &mut info) } == 0 {
        return Err(Deleted::Failed(os_reason(last_code())));
    }
    if info.attributes & ATTR_REPARSE != 0 {
        return Err(Deleted::Kept(Reason::Link));
    }
    let mut buf = vec![0_u16; 33_000];
    // SAFETY: the buffer length passed matches the allocation.
    let len = unsafe { GetFinalPathNameByHandleW(handle.0, buf.as_mut_ptr(), buf.len() as u32, 0) }
        as usize;
    if len == 0 || len >= buf.len() {
        return Err(Deleted::Kept(Reason::OutsideRoot));
    }
    let actual = String::from_utf16_lossy(&buf[..len]);
    if path_key(&actual) != path_key(&wanted.to_string_lossy()) {
        return Err(Deleted::Kept(Reason::OutsideRoot));
    }
    Ok((handle, info))
}

fn dispose(handle: &Handle, attributes: u32) -> Result<(), i32> {
    // FileDispositionInfoEx: delete, POSIX semantics (the name goes at once), ignore read-only.
    let flags: u32 = 0x1 | 0x2 | 0x10;
    // SAFETY: each class receives the structure it documents, with its exact size.
    unsafe {
        if SetFileInformationByHandle(handle.0, 21, (&raw const flags).cast(), 4) != 0 {
            return Ok(());
        }
        let code = last_code();
        // Drives without support for the newer call (FAT32, exFAT) use the classic one.
        if !matches!(code, 1 | 50 | 87) {
            return Err(code);
        }
        if attributes & ATTR_READONLY != 0 {
            let cleared = match attributes & !ATTR_READONLY {
                0 => ATTR_NORMAL,
                other => other,
            };
            let basic = BasicInfo {
                creation: 0,
                access: 0,
                write: 0,
                change: 0,
                attributes: cleared,
            };
            SetFileInformationByHandle(
                handle.0,
                0,
                (&raw const basic).cast(),
                size_of::<BasicInfo>() as u32,
            );
        }
        let yes: u8 = 1;
        if SetFileInformationByHandle(handle.0, 4, (&raw const yes).cast(), 1) != 0 {
            return Ok(());
        }
    }
    Err(last_code())
}

/// Deletes one file. With `expect`, only if it still has the size and time seen in the preview.
pub fn delete_file(root: &SafeRoot, rel: &Path, expect: Option<Stamp>) -> Deleted {
    let (handle, info) = match open_checked(root, rel) {
        Ok(v) => v,
        Err(d) => return d,
    };
    if info.attributes & ATTR_DIRECTORY != 0 {
        return Deleted::Kept(Reason::ChangedSincePreview);
    }
    let size = (u64::from(info.size_high) << 32) | u64::from(info.size_low);
    if let Some(expect) = expect {
        // FILETIME counts from 1601, the recorded stamps from 1970; both in 100 ns steps.
        let written = (u64::from(info.write[1]) << 32) | u64::from(info.write[0]);
        let modified = written.checked_sub(116_444_736_000_000_000);
        if size != expect.size || modified != expect.modified {
            return Deleted::Kept(Reason::ChangedSincePreview);
        }
    }
    match dispose(&handle, info.attributes) {
        Ok(()) => Deleted::Yes(size),
        Err(code) => Deleted::Failed(os_reason(code)),
    }
}

/// Removes a folder only if it is empty. Returns whether it is gone.
pub fn remove_empty_dir(root: &SafeRoot, rel: &Path) -> bool {
    match open_checked(root, rel) {
        Ok((handle, info)) => {
            info.attributes & ATTR_DIRECTORY != 0
                && fs::read_dir(root.join(rel)).is_ok_and(|mut d| d.next().is_none())
                // Windows itself refuses to delete a folder that is not empty.
                && dispose(&handle, info.attributes).is_ok()
        }
        Err(Deleted::Absent) => true,
        Err(_) => false,
    }
}

/// Removes the root folder itself, only if it is empty and not protected.
pub fn remove_empty_root(root: &SafeRoot, protected: &Protected) -> bool {
    let Some(parent) = root.path().parent() else {
        return false;
    };
    let Some(name) = root.path().file_name() else {
        return false;
    };
    if protected.refuses(&root.key()) {
        return false;
    }
    remove_empty_dir(
        &SafeRoot {
            real: parent.to_path_buf(),
        },
        Path::new(name),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::TempDir;

    fn none() -> Protected {
        Protected::new([], [])
    }

    pub fn junction(link: &Path, target: &Path) {
        let ok = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "could not create a junction for the test");
    }

    #[test]
    fn refuses_drive_roots_system_and_personal_folders() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let docs = home.join("Documents");
        let win = tmp.path().join("Windows");
        fs::create_dir_all(docs.join("MyGame")).unwrap();
        fs::create_dir_all(win.join("System32")).unwrap();
        let p = Protected::new([home.clone(), docs.clone()], [win.clone()]);

        for drive in ["C:\\", "D:\\"] {
            assert_eq!(
                SafeRoot::open(Path::new(drive), &none()).unwrap_err(),
                Reason::ProtectedFolder,
                "{drive}"
            );
        }
        // The folder itself, any parent of it, and anything inside Windows.
        for bad in [
            &docs,
            &home,
            &tmp.path().to_path_buf(),
            &win,
            &win.join("System32"),
        ] {
            assert_eq!(
                SafeRoot::open(bad, &p).unwrap_err(),
                Reason::ProtectedFolder,
                "{}",
                bad.display()
            );
        }
        // A folder of its own inside Documents is fine.
        assert!(SafeRoot::open(&docs.join("MyGame"), &p).unwrap().is_some());
        let vault = tmp.path().join("PreservationVault").join("x");
        fs::create_dir_all(&vault).unwrap();
        assert_eq!(
            SafeRoot::open(&vault, &none()).unwrap_err(),
            Reason::ProtectedFolder
        );
    }

    #[test]
    fn refuses_relative_traversal_and_network_roots() {
        for bad in [
            "",
            "games",
            r"D:games",
            r"D:\a\..\b",
            r"D:\a\.\b",
            r"\\server\share\x",
            r"\\?\UNC\s\h\x",
            r"\\.\C:",
            "/x",
        ] {
            assert_eq!(
                SafeRoot::open(Path::new(bad), &none()).unwrap_err(),
                Reason::UnsafePath,
                "{bad}"
            );
        }
        assert!(
            SafeRoot::open(Path::new(r"C:\definitely-missing-folder-9f2\x"), &none())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn traversal_in_a_relative_path_never_leaves_the_root() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("root");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(tmp.path().join("victim.txt"), b"keep").unwrap();
        fs::write(dir.join("a.txt"), b"x").unwrap();
        let root = SafeRoot::open(&dir, &none()).unwrap().unwrap();
        let absolute = tmp.path().join("victim.txt");
        for bad in [
            "../victim.txt",
            r"sub\..\..\victim.txt",
            r"..\victim.txt",
            r"\victim.txt",
            "./a.txt",
            "a.txt:stream",
            "a.txt.",
            "a.txt ",
            absolute.to_str().unwrap(),
        ] {
            assert_eq!(
                delete_file(&root, Path::new(bad), None),
                Deleted::Kept(Reason::UnsafePath),
                "{bad}"
            );
        }
        assert_eq!(fs::read(tmp.path().join("victim.txt")).unwrap(), b"keep");
        assert_eq!(
            delete_file(&root, Path::new("a.txt"), None),
            Deleted::Yes(1)
        );
        assert_eq!(
            delete_file(&root, Path::new("a.txt"), None),
            Deleted::Absent
        );
    }

    #[test]
    fn junctions_are_never_followed_or_removed() {
        let tmp = TempDir::new().unwrap();
        let outside = tmp.path().join("outside");
        let dir = tmp.path().join("root");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(outside.join("photo.jpg"), b"precious").unwrap();
        junction(&dir.join("link"), &outside);
        junction(&tmp.path().join("root-link"), &dir);

        let root = SafeRoot::open(&dir, &none()).unwrap().unwrap();
        let seen = list(&root, Path::new(""), 1000, &|_| false);
        assert!(seen.files.is_empty(), "listing must not enter a junction");
        assert_eq!(seen.links, [PathBuf::from("link")]);
        assert!(list(&root, Path::new("link"), 1000, &|_| false)
            .files
            .is_empty());

        assert_eq!(
            delete_file(&root, Path::new("link/photo.jpg"), None),
            Deleted::Kept(Reason::OutsideRoot)
        );
        assert_eq!(
            delete_file(&root, Path::new("link"), None),
            Deleted::Kept(Reason::Link)
        );
        assert!(!remove_empty_dir(&root, Path::new("link")));
        // A root reached through a junction is refused outright.
        assert_eq!(
            SafeRoot::open(&tmp.path().join("root-link"), &none()).unwrap_err(),
            Reason::Link
        );
        assert_eq!(fs::read(outside.join("photo.jpg")).unwrap(), b"precious");
        assert!(dir.join("link").exists());
    }

    #[test]
    fn folder_swapped_for_a_junction_after_the_preview_is_not_followed() {
        let tmp = TempDir::new().unwrap();
        let outside = tmp.path().join("outside");
        let dir = tmp.path().join("root");
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(dir.join("data/f.bin"), b"ours").unwrap();
        fs::write(outside.join("f.bin"), b"ours").unwrap();
        let root = SafeRoot::open(&dir, &none()).unwrap().unwrap();
        let preview = list(&root, Path::new(""), 1000, &|_| false);
        assert_eq!(preview.files.len(), 1);

        fs::remove_dir_all(dir.join("data")).unwrap();
        junction(&dir.join("data"), &outside);
        assert_eq!(
            delete_file(&root, &preview.files[0].rel, None),
            Deleted::Kept(Reason::OutsideRoot)
        );
        assert!(outside.join("f.bin").exists());
    }

    #[test]
    fn changed_locked_and_read_only_files() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = TempDir::new().unwrap();
        let root = SafeRoot::open(tmp.path(), &none()).unwrap().unwrap();
        let stamp = |rel: &str| {
            list(&root, Path::new(""), 100, &|_| false)
                .files
                .into_iter()
                .find(|f| f.rel == Path::new(rel))
                .unwrap()
                .stamp
        };

        fs::write(tmp.path().join("a"), b"1234").unwrap();
        let before = stamp("a");
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(tmp.path().join("a"), b"4321").unwrap();
        assert_eq!(
            delete_file(&root, Path::new("a"), Some(before)),
            Deleted::Kept(Reason::ChangedSincePreview)
        );
        assert_eq!(
            delete_file(&root, Path::new("a"), Some(stamp("a"))),
            Deleted::Yes(4)
        );

        fs::write(tmp.path().join("b"), b"busy").unwrap();
        let hold = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(tmp.path().join("b"))
            .unwrap();
        assert_eq!(
            delete_file(&root, Path::new("b"), None),
            Deleted::Failed(Reason::Locked)
        );
        drop(hold);
        assert_eq!(delete_file(&root, Path::new("b"), None), Deleted::Yes(4));

        fs::write(tmp.path().join("ro"), b"r").unwrap();
        let mut perms = fs::metadata(tmp.path().join("ro")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(tmp.path().join("ro"), perms).unwrap();
        assert_eq!(delete_file(&root, Path::new("ro"), None), Deleted::Yes(1));
    }

    #[test]
    fn folders_go_only_when_empty() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("root");
        fs::create_dir_all(dir.join("full")).unwrap();
        fs::create_dir_all(dir.join("empty")).unwrap();
        fs::write(dir.join("full/mine.txt"), b"x").unwrap();
        let root = SafeRoot::open(&dir, &none()).unwrap().unwrap();
        assert!(remove_empty_dir(&root, Path::new("empty")));
        assert!(!remove_empty_dir(&root, Path::new("full")));
        assert!(!remove_empty_root(&root, &none()));
        fs::remove_file(dir.join("full/mine.txt")).unwrap();
        assert!(remove_empty_dir(&root, Path::new("full")));
        assert!(!remove_empty_root(
            &root,
            &Protected::new([dir.clone()], [])
        ));
        assert!(remove_empty_root(&root, &none()));
        assert!(!dir.exists());
    }
}
