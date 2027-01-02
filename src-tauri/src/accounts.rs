use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use std::io::Read;

use crate::error::LauncherError;
use crate::localplay::{python_command, LocalPlayPaths};
use crate::settings::{validate_path_string, LauncherConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveStatus {
    Healthy,
    Empty,
    Missing,
    Protected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum CreateSaveMode {
    #[serde(alias = "login_identity")]
    NewSave,
    CloneSave {
        #[serde(rename = "sourceProfileId")]
        source_profile_id: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSaveRequest {
    pub source_path: String,
    pub display_name: String,
    pub avatar_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfile {
    pub id: String,
    pub uid: u64,
    pub display_name: String,
    pub avatar_id: String,
    pub save_status: SaveStatus,
    pub save_path: String,
    pub last_played: Option<String>,
    pub created_at: String,
    pub is_protected: bool,
    pub protection_tag: Option<String>,
    #[serde(default)]
    pub player_label: Option<u32>,
    #[serde(default)]
    pub sdk_uid: Option<String>,
    #[serde(default)]
    pub account_type: Option<u32>,
    #[serde(default)]
    pub schema_version: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProfileRequest {
    pub display_name: String,
    pub avatar_id: String,
    pub save_mode: CreateSaveMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBackupInfo {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub file_name: String,
    pub file_path: String,
    pub size_bytes: u64,
    pub created_at: String,
}

/// What happens to a save when the backend moves to another version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveSwitchStatus {
    /// Opens as it is.
    Compatible,
    /// Can be converted without losing progress.
    Downgrade,
    /// The other version cannot open it.
    Blocked,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSwitchPlan {
    pub profile_id: String,
    pub profile_name: String,
    pub status: SaveSwitchStatus,
    /// For a blocked save: the newest backup the other version can open.
    pub backup: Option<SaveBackupInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfilesFile {
    schema_version: u32,
    next_uid: u64,
    profiles: Vec<AccountProfile>,
}

#[derive(Debug, Clone)]
pub struct ProfileBackendConfig {
    pub saves_root: PathBuf,
    pub lh_server_path: PathBuf,
    pub catalog_dir: PathBuf,
    pub python_exe: PathBuf,
    pub profile_tool_script: PathBuf,
    pub canonical_db_path: PathBuf,
    pub real_sqlite_enabled: bool,
}

impl ProfileBackendConfig {
    pub fn from_launcher_config(cfg: &LauncherConfig) -> Self {
        let localplay_dir = PathBuf::from(&cfg.localplay_dir);
        let paths = LocalPlayPaths::resolve(&localplay_dir);
        // A downloaded backend keeps player saves outside its own folder, so reinstalling or
        // removing the backend never touches them.
        let install_root = cfg
            .install_root
            .as_deref()
            .map(str::trim)
            .filter(|root| !root.is_empty());
        let saves_root = match install_root {
            Some(root) if paths.packaged => Path::new(root).join("Saves"),
            _ => localplay_dir.join("save_profiles_v3"),
        };
        let canonical_db_path = saves_root.join("AnhDat_Canonical").join("state_v3.sqlite3");
        let profile_tool_script = paths.profile_tool;
        let lh_server_path = PathBuf::from(cfg.active_backend());
        let catalog_dir = PathBuf::from(&cfg.catalog_dir);
        let python_exe = paths.python_exe;
        let real_sqlite_enabled =
            profile_tool_script.is_file() && lh_server_path.is_file() && catalog_dir.is_dir();

        Self {
            saves_root,
            lh_server_path,
            catalog_dir,
            python_exe,
            profile_tool_script,
            canonical_db_path,
            real_sqlite_enabled,
        }
    }
}

/// Repository abstraction separating UI/IPC from persistence.
pub trait AccountRepository: Send + Sync {
    fn list_profiles(&self) -> Result<Vec<AccountProfile>, LauncherError>;
    fn get_profile(&self, profile_id: &str) -> Result<AccountProfile, LauncherError>;
    fn create_profile(
        &mut self,
        req: CreateProfileRequest,
    ) -> Result<AccountProfile, LauncherError>;
    fn import_profile_save(
        &mut self,
        req: ImportSaveRequest,
    ) -> Result<AccountProfile, LauncherError>;
    fn rename_profile(
        &mut self,
        profile_id: &str,
        new_display_name: &str,
    ) -> Result<AccountProfile, LauncherError>;
    fn delete_profile(&mut self, profile_id: &str) -> Result<(), LauncherError>;
    fn backup_profile_save(&self, profile_id: &str) -> Result<SaveBackupInfo, LauncherError>;
    fn list_backups(&self, profile_id: Option<&str>) -> Result<Vec<SaveBackupInfo>, LauncherError>;
    fn restore_backup(
        &mut self,
        profile_id: &str,
        backup_id: &str,
    ) -> Result<AccountProfile, LauncherError>;
    fn mark_last_played(&mut self, profile_id: &str) -> Result<AccountProfile, LauncherError>;
}

pub struct JsonAccountRepository {
    app_data_dir: PathBuf,
    profiles_path: PathBuf,
    saves_dir: PathBuf,
    backups_dir: PathBuf,
    store: ProfilesFile,
    backend: Option<ProfileBackendConfig>,
}

fn is_protected_path(path: &Path) -> bool {
    let text = path.to_string_lossy().to_lowercase();
    text.contains("anhdat_canonical") || text.contains("preservationvault")
}

fn remove_sqlite_sidefiles(db_path: &Path) {
    let base = db_path.to_string_lossy();
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = PathBuf::from(format!("{base}{suffix}"));
        if side.exists() {
            let _ = fs::remove_file(side);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn init_blank_account_slot_db(
    lh_server: &Path,
    catalog_dir: &Path,
    python_exe: &Path,
    dest_db: &Path,
    player_id: u32,
    sdk_uid: &str,
    display_name: &str,
    account_type: u32,
) -> Result<(), LauncherError> {
    if is_protected_path(dest_db) {
        return Err(LauncherError::ProtectedProfile(display_name.to_string()));
    }
    if !lh_server.is_file() {
        return Err(LauncherError::ProcessFailed(format!(
            "lh-server.exe not found: {}",
            lh_server.display()
        )));
    }
    if !catalog_dir.is_dir() {
        return Err(LauncherError::ProcessFailed(format!(
            "Catalog directory not found: {}",
            catalog_dir.display()
        )));
    }

    let parent = dest_db.parent().ok_or_else(|| {
        LauncherError::InvalidPath("Destination DB has no parent directory".to_string())
    })?;
    fs::create_dir_all(parent)?;

    let tmp_db = parent.join(format!(".init-slot-{}.sqlite3", Uuid::new_v4().simple()));
    let run_result = (|| -> Result<(), LauncherError> {
        let mut init_cmd = Command::new(lh_server);
        init_cmd
            .arg("init-account-slot")
            .arg("--db")
            .arg(&tmp_db)
            .arg("--catalog")
            .arg(catalog_dir)
            .arg("--player-id")
            .arg(player_id.to_string())
            .arg("--sdk-uid")
            .arg(sdk_uid)
            .arg("--name")
            .arg(display_name)
            .arg("--account-type")
            .arg(account_type.to_string());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            init_cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let init_out = init_cmd.output().map_err(|e| {
            LauncherError::ProcessFailed(format!("Failed to run lh-server init-account-slot: {e}"))
        })?;
        if !init_out.status.success() {
            let stderr = String::from_utf8_lossy(&init_out.stderr);
            let stdout = String::from_utf8_lossy(&init_out.stdout);
            let detail = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            return Err(LauncherError::ProcessFailed(format!(
                "lh-server init-account-slot failed ({}): {detail}",
                init_out.status
            )));
        }

        // Checkpoint WAL and verify integrity + FK constraints so immutable-mode readers
        // (lhcore_guest_backend.py) can query `accounts` and `players` immediately.
        let py_script = "import sqlite3, sys; c = sqlite3.connect(sys.argv[1]); c.execute('PRAGMA wal_checkpoint(TRUNCATE)').fetchall(); ic = c.execute('PRAGMA integrity_check').fetchall(); fk = c.execute('PRAGMA foreign_key_check').fetchall(); c.commit(); c.close(); assert ic == [('ok',)], ic; assert not fk, fk";
        let mut py_cmd = python_command(python_exe);
        py_cmd.arg("-c").arg(py_script).arg(&tmp_db);
        let py_out = py_cmd.output().map_err(|e| {
            LauncherError::ProcessFailed(format!("Failed to checkpoint slot SQLite DB: {e}"))
        })?;
        if !py_out.status.success() {
            let stderr = String::from_utf8_lossy(&py_out.stderr);
            return Err(LauncherError::ProcessFailed(format!(
                "SQLite checkpoint/verify failed: {}",
                stderr.trim()
            )));
        }

        remove_sqlite_sidefiles(&tmp_db);
        remove_sqlite_sidefiles(dest_db);
        fs::rename(&tmp_db, dest_db)?;
        Ok(())
    })();

    if run_result.is_err() {
        remove_sqlite_sidefiles(&tmp_db);
        if tmp_db.exists() {
            let _ = fs::remove_file(&tmp_db);
        }
    }
    run_result
}

pub fn validate_sqlite_file(path: &Path) -> Result<u64, LauncherError> {
    if !path.is_file() {
        return Err(LauncherError::InvalidPath(format!(
            "SQLite file not found: {}",
            path.display()
        )));
    }
    let meta = fs::metadata(path)?;
    let size = meta.len();
    if size < 100 {
        return Err(LauncherError::InvalidPath(
            "Selected file is too small to be a valid SQLite3 database".to_string(),
        ));
    }

    let mut file = fs::File::open(path)?;
    let mut header = [0_u8; 100];
    file.read_exact(&mut header)
        .map_err(|e| LauncherError::InvalidPath(format!("Failed to read SQLite3 header: {e}")))?;

    if &header[..16] != b"SQLite format 3\0" {
        return Err(LauncherError::InvalidPath(
            "Selected file is not a valid SQLite3 database (invalid header)".to_string(),
        ));
    }

    let raw_page_size = u16::from_be_bytes([header[16], header[17]]);
    let valid_page_size = raw_page_size == 1
        || ((512..=32768).contains(&raw_page_size) && raw_page_size.is_power_of_two());
    if !valid_page_size {
        return Err(LauncherError::InvalidPath(
            "Selected file has an invalid SQLite3 page size".to_string(),
        ));
    }

    Ok(size)
}

#[derive(Debug, Deserialize)]
struct ToolInspectResult {
    size_bytes: u64,
    schema_version: u32,
    player_id: u32,
    player_label: u32,
    account_type: u32,
    sdk_uid: String,
    player_name: String,
}

fn has_sqlite_sidefiles(path: &Path) -> bool {
    let base = path.to_string_lossy();
    ["-wal", "-shm", "-journal"]
        .iter()
        .any(|sfx| PathBuf::from(format!("{base}{sfx}")).exists())
}

fn is_empty_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0)
}

/// A new profile has an empty file until its first start. An empty file of any other profile is a save that was
/// lost: a new character must not take its place.
pub fn awaits_first_start(profile: &AccountProfile) -> bool {
    profile.schema_version.is_none()
        && profile.last_played.is_none()
        && !has_sqlite_sidefiles(Path::new(&profile.save_path))
}

/// What SQLite had not moved out of the `-wal` file may still be there, but SQLite deletes that file when it opens
/// an empty save, even only to read it.
pub fn refuse_emptied(save: &Path) -> Result<(), LauncherError> {
    if is_empty_file(save) {
        return Err(LauncherError::InvalidPath(format!(
            "Save is empty (0 bytes) and was left as it is: {}",
            save.display()
        )));
    }
    Ok(())
}

fn ensure_no_sidefiles_without_tool(path: &Path, action: &str) -> Result<(), LauncherError> {
    if has_sqlite_sidefiles(path) {
        return Err(LauncherError::InvalidPath(format!(
            "Cannot {action} save file '{}' while SQLite WAL/journal sidecar files exist and the backend profile tool is not installed. Install the backend runtime or create a checkpointed backup first.",
            path.display()
        )));
    }
    Ok(())
}

impl JsonAccountRepository {
    pub fn open(app_data_dir: &Path) -> Result<Self, LauncherError> {
        Self::open_internal(app_data_dir, None)
    }

    pub fn open_with_backend(
        app_data_dir: &Path,
        backend: ProfileBackendConfig,
    ) -> Result<Self, LauncherError> {
        let active_backend = backend.real_sqlite_enabled.then_some(backend);
        Self::open_internal(app_data_dir, active_backend)
    }

    fn open_internal(
        app_data_dir: &Path,
        backend: Option<ProfileBackendConfig>,
    ) -> Result<Self, LauncherError> {
        let profiles_path = app_data_dir.join("profiles.json");
        let saves_dir = app_data_dir.join("saves");
        let backups_dir = app_data_dir.join("backups");
        fs::create_dir_all(&saves_dir)?;
        fs::create_dir_all(&backups_dir)?;

        let mut repo = if profiles_path.exists() {
            let raw = fs::read_to_string(&profiles_path)?;
            let parsed: ProfilesFile = serde_json::from_str(&raw)?;
            Self {
                app_data_dir: app_data_dir.to_path_buf(),
                profiles_path,
                saves_dir,
                backups_dir,
                store: parsed,
                backend,
            }
        } else {
            // First run starts without any profile: the player creates or imports their own.
            let instance = Self {
                app_data_dir: app_data_dir.to_path_buf(),
                profiles_path,
                saves_dir,
                backups_dir,
                store: ProfilesFile {
                    schema_version: 1,
                    next_uid: 2_000_001,
                    profiles: Vec::new(),
                },
                backend,
            };
            instance.persist()?;
            instance
        };

        if repo.backend.is_some() {
            repo.sync_real_profiles()?;
        } else {
            repo.refresh_save_statuses();
        }
        Ok(repo)
    }

    /// Switches to real saves once a backend has been installed while the launcher is open.
    pub fn attach_backend(&mut self, backend: ProfileBackendConfig) -> Result<(), LauncherError> {
        if backend.real_sqlite_enabled {
            self.backend = Some(backend);
            self.sync_real_profiles()?;
        } else if let Some(ref mut current) = self.backend {
            current.catalog_dir = backend.catalog_dir;
            current.lh_server_path = backend.lh_server_path;
            current.profile_tool_script = backend.profile_tool_script;
            current.python_exe = backend.python_exe;
            current.real_sqlite_enabled = false;
        }
        Ok(())
    }

    /// Refreshes backend paths (e.g. `catalog_dir`) after config updates without dropping state.
    pub fn refresh_backend_paths(
        &mut self,
        backend: ProfileBackendConfig,
    ) -> Result<(), LauncherError> {
        if backend.real_sqlite_enabled {
            let needs_sync = self.backend.is_none();
            self.backend = Some(backend);
            if needs_sync {
                self.sync_real_profiles()?;
            }
        } else if let Some(ref mut current) = self.backend {
            current.catalog_dir = backend.catalog_dir;
            current.lh_server_path = backend.lh_server_path;
            current.profile_tool_script = backend.profile_tool_script;
            current.python_exe = backend.python_exe;
            current.real_sqlite_enabled = false;
        }
        Ok(())
    }

    fn has_profile_tool(&self) -> bool {
        self.backend
            .as_ref()
            .is_some_and(|b| b.profile_tool_script.is_file())
    }

    pub fn saves_dir(&self) -> &Path {
        if let Some(ref b) = self.backend {
            &b.saves_root
        } else {
            &self.saves_dir
        }
    }

    pub fn backups_dir(&self) -> &Path {
        &self.backups_dir
    }

    pub fn app_data_dir(&self) -> &Path {
        &self.app_data_dir
    }

    pub fn backend_config(&self) -> Option<&ProfileBackendConfig> {
        self.backend.as_ref()
    }

    pub fn sync_profile_identity(
        &mut self,
        profile_id: &str,
        player_label: u32,
        account_type: u32,
        sdk_uid: String,
        schema_version: u32,
    ) -> Result<(), LauncherError> {
        if let Some(p) = self.store.profiles.iter_mut().find(|p| p.id == profile_id) {
            p.uid = u64::from(player_label);
            p.player_label = Some(player_label);
            p.account_type = Some(account_type);
            p.sdk_uid = Some(sdk_uid);
            p.schema_version = Some(schema_version);
            if !p.is_protected {
                p.save_status = SaveStatus::Healthy;
            }
            self.store.next_uid = self.store.next_uid.max(u64::from(player_label) + 1);
            self.persist()?;
        }
        Ok(())
    }

    fn run_tool(&self, args: &[&str]) -> Result<serde_json::Value, LauncherError> {
        let backend = self
            .backend
            .as_ref()
            .ok_or_else(|| LauncherError::Other("Real SQLite backend is not configured".into()))?;
        // Here too, because the helper comes with the backend and an older one does not look.
        for pair in args.windows(2) {
            if matches!(pair[0], "--db" | "--source-db") {
                refuse_emptied(Path::new(pair[1]))?;
            }
        }
        let output = python_command(&backend.python_exe)
            .arg(&backend.profile_tool_script)
            .args(args)
            .output()
            .map_err(|e| {
                LauncherError::ProcessFailed(format!("Failed to execute profile tool: {e}"))
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let msg = serde_json::from_str::<serde_json::Value>(stderr.trim())
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
                .unwrap_or_else(|| stderr.trim().to_string());
            return Err(LauncherError::ProcessFailed(if msg.is_empty() {
                format!("Profile tool exited with {}", output.status)
            } else {
                msg
            }));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str::<serde_json::Value>(stdout.trim()).map_err(|e| {
            LauncherError::ProcessFailed(format!("Invalid profile tool JSON output: {e}"))
        })
    }

    #[cfg(test)]
    pub(crate) fn add_test_profile(&mut self, name: &str, save: &[u8]) {
        let backend = self.backend.take();
        let profile = self
            .create_profile(CreateProfileRequest {
                display_name: name.into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create profile");
        fs::write(profile.save_path, save).expect("write save");
        self.backend = backend;
    }

    /// Copies the files of a save that cannot be opened, byte for byte, next to the backups. Nothing deletes them.
    fn keep_remains(&self, profile_id: &str, save: &Path) -> Result<PathBuf, LauncherError> {
        let stamp = Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let dir = self
            .backups_dir
            .join(format!("{profile_id}_{stamp}-remains"));
        fs::create_dir_all(&dir)?;
        let base = save.to_string_lossy();
        let sides =
            ["", "-wal", "-shm", "-journal"].map(|end| PathBuf::from(format!("{base}{end}")));
        for file in sides.iter().filter(|file| file.is_file()) {
            if let Some(name) = file.file_name() {
                fs::copy(file, dir.join(name))?;
            }
        }
        Ok(dir)
    }

    fn profiles_with_saves(&self) -> impl Iterator<Item = &AccountProfile> {
        self.store
            .profiles
            .iter()
            .filter(|p| fs::metadata(&p.save_path).is_ok_and(|m| m.is_file() && m.len() > 0))
    }

    /// Backs up every save, or fails without leaving the caller to guess which one is missing.
    pub fn backup_all_saves(&self) -> Result<Vec<SaveBackupInfo>, LauncherError> {
        self.profiles_with_saves()
            .map(|p| {
                self.backup_profile_save(&p.id).map_err(|e| {
                    LauncherError::Other(format!("Could not back up '{}': {e}", p.display_name))
                })
            })
            .collect()
    }

    fn switch_status(
        &self,
        db: &Path,
        target_migration: i64,
    ) -> Result<SaveSwitchStatus, LauncherError> {
        let db = db.to_string_lossy();
        let target = target_migration.to_string();
        if let Ok(plan) =
            self.run_tool(&["plan-switch", "--db", &db, "--target-migration", &target])
        {
            return Ok(serde_json::from_value(plan["status"].clone())?);
        }
        // The helper shipped with backend 1.0 cannot plan; the save's own version still tells
        // whether the target is new enough.
        let info = self.run_tool(&["inspect", "--db", &db])?;
        let migration = info["migration_version"].as_i64().unwrap_or(i64::MAX);
        Ok(if migration <= target_migration {
            SaveSwitchStatus::Compatible
        } else {
            SaveSwitchStatus::Blocked
        })
    }

    /// How each save fares on a backend that knows migrations up to `target_migration`. `None`
    /// means that is unknown, which counts as "cannot open it".
    pub fn plan_save_switch(&self, target_migration: Option<i64>) -> Vec<SaveSwitchPlan> {
        let status = |path: &Path| {
            target_migration
                .and_then(|target| self.switch_status(path, target).ok())
                .unwrap_or(SaveSwitchStatus::Blocked)
        };
        self.profiles_with_saves()
            .map(|p| {
                let mut plan = SaveSwitchPlan {
                    profile_id: p.id.clone(),
                    profile_name: p.display_name.clone(),
                    status: status(Path::new(&p.save_path)),
                    backup: None,
                };
                // Protected saves are never rewritten by the launcher.
                if p.is_protected && plan.status == SaveSwitchStatus::Downgrade {
                    plan.status = SaveSwitchStatus::Blocked;
                }
                if plan.status == SaveSwitchStatus::Blocked && !p.is_protected {
                    plan.backup = self
                        .list_backups(Some(&p.id))
                        .unwrap_or_default()
                        .into_iter()
                        .find(|b| status(Path::new(&b.file_path)) == SaveSwitchStatus::Compatible);
                }
                plan
            })
            .collect()
    }

    /// Converts one save for an older backend. The helper works on a copy and swaps it in only
    /// after checking it.
    pub fn downgrade_save(
        &self,
        profile_id: &str,
        target_migration: i64,
    ) -> Result<(), LauncherError> {
        let profile = self.get_profile(profile_id)?;
        if profile.is_protected {
            return Err(LauncherError::ProtectedProfile(profile.display_name));
        }
        self.run_tool(&[
            "downgrade",
            "--db",
            &profile.save_path,
            "--target-migration",
            &target_migration.to_string(),
        ])?;
        Ok(())
    }

    fn inspect_real_save(&self, db_path: &Path) -> Result<ToolInspectResult, LauncherError> {
        let db_str = db_path.to_string_lossy().to_string();
        let json = self.run_tool(&["inspect", "--db", &db_str])?;
        serde_json::from_value(json).map_err(|e| {
            LauncherError::ProcessFailed(format!("Failed to decode save inspection: {e}"))
        })
    }

    fn sync_real_profiles(&mut self) -> Result<(), LauncherError> {
        let Some(backend) = self.backend.clone() else {
            return Ok(());
        };
        fs::create_dir_all(&backend.saves_root)?;

        // Drop the sample entries older builds seeded into appData/saves, unless a real save takes
        // over their id below. Profiles the player created there before the backend was installed
        // are real and stay.
        let local_saves_prefix = self.saves_dir.to_string_lossy().to_lowercase();
        let has_real_aiorilaa = backend
            .saves_root
            .join("Aiorilaa")
            .join("state_v3.sqlite3")
            .is_file();
        self.store.profiles.retain(|p| {
            if !p.save_path.to_lowercase().starts_with(&local_saves_prefix) {
                return true;
            }
            match p.id.as_str() {
                "anhdat-canonical" => backend.canonical_db_path.is_file(),
                "aiorilaa" => has_real_aiorilaa,
                "local-explorer" => validate_sqlite_file(Path::new(&p.save_path)).is_ok(),
                _ => Path::new(&p.save_path).is_file(),
            }
        });

        let canonical_str = backend.canonical_db_path.to_string_lossy().to_string();
        if backend.canonical_db_path.is_file() {
            let info = self.inspect_real_save(&backend.canonical_db_path).ok();
            let existing = self
                .store
                .profiles
                .iter_mut()
                .find(|p| p.id == "anhdat-canonical");
            if let Some(p) = existing {
                p.is_protected = true;
                p.protection_tag = Some("canonical/protected".to_string());
                p.save_status = SaveStatus::Protected;
                p.save_path = canonical_str.clone();
                if let Some(ref i) = info {
                    p.uid = u64::from(i.player_label);
                    p.player_label = Some(i.player_label);
                    p.sdk_uid = Some(i.sdk_uid.clone());
                    p.account_type = Some(i.account_type);
                    p.schema_version = Some(i.schema_version);
                }
            } else {
                self.store.profiles.insert(
                    0,
                    AccountProfile {
                        id: "anhdat-canonical".to_string(),
                        uid: info
                            .as_ref()
                            .map_or(8_150_155, |i| u64::from(i.player_label)),
                        display_name: "AnhDat_Canonical".to_string(),
                        avatar_id: "avatar-01".to_string(),
                        save_status: SaveStatus::Protected,
                        save_path: canonical_str.clone(),
                        last_played: None,
                        created_at: Utc::now().to_rfc3339(),
                        is_protected: true,
                        protection_tag: Some("canonical/protected".to_string()),
                        player_label: info.as_ref().map(|i| i.player_label).or(Some(8_150_155)),
                        sdk_uid: info
                            .as_ref()
                            .map(|i| i.sdk_uid.clone())
                            .or_else(|| Some("canonical-8150155".to_string())),
                        account_type: info.as_ref().map(|i| i.account_type).or(Some(30114)),
                        schema_version: info.as_ref().map(|i| i.schema_version).or(Some(3)),
                    },
                );
            }
        }

        // Sync known Aiorilaa & AnhDat_Play + any other valid v3 folders under save_profiles_v3.
        let mut discovered_dirs = Vec::new();
        if backend.saves_root.is_dir() {
            for entry in fs::read_dir(&backend.saves_root)? {
                let entry = entry?;
                let dir_path = entry.path();
                if !dir_path.is_dir() {
                    continue;
                }
                let Some(folder_name) = dir_path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if folder_name.starts_with('.')
                    || folder_name.eq_ignore_ascii_case("AnhDat_Canonical")
                {
                    continue;
                }
                let db_file = dir_path.join("state_v3.sqlite3");
                if db_file.is_file() {
                    discovered_dirs.push((folder_name.to_string(), db_file));
                }
            }
        }
        discovered_dirs.sort_by(|a, b| a.0.cmp(&b.0));

        for (folder_name, db_file) in discovered_dirs {
            let db_str = db_file.to_string_lossy().to_string();
            let Ok(info) = self.inspect_real_save(&db_file) else {
                continue;
            };
            let canonical_id = if folder_name.eq_ignore_ascii_case("Aiorilaa") {
                Some("aiorilaa")
            } else {
                None
            };
            let existing = self.store.profiles.iter_mut().find(|p| {
                p.save_path.eq_ignore_ascii_case(&db_str)
                    || canonical_id.is_some_and(|cid| p.id == cid)
            });

            if let Some(p) = existing {
                p.save_path = db_str;
                p.save_status = if info.size_bytes > 0 {
                    SaveStatus::Healthy
                } else {
                    SaveStatus::Empty
                };
                p.uid = u64::from(info.player_label);
                p.player_label = Some(info.player_label);
                p.sdk_uid = Some(info.sdk_uid);
                p.account_type = Some(info.account_type);
                p.schema_version = Some(info.schema_version);
                if p.id != "aiorilaa" && p.display_name.trim().is_empty() {
                    p.display_name = folder_name;
                }
            } else {
                let mut candidate_id = folder_name
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect::<String>()
                    .trim_matches('-')
                    .to_string();
                if candidate_id.is_empty()
                    || self.store.profiles.iter().any(|p| p.id == candidate_id)
                {
                    candidate_id = Self::slugify_id(&folder_name);
                }
                let mut display = if !info.player_name.trim().is_empty()
                    && !info.player_name.eq_ignore_ascii_case("AnhDat")
                    && !self
                        .store
                        .profiles
                        .iter()
                        .any(|p| p.display_name.eq_ignore_ascii_case(&info.player_name))
                {
                    info.player_name
                } else {
                    folder_name.clone()
                };
                if self
                    .store
                    .profiles
                    .iter()
                    .any(|p| p.display_name.eq_ignore_ascii_case(&display))
                {
                    display = format!("{display}-{}", info.player_label % 1000);
                }

                self.store.profiles.push(AccountProfile {
                    id: candidate_id,
                    uid: u64::from(info.player_label),
                    display_name: display,
                    avatar_id: "avatar-04".to_string(),
                    save_status: if info.size_bytes > 0 {
                        SaveStatus::Healthy
                    } else {
                        SaveStatus::Empty
                    },
                    save_path: db_str,
                    last_played: None,
                    created_at: Utc::now().to_rfc3339(),
                    is_protected: false,
                    protection_tag: None,
                    player_label: Some(info.player_label),
                    sdk_uid: Some(info.sdk_uid),
                    account_type: Some(info.account_type),
                    schema_version: Some(info.schema_version),
                });
            }
            self.store.next_uid = self.store.next_uid.max(u64::from(info.player_id) + 1);
        }

        // Refresh status on any remaining entries.
        self.refresh_save_statuses();
        self.persist()?;
        Ok(())
    }

    /// Opens a repository pre-filled with fixture profiles. Test builds only: the shipped
    /// launcher never creates profiles on its own.
    #[cfg(test)]
    pub(crate) fn open_with_fixtures(app_data_dir: &Path) -> Result<Self, LauncherError> {
        let store = Self::fixture_profiles(&app_data_dir.join("saves"))?;
        fs::write(
            app_data_dir.join("profiles.json"),
            serde_json::to_string_pretty(&store)?,
        )?;
        Self::open(app_data_dir)
    }

    #[cfg(test)]
    fn fixture_profiles(saves_dir: &Path) -> Result<ProfilesFile, LauncherError> {
        let now = Utc::now().to_rfc3339();
        let seed_specs = vec![
            (
                "anhdat-canonical",
                1_000_001_u64,
                "AnhDat_Canonical",
                "avatar-01",
                SaveStatus::Protected,
                Some("canonical/protected".to_string()),
                true,
                Some("2026-12-17T21:30:00Z".to_string()),
                b"AIORILA_LHLAUNCHER_CANONICAL_SHADOW_V3".as_slice(),
            ),
            (
                "aiorilaa",
                1_000_002_u64,
                "Aiorilaa",
                "avatar-02",
                SaveStatus::Healthy,
                None,
                false,
                Some("2026-12-18T05:10:00Z".to_string()),
                b"AIORILA_LHLAUNCHER_LOCAL_SAVE_V3_AIORILAA".as_slice(),
            ),
            (
                "local-explorer",
                1_000_003_u64,
                "LocalExplorer",
                "avatar-05",
                SaveStatus::Empty,
                None,
                false,
                None,
                b"".as_slice(),
            ),
        ];

        let mut profiles = Vec::with_capacity(seed_specs.len());
        for (id, uid, name, avatar, status, tag, is_protected, last_played, seed_bytes) in
            seed_specs
        {
            let profile_save_dir = saves_dir.join(id);
            fs::create_dir_all(&profile_save_dir)?;
            let save_file = profile_save_dir.join("state.sqlite3");
            if !save_file.exists() {
                fs::write(&save_file, seed_bytes)?;
            }
            profiles.push(AccountProfile {
                id: id.to_string(),
                uid,
                display_name: name.to_string(),
                avatar_id: avatar.to_string(),
                save_status: status,
                save_path: save_file.to_string_lossy().to_string(),
                last_played,
                created_at: now.clone(),
                is_protected,
                protection_tag: tag,
                player_label: None,
                sdk_uid: None,
                account_type: None,
                schema_version: None,
            });
        }

        Ok(ProfilesFile {
            schema_version: 1,
            next_uid: 2_000_001,
            profiles,
        })
    }

    fn persist(&self) -> Result<(), LauncherError> {
        let tmp_path = self.profiles_path.with_extension("json.tmp");
        let content = serde_json::to_string_pretty(&self.store)?;
        fs::write(&tmp_path, content)?;
        fs::rename(&tmp_path, &self.profiles_path)?;
        Ok(())
    }

    fn validate_display_name(
        &self,
        name: &str,
        ignore_id: Option<&str>,
    ) -> Result<String, LauncherError> {
        let trimmed = name.trim();
        let len = trimmed.chars().count();
        if !(2..=32).contains(&len) {
            return Err(LauncherError::InvalidProfileName(
                "Display name must be between 2 and 32 characters".to_string(),
            ));
        }
        if trimmed.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        }) {
            return Err(LauncherError::InvalidProfileName(
                "Display name contains forbidden filename characters".to_string(),
            ));
        }
        if trimmed.eq_ignore_ascii_case("AnhDat") {
            return Err(LauncherError::InvalidProfileName(
                "'AnhDat' is reserved for the protected Owner account".to_string(),
            ));
        }
        let lower = trimmed.to_lowercase();
        let duplicate = self.store.profiles.iter().any(|p| {
            ignore_id.is_none_or(|id| p.id != id) && p.display_name.to_lowercase() == lower
        });
        if duplicate {
            return Err(LauncherError::DuplicateProfileName(trimmed.to_string()));
        }
        Ok(trimmed.to_string())
    }

    fn refresh_save_statuses(&mut self) {
        for p in &mut self.store.profiles {
            if p.is_protected {
                p.save_status = SaveStatus::Protected;
                continue;
            }
            let path = Path::new(&p.save_path);
            p.save_status = match fs::metadata(path) {
                Ok(meta) if meta.len() > 0 => SaveStatus::Healthy,
                Ok(_) if awaits_first_start(p) => SaveStatus::Empty,
                _ => SaveStatus::Missing,
            };
        }
    }

    fn slugify_id(display_name: &str) -> String {
        let mut slug: String = display_name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        while slug.contains("--") {
            slug = slug.replace("--", "-");
        }
        let slug = slug.trim_matches('-').to_string();
        let suffix = &Uuid::new_v4().simple().to_string()[..6];
        if slug.is_empty() {
            format!("profile-{suffix}")
        } else {
            format!("{slug}-{suffix}")
        }
    }

    fn next_available_player_id(&mut self) -> u32 {
        let used: HashSet<u64> = self
            .store
            .profiles
            .iter()
            .flat_map(|p| [p.uid, u64::from(p.player_label.unwrap_or(0))])
            .collect();
        let mut candidate = self.store.next_uid.max(2_000_001);
        while used.contains(&candidate) || candidate == 8_150_155 {
            candidate += 1;
        }
        self.store.next_uid = candidate + 1;
        u32::try_from(candidate).unwrap_or(2_000_001)
    }
}

fn rollback_restore_from_dir(dest_path: &Path, rollback_dir: &Path) -> Result<(), String> {
    if !rollback_dir.is_dir() {
        return Ok(());
    }
    let parent = dest_path
        .parent()
        .ok_or_else(|| format!("Invalid destination path: {}", dest_path.display()))?;
    let mut errors = Vec::new();
    let trash_dir =
        rollback_dir.with_file_name(format!(".restore-trash-{}", Uuid::new_v4().simple()));
    let mut moved_to_trash: Vec<(PathBuf, PathBuf)> = Vec::new();

    // Move newly written dest (and any sidefiles) aside before restoring original files.
    let base = dest_path.to_string_lossy();
    let candidate_dests = [
        dest_path.to_path_buf(),
        PathBuf::from(format!("{base}-wal")),
        PathBuf::from(format!("{base}-shm")),
        PathBuf::from(format!("{base}-journal")),
    ];
    for cur in candidate_dests {
        if cur.exists() {
            if let Err(e) = fs::create_dir_all(&trash_dir) {
                errors.push(format!("create trash dir {}: {e}", trash_dir.display()));
                break;
            }
            let Some(name) = cur.file_name() else {
                continue;
            };
            let trash_path = trash_dir.join(name);
            if let Err(e) = fs::rename(&cur, &trash_path) {
                errors.push(format!("move aside {}: {e}", cur.display()));
            } else {
                moved_to_trash.push((cur, trash_path));
            }
        }
    }

    if errors.is_empty() {
        match fs::read_dir(rollback_dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let saved = entry.path();
                    if !saved.is_file() {
                        continue;
                    }
                    let original = parent.join(entry.file_name());
                    if let Err(rename_err) = fs::rename(&saved, &original) {
                        if let Err(copy_err) = fs::copy(&saved, &original) {
                            errors.push(format!(
                                "restore {} -> {} failed (rename: {rename_err}; copy: {copy_err})",
                                saved.display(),
                                original.display()
                            ));
                        } else if let Err(rm_err) = fs::remove_file(&saved) {
                            errors.push(format!(
                                "remove restored backup {}: {rm_err}",
                                saved.display()
                            ));
                        }
                    }
                }
            }
            Err(e) => errors.push(format!("read rollback dir {}: {e}", rollback_dir.display())),
        }
    }

    if errors.is_empty() {
        let _ = fs::remove_dir_all(&trash_dir);
        let _ = fs::remove_dir_all(rollback_dir);
        Ok(())
    } else {
        // Put newly moved files back if we didn't finish restoring, and KEEP rollback_dir intact.
        for (cur, trash_path) in moved_to_trash {
            if !cur.exists() && trash_path.exists() {
                let _ = fs::rename(&trash_path, &cur);
            }
        }
        let _ = fs::remove_dir_all(&trash_dir);
        Err(errors.join("; "))
    }
}

impl AccountRepository for JsonAccountRepository {
    fn list_profiles(&self) -> Result<Vec<AccountProfile>, LauncherError> {
        Ok(self.store.profiles.clone())
    }

    fn get_profile(&self, profile_id: &str) -> Result<AccountProfile, LauncherError> {
        self.store
            .profiles
            .iter()
            .find(|p| p.id == profile_id)
            .cloned()
            .ok_or_else(|| LauncherError::ProfileNotFound(profile_id.to_string()))
    }

    fn create_profile(
        &mut self,
        req: CreateProfileRequest,
    ) -> Result<AccountProfile, LauncherError> {
        let clean_name = self.validate_display_name(&req.display_name, None)?;
        let avatar = if req.avatar_id.trim().is_empty() {
            "avatar-01".to_string()
        } else {
            req.avatar_id.trim().to_string()
        };

        let id = Self::slugify_id(&clean_name);

        if let Some(backend) = self.backend.clone() {
            let folder_name = id.replace('-', "_");
            let save_dir = backend.saves_root.join(&folder_name);
            let dest_save = save_dir.join("state_v3.sqlite3");
            if is_protected_path(&save_dir) || is_protected_path(&dest_save) {
                return Err(LauncherError::ProtectedProfile(clean_name));
            }
            let sdk_uid = format!("local-{id}");

            match req.save_mode {
                CreateSaveMode::NewSave => {
                    // Login Identity Slot: initialize blank Day-0 account slot (scene 100
                    // pending_first_login, no pre-seeded character/world9999) via lh-server.
                    let pid = self.next_available_player_id();
                    init_blank_account_slot_db(
                        &backend.lh_server_path,
                        &backend.catalog_dir,
                        &backend.python_exe,
                        &dest_save,
                        pid,
                        &sdk_uid,
                        &clean_name,
                        30114,
                    )?;
                    let inspect = self.inspect_real_save(&dest_save)?;

                    let profile = AccountProfile {
                        id,
                        uid: u64::from(inspect.player_label),
                        display_name: clean_name,
                        avatar_id: avatar,
                        save_status: if inspect.size_bytes > 0 {
                            SaveStatus::Healthy
                        } else {
                            SaveStatus::Empty
                        },
                        save_path: dest_save.to_string_lossy().to_string(),
                        last_played: None,
                        created_at: Utc::now().to_rfc3339(),
                        is_protected: false,
                        protection_tag: None,
                        player_label: Some(inspect.player_label),
                        sdk_uid: Some(inspect.sdk_uid),
                        account_type: Some(inspect.account_type),
                        schema_version: Some(inspect.schema_version),
                    };

                    self.store.profiles.push(profile.clone());
                    self.persist()?;
                    return Ok(profile);
                }
                CreateSaveMode::CloneSave { source_profile_id } => {
                    let source = self.get_profile(&source_profile_id)?;
                    let dest_str = dest_save.to_string_lossy().to_string();
                    let val = self.run_tool(&[
                        "clone",
                        "--source-db",
                        &source.save_path,
                        "--dest-db",
                        &dest_str,
                        "--name",
                        &clean_name,
                        "--sdk-uid",
                        &sdk_uid,
                    ])?;
                    let inspect: ToolInspectResult = serde_json::from_value(val).map_err(|e| {
                        LauncherError::ProcessFailed(format!("Failed to parse clone result: {e}"))
                    })?;

                    let profile = AccountProfile {
                        id,
                        uid: u64::from(inspect.player_label),
                        display_name: clean_name,
                        avatar_id: avatar,
                        save_status: if inspect.size_bytes > 0 {
                            SaveStatus::Healthy
                        } else {
                            SaveStatus::Empty
                        },
                        save_path: dest_save.to_string_lossy().to_string(),
                        last_played: None,
                        created_at: Utc::now().to_rfc3339(),
                        is_protected: false,
                        protection_tag: None,
                        player_label: Some(inspect.player_label),
                        sdk_uid: Some(inspect.sdk_uid),
                        account_type: Some(inspect.account_type),
                        schema_version: Some(inspect.schema_version),
                    };

                    self.store.profiles.push(profile.clone());
                    self.persist()?;
                    return Ok(profile);
                }
            }
        }

        let save_dir = self.saves_dir.join(&id);
        fs::create_dir_all(&save_dir)?;
        let dest_save = save_dir.join("state.sqlite3");

        let (save_status, assigned_uid, player_label, sdk_uid, account_type) = match req.save_mode {
            CreateSaveMode::NewSave => {
                let pid = self.next_available_player_id();
                fs::write(&dest_save, b"")?;
                (
                    SaveStatus::Empty,
                    u64::from(pid),
                    Some(pid),
                    Some(format!("local-{id}")),
                    Some(30114),
                )
            }
            CreateSaveMode::CloneSave { source_profile_id } => {
                let source = self.get_profile(&source_profile_id)?;
                let src_path = Path::new(&source.save_path);
                if src_path.exists() {
                    ensure_no_sidefiles_without_tool(src_path, "clone")?;
                    fs::copy(src_path, &dest_save)?;
                } else {
                    fs::write(&dest_save, b"")?;
                }
                let uid = self.store.next_uid;
                self.store.next_uid += 1;
                let status = if fs::metadata(&dest_save)?.len() > 0 {
                    SaveStatus::Healthy
                } else {
                    SaveStatus::Empty
                };
                (status, uid, None, None, None)
            }
        };

        let profile = AccountProfile {
            id,
            uid: assigned_uid,
            display_name: clean_name,
            avatar_id: avatar,
            save_status,
            save_path: dest_save.to_string_lossy().to_string(),
            last_played: None,
            created_at: Utc::now().to_rfc3339(),
            is_protected: false,
            protection_tag: None,
            player_label,
            sdk_uid,
            account_type,
            schema_version: None,
        };

        self.store.profiles.push(profile.clone());
        self.persist()?;
        Ok(profile)
    }

    fn import_profile_save(
        &mut self,
        req: ImportSaveRequest,
    ) -> Result<AccountProfile, LauncherError> {
        validate_path_string(&req.source_path)?;
        let src_path = Path::new(req.source_path.trim());
        validate_sqlite_file(src_path)?;

        let clean_name = self.validate_display_name(&req.display_name, None)?;
        let avatar = if req.avatar_id.trim().is_empty() {
            "avatar-04".to_string()
        } else {
            req.avatar_id.trim().to_string()
        };
        let id = Self::slugify_id(&clean_name);

        if let Some(backend) = self
            .backend
            .clone()
            .filter(|b| b.profile_tool_script.is_file())
        {
            let folder_name = id.replace('-', "_");
            let save_dir = backend.saves_root.join(&folder_name);
            let dest_save = save_dir.join("state_v3.sqlite3");
            if is_protected_path(&save_dir) || is_protected_path(&dest_save) {
                return Err(LauncherError::ProtectedProfile(clean_name));
            }
            if dest_save.exists() {
                return Err(LauncherError::InvalidPath(format!(
                    "Destination save already exists: {}",
                    dest_save.display()
                )));
            }
            let src_str = src_path.to_string_lossy().to_string();
            let dst_str = dest_save.to_string_lossy().to_string();
            let created_save_dir = !save_dir.exists();
            let val =
                self.run_tool(&["import", "--source-db", &src_str, "--dest-file", &dst_str])?;
            let info: ToolInspectResult = serde_json::from_value(val).map_err(|e| {
                if created_save_dir {
                    let _ = fs::remove_dir_all(&save_dir);
                } else {
                    let _ = fs::remove_file(&dest_save);
                }
                LauncherError::ProcessFailed(format!("Failed to decode save import result: {e}"))
            })?;

            let profile = AccountProfile {
                id: id.clone(),
                uid: u64::from(info.player_label),
                display_name: clean_name,
                avatar_id: avatar,
                save_status: SaveStatus::Healthy,
                save_path: dest_save.to_string_lossy().to_string(),
                last_played: None,
                created_at: Utc::now().to_rfc3339(),
                is_protected: false,
                protection_tag: None,
                player_label: Some(info.player_label),
                sdk_uid: Some(info.sdk_uid),
                account_type: Some(info.account_type),
                schema_version: Some(info.schema_version),
            };
            self.store.profiles.push(profile.clone());
            if let Err(err) = self.persist() {
                self.store.profiles.retain(|p| p.id != id);
                if created_save_dir {
                    let _ = fs::remove_dir_all(&save_dir);
                } else {
                    let _ = fs::remove_file(&dest_save);
                }
                return Err(err);
            }
            return Ok(profile);
        }

        ensure_no_sidefiles_without_tool(src_path, "import")?;
        let save_dir = self.saves_dir.join(&id);
        let created_save_dir = !save_dir.exists();
        fs::create_dir_all(&save_dir)?;
        let dest_save = save_dir.join("state.sqlite3");
        let tmp_dest = save_dir.join(format!(".import-{}.sqlite3.tmp", Uuid::new_v4().simple()));
        if let Err(err) =
            fs::copy(src_path, &tmp_dest).and_then(|_| fs::rename(&tmp_dest, &dest_save))
        {
            let _ = fs::remove_file(&tmp_dest);
            if created_save_dir {
                let _ = fs::remove_dir_all(&save_dir);
            }
            return Err(err.into());
        }

        let pid = self.next_available_player_id();
        let profile = AccountProfile {
            id: id.clone(),
            uid: u64::from(pid),
            display_name: clean_name,
            avatar_id: avatar,
            save_status: SaveStatus::Healthy,
            save_path: dest_save.to_string_lossy().to_string(),
            last_played: None,
            created_at: Utc::now().to_rfc3339(),
            is_protected: false,
            protection_tag: None,
            player_label: Some(pid),
            sdk_uid: Some(format!("imported-{id}")),
            account_type: Some(30114),
            schema_version: Some(3),
        };
        self.store.profiles.push(profile.clone());
        if let Err(err) = self.persist() {
            self.store.profiles.retain(|p| p.id != id);
            if created_save_dir {
                let _ = fs::remove_dir_all(&save_dir);
            } else {
                let _ = fs::remove_file(&dest_save);
            }
            return Err(err);
        }
        Ok(profile)
    }

    fn rename_profile(
        &mut self,
        profile_id: &str,
        new_display_name: &str,
    ) -> Result<AccountProfile, LauncherError> {
        let existing = self.get_profile(profile_id)?;
        if existing.is_protected || is_protected_path(Path::new(&existing.save_path)) {
            return Err(LauncherError::ProtectedProfile(existing.display_name));
        }

        let clean_name = self.validate_display_name(new_display_name, Some(profile_id))?;
        let has_populated_db = fs::metadata(&existing.save_path).is_ok_and(|m| m.len() > 0);
        if self.backend.is_some() && has_populated_db {
            let _ =
                self.run_tool(&["rename", "--db", &existing.save_path, "--name", &clean_name])?;
        }

        let target = self
            .store
            .profiles
            .iter_mut()
            .find(|p| p.id == profile_id)
            .ok_or_else(|| LauncherError::ProfileNotFound(profile_id.to_string()))?;
        target.display_name = clean_name;
        let updated = target.clone();
        self.persist()?;
        Ok(updated)
    }

    fn delete_profile(&mut self, profile_id: &str) -> Result<(), LauncherError> {
        let existing = self.get_profile(profile_id)?;
        if existing.is_protected || is_protected_path(Path::new(&existing.save_path)) {
            return Err(LauncherError::ProtectedProfile(existing.display_name));
        }

        let save_path = PathBuf::from(&existing.save_path);
        let dir_to_remove: Option<PathBuf> = if self.backend.is_some() {
            save_path.parent().and_then(|parent| {
                if !is_protected_path(parent) && parent.exists() {
                    let owned = self.backend.as_ref().is_some_and(|backend| {
                        [&backend.saves_root, &self.saves_dir]
                            .into_iter()
                            .any(|root| parent.starts_with(root) && parent != root.as_path())
                    });
                    owned.then(|| parent.to_path_buf())
                } else {
                    None
                }
            })
        } else {
            let save_dir = self.saves_dir.join(profile_id);
            save_dir.exists().then_some(save_dir)
        };

        // Rename to a sibling temp name first so Windows refuses atomically if any DB file is open,
        // without deleting unlocked sibling files (-wal/-shm) or mutating profiles.json early.
        let mut staged_delete: Option<(PathBuf, PathBuf)> = None;
        if let Some(target_dir) = dir_to_remove {
            let name = target_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("profile");
            let temp_dir = target_dir
                .with_file_name(format!(".lh-deleting-{name}-{}", Uuid::new_v4().simple()));
            fs::rename(&target_dir, &temp_dir)?;
            staged_delete = Some((target_dir, temp_dir));
        }

        let original_profiles = self.store.profiles.clone();
        self.store.profiles.retain(|p| p.id != profile_id);
        if let Err(err) = self.persist() {
            self.store.profiles = original_profiles;
            if let Some((orig_dir, temp_dir)) = staged_delete {
                let _ = fs::rename(&temp_dir, &orig_dir);
            }
            return Err(err);
        }

        if let Some((_orig_dir, temp_dir)) = staged_delete {
            let _ = fs::remove_dir_all(&temp_dir);
        }
        Ok(())
    }

    fn backup_profile_save(&self, profile_id: &str) -> Result<SaveBackupInfo, LauncherError> {
        let profile = self.get_profile(profile_id)?;
        let src_path = Path::new(&profile.save_path);
        if !src_path.exists() {
            return Err(LauncherError::Other(format!(
                "Save file not found for '{}'",
                profile.display_name
            )));
        }

        let stamp = Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        let file_name = format!("{profile_id}_{stamp}.sqlite3");
        let backup_path = self.backups_dir.join(&file_name);

        let size_bytes = if self.has_profile_tool() {
            let bak_str = backup_path.to_string_lossy().to_string();
            let res = self.run_tool(&[
                "backup",
                "--source-db",
                &profile.save_path,
                "--dest-file",
                &bak_str,
            ])?;
            res.get("size_bytes")
                .and_then(|v| v.as_u64())
                .unwrap_or_else(|| fs::metadata(&backup_path).map_or(0, |m| m.len()))
        } else {
            ensure_no_sidefiles_without_tool(src_path, "back up")?;
            fs::copy(src_path, &backup_path)?;
            fs::metadata(&backup_path)?.len()
        };

        Ok(SaveBackupInfo {
            id: file_name.clone(),
            profile_id: profile.id,
            profile_name: profile.display_name,
            file_name,
            file_path: backup_path.to_string_lossy().to_string(),
            size_bytes,
            created_at: Utc::now().to_rfc3339(),
        })
    }

    fn list_backups(&self, profile_id: Option<&str>) -> Result<Vec<SaveBackupInfo>, LauncherError> {
        let mut results = Vec::new();
        if !self.backups_dir.exists() {
            return Ok(results);
        }

        for entry in fs::read_dir(&self.backups_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !file_name.ends_with(".sqlite3") {
                continue;
            }
            let Some((pid, _rest)) = file_name.split_once('_') else {
                continue;
            };
            if let Some(filter) = profile_id {
                if pid != filter {
                    continue;
                }
            }
            let profile_name = self
                .store
                .profiles
                .iter()
                .find(|p| p.id == pid)
                .map(|p| p.display_name.clone())
                .unwrap_or_else(|| pid.to_string());
            let meta = entry.metadata()?;
            let created_at = meta
                .modified()
                .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
                .unwrap_or_else(|_| Utc::now().to_rfc3339());

            results.push(SaveBackupInfo {
                id: file_name.to_string(),
                profile_id: pid.to_string(),
                profile_name,
                file_name: file_name.to_string(),
                file_path: path.to_string_lossy().to_string(),
                size_bytes: meta.len(),
                created_at,
            });
        }

        results.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(results)
    }

    fn restore_backup(
        &mut self,
        profile_id: &str,
        backup_id: &str,
    ) -> Result<AccountProfile, LauncherError> {
        let existing = self.get_profile(profile_id)?;
        if existing.is_protected || is_protected_path(Path::new(&existing.save_path)) {
            return Err(LauncherError::ProtectedProfile(existing.display_name));
        }

        let backup_path = self.backups_dir.join(backup_id);
        if !backup_path.is_file() {
            return Err(LauncherError::BackupNotFound(backup_id.to_string()));
        }
        let backup_size = fs::metadata(&backup_path)?.len();
        if backup_size == 0 {
            return Err(LauncherError::InvalidPath(format!(
                "Refusing to restore empty (0-byte) backup '{}'",
                backup_path.display()
            )));
        }
        if has_sqlite_sidefiles(&backup_path) {
            return Err(LauncherError::InvalidPath(format!(
                "Refusing to restore un-snapshotted backup '{}' with SQLite sidecar files",
                backup_path.display()
            )));
        }

        // Fail closed when the SQLite validation helper is unavailable: never overwrite a save
        // using an unverified raw file copy.
        if !self.has_profile_tool() {
            return Err(LauncherError::ProcessFailed(
                "Cannot verify SQLite backup without launcher_profile_tool.py. Install or configure the local backend before restoring a save backup."
                    .to_string(),
            ));
        }

        let dest_path = PathBuf::from(&existing.save_path);
        if is_empty_file(&dest_path) {
            if has_sqlite_sidefiles(&dest_path) {
                self.keep_remains(profile_id, &dest_path)?;
            }
        } else if dest_path.exists() {
            // Never swallow pre-restore backup failures.
            self.backup_profile_save(profile_id)?;
        }

        let bak_str = backup_path.to_string_lossy().to_string();
        let rollback_dir =
            dest_path.with_file_name(format!(".restore-rollback-{}", Uuid::new_v4().simple()));
        let rb_str = rollback_dir.to_string_lossy().to_string();
        let val = self.run_tool(&[
            "restore",
            "--backup-file",
            &bak_str,
            "--dest-db",
            &existing.save_path,
            "--rollback-dir",
            &rb_str,
            "--keep-rollback",
        ])?;

        let original_profiles = self.store.profiles.clone();
        let commit_result: Result<(), LauncherError> = (|| {
            let inspect: ToolInspectResult = serde_json::from_value(val).map_err(|e| {
                LauncherError::ProcessFailed(format!("Failed to parse restore result: {e}"))
            })?;
            if let Some(p) = self.store.profiles.iter_mut().find(|p| p.id == profile_id) {
                p.uid = u64::from(inspect.player_label);
                p.player_label = Some(inspect.player_label);
                p.sdk_uid = Some(inspect.sdk_uid);
                p.account_type = Some(inspect.account_type);
                p.schema_version = Some(inspect.schema_version);
            }
            self.refresh_save_statuses();
            self.persist()?;
            Ok(())
        })();

        if let Err(err) = commit_result {
            self.store.profiles = original_profiles;
            if let Err(rb_err) = rollback_restore_from_dir(&dest_path, &rollback_dir) {
                return Err(LauncherError::ProcessFailed(format!(
                    "Restore index commit failed ({err}); rollback incomplete (backup preserved at {}): {rb_err}",
                    rollback_dir.display()
                )));
            }
            return Err(err);
        }

        let _ = fs::remove_dir_all(&rollback_dir);
        self.get_profile(profile_id)
    }

    fn mark_last_played(&mut self, profile_id: &str) -> Result<AccountProfile, LauncherError> {
        let target = self
            .store
            .profiles
            .iter_mut()
            .find(|p| p.id == profile_id)
            .ok_or_else(|| LauncherError::ProfileNotFound(profile_id.to_string()))?;
        target.last_played = Some(Utc::now().to_rfc3339());
        let updated = target.clone();
        self.persist()?;
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn canonical_protected_profile_cannot_be_deleted_renamed_or_overwritten() {
        let dir = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open_with_fixtures(dir.path()).expect("open repo");

        let del_err = repo
            .delete_profile("anhdat-canonical")
            .expect_err("protected profile deletion must fail");
        assert!(matches!(del_err, LauncherError::ProtectedProfile(_)));

        let ren_err = repo
            .rename_profile("anhdat-canonical", "Renamed")
            .expect_err("protected profile rename must fail");
        assert!(matches!(ren_err, LauncherError::ProtectedProfile(_)));

        let backup = repo
            .backup_profile_save("anhdat-canonical")
            .expect("backing up protected profile is allowed");
        assert!(Path::new(&backup.file_path).exists());

        let restore_err = repo
            .restore_backup("anhdat-canonical", &backup.id)
            .expect_err("restoring over protected profile must fail");
        assert!(matches!(restore_err, LauncherError::ProtectedProfile(_)));
    }

    #[test]
    fn first_run_has_no_profiles_and_first_created_one_persists() {
        let dir = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");
        assert!(repo.list_profiles().expect("list").is_empty());
        assert_eq!(
            fs::read_dir(dir.path().join("saves"))
                .expect("saves dir")
                .count(),
            0,
            "first run must not create placeholder saves"
        );

        let created = repo
            .create_profile(CreateProfileRequest {
                display_name: "FirstPlayer".into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create first profile");

        let mut reopened = JsonAccountRepository::open(dir.path()).expect("reopen repo");
        let list = reopened.list_profiles().expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, created.id);

        reopened
            .delete_profile(&created.id)
            .expect("delete last profile");
        let emptied = JsonAccountRepository::open(dir.path()).expect("reopen empty repo");
        assert!(emptied.list_profiles().expect("list").is_empty());
    }

    #[test]
    fn existing_profiles_are_kept_when_reopened() {
        let dir = TempDir::new().expect("tempdir");
        let before = JsonAccountRepository::open_with_fixtures(dir.path())
            .expect("open fixtures")
            .list_profiles()
            .expect("list");
        let after = JsonAccountRepository::open(dir.path())
            .expect("reopen")
            .list_profiles()
            .expect("list");
        assert_eq!(after.len(), 3);
        assert_eq!(
            before.iter().map(|p| &p.id).collect::<Vec<_>>(),
            after.iter().map(|p| &p.id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn create_clone_rename_backup_restore_and_delete_normal_profile() {
        let dir = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open_with_fixtures(dir.path()).expect("open repo");

        let created = repo
            .create_profile(CreateProfileRequest {
                display_name: "StarTraveler".into(),
                avatar_id: "avatar-03".into(),
                save_mode: CreateSaveMode::CloneSave {
                    source_profile_id: "aiorilaa".into(),
                },
            })
            .expect("clone profile");
        assert_eq!(created.save_status, SaveStatus::Healthy);
        assert!(!created.is_protected);

        let dup_err = repo
            .create_profile(CreateProfileRequest {
                display_name: "startraveler".into(),
                avatar_id: "avatar-04".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect_err("case-insensitive duplicate must fail");
        assert!(matches!(dup_err, LauncherError::DuplicateProfileName(_)));

        let renamed = repo
            .rename_profile(&created.id, "SkyVoyager")
            .expect("rename normal profile");
        assert_eq!(renamed.display_name, "SkyVoyager");

        let backup = repo
            .backup_profile_save(&created.id)
            .expect("backup normal profile");
        fs::write(&renamed.save_path, b"MODIFIED_SAVE").expect("modify save");

        let restore_err = repo
            .restore_backup(&created.id, &backup.id)
            .expect_err("restore without profile tool must fail closed");
        assert!(
            restore_err.to_string().contains("launcher_profile_tool"),
            "unexpected error: {restore_err}"
        );
        let bytes = fs::read(&renamed.save_path).expect("read unchanged save");
        assert_eq!(bytes, b"MODIFIED_SAVE");

        repo.delete_profile(&created.id)
            .expect("delete normal profile");
        assert!(repo.get_profile(&created.id).is_err());
    }

    #[test]
    fn login_identity_slot_creates_empty_container_with_sdk_uid_and_rejects_empty_name() {
        let dir = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");

        let blank_err = repo
            .create_profile(CreateProfileRequest {
                display_name: "   ".into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect_err("blank login name must be rejected");
        assert!(matches!(blank_err, LauncherError::InvalidProfileName(_)));

        let slot = repo
            .create_profile(CreateProfileRequest {
                display_name: "IdentitySlot01".into(),
                avatar_id: "avatar-06".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create login identity slot");

        assert_eq!(slot.display_name, "IdentitySlot01");
        assert_eq!(slot.save_status, SaveStatus::Empty);
        assert!(slot
            .sdk_uid
            .as_deref()
            .is_some_and(|s| s.starts_with("local-")));
        assert!(slot.player_label.is_some());
        assert_eq!(slot.schema_version, None);
        assert_eq!(
            fs::metadata(&slot.save_path).expect("db file exists").len(),
            0,
            "Login Identity Slot must allocate an empty Day-0 container without pre-seeded character data"
        );
    }

    #[test]
    fn import_sqlite_save_copies_safely_without_modifying_source_and_rejects_invalid_files() {
        let dir = TempDir::new().expect("tempdir");
        let src_dir = TempDir::new().expect("source tempdir");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");

        // 1. Reject non-SQLite and truncated files
        let bad_txt = src_dir.path().join("not_sqlite.sqlite3");
        fs::write(&bad_txt, vec![b'A'; 512]).expect("write bad file");
        let bad_err = repo
            .import_profile_save(ImportSaveRequest {
                source_path: bad_txt.to_string_lossy().to_string(),
                display_name: "BadImport".into(),
                avatar_id: "avatar-03".into(),
            })
            .expect_err("non-SQLite header must fail");
        assert!(matches!(bad_err, LauncherError::InvalidPath(_)));

        let tiny = src_dir.path().join("tiny.sqlite3");
        fs::write(&tiny, b"SQLite format 3\0").expect("write tiny file");
        let tiny_err = repo
            .import_profile_save(ImportSaveRequest {
                source_path: tiny.to_string_lossy().to_string(),
                display_name: "TinyImport".into(),
                avatar_id: "avatar-03".into(),
            })
            .expect_err("truncated SQLite file must fail");
        assert!(matches!(tiny_err, LauncherError::InvalidPath(_)));

        // 2. Valid SQLite3 header (4096-byte page size: 0x10 0x00)
        let valid_src = src_dir.path().join("state_v3_playtest_rich.sqlite3");
        let mut payload = vec![0_u8; 4096];
        payload[..16].copy_from_slice(b"SQLite format 3\0");
        payload[16] = 0x10;
        payload[17] = 0x00;
        payload[200..216].copy_from_slice(b"RICH_SAVE_MARKER");
        fs::write(&valid_src, &payload).expect("write valid sqlite header");

        let imported = repo
            .import_profile_save(ImportSaveRequest {
                source_path: valid_src.to_string_lossy().to_string(),
                display_name: "PlaytestRich".into(),
                avatar_id: "avatar-04".into(),
            })
            .expect("import valid sqlite file");

        assert_eq!(imported.display_name, "PlaytestRich");
        assert_eq!(imported.save_status, SaveStatus::Healthy);
        assert_ne!(
            PathBuf::from(&imported.save_path),
            valid_src,
            "Imported profile must use its own managed copy"
        );
        assert_eq!(
            fs::read(&imported.save_path).expect("read copied db"),
            payload
        );
        assert_eq!(
            fs::read(&valid_src).expect("source file still intact"),
            payload,
            "Source .sqlite3 file must remain untouched"
        );
    }

    #[test]
    fn installing_a_backend_keeps_player_profiles_and_drops_only_old_samples() {
        let dir = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open_with_fixtures(dir.path()).expect("open repo");
        let mine = repo
            .create_profile(CreateProfileRequest {
                display_name: "Đạt".to_string(),
                avatar_id: String::new(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create before backend");

        let saves_root = dir.path().join("Saves");
        repo.attach_backend(ProfileBackendConfig {
            canonical_db_path: saves_root.join("AnhDat_Canonical").join("state_v3.sqlite3"),
            saves_root,
            lh_server_path: PathBuf::new(),
            catalog_dir: PathBuf::new(),
            python_exe: PathBuf::from("python"),
            profile_tool_script: PathBuf::new(),
            real_sqlite_enabled: true,
        })
        .expect("attach backend");

        let ids: Vec<_> = repo
            .list_profiles()
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, vec![mine.id.clone()]);
        repo.delete_profile(&mine.id).expect("delete");
        assert!(!Path::new(&mine.save_path).exists());
    }

    #[test]
    fn import_without_backend_rejects_sqlite_with_wal_sidecar() {
        let dir = TempDir::new().expect("tempdir");
        let src_dir = TempDir::new().expect("source tempdir");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");

        let db = src_dir.path().join("live.sqlite3");
        let mut payload = vec![0_u8; 4096];
        payload[..16].copy_from_slice(b"SQLite format 3\0");
        payload[16] = 0x10;
        fs::write(&db, &payload).expect("write db");
        fs::write(src_dir.path().join("live.sqlite3-wal"), b"wal-bytes").expect("write wal");

        let err = repo
            .import_profile_save(ImportSaveRequest {
                source_path: db.to_string_lossy().to_string(),
                display_name: "WalSave".into(),
                avatar_id: "avatar-01".into(),
            })
            .expect_err("must reject raw copy when WAL sidecar exists without profile tool");
        assert!(
            err.to_string().to_lowercase().contains("wal"),
            "unexpected error: {err}"
        );
    }

    fn locate_localplay_profile_tool() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("LH_PROFILE_TOOL") {
            let path = PathBuf::from(p);
            if path.is_file() {
                return Some(path);
            }
        }
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let sibling = manifest_dir
            .parent()?
            .parent()?
            .join("OverField-LocalPlay")
            .join("broker")
            .join("launcher_profile_tool.py");
        sibling.is_file().then_some(sibling)
    }

    fn seed_synthetic_save_sqlite(
        python: &Path,
        path: &Path,
        schema_version: u32,
        player_label: u32,
        sdk_uid: &str,
        nickname: &str,
    ) {
        let script = r#"
import sqlite3, sys
db_path, sv, label, uid, nick = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5]
c = sqlite3.connect(db_path)
c.executescript(f"""
CREATE TABLE save_metadata(singleton INTEGER PRIMARY KEY, schema_version INTEGER, catalog_manifest_sha256 TEXT, source_archive_id TEXT);
INSERT INTO save_metadata VALUES (1, {sv}, 'fixture', 'fixture');
CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY);
INSERT INTO schema_migrations VALUES (34);
CREATE TABLE accounts(player_id INTEGER PRIMARY KEY, player_label INTEGER, account_type INTEGER, sdk_uid TEXT, uid_tier INTEGER);
INSERT INTO accounts VALUES (1, {label}, 30114, '{uid}', 3);
CREATE TABLE players(player_id INTEGER PRIMARY KEY, nickname TEXT, player_name TEXT, uid_tier INTEGER);
INSERT INTO players VALUES (1, '{nick}', '{nick}', 3);
""")
c.commit()
c.close()
"#;
        let out = Command::new(python)
            .arg("-c")
            .arg(script)
            .arg(path)
            .arg(schema_version.to_string())
            .arg(player_label.to_string())
            .arg(sdk_uid)
            .arg(nickname)
            .output()
            .expect("seed synthetic sqlite via python");
        assert!(
            out.status.success(),
            "python seed failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn l05_restore_without_helper_rejects_empty_backup_and_preserves_target() {
        let dir = TempDir::new().expect("tempdir");
        let python = PathBuf::from("python");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");
        let p = repo
            .create_profile(CreateProfileRequest {
                display_name: "Fixture".into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create profile");
        let source_db = dir.path().join("source.sqlite3");
        let current_db = dir.path().join("current.sqlite3");
        seed_synthetic_save_sqlite(&python, &source_db, 3, 2_000_011, "src-uid", "Source");
        seed_synthetic_save_sqlite(&python, &current_db, 3, 2_000_012, "cur-uid", "Current");

        fs::copy(&source_db, &p.save_path).expect("copy source");
        let bak = repo.backup_profile_save(&p.id).expect("backup source");
        fs::copy(&current_db, &p.save_path).expect("copy current");
        let before = fs::read(&p.save_path).expect("read current");
        assert!(!before.is_empty());

        fs::write(&bak.file_path, b"").expect("truncate backup to 0 bytes");
        let err = repo
            .restore_backup(&p.id, &bak.id)
            .expect_err("empty backup restore without helper must fail");
        assert!(
            err.to_string().to_lowercase().contains("empty") || err.to_string().contains("0-byte"),
            "unexpected error: {err}"
        );
        assert_eq!(fs::read(&p.save_path).expect("read after"), before);

        // Also reject non-empty valid-looking backup when helper is missing (fail-closed).
        fs::copy(&source_db, &bak.file_path).expect("restore valid bytes into backup");
        let no_helper_err = repo
            .restore_backup(&p.id, &bak.id)
            .expect_err("restore without helper must fail closed even for non-empty file");
        assert!(
            no_helper_err.to_string().contains("launcher_profile_tool"),
            "unexpected error: {no_helper_err}"
        );
        assert_eq!(fs::read(&p.save_path).expect("read after"), before);
    }

    #[test]
    fn saves_are_planned_downgraded_and_recovered_for_an_older_backend() {
        let Some(tool_script) = locate_localplay_profile_tool() else {
            eprintln!("SKIP: launcher_profile_tool.py not found");
            return;
        };
        let dir = TempDir::new().expect("tempdir");
        let saves_root = dir.path().join("Saves");
        let python = PathBuf::from("python");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");
        let mut create = |name: &str| {
            repo.create_profile(CreateProfileRequest {
                display_name: name.into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create profile")
        };
        let (kept, stuck) = (create("Kept"), create("Stuck"));
        repo.backend = Some(ProfileBackendConfig {
            canonical_db_path: saves_root.join("AnhDat_Canonical").join("state_v3.sqlite3"),
            saves_root,
            lh_server_path: PathBuf::new(),
            catalog_dir: PathBuf::new(),
            python_exe: python.clone(),
            profile_tool_script: tool_script,
            real_sqlite_enabled: false,
        });
        let sql = |db: &str, script: &str| {
            let out = Command::new(&python)
                .args(["-c", "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.executescript(sys.argv[2]); c.close()", db, script])
                .output()
                .expect("run sqlite");
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        const M34: &str = "CREATE TABLE applied_commands(player_id INTEGER, command TEXT, garden_hand_id INTEGER, recorded_at_utc TEXT);
            CREATE INDEX idx_applied_commands_command ON applied_commands(command);
            CREATE INDEX idx_applied_commands_player_hand ON applied_commands(player_id);";
        for (p, label) in [(&kept, 2_000_031), (&stuck, 2_000_032)] {
            let _ = fs::remove_file(&p.save_path);
            seed_synthetic_save_sqlite(&python, Path::new(&p.save_path), 3, label, "u", "Nick");
            sql(&p.save_path, "UPDATE schema_migrations SET version=33");
        }
        // Both saves were backed up on the old backend, then one went further than can be undone.
        assert_eq!(repo.backup_all_saves().expect("backups").len(), 2);
        sql(
            &kept.save_path,
            &format!("{M34} INSERT INTO schema_migrations VALUES (34)"),
        );
        sql(
            &stuck.save_path,
            "INSERT INTO schema_migrations VALUES (34),(99)",
        );

        let status = |target| -> Vec<_> {
            repo.plan_save_switch(target)
                .into_iter()
                .map(|p| (p.profile_name, p.status, p.backup.is_some()))
                .collect()
        };
        use SaveSwitchStatus::{Blocked, Compatible, Downgrade};
        assert_eq!(
            status(Some(33)),
            [
                ("Kept".into(), Downgrade, false),
                ("Stuck".into(), Blocked, true)
            ]
        );
        assert_eq!(
            status(Some(99)),
            [
                ("Kept".into(), Compatible, false),
                ("Stuck".into(), Compatible, false)
            ]
        );
        assert!(status(None).iter().all(|s| s.1 == Blocked));

        repo.downgrade_save(&kept.id, 33).expect("downgrade");
        assert_eq!(status(Some(33))[0].1, Compatible);
        let untouched = fs::read(&stuck.save_path).unwrap();
        assert!(repo.downgrade_save(&stuck.id, 33).is_err());
        assert_eq!(fs::read(&stuck.save_path).unwrap(), untouched);

        let backup = repo
            .plan_save_switch(Some(33))
            .pop()
            .and_then(|p| p.backup)
            .unwrap();
        repo.restore_backup(&stuck.id, &backup.id).expect("restore");
        assert!(repo
            .plan_save_switch(Some(33))
            .iter()
            .all(|p| p.status == Compatible));
    }

    #[test]
    fn l05_restore_with_helper_validates_sources_backup_failure_and_persist_rollback() {
        let Some(tool_script) = locate_localplay_profile_tool() else {
            eprintln!("SKIP: launcher_profile_tool.py not found");
            return;
        };
        let dir = TempDir::new().expect("tempdir");
        let saves_root = dir.path().join("Saves");
        let python = PathBuf::from("python");
        let backend_cfg = ProfileBackendConfig {
            canonical_db_path: saves_root.join("AnhDat_Canonical").join("state_v3.sqlite3"),
            saves_root: saves_root.clone(),
            lh_server_path: PathBuf::new(),
            catalog_dir: PathBuf::new(),
            python_exe: python.clone(),
            profile_tool_script: tool_script,
            real_sqlite_enabled: false,
        };
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");
        let p = repo
            .create_profile(CreateProfileRequest {
                display_name: "HelperFixture".into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create profile");
        repo.backend = Some(backend_cfg);

        let source_db = dir.path().join("source.sqlite3");
        let current_db = dir.path().join("current.sqlite3");
        let wrong_schema_db = dir.path().join("wrong_schema.sqlite3");
        seed_synthetic_save_sqlite(&python, &source_db, 3, 2_000_021, "src-uid", "Source");
        seed_synthetic_save_sqlite(&python, &current_db, 3, 2_000_022, "cur-uid", "Current");
        seed_synthetic_save_sqlite(&python, &wrong_schema_db, 2, 2_000_023, "bad-uid", "Bad");

        fs::copy(&source_db, &p.save_path).expect("copy source");
        let valid_bak = repo.backup_profile_save(&p.id).expect("backup source");
        fs::copy(&current_db, &p.save_path).expect("copy current");
        let current_bytes = fs::read(&p.save_path).expect("read current bytes");

        // 1. Reject 0-byte backup.
        let empty_bak = repo.backups_dir().join(format!("{}_empty.sqlite3", p.id));
        fs::write(&empty_bak, b"").expect("write empty");
        assert!(repo
            .restore_backup(&p.id, &format!("{}_empty.sqlite3", p.id))
            .is_err());
        assert_eq!(fs::read(&p.save_path).unwrap(), current_bytes);

        // 2. Reject fake SQLite header.
        let mut fake = vec![0_u8; 4096];
        fake[..16].copy_from_slice(b"SQLite format 3\0");
        fake[16] = 0x10;
        let fake_name = format!("{}_fake.sqlite3", p.id);
        fs::write(repo.backups_dir().join(&fake_name), &fake).expect("write fake");
        assert!(repo.restore_backup(&p.id, &fake_name).is_err());
        assert_eq!(fs::read(&p.save_path).unwrap(), current_bytes);

        // 3. Reject wrong schema_version.
        let ws_name = format!("{}_wrongschema.sqlite3", p.id);
        fs::copy(&wrong_schema_db, repo.backups_dir().join(&ws_name)).expect("copy wrong schema");
        assert!(repo.restore_backup(&p.id, &ws_name).is_err());
        assert_eq!(fs::read(&p.save_path).unwrap(), current_bytes);

        // 4. Reject backup with un-snapshotted WAL sidecar.
        let wal_bak_name = format!("{}_withwal.sqlite3", p.id);
        let wal_bak_path = repo.backups_dir().join(&wal_bak_name);
        fs::copy(&source_db, &wal_bak_path).expect("copy source");
        fs::write(format!("{}-wal", wal_bak_path.display()), b"uncheckpointed").expect("write wal");
        assert!(repo.restore_backup(&p.id, &wal_bak_name).is_err());
        assert_eq!(fs::read(&p.save_path).unwrap(), current_bytes);

        // 5. Reject when pre-restore safety backup fails (corrupt current target).
        let saved_current = fs::read(&p.save_path).unwrap();
        fs::write(&p.save_path, b"not-a-valid-sqlite-target").expect("corrupt target");
        let safety_err = repo
            .restore_backup(&p.id, &valid_bak.id)
            .expect_err("must abort when pre-restore safety backup fails");
        assert_eq!(
            fs::read(&p.save_path).unwrap(),
            b"not-a-valid-sqlite-target"
        );
        assert!(!safety_err.to_string().is_empty());
        fs::write(&p.save_path, &saved_current).expect("restore valid target bytes");

        // 6. Roll back target DB + identity if persisting profiles.json fails.
        let before_profile = repo.get_profile(&p.id).unwrap();
        let profiles_tmp = repo.profiles_path.with_extension("json.tmp");
        fs::create_dir_all(&profiles_tmp).expect("block profiles.json.tmp with directory");
        let persist_err = repo
            .restore_backup(&p.id, &valid_bak.id)
            .expect_err("persist failure must fail restore");
        assert!(
            persist_err.to_string().to_lowercase().contains("access")
                || persist_err.to_string().to_lowercase().contains("denied")
                || persist_err.to_string().to_lowercase().contains("directory")
                || persist_err.to_string().to_lowercase().contains("exist")
                || !persist_err.to_string().is_empty()
        );
        fs::remove_dir_all(&profiles_tmp).expect("unblock profiles.json.tmp");
        assert_eq!(
            fs::read(&p.save_path).unwrap(),
            saved_current,
            "target DB must be rolled back after profiles.json persist failure"
        );
        let after_failed_profile = repo.get_profile(&p.id).unwrap();
        assert_eq!(after_failed_profile.uid, before_profile.uid);
        assert_eq!(after_failed_profile.sdk_uid, before_profile.sdk_uid);

        // 7. Valid restore succeeds and updates profile identity to source DB.
        let restored = repo
            .restore_backup(&p.id, &valid_bak.id)
            .expect("valid restore must succeed");
        assert_eq!(restored.player_label, Some(2_000_021));
        assert_eq!(restored.sdk_uid.as_deref(), Some("src-uid"));
        assert_eq!(restored.schema_version, Some(3));
        assert_eq!(
            fs::read(&restored.save_path).unwrap(),
            fs::read(&valid_bak.file_path).unwrap()
        );
    }

    #[test]
    fn l05_rollback_restore_from_dir_restores_db_and_sidecars_and_preserves_on_lock() {
        let dir = TempDir::new().expect("tempdir");
        let dest = dir.path().join("state_v3.sqlite3");
        let dest_wal = PathBuf::from(format!("{}-wal", dest.display()));
        let rollback_dir = dir.path().join(".restore-rollback-test");
        fs::create_dir_all(&rollback_dir).expect("mkdir rollback");

        // Stage original DB + WAL sidecar in rollback_dir and place newer DB at dest.
        fs::write(&dest, b"NEW_RESTORED_DB").expect("write new db");
        fs::write(rollback_dir.join("state_v3.sqlite3"), b"ORIG_DB").expect("write orig db");
        fs::write(rollback_dir.join("state_v3.sqlite3-wal"), b"ORIG_WAL").expect("write orig wal");

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&dest)
                .expect("lock dest");
            let err = rollback_restore_from_dir(&dest, &rollback_dir)
                .expect_err("locked dest must fail rollback and preserve rollback_dir");
            assert!(!err.is_empty());
            assert!(rollback_dir.join("state_v3.sqlite3").is_file());
            assert!(rollback_dir.join("state_v3.sqlite3-wal").is_file());
            drop(lock);
        }

        rollback_restore_from_dir(&dest, &rollback_dir)
            .expect("rollback must succeed after unlocking");
        assert_eq!(fs::read(&dest).unwrap(), b"ORIG_DB");
        assert_eq!(fs::read(&dest_wal).unwrap(), b"ORIG_WAL");
        assert!(!rollback_dir.exists());
    }

    #[test]
    fn an_emptied_save_is_no_new_profile() {
        let Some(tool_script) = locate_localplay_profile_tool() else {
            eprintln!("SKIP: launcher_profile_tool.py not found");
            return;
        };
        let dir = TempDir::new().expect("tempdir");
        let python = PathBuf::from("python");
        let mut repo = JsonAccountRepository::open(dir.path()).expect("open repo");
        let mut create = |name: &str| {
            repo.create_profile(CreateProfileRequest {
                display_name: name.into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create profile")
        };
        let (new, played) = (create("New"), create("Played"));
        assert!(awaits_first_start(&new));
        let saves_root = dir.path().join("Saves");
        repo.backend = Some(ProfileBackendConfig {
            canonical_db_path: saves_root.join("AnhDat_Canonical").join("state_v3.sqlite3"),
            saves_root,
            lh_server_path: PathBuf::new(),
            catalog_dir: PathBuf::new(),
            python_exe: python.clone(),
            profile_tool_script: tool_script,
            real_sqlite_enabled: false,
        });
        let save = PathBuf::from(&played.save_path);
        fs::remove_file(&save).unwrap();
        seed_synthetic_save_sqlite(&python, &save, 3, 2_000_041, "u", "Nick");
        repo.sync_profile_identity(&played.id, 2_000_041, 30114, "u".into(), 3)
            .unwrap();
        let backup = repo.backup_profile_save(&played.id).expect("backup");

        let wal = PathBuf::from(format!("{}-wal", save.display()));
        fs::write(&save, b"").unwrap();
        fs::write(&wal, b"what is left").unwrap();
        repo.refresh_save_statuses();
        let now = repo.get_profile(&played.id).unwrap();
        assert!(!awaits_first_start(&now));
        assert_eq!(now.save_status, SaveStatus::Missing);
        let status = repo.get_profile(&new.id).unwrap().save_status;
        assert_eq!(status, SaveStatus::Empty);
        for err in [
            repo.inspect_real_save(&save).map(|_| ()),
            repo.backup_profile_save(&played.id).map(|_| ()),
            refuse_emptied(&save),
        ] {
            assert!(err.unwrap_err().to_string().contains("empty (0 bytes)"));
        }
        assert_eq!(fs::read(&wal).unwrap(), b"what is left");
        assert_eq!(fs::metadata(&save).unwrap().len(), 0);

        // A backup takes its place, and what was left is kept.
        repo.restore_backup(&played.id, &backup.id)
            .expect("restore");
        assert!(!wal.exists());
        let label = repo.inspect_real_save(&save).unwrap().player_label;
        assert_eq!(label, 2_000_041);
        let kept: Vec<_> = fs::read_dir(repo.backups_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_dir())
            .collect();
        assert_eq!(kept.len(), 1);
        let left = kept[0].path().join("state.sqlite3-wal");
        assert_eq!(fs::read(left).unwrap(), b"what is left");
        assert_eq!(repo.list_backups(Some(&played.id)).unwrap().len(), 1);
    }
}
