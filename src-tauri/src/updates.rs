//! What is new on the official server, and which backend version the player wants to run.
//!
//! Everything here only reads the signed channel files. The game never depends on it: without a
//! network connection, or when a signature is wrong, the installed version simply keeps working.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lh_tuf_core::{
    embedded_public_key_bytes, is_version_newer, BackendChannelManifest, Changelog,
    GameBuildManifest, GameChannelManifest,
};
use serde::Serialize;

use crate::accounts::SaveSwitchPlan;
use crate::backend_updater::{
    evaluate_backend_update, fetch_backend_channel, installed_backend_is_intact,
    list_archived_backends, load_backend_installed_state, save_migration_of,
    BackendUpdateCheckResult, BackendUpdateOutcome,
};
use crate::download_engine::{DownloadControl, ProgressFn};
use crate::error::LauncherError;
use crate::game_updater::{
    check_game_release, estimate_download, fetch_game_channel, fetch_game_release,
    load_installed_state, FetchRetryPolicy, GameUpdateCheckResult,
};
use crate::localplay::{is_localplay_ready, is_workspace_localplay};
use crate::orchestrator::{EventSink, LauncherRuntime};
use crate::self_updater::{check_launcher_update, LauncherUpdateInfo};
use crate::settings::LauncherConfig;

/// Opening or reloading the launcher again within this time reuses the last answer.
const CHECK_REUSE: Duration = Duration::from_secs(5 * 60);
/// Earlier backends are not downloaded any more. One already on this PC can still be used.
const OLDEST_BACKEND: &str = "W6.0.0";
/// Published before [`OLDEST_BACKEND`] and taken off the server since, with their release dates.
/// They stay in the list so that a player who looks for one sees that it is gone.
const RETIRED_BACKENDS: [(&str, &str); 3] = [
    ("W5.2.0", "2026-12-26T09:06:24Z"),
    ("W5.1.0", "2026-12-24T10:00:27Z"),
    ("W5.0-BetaTest-1.0", "2026-12-19T10:44:24Z"),
];
/// Longest time pressing Play may wait for the server.
const PLAY_WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct UpdateCache {
    backend: Option<(Instant, String, BackendChannelManifest)>,
    launcher: Option<(Instant, String)>,
}

/// Answer to "is there anything new?". A missing part means it could not be checked.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOverview {
    pub launcher: Option<LauncherUpdateInfo>,
    pub backend: Option<BackendUpdateCheckResult>,
    pub pinned_backend_version: Option<String>,
    /// Changes of the installed backend, shown when nothing newer exists.
    pub installed_changelog: Option<Changelog>,
    pub offline: bool,
    /// Set when the server answered with a file that is not signed by us.
    pub signature_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendUpdatePrompt {
    /// Ask the player about this update before starting. `None` means start right away.
    pub update: Option<BackendUpdateCheckResult>,
    pub signature_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub version: String,
    pub published_at: Option<String>,
    pub changelog: Option<Changelog>,
    pub size: u64,
    pub installed: bool,
    pub latest: bool,
    pub on_disk: bool,
    pub revoked: bool,
    /// Neither on this PC nor on the server any more.
    pub retired: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionList {
    pub pinned: Option<String>,
    /// Path of the server program the player picked, when it is used instead of these.
    pub custom_path: Option<String>,
    pub versions: Vec<VersionInfo>,
    /// Only versions on this PC are listed.
    pub offline: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendSwitchPlan {
    pub version: String,
    pub on_disk: bool,
    pub download_bytes: u64,
    pub saves: Vec<SaveSwitchPlan>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSwitchPlan {
    pub version: String,
    pub file_count: usize,
    pub download_bytes: u64,
}

/// A version the player can switch to, and where it comes from.
pub struct BackendTarget {
    pub manifest: Option<BackendChannelManifest>,
    pub on_disk: bool,
    pub is_latest: bool,
    pub save_migration: Option<i64>,
}

fn backend_ready(cfg: &LauncherConfig) -> bool {
    let binary = Path::new(&cfg.backend_binary_path);
    binary.is_file()
        && is_localplay_ready(&cfg.localplay_dir)
        && installed_backend_is_intact(binary)
}

/// The release a player may download. The newest one always is, whatever its number.
fn downloadable(channel: &BackendChannelManifest, version: &str) -> Option<BackendChannelManifest> {
    if version != channel.version && is_version_newer(version, OLDEST_BACKEND) {
        return None;
    }
    channel.release(version)
}

fn not_offered(version: &str) -> LauncherError {
    LauncherError::Other(format!(
        "Game {version} was withdrawn or is no longer offered"
    ))
}

fn sort_newest_first(versions: &mut [VersionInfo]) {
    versions.sort_by(|a, b| match (a, b) {
        _ if is_version_newer(&a.version, &b.version) => std::cmp::Ordering::Greater,
        _ if is_version_newer(&b.version, &a.version) => std::cmp::Ordering::Less,
        _ => std::cmp::Ordering::Equal,
    });
}

fn today() -> String {
    chrono::Local::now().date_naive().to_string()
}

impl LauncherRuntime {
    /// The verified backend channel, downloaded again when older than `max_age`.
    pub async fn backend_channel(
        &self,
        max_age: Duration,
    ) -> Result<BackendChannelManifest, LauncherError> {
        self.backend_channel_with(max_age, FetchRetryPolicy::default())
            .await
    }

    async fn backend_channel_with(
        &self,
        max_age: Duration,
        policy: FetchRetryPolicy,
    ) -> Result<BackendChannelManifest, LauncherError> {
        let url = self.config.lock().await.backend_channel_url.clone();
        if let Some((at, from, manifest)) = &self.update_cache.lock().await.backend {
            if *from == url && at.elapsed() < max_age {
                return Ok(manifest.clone());
            }
        }
        let pubkey = self.channel_public_key()?;
        let manifest = fetch_backend_channel(&self.http_client, &url, &pubkey, policy).await?;
        self.update_cache.lock().await.backend = Some((Instant::now(), url, manifest.clone()));
        Ok(manifest)
    }

    fn channel_public_key(&self) -> Result<[u8; 32], LauncherError> {
        #[cfg(test)]
        if let Some(key) = tests::TEST_KEY.get() {
            return Ok(*key);
        }
        Ok(embedded_public_key_bytes()?)
    }

    async fn launcher_update(
        &self,
        max_age: Duration,
    ) -> Result<LauncherUpdateInfo, LauncherError> {
        let url = self.config.lock().await.launcher_channel_url.clone();
        if let Some((at, from)) = &self.update_cache.lock().await.launcher {
            if *from == url && at.elapsed() < max_age {
                if let Some(info) = self.cached_launcher_update.lock().await.clone() {
                    return Ok(info);
                }
            }
        }
        let pubkey = self.channel_public_key()?;
        let info =
            check_launcher_update(&self.http_client, &url, env!("CARGO_PKG_VERSION"), &pubkey)
                .await?;
        *self.cached_launcher_update.lock().await = Some(info.clone());
        self.update_cache.lock().await.launcher = Some((Instant::now(), url));
        Ok(info)
    }

    /// Looks for new launcher and backend versions. Never fails: problems are part of the answer.
    pub async fn check_updates(&self, force: bool) -> UpdateOverview {
        let max_age = if force { Duration::ZERO } else { CHECK_REUSE };
        let cfg = self.config.lock().await.clone();
        let binary = Path::new(&cfg.backend_binary_path);
        let mut overview = UpdateOverview {
            pinned_backend_version: cfg.pinned_backend_version.clone(),
            installed_changelog: binary
                .parent()
                .and_then(load_backend_installed_state)
                .and_then(|s| s.changelog),
            ..Default::default()
        };
        let (launcher, channel) =
            tokio::join!(self.launcher_update(max_age), self.backend_channel(max_age));
        let mut note = |err: LauncherError| match err {
            LauncherError::SignatureVerificationFailed(m) => overview.signature_error = Some(m),
            LauncherError::Network(_) => overview.offline = true,
            // Not published yet, expired, or meant for a newer launcher: nothing to offer.
            _ => {}
        };
        let launcher = launcher.map_err(&mut note).ok();
        let backend = channel
            .and_then(|c| evaluate_backend_update(&c, binary, &cfg.localplay_dir))
            .map_err(&mut note)
            .ok();
        overview.launcher = launcher;
        // A developer workspace is managed by hand and is never replaced from here.
        overview.backend = backend.filter(|_| !is_workspace_localplay(&cfg.localplay_dir));
        overview
    }

    /// Decides whether pressing Play should first ask about a new backend: at most once a day,
    /// never for a version the player skipped, and never when the server cannot be reached.
    pub async fn backend_update_prompt(&self) -> BackendUpdatePrompt {
        let none = BackendUpdatePrompt::default();
        let cfg = self.config.lock().await.clone();
        if cfg.dry_run_mode
            || !cfg.auto_check_backend_updates
            || cfg.pinned_backend_version.is_some()
            || cfg.custom_backend_path.is_some()
            || cfg.last_backend_prompt_day.as_deref() == Some(today().as_str())
            || is_workspace_localplay(&cfg.localplay_dir)
            // A missing or damaged backend is downloaded by Play itself without asking.
            || !backend_ready(&cfg)
        {
            return none;
        }
        let once = FetchRetryPolicy {
            max_retries: 0,
            base_backoff_ms: 0,
        };
        let channel =
            tokio::time::timeout(PLAY_WAIT, self.backend_channel_with(CHECK_REUSE, once)).await;
        let channel = match channel {
            Ok(Ok(channel)) => channel,
            Ok(Err(LauncherError::SignatureVerificationFailed(message))) => {
                return BackendUpdatePrompt {
                    update: None,
                    signature_error: Some(message),
                };
            }
            Ok(Err(_)) | Err(_) => return none,
        };
        let binary = Path::new(&cfg.backend_binary_path);
        let Ok(check) = evaluate_backend_update(&channel, binary, &cfg.localplay_dir) else {
            return none;
        };
        if !check.update_available
            || cfg.skipped_backend_version.as_deref() == Some(check.latest_version.as_str())
        {
            return none;
        }
        let mut live = self.config.lock().await;
        live.last_backend_prompt_day = Some(today());
        let _ = self.config_store.save(&live);
        BackendUpdatePrompt {
            update: Some(check),
            signature_error: None,
        }
    }

    pub async fn skip_backend_version(&self, version: String) -> Result<(), LauncherError> {
        let mut cfg = self.config.lock().await;
        cfg.skipped_backend_version = Some(version);
        self.config_store.save(&cfg)
    }

    pub async fn list_backend_versions(&self) -> Result<VersionList, LauncherError> {
        let cfg = self.config.lock().await.clone();
        let channel = match self.backend_channel(CHECK_REUSE).await {
            Ok(channel) => Some(channel),
            Err(err @ LauncherError::SignatureVerificationFailed(_)) => return Err(err),
            Err(_) => None,
        };
        let dir = Path::new(&cfg.backend_binary_path)
            .parent()
            .unwrap_or(Path::new(""));
        let installed = load_backend_installed_state(dir);
        let archived = list_archived_backends(dir);

        let offline = channel.is_none();
        let mut versions: Vec<VersionInfo> = Vec::new();
        if let Some(channel) = &channel {
            let names =
                std::iter::once(&channel.version).chain(channel.history.iter().map(|r| &r.version));
            for release in names.filter_map(|v| downloadable(channel, v)) {
                versions.push(VersionInfo {
                    size: release.size + release.runtime.as_ref().map_or(0, |r| r.size),
                    installed: false,
                    latest: release.version == channel.version,
                    on_disk: false,
                    revoked: channel.is_revoked(&release.version),
                    retired: false,
                    version: release.version,
                    published_at: release.published_at,
                    changelog: release.changelog,
                });
            }
        }
        for (state, is_installed) in installed
            .iter()
            .map(|s| (s, true))
            .chain(archived.iter().map(|s| (s, false)))
        {
            let index = versions
                .iter()
                .position(|v| v.version == state.version)
                .unwrap_or_else(|| {
                    versions.push(VersionInfo {
                        version: state.version.clone(),
                        published_at: state.published_at.clone(),
                        changelog: state.changelog.clone(),
                        size: 0,
                        installed: false,
                        latest: false,
                        on_disk: false,
                        revoked: channel
                            .as_ref()
                            .is_some_and(|c| c.is_revoked(&state.version)),
                        retired: false,
                    });
                    versions.len() - 1
                });
            versions[index].installed |= is_installed;
            versions[index].on_disk = true;
        }
        if channel.is_some_and(|c| !is_version_newer(&c.version, OLDEST_BACKEND)) {
            for (version, published_at) in RETIRED_BACKENDS {
                if versions.iter().all(|v| v.version != version) {
                    versions.push(VersionInfo {
                        version: version.into(),
                        published_at: Some(published_at.into()),
                        changelog: None,
                        size: 0,
                        installed: false,
                        latest: false,
                        on_disk: false,
                        revoked: false,
                        retired: true,
                    });
                }
            }
        }
        sort_newest_first(&mut versions);
        Ok(VersionList {
            pinned: cfg.pinned_backend_version,
            custom_path: cfg.custom_backend_path,
            versions,
            offline,
        })
    }

    /// Finds `version` on this PC or in the signed channel.
    /// Installs what the channel offers now. An older version is accepted only when the installed
    /// one was withdrawn; an old copy of the channel must not take a player back.
    pub async fn update_backend(
        &self,
        sink: Arc<dyn EventSink>,
    ) -> Result<BackendUpdateOutcome, LauncherError> {
        let manifest = self.backend_channel(Duration::ZERO).await?;
        let withdrawn = Path::new(&self.config.lock().await.backend_binary_path)
            .parent()
            .and_then(load_backend_installed_state)
            .is_some_and(|s| {
                manifest.is_revoked(&s.version) && is_version_newer(&manifest.version, &s.version)
            });
        if withdrawn {
            // Saves have to be converted for the older version, which only a switch does.
            return self
                .switch_backend_version(&manifest.version, false, sink)
                .await;
        }
        self.install_backend(&manifest, None, sink).await
    }

    pub async fn resolve_backend_target(
        &self,
        version: &str,
    ) -> Result<BackendTarget, LauncherError> {
        let cfg = self.config.lock().await.clone();
        let channel = match self.backend_channel(CHECK_REUSE).await {
            Ok(channel) => Some(channel),
            Err(err @ LauncherError::SignatureVerificationFailed(_)) => return Err(err),
            Err(_) => None,
        };
        if channel.as_ref().is_some_and(|c| c.is_revoked(version)) {
            return Err(LauncherError::Other(format!(
                "Backend {version} was withdrawn and can no longer be installed"
            )));
        }
        let dir = Path::new(&cfg.backend_binary_path)
            .parent()
            .unwrap_or(Path::new(""));
        let archived = list_archived_backends(dir)
            .into_iter()
            .find(|s| s.version == version);
        let manifest = channel.as_ref().and_then(|c| downloadable(c, version));
        if manifest.is_none() && archived.is_none() {
            return Err(LauncherError::Other(format!(
                "Backend {version} is not on this PC and cannot be downloaded right now"
            )));
        }
        let declared = manifest
            .as_ref()
            .and_then(|m| m.save_migration)
            .or_else(|| archived.as_ref().and_then(|s| s.save_migration));
        let newer_than_installed =
            load_backend_installed_state(dir).is_none_or(|s| is_version_newer(&s.version, version));
        Ok(BackendTarget {
            on_disk: archived.is_some(),
            is_latest: channel.is_some_and(|c| c.version == version),
            // A newer server upgrades every older save, even if its channel does not say so.
            save_migration: save_migration_of(version, declared)
                .or(newer_than_installed.then_some(i64::MAX)),
            manifest,
        })
    }

    async fn game_channel(
        &self,
        cfg: &LauncherConfig,
        policy: FetchRetryPolicy,
    ) -> Result<GameChannelManifest, LauncherError> {
        let pubkey = self.channel_public_key()?;
        fetch_game_channel(&self.http_client, &cfg.game_channel_url, &pubkey, policy).await
    }

    /// Checks the game against `switch_to`, or else against the version the player stays on, or
    /// else against the newest one. A version that was withdrawn no longer holds the player back.
    /// The last value tells whether the checked version is the newest.
    pub async fn check_game(
        &self,
        switch_to: Option<&str>,
        watch: Option<(&DownloadControl, &ProgressFn)>,
    ) -> Result<
        (
            GameUpdateCheckResult,
            GameChannelManifest,
            GameBuildManifest,
            String,
            bool,
        ),
        LauncherError,
    > {
        let cfg = self.config.lock().await.clone();
        let (release, is_newest) = self.game_release(switch_to).await?;
        let (result, release, manifest, sha) = check_game_release(
            &self.http_client,
            release,
            &self.channel_public_key()?,
            Path::new(&cfg.game_dir),
            Path::new(&cfg.catalog_dir),
            watch,
        )
        .await?;
        Ok((result, release, manifest, sha, is_newest))
    }

    /// The version to install: `switch_to`, the one the player stays on, or the newest. Also
    /// tells whether it is the newest.
    pub async fn game_release(
        &self,
        switch_to: Option<&str>,
    ) -> Result<(GameChannelManifest, bool), LauncherError> {
        let cfg = self.config.lock().await.clone();
        let channel = self.game_channel(&cfg, FetchRetryPolicy::default()).await?;
        let newest = channel.version.clone();
        let installed = load_installed_state(Path::new(&cfg.game_dir)).map(|s| s.version);
        if let Some(installed) = installed.filter(|v| {
            switch_to.is_none() && is_version_newer(&newest, v) && !channel.is_revoked(v)
        }) {
            // An old copy of the channel, for example from a cache.
            return Err(LauncherError::SchemaInvalid(format!(
                "Downgrade rejected: the channel offers game '{newest}', older than installed '{installed}'"
            )));
        }
        let release = match switch_to {
            Some(version) => channel
                .release(version)
                .ok_or_else(|| not_offered(version))?,
            None => cfg
                .pinned_game_version
                .as_deref()
                .and_then(|version| channel.release(version))
                .unwrap_or(channel),
        };
        let is_newest = release.version == newest;
        Ok((release, is_newest))
    }

    pub async fn list_game_versions(&self) -> Result<VersionList, LauncherError> {
        let cfg = self.config.lock().await.clone();
        let once = FetchRetryPolicy {
            max_retries: 1,
            base_backoff_ms: 250,
        };
        let channel = match self.game_channel(&cfg, once).await {
            Ok(channel) => Some(channel),
            Err(err @ LauncherError::SignatureVerificationFailed(_)) => return Err(err),
            Err(_) => None,
        };
        let installed = load_installed_state(Path::new(&cfg.game_dir)).map(|s| s.version);
        let info = |version: &str, published_at: Option<&String>, changelog: Option<&Changelog>| {
            let is_installed = installed.as_deref() == Some(version);
            VersionInfo {
                version: version.to_string(),
                published_at: published_at.cloned(),
                changelog: changelog.cloned(),
                size: 0,
                installed: is_installed,
                latest: channel.as_ref().is_some_and(|c| c.version == version),
                on_disk: is_installed,
                revoked: channel.as_ref().is_some_and(|c| c.is_revoked(version)),
                retired: false,
            }
        };
        let mut versions: Vec<VersionInfo> = Vec::new();
        if let Some(c) = &channel {
            versions.push(info(
                &c.version,
                Some(&c.published_at),
                c.changelog.as_ref(),
            ));
            versions.extend(
                c.history
                    .iter()
                    .map(|r| info(&r.version, Some(&r.published_at), r.changelog.as_ref())),
            );
        }
        if let Some(version) = &installed {
            if versions.iter().all(|v| v.version != *version) {
                versions.push(info(version, None, None));
            }
        }
        sort_newest_first(&mut versions);
        Ok(VersionList {
            pinned: cfg.pinned_game_version.clone(),
            custom_path: None,
            offline: channel.is_none(),
            versions,
        })
    }

    /// How much moving the game to `version` would download, without changing anything.
    pub async fn plan_game_switch(&self, version: &str) -> Result<GameSwitchPlan, LauncherError> {
        let cfg = self.config.lock().await.clone();
        let channel = self.game_channel(&cfg, FetchRetryPolicy::default()).await?;
        let release = channel
            .release(version)
            .ok_or_else(|| not_offered(version))?;
        let pubkey = self.channel_public_key()?;
        let (manifest, _) = fetch_game_release(&self.http_client, &release, &pubkey).await?;
        let (file_count, download_bytes) = estimate_download(
            &manifest,
            Path::new(&cfg.game_dir),
            Path::new(&cfg.catalog_dir),
        );
        Ok(GameSwitchPlan {
            version: version.to_string(),
            file_count,
            download_bytes,
        })
    }

    /// Remembers the version the player stays on. The newest one is followed instead of kept.
    pub async fn game_version_applied(
        &self,
        version: &str,
        is_newest: bool,
        switched: bool,
    ) -> Result<(), LauncherError> {
        let mut cfg = self.config.lock().await;
        let pin = (!is_newest && (switched || cfg.pinned_game_version.is_some()))
            .then(|| version.to_string());
        if cfg.pinned_game_version != pin {
            cfg.pinned_game_version = pin;
            self.config_store.save(&cfg)?;
        }
        Ok(())
    }

    /// What switching to `version` would do, without changing anything.
    pub async fn plan_backend_switch(
        &self,
        version: &str,
    ) -> Result<BackendSwitchPlan, LauncherError> {
        let target = self.resolve_backend_target(version).await?;
        let saves = self
            .accounts
            .lock()
            .await
            .plan_save_switch(target.save_migration);
        Ok(BackendSwitchPlan {
            version: version.to_string(),
            on_disk: target.on_disk,
            download_bytes: target
                .manifest
                .filter(|_| !target.on_disk)
                .map_or(0, |m| m.size + m.runtime.map_or(0, |r| r.size)),
            saves,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use crate::download_engine::{BandwidthLimiter, DownloadControl, DownloadOptions};
    use ed25519_dalek::SigningKey;
    use lh_tuf_core::{
        compute_bytes_sha256, sign_bytes, BackendRelease, BackendRuntimePackage, GameRelease,
        ManifestComponent, ManifestFileEntry,
    };
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::accounts::{AccountRepository, JsonAccountRepository};
    use crate::game_updater::{apply_game_manifest_update, CompareMode};
    use crate::orchestrator::EventSink;
    use crate::settings::ConfigStore;
    use crate::state::{
        LauncherState, LauncherStateMachine, LogLinePayload, ProgressPayload, StateChangedPayload,
    };

    pub static TEST_KEY: OnceLock<[u8; 32]> = OnceLock::new();

    struct Quiet;
    impl EventSink for Quiet {
        fn emit_state(&self, _: &StateChangedPayload) {}
        fn emit_progress(&self, _: &ProgressPayload) {}
        fn emit_log(&self, _: &LogLinePayload) {}
    }

    type Routes = Arc<Mutex<HashMap<String, Vec<u8>>>>;

    struct Server {
        base: String,
        routes: Routes,
        hang: Arc<AtomicBool>,
        key: SigningKey,
    }

    impl Server {
        async fn start() -> Self {
            let key = SigningKey::from_bytes(&[7; 32]);
            let _ = TEST_KEY.set(key.verifying_key().to_bytes());
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let routes = Routes::default();
            let hang = Arc::new(AtomicBool::new(false));
            let (serve, stuck) = (routes.clone(), hang.clone());
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let (serve, stuck) = (serve.clone(), stuck.clone());
                    tokio::spawn(async move {
                        let mut buf = vec![0; 4096];
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if stuck.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_secs(60)).await;
                        }
                        let text = String::from_utf8_lossy(&buf[..n]).to_string();
                        let path = text.split_whitespace().nth(1).unwrap_or("/");
                        let path = path.split('?').next().unwrap_or("/");
                        let body = serve.lock().unwrap().get(path).cloned();
                        let (status, body) = match body {
                            Some(body) => ("200 OK", body),
                            None => ("404 Not Found", Vec::new()),
                        };
                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(&body).await;
                    });
                }
            });
            Self {
                base,
                routes,
                hang,
                key,
            }
        }

        fn put(&self, path: &str, body: Vec<u8>) {
            self.routes.lock().unwrap().insert(path.into(), body);
        }

        fn put_signed<T: Serialize>(&self, path: &str, value: &T) {
            let body = serde_json::to_vec(value).unwrap();
            let sig: String = sign_bytes(&self.key, &body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            self.put(path, body);
            self.put(&format!("{path}.sig"), sig.into_bytes());
        }

        fn publish(&self, manifest: &BackendChannelManifest) {
            self.put_signed("/backend.json", manifest);
        }

        /// Publishes one game version and returns its entry in the channel.
        fn game(&self, version: &str, files: &[(&str, &str)]) -> GameRelease {
            let base_url = format!("{}/{version}", self.base);
            let files = files
                .iter()
                .map(|(path, text)| {
                    self.put(&format!("/{version}/{path}"), text.as_bytes().to_vec());
                    ManifestFileEntry {
                        path: path.to_string(),
                        size: text.len() as u64,
                        sha256: compute_bytes_sha256(text.as_bytes()),
                        component: ManifestComponent::Client,
                        url: None,
                        remote_path: None,
                    }
                })
                .collect();
            self.put_signed(
                &format!("/{version}/manifest.json"),
                &GameBuildManifest {
                    schema_version: 1,
                    version: version.into(),
                    published_at: "2026-12-19T00:00:00Z".into(),
                    base_url: base_url.clone(),
                    fallback_base_urls: vec![],
                    files,
                },
            );
            GameRelease {
                version: version.into(),
                published_at: "2026-12-19T00:00:00Z".into(),
                release_sequence: None,
                min_launcher_version: None,
                manifest_url: format!("{base_url}/manifest.json"),
                fallback_base_urls: vec![],
                changelog: None,
            }
        }

        fn publish_game(&self, newest: &GameRelease, history: &[&GameRelease], revoked: &[&str]) {
            self.put_signed(
                "/game.json",
                &GameChannelManifest {
                    schema_version: 1,
                    channel: "stable".into(),
                    version: newest.version.clone(),
                    published_at: newest.published_at.clone(),
                    release_sequence: None,
                    expires_at: None,
                    release_notes: None,
                    manifest_url: newest.manifest_url.clone(),
                    fallback_base_urls: vec![],
                    min_launcher_version: None,
                    changelog: None,
                    history: history.iter().map(|r| (*r).clone()).collect(),
                    revoked_versions: revoked.iter().map(|v| v.to_string()).collect(),
                },
            );
        }

        /// Publishes the files of one backend release and returns its manifest.
        fn release(&self, version: &str, sequence: u64, migration: i64) -> BackendChannelManifest {
            let server = format!("SERVER {version}").into_bytes();
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let mut unpacked_size = 0;
            for name in [
                "runtime/python.exe",
                "broker/lhcore_guest_backend.py",
                "broker/observe_dispatch.py",
                "broker/launcher_profile_tool.py",
                "control_plane/overfield_control/dispatch_service.py",
                "dispatch/cn-resource-index.json",
            ] {
                let data = format!("{name} {version}");
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(data.as_bytes()).unwrap();
                unpacked_size += data.len() as u64;
            }
            let zip = zip.finish().unwrap().into_inner();
            let (exe_url, zip_url) = (format!("/{version}/s.exe"), format!("/{version}/r.zip"));
            self.put(&exe_url, server.clone());
            self.put(&zip_url, zip.clone());
            BackendChannelManifest {
                schema_version: 1,
                version: version.into(),
                release_sequence: Some(sequence),
                filename: "lh-server.exe".into(),
                size: server.len() as u64,
                sha256: compute_bytes_sha256(&server),
                urls: vec![format!("{}{exe_url}", self.base)],
                runtime: Some(BackendRuntimePackage {
                    filename: "r.zip".into(),
                    size: zip.len() as u64,
                    sha256: compute_bytes_sha256(&zip),
                    urls: vec![format!("{}{zip_url}", self.base)],
                    unpacked_size,
                }),
                save_migration: Some(migration),
                changelog: Some(Changelog {
                    vi: vec![format!("Sửa lỗi {version}")],
                    en: vec![format!("Fixes {version}")],
                }),
                ..Default::default()
            }
        }
    }

    fn with_history(
        mut latest: BackendChannelManifest,
        old: &[&BackendChannelManifest],
    ) -> BackendChannelManifest {
        latest.history = old
            .iter()
            .map(|m| BackendRelease {
                version: m.version.clone(),
                release_sequence: m.release_sequence,
                filename: m.filename.clone(),
                size: m.size,
                sha256: m.sha256.clone(),
                urls: m.urls.clone(),
                runtime: m.runtime.clone(),
                save_migration: m.save_migration,
                ..Default::default()
            })
            .collect();
        latest
    }

    fn launcher(dir: &Path, channel: &str) -> LauncherRuntime {
        let store = ConfigStore::new(dir);
        let mut cfg = store.load_or_init().unwrap();
        cfg.dry_run_mode = false;
        cfg.install_root = Some(dir.join("Game").to_string_lossy().into_owned());
        cfg.backend_dir = String::new();
        cfg.backend_binary_path = String::new();
        cfg.localplay_dir = String::new();
        cfg.backend_channel_url = channel.into();
        cfg.launcher_channel_url = format!("{channel}.launcher");
        store.save(&cfg).unwrap();
        let accounts = JsonAccountRepository::open(dir).unwrap();
        LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            store,
            cfg,
            accounts,
        )
    }

    async fn installed(rt: &LauncherRuntime) -> (String, String) {
        let path = rt.config.lock().await.backend_binary_path.clone();
        let state = load_backend_installed_state(Path::new(&path).parent().unwrap()).unwrap();
        (state.version, fs::read_to_string(path).unwrap())
    }

    async fn forget_cache(rt: &LauncherRuntime) {
        *rt.update_cache.lock().await = UpdateCache::default();
    }

    async fn ask_again(rt: &LauncherRuntime) {
        rt.config.lock().await.last_backend_prompt_day = None;
        forget_cache(rt).await;
    }

    /// What the update and switch commands do, without their window events.
    async fn apply_game(rt: &LauncherRuntime, switch_to: Option<&str>) -> String {
        let (_, channel, manifest, sha, is_newest) = rt.check_game(switch_to, None).await.unwrap();
        let cfg = rt.config.lock().await.clone();
        apply_game_manifest_update(
            &rt.http_client,
            &manifest,
            &sha,
            &channel.fallback_base_urls,
            Path::new(&cfg.game_dir),
            Path::new(&cfg.catalog_dir),
            CompareMode::FastSizeAndExists,
            false,
            DownloadOptions {
                concurrency: 2,
                max_retries: 0,
                base_backoff_ms: 1,
                verify_sha256: true,
            },
            &BandwidthLimiter::new(0),
            &DownloadControl::default(),
            Arc::new(|_| {}),
            None,
        )
        .await
        .unwrap();
        rt.game_version_applied(&manifest.version, is_newest, switch_to.is_some())
            .await
            .unwrap();
        manifest.version
    }

    #[tokio::test]
    async fn going_back_to_an_older_game_keeps_mods_and_stays_there() {
        let srv = Server::start().await;
        let v1 = srv.game("W7.0", &[("same.dat", "SAME"), ("game.dll", "ONE")]);
        let v2_files = [
            ("same.dat", "SAME"),
            ("game.dll", "TWO"),
            ("new/extra.dll", "EXTRA"),
            ("new/edited.ini", "DEFAULT"),
        ];
        let v2 = srv.game("W7.1", &v2_files);
        srv.publish_game(&v2, &[&v1], &[]);
        let tmp = TempDir::new().unwrap();
        let rt = launcher(tmp.path(), &format!("{}/backend.json", srv.base));
        let game = tmp.path().join("OverField");
        {
            let mut cfg = rt.config.lock().await;
            cfg.game_channel_url = format!("{}/game.json", srv.base);
            cfg.game_dir = game.to_string_lossy().into_owned();
            cfg.catalog_dir = game.join("catalog").to_string_lossy().into_owned();
        }
        assert_eq!(apply_game(&rt, None).await, "W7.1");
        fs::write(game.join("new/mod.dll"), "MOD").unwrap();
        fs::write(game.join("new/edited.ini"), "MINE").unwrap();

        let list = rt.list_game_versions().await.unwrap();
        let names: Vec<_> = list
            .versions
            .iter()
            .map(|v| (v.version.as_str(), v.installed, v.latest))
            .collect();
        assert_eq!(names, [("W7.1", true, true), ("W7.0", false, false)]);
        let plan = rt.plan_game_switch("W7.0").await.unwrap();
        assert_eq!((plan.file_count, plan.download_bytes), (1, 3));

        assert_eq!(apply_game(&rt, Some("W7.0")).await, "W7.0");
        assert_eq!(fs::read_to_string(game.join("game.dll")).unwrap(), "ONE");
        assert!(!game.join("new/extra.dll").exists(), "leftover of W7.1");
        assert_eq!(fs::read_to_string(game.join("new/mod.dll")).unwrap(), "MOD");
        assert_eq!(
            fs::read_to_string(game.join("new/edited.ini")).unwrap(),
            "MINE"
        );

        // Checks and repairs now stay on the chosen version.
        let pinned = |rt: &LauncherRuntime| rt.config_store.load_or_init().unwrap();
        assert_eq!(pinned(&rt).pinned_game_version.as_deref(), Some("W7.0"));
        assert!(!rt.check_game(None, None).await.unwrap().0.update_available);
        fs::write(game.join("game.dll"), "BROKEN").unwrap();
        assert_eq!(apply_game(&rt, None).await, "W7.0");
        assert_eq!(fs::read_to_string(game.join("game.dll")).unwrap(), "ONE");

        // An old copy of the channel cannot take the player back, a withdrawal can.
        assert_eq!(apply_game(&rt, Some("W7.1")).await, "W7.1");
        srv.publish_game(&v1, &[], &[]);
        assert!(rt.check_game(None, None).await.is_err());
        srv.publish_game(&v1, &[], &["W7.1"]);
        assert!(rt.check_game(None, None).await.unwrap().0.update_available);
        srv.publish_game(&v2, &[&v1], &[]);
        assert_eq!(apply_game(&rt, Some("W7.0")).await, "W7.0");

        // Without the server the installed version is still listed.
        srv.hang.store(true, Ordering::SeqCst);
        rt.config.lock().await.game_channel_url = "http://127.0.0.1:1/game.json".into();
        let offline = rt.list_game_versions().await.unwrap();
        assert!(offline.offline && offline.versions.len() == 1);
        srv.hang.store(false, Ordering::SeqCst);
        rt.config.lock().await.game_channel_url = format!("{}/game.json", srv.base);

        // A withdrawn version cannot be picked and no longer holds the player back.
        srv.publish_game(&v2, &[], &["W7.0"]);
        assert!(rt.check_game(Some("W7.0"), None).await.is_err());
        assert!(rt.plan_game_switch("W7.0").await.is_err());
        assert_eq!(apply_game(&rt, None).await, "W7.1");
        assert_eq!(pinned(&rt).pinned_game_version, None);
        assert!(game.join("new/extra.dll").is_file());
    }

    #[tokio::test]
    async fn play_asks_once_a_day_and_never_depends_on_the_server() {
        let srv = Server::start().await;
        let (v1, v2) = (srv.release("W7.0", 1, 33), srv.release("W7.1", 2, 35));
        srv.publish(&v1);
        let tmp = TempDir::new().unwrap();
        let rt = launcher(tmp.path(), &format!("{}/backend.json", srv.base));

        // Nothing installed yet: Play downloads by itself, so there is nothing to ask.
        assert!(rt.backend_update_prompt().await.update.is_none());
        rt.install_backend(&v1, None, Arc::new(Quiet))
            .await
            .unwrap();
        assert!(rt.backend_update_prompt().await.update.is_none());

        srv.publish(&v2);
        assert!(
            rt.check_updates(false)
                .await
                .backend
                .is_some_and(|b| !b.update_available),
            "a recent answer is reused"
        );
        let news = rt.check_updates(true).await;
        assert!(!news.offline && news.signature_error.is_none());
        assert!(news.backend.unwrap().update_available);

        let asked = rt.backend_update_prompt().await.update.unwrap();
        assert_eq!(asked.latest_version, "W7.1");
        assert_eq!(asked.changelog, v2.changelog);
        assert!(
            rt.backend_update_prompt().await.update.is_none(),
            "same day"
        );
        let saved = rt.config_store.load_or_init().unwrap();
        assert_eq!(saved.last_backend_prompt_day, Some(today()));

        rt.skip_backend_version("W7.1".into()).await.unwrap();
        ask_again(&rt).await;
        assert!(rt.backend_update_prompt().await.update.is_none(), "skipped");
        rt.config.lock().await.skipped_backend_version = Some("W7.0".into());
        assert!(rt.backend_update_prompt().await.update.is_some());

        // A wrong signature rejects the update with a warning and keeps the installed version.
        ask_again(&rt).await;
        srv.put("/backend.json.sig", "00".repeat(64).into_bytes());
        let prompt = rt.backend_update_prompt().await;
        assert!(prompt.update.is_none() && prompt.signature_error.is_some());
        assert!(rt.check_updates(true).await.signature_error.is_some());
        assert!(rt.list_backend_versions().await.is_err());
        assert_eq!(installed(&rt).await.0, "W7.0");

        // A server that never answers costs Play about three seconds.
        srv.hang.store(true, Ordering::SeqCst);
        let started = Instant::now();
        let prompt = rt.backend_update_prompt().await;
        assert!(prompt.update.is_none() && prompt.signature_error.is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn a_hand_picked_backend_runs_beside_the_installed_one() {
        let srv = Server::start().await;
        let (v1, v2) = (srv.release("W7.0", 1, 33), srv.release("W7.1", 2, 35));
        srv.publish(&v1);
        let tmp = TempDir::new().unwrap();
        let rt = launcher(tmp.path(), &format!("{}/backend.json", srv.base));
        let sink: Arc<dyn EventSink> = Arc::new(Quiet);
        rt.install_backend(&v1, None, sink.clone()).await.unwrap();
        let official = rt.config.lock().await.backend_binary_path.clone();

        // Only a file that looks like the server is accepted.
        let own = tmp.path().join("my build").join("lh-server-own.exe");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, b"MZ some other program").unwrap();
        let own = own.to_string_lossy().into_owned();
        let pick = |path: Option<String>| rt.select_backend_file(path, sink.clone());
        assert!(pick(Some(own.clone())).await.is_err());
        assert!(pick(Some(format!("{own}.missing.exe"))).await.is_err());
        assert_eq!(rt.config.lock().await.active_backend(), official);
        assert!(rt.active_download.lock().await.is_none());

        fs::write(&own, b"MZ .. init-account-slot ..").unwrap();
        let cfg = pick(Some(own.clone())).await.unwrap();
        assert_eq!(cfg.active_backend(), own);
        assert_eq!(cfg.backend_binary_path, official, "the installed one stays");
        assert_eq!(rt.config_store.load_or_init().unwrap(), cfg);
        let list = rt.list_backend_versions().await.unwrap();
        assert_eq!(list.custom_path.as_deref(), Some(own.as_str()));
        assert!(list.versions.iter().any(|v| v.installed));
        let files =
            crate::orchestrator::scan_backend_binaries(&cfg.backend_dir, cfg.active_backend());
        let files = files.unwrap();
        assert_eq!(files.iter().filter(|f| f.is_selected).count(), 1);
        assert!(files[0].is_selected && files.len() == 2);

        // Play does not offer to replace it, but the player can go back or take an update.
        srv.publish(&v2);
        forget_cache(&rt).await;
        assert!(rt.backend_update_prompt().await.update.is_none());
        let back = pick(None).await.unwrap();
        assert_eq!(back.active_backend(), official);
        pick(Some(own)).await.unwrap();
        rt.update_backend(sink.clone()).await.unwrap();
        assert_eq!(rt.config.lock().await.custom_backend_path, None);
        assert_eq!(installed(&rt).await.0, "W7.1");
    }

    #[tokio::test]
    async fn backends_before_the_renewed_core_are_not_downloaded() {
        let srv = Server::start().await;
        let (old, older, new) = (
            srv.release("W5.2.0", 2, 35),
            srv.release("W5.1.1", 1, 35),
            srv.release("W6.0.0", 3, 35),
        );
        let tmp = TempDir::new().unwrap();
        let rt = launcher(tmp.path(), &format!("{}/backend.json", srv.base));
        let sink: Arc<dyn EventSink> = Arc::new(Quiet);
        let listed = |list: VersionList| -> Vec<String> {
            list.versions.into_iter().map(|v| v.version).collect()
        };

        // Until the new one is out, the newest release still installs on a new PC.
        srv.publish(&with_history(old.clone(), &[&older]));
        assert_eq!(
            listed(rt.list_backend_versions().await.unwrap()),
            ["W5.2.0"]
        );
        rt.update_backend(sink.clone()).await.unwrap();
        assert_eq!(installed(&rt).await.0, "W5.2.0");

        srv.publish(&with_history(new, &[&old, &older]));
        forget_cache(&rt).await;
        assert!(rt.plan_backend_switch("W5.1.1").await.is_err());
        rt.update_backend(sink.clone()).await.unwrap();
        assert_eq!(installed(&rt).await.0, "W6.0.0");

        // The one this PC already had is still there, the other cannot be fetched.
        let list = rt.list_backend_versions().await.unwrap();
        let flags: Vec<_> = list
            .versions
            .iter()
            .map(|v| (v.version.as_str(), v.on_disk, v.retired))
            .collect();
        assert_eq!(
            flags,
            [
                ("W6.0.0", true, false),
                ("W5.2.0", true, false),
                ("W5.1.0", false, true),
                ("W5.0-BetaTest-1.0", false, true),
            ]
        );
        assert!(rt.plan_backend_switch("W5.1.0").await.is_err());
        assert!(rt.plan_backend_switch("W5.2.0").await.unwrap().on_disk);
        assert!(rt.plan_backend_switch("W5.1.1").await.is_err());
    }

    #[tokio::test]
    async fn switching_versions_keeps_one_spare_and_remembers_the_choice() {
        let srv = Server::start().await;
        let (v1, v2, v3) = (
            srv.release("W7.0", 1, 33),
            srv.release("W7.1", 2, 35),
            srv.release("W7.2", 3, 35),
        );
        srv.publish(&with_history(v2.clone(), &[&v1]));
        let tmp = TempDir::new().unwrap();
        let rt = launcher(tmp.path(), &format!("{}/backend.json", srv.base));
        let sink: Arc<dyn EventSink> = Arc::new(Quiet);
        rt.install_backend(&v1, None, sink.clone()).await.unwrap();
        rt.install_backend(&v2, None, sink.clone()).await.unwrap();
        assert!(
            rt.install_backend(&v1, None, sink.clone()).await.is_err(),
            "the channel cannot push an older release"
        );

        // Nor can "update now" when the server answers with an old copy of the channel.
        srv.publish(&v1);
        assert!(rt.update_backend(sink.clone()).await.is_err());
        assert_eq!(installed(&rt).await.0, "W7.1");
        srv.publish(&with_history(v2.clone(), &[&v1]));

        // Back to the version kept on this PC, with no server at all.
        let online = std::mem::take(&mut *srv.routes.lock().unwrap());
        forget_cache(&rt).await;
        let list = rt.list_backend_versions().await.unwrap();
        assert!(list.offline && list.versions.iter().all(|v| v.on_disk));
        assert!(rt.plan_backend_switch("W7.0").await.unwrap().on_disk);
        rt.switch_backend_version("W7.0", false, sink.clone())
            .await
            .unwrap();
        assert_eq!(installed(&rt).await, ("W7.0".into(), "SERVER W7.0".into()));
        let dir = tmp.path().join("Game").join("Backend");
        assert_eq!(
            fs::read_to_string(dir.join("broker/observe_dispatch.py")).unwrap(),
            "broker/observe_dispatch.py W7.0"
        );

        // The player chose this version, so nothing offers the newer one before Play.
        *srv.routes.lock().unwrap() = online;
        forget_cache(&rt).await;
        assert!(rt.backend_update_prompt().await.update.is_none());
        let list = rt.list_backend_versions().await.unwrap();
        assert_eq!(list.pinned.as_deref(), Some("W7.0"));
        let flags: Vec<_> = list
            .versions
            .iter()
            .filter(|v| !v.retired)
            .map(|v| (v.version.as_str(), v.installed, v.latest, v.on_disk))
            .collect();
        assert_eq!(
            flags,
            [("W7.1", false, true, true), ("W7.0", true, false, true)]
        );

        // Following the latest version again ends the pin, and later updates still install.
        rt.switch_backend_version("W7.1", false, sink.clone())
            .await
            .unwrap();
        assert_eq!(rt.config.lock().await.pinned_backend_version, None);
        srv.publish(&with_history(v3.clone(), &[&v2, &v1]));
        forget_cache(&rt).await;
        rt.install_backend(&v3, None, sink.clone()).await.unwrap();
        assert_eq!(installed(&rt).await.0, "W7.2");
        let spare: Vec<_> = list_archived_backends(&dir)
            .into_iter()
            .map(|s| s.version)
            .collect();
        assert_eq!(spare, ["W7.1"]);

        // W7.0 is no longer on this PC, so it is downloaded.
        assert!(rt.plan_backend_switch("W7.0").await.unwrap().download_bytes > 0);
        rt.switch_backend_version("W7.0", false, sink.clone())
            .await
            .unwrap();
        assert_eq!(installed(&rt).await.1, "SERVER W7.0");
        assert_eq!(
            rt.config.lock().await.pinned_backend_version.as_deref(),
            Some("W7.0")
        );

        // The uninstaller's list covers the spare copy.
        let owned = fs::read_to_string(dir.join(lh_tuf_core::ownership::OWNERSHIP_FILE)).unwrap();
        assert!(owned.contains(".lh-versions/W7.2/lh-server.exe"));
        assert!(!owned.contains(".lh-versions/W7.1/"));

        // A withdrawn release cannot be chosen, and one that is installed may go back.
        let mut recalled = with_history(v2.clone(), &[&v1]);
        recalled.revoked_versions = vec!["W7.2".into()];
        srv.publish(&recalled);
        forget_cache(&rt).await;
        assert!(rt.plan_backend_switch("W7.2").await.is_err());
        assert!(rt
            .switch_backend_version("W7.2", true, sink.clone())
            .await
            .is_err());
        restore_for_test(&rt, &dir).await;
        let news = rt.check_updates(true).await.backend.unwrap();
        assert!(news.installed_revoked && news.update_available);
        rt.update_backend(sink).await.unwrap();
        assert_eq!(installed(&rt).await.0, "W7.1");
    }

    async fn restore_for_test(rt: &LauncherRuntime, dir: &Path) {
        crate::backend_updater::restore_archived_backend(dir, "W7.2", false).unwrap();
        rt.config.lock().await.pinned_backend_version = None;
        assert_eq!(installed(rt).await.0, "W7.2");
    }

    #[tokio::test]
    async fn no_update_without_a_backup_and_no_silent_loss_of_a_save() {
        let srv = Server::start().await;
        let (v1, v2) = (srv.release("W7.0", 1, 33), srv.release("W7.1", 2, 35));
        srv.publish(&with_history(v2.clone(), &[&v1]));
        let tmp = TempDir::new().unwrap();
        let rt = launcher(tmp.path(), &format!("{}/backend.json", srv.base));
        let sink: Arc<dyn EventSink> = Arc::new(Quiet);
        let catalog = tmp.path().join("catalog");
        fs::create_dir(&catalog).unwrap();
        rt.config.lock().await.catalog_dir = catalog.to_string_lossy().into_owned();
        rt.install_backend(&v1, None, sink.clone()).await.unwrap();

        // The fake Python in this backend cannot run, so no save can be backed up or read.
        let save = {
            let mut accounts = rt.accounts.lock().await;
            let backend = accounts.backend_config().cloned();
            accounts.add_test_profile("Player", b"SQLite format 3\0player data");
            assert!(backend.is_some());
            accounts.list_profiles().unwrap()[0].save_path.clone()
        };
        let before = fs::read(&save).unwrap();
        assert!(rt.install_backend(&v2, None, sink.clone()).await.is_err());
        assert_eq!(installed(&rt).await.0, "W7.0");
        assert!(rt.active_download.lock().await.is_none());

        let plan = rt.plan_backend_switch("W7.1").await.unwrap();
        assert_eq!(
            plan.saves[0].status,
            crate::accounts::SaveSwitchStatus::Blocked
        );
        for accept in [false, true] {
            assert!(rt
                .switch_backend_version("W7.1", accept, sink.clone())
                .await
                .is_err());
        }
        assert_eq!(installed(&rt).await.0, "W7.0");
        assert_eq!(fs::read(&save).unwrap(), before);

        // A damaged backend is still repaired, or the game could never start again.
        fs::write(&rt.config.lock().await.backend_binary_path, b"broken").unwrap();
        rt.install_backend(&v2, None, sink).await.unwrap();
        assert_eq!(installed(&rt).await.0, "W7.1");
        assert_eq!(fs::read(&save).unwrap(), before);
    }
}
