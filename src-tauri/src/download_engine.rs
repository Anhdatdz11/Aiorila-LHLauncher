use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::RANGE;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Mutex, Semaphore};
use tokio::time::sleep;

use lh_tuf_core::{
    compute_file_sha256_checked, join_url, validate_manifest_rel_path, ManifestFileEntry,
};

use crate::error::LauncherError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    Idle,
    Checking,
    Downloading,
    Verifying,
    Applying,
    Paused,
    Ready,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressPayload {
    pub phase: UpdatePhase,
    pub files_done: usize,
    pub total_files: usize,
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub percent: f32,
    pub speed_mbps: f32,
    pub eta_seconds: Option<u32>,
    pub current_file: Option<String>,
    pub paused: bool,
}

/// Shared async token-bucket rate limiter enforced across all download workers.
/// `limit_bytes_per_sec == 0` disables throttling (unlimited).
#[derive(Clone)]
pub struct BandwidthLimiter {
    limit_bytes_per_sec: Arc<AtomicU64>,
    state: Arc<Mutex<TokenBucketState>>,
}

struct TokenBucketState {
    tokens: f64,
    last_refill: Instant,
}

impl Default for BandwidthLimiter {
    fn default() -> Self {
        Self::new(0)
    }
}

impl BandwidthLimiter {
    pub fn new(limit_bytes_per_sec: u64) -> Self {
        let initial_burst = (limit_bytes_per_sec as f64 * 0.1).min(65_536.0);
        Self {
            limit_bytes_per_sec: Arc::new(AtomicU64::new(limit_bytes_per_sec)),
            state: Arc::new(Mutex::new(TokenBucketState {
                tokens: initial_burst,
                last_refill: Instant::now(),
            })),
        }
    }

    pub fn set_limit_mbps(&self, mbps: u32) {
        let bps = u64::from(mbps).saturating_mul(1024 * 1024);
        self.set_limit_bytes_per_sec(bps);
    }

    pub fn set_limit_bytes_per_sec(&self, bps: u64) {
        self.limit_bytes_per_sec.store(bps, Ordering::Relaxed);
    }

    pub fn limit_bytes_per_sec(&self) -> u64 {
        self.limit_bytes_per_sec.load(Ordering::Relaxed)
    }

    pub async fn acquire(&self, bytes: usize) {
        let mut remaining = bytes as f64;
        while remaining > 0.0 {
            let rate = self.limit_bytes_per_sec.load(Ordering::Relaxed);
            if rate == 0 {
                return;
            }
            let rate_f = rate as f64;
            let burst = (rate_f * 0.25).clamp(32_768.0, 1_048_576.0);

            let sleep_for = {
                let mut st = self.state.lock().await;
                let now = Instant::now();
                let elapsed = now.duration_since(st.last_refill).as_secs_f64();
                st.last_refill = now;
                st.tokens = (st.tokens + elapsed * rate_f).min(burst);

                let take = remaining.min(burst);
                if st.tokens >= take {
                    st.tokens -= take;
                    remaining -= take;
                    None
                } else {
                    let deficit = take - st.tokens;
                    let wait = Duration::from_secs_f64((deficit / rate_f).clamp(0.005, 1.0));
                    Some(wait)
                }
            };

            if let Some(d) = sleep_for {
                sleep(d).await;
            }
        }
    }
}

pub type ProgressFn = Arc<dyn Fn(UpdateProgressPayload) + Send + Sync>;

/// Shortest time between two progress events of the same phase.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
/// Seconds over which the shown speed follows the real one.
const SPEED_WINDOW_SECS: f64 = 5.0;

/// Limits how often `inner` runs: downloads report every network chunk, far more than a window
/// can draw. Also replaces the average since the start with the current speed, which stays right
/// after a pause and when a download continues from files that are already here.
pub fn paced_progress(inner: ProgressFn) -> ProgressFn {
    struct Last {
        at: Instant,
        phase: UpdatePhase,
        bytes: u64,
        speed: Option<f64>,
    }
    let last: std::sync::Mutex<Option<Last>> = std::sync::Mutex::new(None);
    Arc::new(move |mut p| {
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut speed = None;
        if let Some(prev) = last.as_ref().filter(|l| l.phase == p.phase) {
            let gap = now.duration_since(prev.at);
            let finished = p.total_files > 0 && p.files_done >= p.total_files;
            if gap < PROGRESS_INTERVAL && !finished {
                return;
            }
            let gap = gap.as_secs_f64().max(0.001);
            let current = p.bytes_done.saturating_sub(prev.bytes) as f64 / gap;
            speed = Some(prev.speed.map_or(current, |s| {
                s + (current - s) * (1.0 - (-gap / SPEED_WINDOW_SECS).exp())
            }));
        }
        *last = Some(Last {
            at: now,
            phase: p.phase,
            bytes: p.bytes_done,
            speed,
        });
        if p.phase == UpdatePhase::Downloading {
            let left = p.total_bytes.saturating_sub(p.bytes_done);
            p.speed_mbps = (speed.unwrap_or(0.0) / (1024.0 * 1024.0)) as f32;
            p.eta_seconds = speed
                .filter(|s| *s > 1.0 && left > 0)
                .map(|s| (left as f64 / s).ceil() as u32);
        }
        inner(p);
    })
}

impl UpdateProgressPayload {
    /// What the window shows while paused. `None` when this step cannot be paused.
    pub fn as_paused(&self) -> Option<Self> {
        matches!(
            self.phase,
            UpdatePhase::Downloading | UpdatePhase::Verifying | UpdatePhase::Paused
        )
        .then(|| Self {
            phase: UpdatePhase::Paused,
            paused: true,
            speed_mbps: 0.0,
            eta_seconds: None,
            ..self.clone()
        })
    }

    /// What the window shows right after resuming: the step that was paused.
    pub fn as_resumed(&self) -> Self {
        Self {
            phase: match self.phase {
                UpdatePhase::Paused => UpdatePhase::Downloading,
                phase => phase,
            },
            paused: false,
            ..self.clone()
        }
    }
}

/// Runs disk-heavy work such as hashing without holding up the other launcher commands.
pub fn run_blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(h) if h.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}

#[derive(Clone)]
pub struct DownloadControl {
    cancelled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    notify_tx: watch::Sender<u64>,
    notify_rx: watch::Receiver<u64>,
}

impl Default for DownloadControl {
    fn default() -> Self {
        let (tx, rx) = watch::channel(0_u64);
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            notify_tx: tx,
            notify_rx: rx,
        }
    }
}

impl DownloadControl {
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        let next = self.notify_tx.borrow().wrapping_add(1);
        let _ = self.notify_tx.send(next);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        let next = self.notify_tx.borrow().wrapping_add(1);
        let _ = self.notify_tx.send(next);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        let next = self.notify_tx.borrow().wrapping_add(1);
        let _ = self.notify_tx.send(next);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// For blocking work: waits while paused and fails once cancelled.
    pub fn checkpoint(&self) -> Result<(), LauncherError> {
        while self.is_paused() && !self.is_cancelled() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.is_cancelled() {
            return Err(LauncherError::DownloadCancelled);
        }
        Ok(())
    }

    /// SHA-256 of a file that follows pause and cancel while it reads. Blocking.
    pub fn hash_file(&self, path: &Path) -> Result<String, LauncherError> {
        compute_file_sha256_checked(path, || self.checkpoint())
    }

    pub async fn cancelled(&self) {
        let mut rx = self.notify_rx.clone();
        loop {
            if self.is_cancelled() {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    pub async fn wait_if_paused(&self) -> Result<(), LauncherError> {
        let mut rx = self.notify_rx.clone();
        loop {
            if self.is_cancelled() {
                return Err(LauncherError::DownloadCancelled);
            }
            if !self.is_paused() {
                return Ok(());
            }
            if rx.changed().await.is_err() {
                return Ok(());
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct DownloadOptions {
    pub concurrency: usize,
    pub max_retries: u32,
    pub base_backoff_ms: u64,
    pub verify_sha256: bool,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            concurrency: 6,
            max_retries: 3,
            base_backoff_ms: 250,
            verify_sha256: true,
        }
    }
}

pub fn build_candidate_urls(
    primary_base_url: &str,
    fallback_base_urls: &[String],
    entry: &ManifestFileEntry,
) -> Vec<String> {
    let remote_rel = entry.remote_path.as_deref().unwrap_or(&entry.path);
    let mut urls = Vec::new();
    if let Some(ref explicit) = entry.url {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            urls.push(trimmed.to_string());
        }
    } else {
        urls.push(join_url(primary_base_url, remote_rel));
    }
    for fb in fallback_base_urls {
        let trimmed = fb.trim();
        if !trimmed.is_empty() {
            let candidate = join_url(trimmed, remote_rel);
            if !urls.contains(&candidate) {
                urls.push(candidate);
            }
        }
    }
    urls
}

#[allow(clippy::too_many_arguments)]
pub async fn download_file_with_resume_retry_fallback(
    client: &reqwest::Client,
    urls: &[String],
    dest_file: &Path,
    expected_size: u64,
    expected_sha256: &str,
    options: DownloadOptions,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_bytes: Arc<dyn Fn(u64) + Send + Sync>,
) -> Result<(), LauncherError> {
    if let Some(parent) = dest_file.parent() {
        fs::create_dir_all(parent)?;
    }

    // If final staged file already exists and passes hash (or size), reuse it.
    if dest_file.is_file() {
        if let Ok(meta) = fs::metadata(dest_file) {
            if meta.len() == expected_size {
                if !options.verify_sha256 {
                    on_bytes(expected_size);
                    return Ok(());
                }
                match run_blocking(|| control.hash_file(dest_file)) {
                    Ok(actual) if actual.eq_ignore_ascii_case(expected_sha256) => {
                        on_bytes(expected_size);
                        return Ok(());
                    }
                    // Keep the finished file for the next try.
                    Err(LauncherError::DownloadCancelled) => {
                        return Err(LauncherError::DownloadCancelled);
                    }
                    _ => {}
                }
                let _ = fs::remove_file(dest_file);
            } else {
                // Remove mismatched-size staged file before re-downloading.
                let _ = fs::remove_file(dest_file);
            }
        }
    }

    let part_path = PathBuf::from(format!("{}.part", dest_file.display()));
    let mut last_err = LauncherError::Network("No download URLs available".to_string());

    for url in urls {
        for attempt in 0..=options.max_retries {
            control.wait_if_paused().await?;

            match download_single_attempt(
                client,
                url,
                &part_path,
                expected_size,
                expected_sha256,
                options.verify_sha256,
                limiter,
                control,
                on_bytes.clone(),
            )
            .await
            {
                Ok(()) => {
                    if dest_file.exists() {
                        let _ = fs::remove_file(dest_file);
                    }
                    fs::rename(&part_path, dest_file)?;
                    return Ok(());
                }
                Err(LauncherError::DownloadCancelled) => {
                    return Err(LauncherError::DownloadCancelled);
                }
                Err(err @ LauncherError::HttpNotFound { .. }) => {
                    last_err = err;
                    // Do not waste retries on 404 from this host; fail over to fallback URL.
                    break;
                }
                Err(err) => {
                    last_err = err;
                    if attempt < options.max_retries {
                        let delay_ms = options.base_backoff_ms.saturating_mul(1_u64 << attempt);
                        sleep_with_cancel(Duration::from_millis(delay_ms), control).await?;
                    }
                }
            }
        }
    }

    Err(last_err)
}

async fn sleep_with_cancel(
    duration: Duration,
    control: &DownloadControl,
) -> Result<(), LauncherError> {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        control.wait_if_paused().await?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        sleep(remaining.min(Duration::from_millis(50))).await;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_single_attempt(
    client: &reqwest::Client,
    url: &str,
    part_path: &Path,
    expected_size: u64,
    expected_sha256: &str,
    verify_sha256: bool,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_bytes: Arc<dyn Fn(u64) + Send + Sync>,
) -> Result<(), LauncherError> {
    let mut existing_len = fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
    if existing_len > expected_size {
        let _ = fs::remove_file(part_path);
        existing_len = 0;
    }

    let mut req = client.get(url);
    if existing_len > 0 && existing_len < expected_size {
        req = req.header(RANGE, format!("bytes={existing_len}-"));
    }

    let mut resp = tokio::select! {
        biased;
        () = control.cancelled() => return Err(LauncherError::DownloadCancelled),
        res = req.send() => res.map_err(|e| LauncherError::Network(format!("{url}: {e}")))?,
    };
    let status = resp.status();

    let mut file: File = if status == StatusCode::PARTIAL_CONTENT && existing_len > 0 {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(part_path)?
    } else if status.is_success() {
        File::create(part_path)?
    } else if status == StatusCode::RANGE_NOT_SATISFIABLE && existing_len == expected_size {
        // Already completely downloaded in .part; jump straight to verification.
        return verify_part_file(
            part_path,
            expected_size,
            expected_sha256,
            verify_sha256,
            control,
        );
    } else if status == StatusCode::NOT_FOUND {
        return Err(LauncherError::HttpNotFound {
            url: url.to_string(),
        });
    } else {
        return Err(LauncherError::Network(format!("HTTP {status} for {url}")));
    };

    loop {
        let next = tokio::select! {
            biased;
            () = control.cancelled() => return Err(LauncherError::DownloadCancelled),
            res = resp.chunk() => res.map_err(|e| LauncherError::Network(format!("stream error for {url}: {e}")))?,
        };
        let Some(chunk) = next else { break };
        control.wait_if_paused().await?;
        if !chunk.is_empty() {
            let limit = limiter.limit_bytes_per_sec();
            if limit > 0 {
                tokio::select! {
                    biased;
                    () = control.cancelled() => return Err(LauncherError::DownloadCancelled),
                    () = limiter.acquire(chunk.len()) => {}
                }
            }
            file.write_all(&chunk)?;
            on_bytes(chunk.len() as u64);
        }
    }
    file.flush()?;
    drop(file);

    verify_part_file(
        part_path,
        expected_size,
        expected_sha256,
        verify_sha256,
        control,
    )
}

fn verify_part_file(
    part_path: &Path,
    expected_size: u64,
    expected_sha256: &str,
    verify_sha256: bool,
    control: &DownloadControl,
) -> Result<(), LauncherError> {
    let actual_size = fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
    if actual_size != expected_size {
        let _ = fs::remove_file(part_path);
        return Err(LauncherError::Network(format!(
            "Incomplete download for '{}': expected {} bytes, got {}",
            part_path.display(),
            expected_size,
            actual_size
        )));
    }
    if verify_sha256 {
        let actual_sha = run_blocking(|| control.hash_file(part_path))?;
        if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
            let _ = fs::remove_file(part_path);
            return Err(LauncherError::Tuf(lh_tuf_core::TufError::Sha256Mismatch {
                path: part_path.to_string_lossy().to_string(),
                expected: expected_sha256.to_string(),
                actual: actual_sha,
            }));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn download_delta_parallel(
    client: &reqwest::Client,
    primary_base_url: &str,
    fallback_base_urls: &[String],
    staging_root: &Path,
    entries: &[ManifestFileEntry],
    options: DownloadOptions,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_progress: Arc<dyn Fn(UpdateProgressPayload) + Send + Sync>,
) -> Result<Vec<PathBuf>, LauncherError> {
    let total_files = entries.len();
    let total_bytes: u64 = entries.iter().map(|e| e.size).sum();
    if total_files == 0 {
        return Ok(Vec::new());
    }

    let concurrency = options.concurrency.clamp(1, 16);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let bytes_done = Arc::new(AtomicU64::new(0));
    let files_done = Arc::new(AtomicUsize::new(0));
    let started = Instant::now();

    let mut join_set = tokio::task::JoinSet::new();
    let mut staged_rel_paths = Vec::with_capacity(total_files);

    for entry in entries.iter().cloned() {
        let rel = validate_manifest_rel_path(&entry.path, staging_root)?;
        staged_rel_paths.push(rel.clone());

        let dest = staging_root.join(&rel);
        let urls = build_candidate_urls(primary_base_url, fallback_base_urls, &entry);
        let client_c = client.clone();
        let sem_c = semaphore.clone();
        let lim_c = limiter.clone();
        let ctl_c = control.clone();
        let bytes_c = bytes_done.clone();
        let files_c = files_done.clone();
        let cb_c = on_progress.clone();
        let file_label = entry.path.clone();

        join_set.spawn(async move {
            let _permit = tokio::select! {
                biased;
                () = ctl_c.cancelled() => return Err(LauncherError::DownloadCancelled),
                permit = sem_c.acquire() => permit.map_err(|_| LauncherError::DownloadCancelled)?,
            };

            let byte_cb = {
                let bytes_inner = bytes_c.clone();
                let files_inner = files_c.clone();
                let cb_inner = cb_c.clone();
                let ctl_inner = ctl_c.clone();
                let name = file_label.clone();
                Arc::new(move |delta: u64| {
                    let done_b = bytes_inner.fetch_add(delta, Ordering::Relaxed) + delta;
                    let done_f = files_inner.load(Ordering::Relaxed);
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    let speed_bps = done_b as f64 / elapsed;
                    let speed_mbps = (speed_bps / (1024.0 * 1024.0)) as f32;
                    let eta = if speed_bps > 1.0 && total_bytes > done_b {
                        Some(((total_bytes - done_b) as f64 / speed_bps).ceil() as u32)
                    } else {
                        None
                    };
                    let pct = if total_bytes > 0 {
                        ((done_b as f64 / total_bytes as f64) * 100.0).min(100.0) as f32
                    } else {
                        100.0
                    };
                    let paused = ctl_inner.is_paused();
                    cb_inner(UpdateProgressPayload {
                        phase: if paused {
                            UpdatePhase::Paused
                        } else {
                            UpdatePhase::Downloading
                        },
                        files_done: done_f,
                        total_files,
                        bytes_done: done_b,
                        total_bytes,
                        percent: pct,
                        speed_mbps,
                        eta_seconds: eta,
                        current_file: Some(name.clone()),
                        paused,
                    });
                })
            };

            download_file_with_resume_retry_fallback(
                &client_c,
                &urls,
                &dest,
                entry.size,
                &entry.sha256,
                options,
                &lim_c,
                &ctl_c,
                byte_cb,
            )
            .await?;

            let done_f = files_c.fetch_add(1, Ordering::Relaxed) + 1;
            let done_b = bytes_c.load(Ordering::Relaxed);
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let speed_bps = done_b as f64 / elapsed;
            cb_c(UpdateProgressPayload {
                phase: UpdatePhase::Downloading,
                files_done: done_f,
                total_files,
                bytes_done: done_b,
                total_bytes,
                percent: if total_bytes > 0 {
                    ((done_b as f64 / total_bytes as f64) * 100.0).min(100.0) as f32
                } else {
                    100.0
                },
                speed_mbps: (speed_bps / (1024.0 * 1024.0)) as f32,
                eta_seconds: None,
                current_file: Some(file_label),
                paused: false,
            });
            Ok::<_, LauncherError>(())
        });
    }

    let mut first_err: Option<LauncherError> = None;
    while let Some(result) = join_set.join_next().await {
        match result {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err);
                    control.cancel();
                }
            }
            Err(join_err) => {
                if first_err.is_none() {
                    first_err = Some(LauncherError::ProcessFailed(format!(
                        "Download worker panicked: {join_err}"
                    )));
                    control.cancel();
                }
            }
        }
    }

    if let Some(err) = first_err {
        return Err(err);
    }

    Ok(staged_rel_paths)
}

#[cfg(test)]
mod cancel_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use tempfile::TempDir;

    #[tokio::test]
    async fn l06_cancel_interrupts_stalled_http_body_promptly() {
        let dir = TempDir::new().expect("tempdir");
        let control = DownloadControl::default();
        let server = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}/file", server.local_addr().unwrap());
        let (stop, rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            let (mut sock, _) = server.accept().expect("accept");
            let mut buf = [0_u8; 4096];
            let _ = sock.read(&mut buf);
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\na")
                .expect("write partial");
            let _ = rx.recv_timeout(Duration::from_secs(4));
        });

        let cc = control.clone();
        let cb = Arc::new(move |_: u64| cc.cancel());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let res = tokio::time::timeout(
            Duration::from_millis(400),
            download_file_with_resume_retry_fallback(
                &client,
                &[url],
                &dir.path().join("file"),
                2,
                "",
                DownloadOptions {
                    max_retries: 0,
                    ..Default::default()
                },
                &BandwidthLimiter::default(),
                &control,
                cb,
            ),
        )
        .await;
        let _ = stop.send(());
        let _ = t.join();
        let outcome = res.expect("cancel must interrupt stalled body within 400ms");
        assert!(matches!(outcome, Err(LauncherError::DownloadCancelled)));
    }

    fn progress(phase: UpdatePhase, files_done: usize, bytes_done: u64) -> UpdateProgressPayload {
        UpdateProgressPayload {
            phase,
            files_done,
            total_files: 10,
            bytes_done,
            total_bytes: 1_000_000,
            percent: 0.0,
            speed_mbps: 9999.0,
            eta_seconds: Some(1),
            current_file: None,
            paused: false,
        }
    }

    #[test]
    fn progress_is_paced_but_keeps_phase_changes_and_the_end() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let out = seen.clone();
        let send = paced_progress(Arc::new(move |p| out.lock().unwrap().push(p)));
        for i in 0..5_000 {
            send(progress(UpdatePhase::Downloading, 0, i * 100));
        }
        send(progress(UpdatePhase::Verifying, 1, 500_000));
        send(progress(UpdatePhase::Downloading, 9, 600_000));
        std::thread::sleep(PROGRESS_INTERVAL * 2);
        send(progress(UpdatePhase::Downloading, 9, 700_000));
        send(progress(UpdatePhase::Downloading, 10, 1_000_000));

        let seen = seen.lock().unwrap();
        assert!(seen.len() < 60, "{} events", seen.len());
        assert!(seen.iter().any(|p| p.phase == UpdatePhase::Verifying));
        assert_eq!(seen.last().unwrap().bytes_done, 1_000_000);
        // Speed is measured here, not taken from the average that the download reports.
        assert!(seen
            .iter()
            .all(|p| p.phase == UpdatePhase::Verifying || p.speed_mbps < 9999.0));
        let measured = &seen[seen.len() - 2];
        assert!(measured.speed_mbps > 0.0 && measured.eta_seconds.is_some());
    }

    #[test]
    fn hashing_a_file_stops_when_cancelled_even_while_paused() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("large.bin");
        fs::write(&file, vec![7_u8; 1 << 20]).unwrap();
        let control = DownloadControl::default();
        assert_eq!(
            control.hash_file(&file).unwrap(),
            lh_tuf_core::compute_file_sha256(&file).unwrap()
        );

        control.pause();
        let (other, path) = (control.clone(), file.clone());
        let hashing = std::thread::spawn(move || other.hash_file(&path));
        std::thread::sleep(Duration::from_millis(80));
        assert!(!hashing.is_finished());
        control.cancel();
        assert!(matches!(
            hashing.join().unwrap(),
            Err(LauncherError::DownloadCancelled)
        ));
    }

    #[tokio::test]
    async fn cancelling_while_a_finished_file_is_checked_keeps_the_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let control = DownloadControl::default();
        control.cancel();

        let part = dir.path().join("a.bin.part");
        fs::write(&part, b"data").unwrap();
        assert!(matches!(
            verify_part_file(&part, 4, "00", true, &control),
            Err(LauncherError::DownloadCancelled)
        ));
        assert!(part.is_file());

        let done = dir.path().join("b.bin");
        fs::write(&done, b"data").unwrap();
        let options = DownloadOptions {
            verify_sha256: true,
            ..DownloadOptions::default()
        };
        let result = download_file_with_resume_retry_fallback(
            &reqwest::Client::new(),
            &[],
            &done,
            4,
            "00",
            options,
            &BandwidthLimiter::default(),
            &control,
            Arc::new(|_| {}),
        )
        .await;
        assert!(matches!(result, Err(LauncherError::DownloadCancelled)));
        assert!(done.is_file());
    }

    #[test]
    fn pause_is_shown_only_for_steps_that_can_pause() {
        let step = |phase| UpdateProgressPayload {
            phase,
            files_done: 1,
            total_files: 2,
            bytes_done: 5,
            total_bytes: 10,
            percent: 50.0,
            speed_mbps: 3.0,
            eta_seconds: Some(9),
            current_file: None,
            paused: false,
        };
        assert!(step(UpdatePhase::Applying).as_paused().is_none());
        assert!(step(UpdatePhase::Checking).as_paused().is_none());
        let paused = step(UpdatePhase::Verifying).as_paused().unwrap();
        assert!(paused.paused && paused.phase == UpdatePhase::Paused);
        // The last real step is remembered, so resuming a check does not claim to download.
        assert!(step(UpdatePhase::Verifying).as_resumed().phase == UpdatePhase::Verifying);
        assert!(paused.as_resumed().phase == UpdatePhase::Downloading);
        // Pausing again before the next progress event still works.
        assert!(paused.as_paused().is_some());
    }

    #[test]
    fn blocking_work_stops_when_cancelled_even_while_paused() {
        let control = DownloadControl::default();
        assert!(control.checkpoint().is_ok());
        control.pause();
        let other = control.clone();
        let waiting = std::thread::spawn(move || other.checkpoint());
        std::thread::sleep(Duration::from_millis(80));
        assert!(!waiting.is_finished());
        control.cancel();
        assert!(matches!(
            waiting.join().unwrap(),
            Err(LauncherError::DownloadCancelled)
        ));
    }
}
