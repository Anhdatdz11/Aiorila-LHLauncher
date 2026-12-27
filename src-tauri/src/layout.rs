use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::LauncherError;
use lh_tuf_core::drives::{query_available_disk_space, suggest_best_install_root};

/// Clean GRYPHLINK-style install directory layout:
/// - `<root>\AiorilaLH.exe` lives alone at the root folder.
/// - All versioned binaries, tools, caches, logs, backends, saves, and games live in subfolders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallLayout {
    pub root: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallLayoutSummary {
    pub root: String,
    pub version: String,
    pub exe_name: String,
    pub version_dir: String,
    pub everything_tools_dir: String,
    pub cache_dir: String,
    pub logs_dir: String,
    pub backend_dir: String,
    pub saves_dir: String,
    pub games_dir: String,
    pub default_game_dir: String,
    #[serde(default)]
    pub suggested_drive_free_bytes: Option<u64>,
}

impl InstallLayout {
    pub fn new(root: impl Into<PathBuf>, version: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            version: version.into(),
        }
    }

    pub fn current(root: impl Into<PathBuf>) -> Self {
        Self::new(root, env!("CARGO_PKG_VERSION"))
    }

    pub fn version_dir(&self) -> PathBuf {
        self.root.join(&self.version)
    }

    pub fn everything_tools_dir(&self) -> PathBuf {
        self.version_dir().join("tools").join("everything")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("Cache")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("Logs")
    }

    pub fn backend_dir(&self) -> PathBuf {
        self.root.join("Backend")
    }

    pub fn saves_dir(&self) -> PathBuf {
        self.root.join("Saves")
    }

    pub fn games_dir(&self) -> PathBuf {
        self.root.join("games")
    }

    pub fn default_game_dir(&self) -> PathBuf {
        self.games_dir().join("OverField")
    }

    pub fn default_catalog_dir(&self) -> PathBuf {
        self.default_game_dir().join("catalog")
    }

    /// Creates the clean subfolder hierarchy without dropping any loose files into `<root>\`.
    pub fn ensure_directories(&self) -> Result<(), LauncherError> {
        for dir in [
            self.root.clone(),
            self.version_dir(),
            self.everything_tools_dir(),
            self.cache_dir(),
            self.logs_dir(),
            self.backend_dir(),
            self.saves_dir(),
            self.games_dir(),
            self.default_game_dir(),
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn to_summary(&self) -> InstallLayoutSummary {
        InstallLayoutSummary {
            root: self.root.to_string_lossy().to_string(),
            version: self.version.clone(),
            exe_name: "AiorilaLH.exe".to_string(),
            version_dir: self.version_dir().to_string_lossy().to_string(),
            everything_tools_dir: self.everything_tools_dir().to_string_lossy().to_string(),
            cache_dir: self.cache_dir().to_string_lossy().to_string(),
            logs_dir: self.logs_dir().to_string_lossy().to_string(),
            backend_dir: self.backend_dir().to_string_lossy().to_string(),
            saves_dir: self.saves_dir().to_string_lossy().to_string(),
            games_dir: self.games_dir().to_string_lossy().to_string(),
            default_game_dir: self.default_game_dir().to_string_lossy().to_string(),
            suggested_drive_free_bytes: query_available_disk_space(&self.root).ok(),
        }
    }
}

/// Suggests a clean default install root on the writable fixed drive with the most free space:
/// `<Drive>:\Aiorila\OverField-LH`. Falls back to `C:\Aiorila\OverField-LH` when no fixed drives
/// report space (e.g. non-Windows).
pub fn suggest_default_install_root() -> PathBuf {
    let (path, _drive) = suggest_best_install_root();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn install_layout_creates_clean_subfolders_with_no_loose_root_files() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path().join("AiorilaLH");
        let layout = InstallLayout::new(&root, "0.9.0");
        layout.ensure_directories().expect("ensure dirs");

        assert!(layout.version_dir().is_dir());
        assert!(layout.everything_tools_dir().is_dir());
        assert!(layout.cache_dir().is_dir());
        assert!(layout.logs_dir().is_dir());
        assert!(layout.backend_dir().is_dir());
        assert!(layout.saves_dir().is_dir());
        assert!(layout.games_dir().is_dir());
        assert!(layout.default_game_dir().is_dir());

        for entry in fs::read_dir(&root).expect("read root") {
            let entry = entry.expect("entry");
            assert!(
                entry.path().is_dir(),
                "Expected no loose files at root, found {:?}",
                entry.path()
            );
        }

        let summary = layout.to_summary();
        assert_eq!(summary.exe_name, "AiorilaLH.exe");
        assert!(
            summary.default_game_dir.ends_with(r"games\OverField")
                || summary.default_game_dir.ends_with("games/OverField")
        );
    }
}
