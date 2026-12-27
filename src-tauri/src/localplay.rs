//! Locates the Python runtime and helper scripts that run next to `lh-server.exe`.
//!
//! Two layouts are supported:
//! - packaged: everything lives inside one directory installed by `backend_updater`
//!   (`runtime/`, `broker/`, `control_plane/`, `dispatch/`);
//! - workspace: the developer checkout, where Python and the control plane come from the
//!   sibling `OverField-LH` folder.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const DISPATCH_INDEX_FILE: &str = "cn-resource-index.json";

pub struct LocalPlayPaths {
    pub python_exe: PathBuf,
    pub broker_script: PathBuf,
    pub dispatch_script: PathBuf,
    pub profile_tool: PathBuf,
    pub control_plane: PathBuf,
    pub dispatch_index: PathBuf,
    pub packaged: bool,
}

impl LocalPlayPaths {
    pub fn resolve(localplay_dir: &Path) -> Self {
        let broker = localplay_dir.join("broker");
        let packaged_python = localplay_dir.join("runtime").join("python.exe");
        let packaged = !localplay_dir.as_os_str().is_empty() && packaged_python.is_file();

        let (python_exe, control_plane, dispatch_index) = if packaged {
            (
                packaged_python,
                localplay_dir.join("control_plane"),
                localplay_dir.join("dispatch").join(DISPATCH_INDEX_FILE),
            )
        } else {
            let engineering = localplay_dir
                .parent()
                .unwrap_or(Path::new(""))
                .join("OverField-LH")
                .join("Engineering");
            let workbench = engineering
                .join("batch-01-final-evidence")
                .join("OverField-Workbench-0.8.8-offline-candidate-win_amd64")
                .join("OverField Workbench");
            let python = workbench.join("runtime").join("python.exe");
            (
                if python.is_file() {
                    python
                } else {
                    PathBuf::from("python")
                },
                workbench.join("control_plane"),
                engineering
                    .join("native-r11-evidence")
                    .join("manifest-01")
                    .join("harness")
                    .join(DISPATCH_INDEX_FILE),
            )
        };

        Self {
            python_exe,
            broker_script: broker.join("lhcore_guest_backend.py"),
            dispatch_script: broker.join("observe_dispatch.py"),
            profile_tool: broker.join("launcher_profile_tool.py"),
            control_plane,
            dispatch_index,
            packaged,
        }
    }

    pub fn is_complete(&self) -> bool {
        [
            &self.broker_script,
            &self.dispatch_script,
            &self.profile_tool,
            &self.dispatch_index,
        ]
        .iter()
        .all(|p| p.is_file())
            && self.control_plane.is_dir()
    }
}

/// True when `localplay_dir` holds everything needed to run the local server.
pub fn is_localplay_ready(localplay_dir: &str) -> bool {
    let dir = localplay_dir.trim();
    !dir.is_empty() && LocalPlayPaths::resolve(Path::new(dir)).is_complete()
}

/// True for a hand-managed developer checkout. The updater must not replace its files.
pub fn is_workspace_localplay(localplay_dir: &str) -> bool {
    let dir = localplay_dir.trim();
    if dir.is_empty() {
        return false;
    }
    let paths = LocalPlayPaths::resolve(Path::new(dir));
    !paths.packaged && paths.is_complete()
}

/// Python command with UTF-8 I/O (names and paths may hold Vietnamese text), no bytecode
/// files, and no console window.
pub fn python_command(python_exe: &Path) -> Command {
    let mut cmd = Command::new(python_exe);
    cmd.args(["-X", "utf8", "-B"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    #[test]
    fn packaged_layout_is_self_contained_and_incomplete_layouts_are_not_ready() {
        assert!(!is_localplay_ready(""));
        assert!(!is_workspace_localplay(""));

        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("Backend");
        let dir_str = dir.to_string_lossy().to_string();
        for rel in [
            "runtime/python.exe",
            "broker/lhcore_guest_backend.py",
            "broker/observe_dispatch.py",
            "broker/launcher_profile_tool.py",
            "control_plane/overfield_control/dispatch_service.py",
        ] {
            write(&dir, rel);
        }
        assert!(!is_localplay_ready(&dir_str), "dispatch index is missing");
        write(&dir, "dispatch/cn-resource-index.json");
        assert!(is_localplay_ready(&dir_str));
        assert!(!is_workspace_localplay(&dir_str));
        let paths = LocalPlayPaths::resolve(&dir);
        assert!(paths.python_exe.starts_with(&dir) && paths.control_plane.starts_with(&dir));
    }
}
