use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::LauncherError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayBehavior {
    MinimizeToTray,
    MinimizeWindow,
    KeepOpen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    Vi,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    DefaultKeyArt,
    GradientFallback,
    CustomImage,
}

fn default_true() -> bool {
    true
}

fn default_localplay_dir() -> String {
    String::new()
}

fn default_catalog_dir() -> String {
    String::new()
}

fn default_broker_port() -> u16 {
    18889
}

fn default_launcher_channel_url() -> String {
    lh_tuf_core::DEFAULT_LAUNCHER_CHANNEL_URL.to_string()
}

fn default_game_channel_url() -> String {
    lh_tuf_core::DEFAULT_GAME_CHANNEL_URL.to_string()
}

fn default_backend_channel_url() -> String {
    lh_tuf_core::DEFAULT_BACKEND_CHANNEL_URL.to_string()
}

fn default_download_concurrency() -> u8 {
    6
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherConfig {
    pub game_dir: String,
    pub backend_binary_path: String,
    /// A server program the player picked. It runs instead of the installed one, which stays where
    /// it is and keeps receiving updates.
    #[serde(default)]
    pub custom_backend_path: Option<String>,
    pub backend_dir: String,
    #[serde(default = "default_localplay_dir")]
    pub localplay_dir: String,
    #[serde(default = "default_catalog_dir")]
    pub catalog_dir: String,
    pub http_port: u16,
    pub tcp_port: u16,
    #[serde(default = "default_broker_port")]
    pub broker_port: u16,
    pub play_behavior: PlayBehavior,
    /// Draws the launcher without animation or graphics card and releases its window while playing.
    #[serde(default)]
    pub low_memory_mode: bool,
    pub language: UiLanguage,
    pub auto_check_backend_updates: bool,
    pub background_mode: BackgroundMode,
    pub custom_background_path: Option<String>,
    pub advanced_mode_enabled: bool,
    pub dry_run_mode: bool,
    pub active_profile_id: Option<String>,
    #[serde(default = "default_true")]
    pub auto_login: bool,
    #[serde(default)]
    pub install_root: Option<String>,
    #[serde(default)]
    pub first_run_completed: bool,
    #[serde(default = "default_launcher_channel_url")]
    pub launcher_channel_url: String,
    #[serde(default = "default_game_channel_url")]
    pub game_channel_url: String,
    #[serde(default = "default_backend_channel_url")]
    pub backend_channel_url: String,
    #[serde(default)]
    pub download_speed_limit_mbps: u32,
    #[serde(default = "default_download_concurrency")]
    pub download_concurrency: u8,
    /// Backend version the player chose to stay on. Updates are not offered while it is set.
    #[serde(default)]
    pub pinned_backend_version: Option<String>,
    /// Game version the player chose to stay on. Checks and repairs then use this version.
    #[serde(default)]
    pub pinned_game_version: Option<String>,
    /// Backend version the player does not want to be asked about again.
    #[serde(default)]
    pub skipped_backend_version: Option<String>,
    /// Local day (`YYYY-MM-DD`) of the last "update before playing?" question.
    #[serde(default)]
    pub last_backend_prompt_day: Option<String>,
    #[cfg(feature = "dev-bypass")]
    #[serde(default)]
    pub dev_disable_sha256: bool,
    #[cfg(feature = "dev-bypass")]
    #[serde(default)]
    pub dev_feedback_api_url: Option<String>,
}

impl LauncherConfig {
    /// The server program the game is played with.
    pub fn active_backend(&self) -> &str {
        self.custom_backend_path
            .as_deref()
            .unwrap_or(&self.backend_binary_path)
    }
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            game_dir: String::new(),
            backend_binary_path: String::new(),
            custom_backend_path: None,
            backend_dir: String::new(),
            localplay_dir: default_localplay_dir(),
            catalog_dir: default_catalog_dir(),
            http_port: 18881,
            tcp_port: 11033,
            broker_port: default_broker_port(),
            play_behavior: PlayBehavior::MinimizeWindow,
            low_memory_mode: false,
            language: UiLanguage::Vi,
            auto_check_backend_updates: true,
            background_mode: BackgroundMode::DefaultKeyArt,
            custom_background_path: None,
            advanced_mode_enabled: false,
            dry_run_mode: false,
            active_profile_id: None,
            auto_login: true,
            install_root: None,
            first_run_completed: false,
            launcher_channel_url: default_launcher_channel_url(),
            game_channel_url: default_game_channel_url(),
            backend_channel_url: default_backend_channel_url(),
            download_speed_limit_mbps: 0,
            download_concurrency: default_download_concurrency(),
            pinned_backend_version: None,
            pinned_game_version: None,
            skipped_backend_version: None,
            last_backend_prompt_day: None,
            #[cfg(feature = "dev-bypass")]
            dev_disable_sha256: false,
            #[cfg(feature = "dev-bypass")]
            dev_feedback_api_url: None,
        }
    }
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

/// Partial update payload for `update_config` so concurrent UI updates to distinct fields
/// never overwrite one another (L07).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherConfigPatch {
    #[serde(default)]
    pub game_dir: Option<String>,
    #[serde(default)]
    pub backend_binary_path: Option<String>,
    #[serde(default)]
    pub backend_dir: Option<String>,
    #[serde(default)]
    pub localplay_dir: Option<String>,
    #[serde(default)]
    pub catalog_dir: Option<String>,
    #[serde(default)]
    pub http_port: Option<u16>,
    #[serde(default)]
    pub tcp_port: Option<u16>,
    #[serde(default)]
    pub broker_port: Option<u16>,
    #[serde(default)]
    pub play_behavior: Option<PlayBehavior>,
    #[serde(default)]
    pub low_memory_mode: Option<bool>,
    #[serde(default)]
    pub language: Option<UiLanguage>,
    #[serde(default)]
    pub auto_check_backend_updates: Option<bool>,
    #[serde(default)]
    pub background_mode: Option<BackgroundMode>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub custom_background_path: Option<Option<String>>,
    #[serde(default)]
    pub advanced_mode_enabled: Option<bool>,
    #[serde(default)]
    pub dry_run_mode: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub active_profile_id: Option<Option<String>>,
    #[serde(default)]
    pub auto_login: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub install_root: Option<Option<String>>,
    #[serde(default)]
    pub first_run_completed: Option<bool>,
    #[serde(default)]
    pub launcher_channel_url: Option<String>,
    #[serde(default)]
    pub game_channel_url: Option<String>,
    #[serde(default)]
    pub backend_channel_url: Option<String>,
    #[serde(default)]
    pub download_speed_limit_mbps: Option<u32>,
    #[serde(default)]
    pub download_concurrency: Option<u8>,
    #[cfg(feature = "dev-bypass")]
    #[serde(default)]
    pub dev_disable_sha256: Option<bool>,
    #[cfg(feature = "dev-bypass")]
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub dev_feedback_api_url: Option<Option<String>>,
}

impl LauncherConfig {
    pub fn apply_patch(&mut self, patch: &LauncherConfigPatch) {
        if let Some(v) = &patch.game_dir {
            self.game_dir = v.clone();
        }
        if let Some(v) = &patch.backend_binary_path {
            self.backend_binary_path = v.clone();
        }
        if let Some(v) = &patch.backend_dir {
            self.backend_dir = v.clone();
        }
        if let Some(v) = &patch.localplay_dir {
            self.localplay_dir = v.clone();
        }
        if let Some(v) = &patch.catalog_dir {
            self.catalog_dir = v.clone();
        }
        if let Some(v) = patch.http_port {
            self.http_port = v;
        }
        if let Some(v) = patch.tcp_port {
            self.tcp_port = v;
        }
        if let Some(v) = patch.broker_port {
            self.broker_port = v;
        }
        if let Some(v) = patch.play_behavior {
            self.play_behavior = v;
        }
        if let Some(v) = patch.low_memory_mode {
            self.low_memory_mode = v;
        }
        if let Some(v) = patch.language {
            self.language = v;
        }
        if let Some(v) = patch.auto_check_backend_updates {
            self.auto_check_backend_updates = v;
        }
        if let Some(v) = patch.background_mode {
            self.background_mode = v;
        }
        if let Some(v) = &patch.custom_background_path {
            self.custom_background_path = v.clone();
        }
        if let Some(v) = patch.advanced_mode_enabled {
            self.advanced_mode_enabled = v;
        }
        if let Some(v) = patch.dry_run_mode {
            self.dry_run_mode = v;
        }
        if let Some(v) = &patch.active_profile_id {
            self.active_profile_id = v.clone();
        }
        if let Some(v) = patch.auto_login {
            self.auto_login = v;
        }
        if let Some(v) = &patch.install_root {
            self.install_root = v.clone();
        }
        if let Some(v) = patch.first_run_completed {
            self.first_run_completed = v;
        }
        if let Some(v) = &patch.launcher_channel_url {
            self.launcher_channel_url = v.clone();
        }
        if let Some(v) = &patch.game_channel_url {
            self.game_channel_url = v.clone();
        }
        if let Some(v) = &patch.backend_channel_url {
            self.backend_channel_url = v.clone();
        }
        if let Some(v) = patch.download_speed_limit_mbps {
            self.download_speed_limit_mbps = v;
        }
        if let Some(v) = patch.download_concurrency {
            self.download_concurrency = v;
        }
        #[cfg(feature = "dev-bypass")]
        if let Some(v) = patch.dev_disable_sha256 {
            self.dev_disable_sha256 = v;
        }
        #[cfg(feature = "dev-bypass")]
        if let Some(v) = &patch.dev_feedback_api_url {
            self.dev_feedback_api_url = v.clone();
        }
    }

    pub fn dev_disable_sha256_requested(&self) -> bool {
        #[cfg(feature = "dev-bypass")]
        {
            self.dev_disable_sha256
        }
        #[cfg(not(feature = "dev-bypass"))]
        {
            false
        }
    }

    /// Resolves the feedback upload endpoint.
    /// Production builds ALWAYS lock strictly to the official HTTPS endpoint so no config
    /// tampering or accidental setting can redirect logs/screenshots to another server.
    pub fn resolve_feedback_api_url(&self) -> String {
        #[cfg(feature = "dev-bypass")]
        {
            if let Some(ref raw) = self.dev_feedback_api_url {
                let trimmed = raw.trim();
                if !trimmed.is_empty() && is_allowed_dev_feedback_url(trimmed) {
                    return trimmed.to_string();
                }
            }
        }
        crate::feedback::DEFAULT_FEEDBACK_API_URL.to_string()
    }
}

#[cfg(feature = "dev-bypass")]
fn is_allowed_dev_feedback_url(url: &str) -> bool {
    url.starts_with("https://")
        || url.starts_with("http://127.0.0.1:")
        || url.starts_with("http://127.0.0.1/")
        || url.starts_with("http://localhost:")
        || url.starts_with("http://localhost/")
}

pub fn validate_ports(http_port: u16, tcp_port: u16) -> Result<(), LauncherError> {
    if http_port < 1024 || tcp_port < 1024 {
        return Err(LauncherError::InvalidPort(
            "HTTP and TCP ports must be >= 1024".to_string(),
        ));
    }
    if http_port == tcp_port {
        return Err(LauncherError::InvalidPort(
            "HTTP port and TCP port must be distinct".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_all_ports(
    http_port: u16,
    tcp_port: u16,
    broker_port: u16,
) -> Result<(), LauncherError> {
    validate_ports(http_port, tcp_port)?;
    if broker_port < 1024 {
        return Err(LauncherError::InvalidPort(
            "Broker port must be >= 1024".to_string(),
        ));
    }
    if broker_port == http_port || broker_port == tcp_port {
        return Err(LauncherError::InvalidPort(
            "Broker port must differ from HTTP and TCP ports".to_string(),
        ));
    }
    Ok(())
}

pub const HARD_BLOCKLIST_PATTERNS: &[&str] = &[
    "preservationvault",
    "coldbackup",
    "validation-reports",
    "client-backup-delta",
    "re_dev",
    "target_bundles",
    "yooasset_index",
    "artifacts\\beta1-",
    "playtest_w2_sandbox",
];

pub fn is_hard_blocklisted_path(path: &Path) -> bool {
    let normalized = path.to_string_lossy().replace('/', "\\").to_lowercase();
    HARD_BLOCKLIST_PATTERNS
        .iter()
        .any(|pat| normalized.contains(pat))
}

pub fn validate_path_string(raw: &str) -> Result<(), LauncherError> {
    if raw.contains('\0') {
        return Err(LauncherError::InvalidPath(
            "Path cannot contain null bytes".to_string(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let p = Path::new(trimmed);
    for comp in p.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(LauncherError::InvalidPath(
                "Path traversal ('..') is not allowed".to_string(),
            ));
        }
    }
    Ok(())
}

pub fn validate_config(cfg: &LauncherConfig) -> Result<(), LauncherError> {
    validate_all_ports(cfg.http_port, cfg.tcp_port, cfg.broker_port)?;
    validate_path_string(&cfg.game_dir)?;
    validate_path_string(&cfg.backend_binary_path)?;
    if let Some(custom) = &cfg.custom_backend_path {
        validate_path_string(custom)?;
    }
    validate_path_string(&cfg.backend_dir)?;
    validate_path_string(&cfg.localplay_dir)?;
    validate_path_string(&cfg.catalog_dir)?;
    if let Some(bg) = &cfg.custom_background_path {
        validate_path_string(bg)?;
    }
    if let Some(root) = &cfg.install_root {
        validate_path_string(root)?;
    }
    #[cfg(feature = "dev-bypass")]
    if let Some(ref raw) = cfg.dev_feedback_api_url {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !is_allowed_dev_feedback_url(trimmed) {
            return Err(LauncherError::InvalidPath(
                "dev_feedback_api_url must use https:// or loopback http://127.0.0.1 / http://localhost".to_string(),
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    config_path: PathBuf,
}

impl ConfigStore {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            config_path: app_data_dir.join("launcher-config.json"),
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn load_or_init(&self) -> Result<LauncherConfig, LauncherError> {
        if !self.config_path.exists() {
            let defaults = LauncherConfig::default();
            self.save(&defaults)?;
            return Ok(defaults);
        }
        let raw = fs::read_to_string(&self.config_path)?;
        let cfg: LauncherConfig = serde_json::from_str(&raw)?;
        validate_config(&cfg)?;
        Ok(cfg)
    }

    pub fn save(&self, cfg: &LauncherConfig) -> Result<(), LauncherError> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::{Mutex, OnceLock};

        static SAVE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

        validate_config(cfg)?;
        let serialized = serde_json::to_string_pretty(cfg)?;
        let _guard = SAVE_LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = self.config_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            "{}.{}.{}.tmp",
            self.config_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("launcher-config.json"),
            std::process::id(),
            seq
        );
        let tmp_path = self.config_path.with_file_name(tmp_name);
        let write_res = (|| -> std::io::Result<()> {
            let mut f = fs::File::create(&tmp_path)?;
            f.write_all(serialized.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        let mut last_err = None;
        for attempt in 0..4_u32 {
            match fs::rename(&tmp_path, &self.config_path) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    last_err = Some(err);
                    if attempt < 3 {
                        std::thread::sleep(std::time::Duration::from_millis(
                            10 * u64::from(attempt + 1),
                        ));
                    }
                }
            }
        }
        let _ = fs::remove_file(&tmp_path);
        Err(last_err
            .unwrap_or_else(|| std::io::Error::other("config rename failed"))
            .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn validates_port_boundaries_and_conflicts() {
        assert!(validate_ports(18881, 11033).is_ok());
        assert!(validate_all_ports(18881, 11033, 18889).is_ok());
        assert!(validate_all_ports(18881, 11033, 18881).is_err());
        assert!(validate_ports(80, 11033).is_err());
        assert!(validate_ports(18881, 443).is_err());
        assert!(validate_ports(11033, 11033).is_err());
    }

    #[test]
    fn rejects_unsafe_path_traversal() {
        assert!(validate_path_string(r"D:\Games\OverField").is_ok());
        assert!(validate_path_string(r"D:\Games\..\Secret").is_err());
        assert!(validate_path_string("bad\0path").is_err());
    }

    #[test]
    fn config_persists_ports_and_auto_login_toggle() {
        let dir = TempDir::new().expect("tempdir");
        let store = ConfigStore::new(dir.path());

        let initial = store.load_or_init().expect("init defaults");
        assert!(initial.auto_login);
        assert!(!initial.dry_run_mode);
        assert_eq!(initial.http_port, 18881);
        assert_eq!(initial.tcp_port, 11033);
        assert_eq!(initial.broker_port, 18889);
        assert_eq!(initial.language, UiLanguage::Vi);

        let mut updated = initial;
        updated.auto_login = false;
        updated.http_port = 19000;
        updated.tcp_port = 12000;
        updated.active_profile_id = Some("local-explorer".into());
        store.save(&updated).expect("save updated config");

        let reloaded = store.load_or_init().expect("reload config");
        assert!(!reloaded.auto_login);
        assert_eq!(reloaded.http_port, 19000);
        assert_eq!(reloaded.tcp_port, 12000);
        assert_eq!(
            reloaded.active_profile_id.as_deref(),
            Some("local-explorer")
        );
    }

    #[test]
    fn l07_concurrent_config_saves_never_collide_on_temp_file() {
        use std::sync::{Arc, Barrier};
        let dir = TempDir::new().expect("tempdir");
        let barrier = Arc::new(Barrier::new(2));
        let mut workers = Vec::new();
        for speed in [1_u32, 100_u32] {
            let b = barrier.clone();
            let s = ConfigStore::new(dir.path());
            workers.push(std::thread::spawn(move || {
                let cfg = LauncherConfig {
                    download_speed_limit_mbps: speed,
                    ..Default::default()
                };
                for _ in 0..40 {
                    b.wait();
                    s.save(&cfg)
                        .expect("concurrent ConfigStore::save must succeed");
                }
            }));
        }
        for w in workers {
            w.join().expect("worker panicked");
        }
        let store = ConfigStore::new(dir.path());
        let loaded = store.load_or_init().expect("config must remain readable");
        assert!(loaded.download_speed_limit_mbps == 1 || loaded.download_speed_limit_mbps == 100);
    }
}
