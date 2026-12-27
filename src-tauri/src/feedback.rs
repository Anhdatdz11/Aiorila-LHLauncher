use std::fs;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use bytes::Bytes;
use futures_core::Stream;
use regex::Regex;
use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use reqwest::Body;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::error::LauncherError;
use crate::state::{FeedbackUploadProgressPayload, LogLinePayload};

pub const DEFAULT_FEEDBACK_API_URL: &str = "https://feedback.aiorila.xyz/v1/feedback";
pub const MAX_FEEDBACK_IMAGES: usize = 3;
pub const MAX_FEEDBACK_IMAGE_BYTES: usize = 5 * 1024 * 1024; // 5 MiB
pub const MAX_FEEDBACK_LOG_BYTES: usize = 1024 * 1024; // 1 MiB
pub const MAX_FEEDBACK_REQUEST_BYTES: usize = 20 * 1024 * 1024; // 20 MiB
pub const MAX_FEEDBACK_TITLE_CHARS: usize = 150;
pub const MAX_FEEDBACK_DESCRIPTION_CHARS: usize = 10_000;
const UPLOAD_CHUNK_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackCategory {
    Bug,
    Crash,
    Performance,
    Gameplay,
    Suggestion,
    Other,
}

impl FeedbackCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Crash => "crash",
            Self::Performance => "performance",
            Self::Gameplay => "gameplay",
            Self::Suggestion => "suggestion",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackVersions {
    pub launcher_version: String,
    pub game_version: String,
    pub backend_version: String,
    pub release_channel: String,
    pub ui_language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackSystemInfo {
    pub os_family: String,
    pub os_arch: String,
    pub os_version: String,
    pub cpu_logical_cores: usize,
    pub memory_total_mb: Option<u64>,
    pub memory_available_mb: Option<u64>,
    pub dry_run_mode: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackDiagnosticPreview {
    pub versions: FeedbackVersions,
    pub launcher_log: Option<String>,
    pub launcher_log_bytes: usize,
    pub backend_log: Option<String>,
    pub backend_log_bytes: usize,
    pub system_info: Option<FeedbackSystemInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackAttachmentInput {
    pub base64_data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackSubmitRequest {
    pub submission_id: String,
    pub category: FeedbackCategory,
    pub title: String,
    pub description: String,
    pub steps_to_reproduce: Option<String>,
    pub expected_result: Option<String>,
    pub attachments: Vec<FeedbackAttachmentInput>,
    pub include_launcher_log: bool,
    pub include_backend_log: bool,
    pub include_system_info: bool,
    /// Kept on this PC only; the description already names the earlier report for the author.
    #[serde(default)]
    pub previous_feedback_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackSubmitResult {
    pub feedback_id: String,
    pub submission_id: String,
    pub storage_status: String,
    pub dispatch_status: String,
    pub issue_created: bool,
    pub issue_url: Option<String>,
    pub deduplicated: bool,
    pub retryable: bool,
    pub message: String,
}

/// Redacts passwords, tokens, authorization headers, GitHub PATs, JWTs,
/// session headers, and Windows user profile directories from diagnostic logs.
pub fn redact_sensitive_text(input: &str) -> String {
    static PATTERNS: std::sync::OnceLock<Vec<(Regex, &'static str)>> = std::sync::OnceLock::new();
    let rules = PATTERNS.get_or_init(|| {
        vec![
            (
                Regex::new(r"(?i)(authorization\s*[:=]\s*(?:bearer|basic|token)\s+)[^\s,;]+")
                    .expect("valid auth regex"),
                "${1}<REDACTED>",
            ),
            (
                Regex::new(r"(?i)(x-(?:overfield-session|lh-control-token)\s*[:=]\s*)[^\s,;]+")
                    .expect("valid session regex"),
                "${1}<REDACTED>",
            ),
            (
                Regex::new(r"(?i)(LH_CONTROL_TOKEN\s*[:=]\s*)[^\s,;]+")
                    .expect("valid control token env regex"),
                "${1}<REDACTED>",
            ),
            (
                Regex::new(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{10,}\b")
                    .expect("valid gh token regex"),
                "<REDACTED_GH_TOKEN>",
            ),
            (
                Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{10,}\b").expect("valid gh pat regex"),
                "<REDACTED_GH_PAT>",
            ),
            (
                Regex::new(r"\bAKIA[0-9A-Z]{16}\b").expect("valid aws key regex"),
                "<REDACTED_ACCESS_KEY>",
            ),
            (
                Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")
                    .expect("valid jwt regex"),
                "<REDACTED_JWT>",
            ),
            (
                Regex::new(
                    r#"(?i)(["']?(?:password|passwd|pwd|secret|token|api[_-]?key|access[_-]?token|refresh[_-]?token|session[_-]?token)["']?\s*[:=]\s*["']?)[^"',\s}\]]+"#,
                )
                .expect("valid kv secret regex"),
                "${1}<REDACTED>",
            ),
            (
                Regex::new(r"(?i)([A-Z]:\\Users\\)[^\\/\r\n]+").expect("valid win user regex"),
                "${1}<REDACTED>",
            ),
            (
                Regex::new(r"(?i)([A-Z]:/Users/)[^\\/\r\n]+").expect("valid posix user regex"),
                "${1}<REDACTED>",
            ),
        ]
    });

    let mut out = input.to_string();
    for (re, replacement) in rules {
        out = re.replace_all(&out, *replacement).into_owned();
    }
    out
}

/// Validates actual image magic bytes. Rejects spoofed extensions, SVG, HTML,
/// scripts, archives, and executables.
pub fn detect_verified_image(bytes: &[u8]) -> Result<(&'static str, &'static str), LauncherError> {
    if bytes.len() < 12 {
        return Err(LauncherError::InvalidPath(
            "Image file is too small or invalid.".to_string(),
        ));
    }

    // PNG: 89 50 4E 47 0D 0A 1A 0A
    if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Ok(("png", "image/png"));
    }

    // JPEG: FF D8 FF followed by valid JPEG marker
    if bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        let marker = bytes[3];
        let valid_marker = matches!(marker, 0xe0..=0xef | 0xdb | 0xc0 | 0xc2 | 0xc4 | 0xfe);
        if valid_marker {
            return Ok(("jpg", "image/jpeg"));
        }
    }

    // WebP: RIFF <4 bytes> WEBP
    if &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok(("webp", "image/webp"));
    }

    Err(LauncherError::InvalidPath(
        "Unsupported image signature. Only real PNG, JPEG, and WebP images are allowed."
            .to_string(),
    ))
}

fn truncate_utf8_tail(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut start = text.len() - max_bytes;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_string()
}

fn format_log_lines(lines: &[LogLinePayload]) -> String {
    lines
        .iter()
        .map(|l| {
            format!(
                "[{}] [{:?}] [{}] {}",
                l.timestamp, l.level, l.source, l.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Collects ONLY non-PII technical diagnostics (no username, hostname, IP, MAC, UID, or paths).
pub fn collect_system_info_safe(dry_run_mode: bool) -> FeedbackSystemInfo {
    let cpu_logical_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let (os_version, memory_total_mb, memory_available_mb) = query_platform_info();

    FeedbackSystemInfo {
        os_family: std::env::consts::OS.to_string(),
        os_arch: std::env::consts::ARCH.to_string(),
        os_version,
        cpu_logical_cores,
        memory_total_mb,
        memory_available_mb,
        dry_run_mode,
    }
}

#[cfg(windows)]
fn query_platform_info() -> (String, Option<u64>, Option<u64>) {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let os_version = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()
        .map(|k| {
            let prod: String = k
                .get_value("ProductName")
                .unwrap_or_else(|_| "Windows".into());
            let build: String = k.get_value("CurrentBuild").unwrap_or_default();
            if build.is_empty() {
                prod
            } else {
                format!("{prod} (build {build})")
            }
        })
        .unwrap_or_else(|| "Windows".to_string());

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };

    // SAFETY: Valid initialized MEMORYSTATUSEX struct pointer passed to kernel32.
    let (total_mb, avail_mb) = unsafe {
        if GlobalMemoryStatusEx(&mut status) != 0 {
            (
                Some(status.ull_total_phys / (1024 * 1024)),
                Some(status.ull_avail_phys / (1024 * 1024)),
            )
        } else {
            (None, None)
        }
    };

    (os_version, total_mb, avail_mb)
}

#[cfg(not(windows))]
fn query_platform_info() -> (String, Option<u64>, Option<u64>) {
    (std::env::consts::OS.to_string(), None, None)
}

pub fn prepare_feedback_diagnostics(
    versions: FeedbackVersions,
    logs: &[LogLinePayload],
    app_data_dir: &Path,
    dry_run_mode: bool,
    include_launcher_log: bool,
    include_backend_log: bool,
    include_system_info: bool,
) -> FeedbackDiagnosticPreview {
    let launcher_log = if include_launcher_log {
        let filtered: Vec<LogLinePayload> = logs
            .iter()
            .filter(|l| {
                !matches!(
                    l.source.as_str(),
                    "backend" | "broker" | "dispatch" | "sdk" | "lh-server"
                )
            })
            .cloned()
            .collect();
        let raw = format_log_lines(&filtered);
        if raw.is_empty() {
            None
        } else {
            let redacted = redact_sensitive_text(&raw);
            Some(truncate_utf8_tail(&redacted, MAX_FEEDBACK_LOG_BYTES))
        }
    } else {
        None
    };

    let backend_log = if include_backend_log {
        let filtered: Vec<LogLinePayload> = logs
            .iter()
            .filter(|l| {
                matches!(
                    l.source.as_str(),
                    "backend" | "broker" | "dispatch" | "sdk" | "lh-server"
                )
            })
            .cloned()
            .collect();
        let mut combined = format_log_lines(&filtered);

        // Read ONLY the single known SDK log path inside launcher app_data_dir (never scan user dirs).
        let known_sdk_log = app_data_dir.join("logs").join("overfield_local_sdk.log");
        if known_sdk_log.is_file() {
            if let Ok(sdk_raw) = fs::read_to_string(&known_sdk_log) {
                let tail = truncate_utf8_tail(&sdk_raw, MAX_FEEDBACK_LOG_BYTES / 2);
                if !tail.trim().is_empty() {
                    if !combined.is_empty() {
                        combined.push_str("\n--- SDK Log Tail ---\n");
                    }
                    combined.push_str(&tail);
                }
            }
        }

        if combined.trim().is_empty() {
            None
        } else {
            let redacted = redact_sensitive_text(&combined);
            Some(truncate_utf8_tail(&redacted, MAX_FEEDBACK_LOG_BYTES))
        }
    } else {
        None
    };

    let system_info = if include_system_info {
        Some(collect_system_info_safe(dry_run_mode))
    } else {
        None
    };

    let launcher_log_bytes = launcher_log.as_ref().map_or(0, String::len);
    let backend_log_bytes = backend_log.as_ref().map_or(0, String::len);

    FeedbackDiagnosticPreview {
        versions,
        launcher_log,
        launcher_log_bytes,
        backend_log,
        backend_log_bytes,
        system_info,
    }
}

fn push_text_field(buf: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    buf.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    buf.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
    );
    buf.extend_from_slice(value.as_bytes());
    buf.extend_from_slice(b"\r\n");
}

fn push_file_field(
    buf: &mut Vec<u8>,
    boundary: &str,
    field_name: &str,
    file_name: &str,
    content_type: &str,
    data: &[u8],
) {
    buf.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    buf.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{field_name}\"; filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    buf.extend_from_slice(data);
    buf.extend_from_slice(b"\r\n");
}

pub fn build_multipart_body(
    request: &FeedbackSubmitRequest,
    diagnostics: &FeedbackDiagnosticPreview,
) -> Result<(String, Vec<u8>), LauncherError> {
    let title = request.title.trim();
    if title.is_empty() || title.chars().count() > MAX_FEEDBACK_TITLE_CHARS {
        return Err(LauncherError::Other(format!(
            "Title is required and must be at most {MAX_FEEDBACK_TITLE_CHARS} characters."
        )));
    }
    let description = request.description.trim();
    if description.is_empty() || description.chars().count() > MAX_FEEDBACK_DESCRIPTION_CHARS {
        return Err(LauncherError::Other(format!(
            "Description is required and must be at most {MAX_FEEDBACK_DESCRIPTION_CHARS} characters."
        )));
    }
    if request.attachments.len() > MAX_FEEDBACK_IMAGES {
        return Err(LauncherError::Other(format!(
            "A maximum of {MAX_FEEDBACK_IMAGES} screenshots is allowed."
        )));
    }

    let boundary = format!("----AiorilaLHFeedback{}", Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(4096);

    push_text_field(
        &mut body,
        &boundary,
        "submission_id",
        request.submission_id.trim(),
    );
    push_text_field(&mut body, &boundary, "category", request.category.as_str());
    push_text_field(&mut body, &boundary, "title", title);
    push_text_field(&mut body, &boundary, "description", description);
    if let Some(steps) = request.steps_to_reproduce.as_deref().map(str::trim) {
        if !steps.is_empty() {
            push_text_field(&mut body, &boundary, "steps_to_reproduce", steps);
        }
    }
    if let Some(expected) = request.expected_result.as_deref().map(str::trim) {
        if !expected.is_empty() {
            push_text_field(&mut body, &boundary, "expected_result", expected);
        }
    }

    push_text_field(
        &mut body,
        &boundary,
        "launcher_version",
        &diagnostics.versions.launcher_version,
    );
    push_text_field(
        &mut body,
        &boundary,
        "game_version",
        &diagnostics.versions.game_version,
    );
    push_text_field(
        &mut body,
        &boundary,
        "backend_version",
        &diagnostics.versions.backend_version,
    );
    push_text_field(
        &mut body,
        &boundary,
        "release_channel",
        &diagnostics.versions.release_channel,
    );
    push_text_field(
        &mut body,
        &boundary,
        "ui_language",
        &diagnostics.versions.ui_language,
    );

    if let Some(ref sys) = diagnostics.system_info {
        let json = serde_json::to_string(sys)?;
        push_text_field(&mut body, &boundary, "system_info", &json);
    }

    for (idx, att) in request.attachments.iter().enumerate() {
        let raw_b64 = att
            .base64_data
            .split_once(',')
            .map_or(att.base64_data.as_str(), |(_, tail)| tail)
            .trim();
        let decoded = BASE64.decode(raw_b64).map_err(|e| {
            LauncherError::InvalidPath(format!("Invalid base64 image #{}: {e}", idx + 1))
        })?;
        if decoded.is_empty() || decoded.len() > MAX_FEEDBACK_IMAGE_BYTES {
            return Err(LauncherError::InvalidPath(format!(
                "Screenshot #{} exceeds the 5 MiB limit or is empty.",
                idx + 1
            )));
        }
        let (ext, mime) = detect_verified_image(&decoded)?;
        let safe_name = format!("screenshot-{:02}.{ext}", idx + 1);
        push_file_field(
            &mut body,
            &boundary,
            "screenshots",
            &safe_name,
            mime,
            &decoded,
        );
    }

    if let Some(ref log) = diagnostics.launcher_log {
        let bytes = log.as_bytes();
        if bytes.len() > MAX_FEEDBACK_LOG_BYTES {
            return Err(LauncherError::Other(
                "Launcher log exceeds 1 MiB limit.".into(),
            ));
        }
        push_file_field(
            &mut body,
            &boundary,
            "launcher_log",
            "launcher.log",
            "text/plain; charset=utf-8",
            bytes,
        );
    }

    if let Some(ref log) = diagnostics.backend_log {
        let bytes = log.as_bytes();
        if bytes.len() > MAX_FEEDBACK_LOG_BYTES {
            return Err(LauncherError::Other(
                "Backend log exceeds 1 MiB limit.".into(),
            ));
        }
        push_file_field(
            &mut body,
            &boundary,
            "backend_log",
            "backend.log",
            "text/plain; charset=utf-8",
            bytes,
        );
    }

    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    if body.len() > MAX_FEEDBACK_REQUEST_BYTES {
        return Err(LauncherError::Other(
            "Total feedback payload exceeds the 20 MiB limit.".to_string(),
        ));
    }

    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

struct ProgressUploadStream {
    data: Vec<u8>,
    offset: usize,
    submission_id: String,
    cancel_flag: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(FeedbackUploadProgressPayload) + Send + Sync>,
}

impl Stream for ProgressUploadStream {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.cancel_flag.load(Ordering::SeqCst) {
            return Poll::Ready(Some(Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "upload cancelled",
            ))));
        }
        if self.offset >= self.data.len() {
            return Poll::Ready(None);
        }
        let end = (self.offset + UPLOAD_CHUNK_BYTES).min(self.data.len());
        let chunk = Bytes::copy_from_slice(&self.data[self.offset..end]);
        self.offset = end;

        let total = self.data.len() as u64;
        let sent = self.offset as u64;
        let percent = if total > 0 {
            ((sent as f64 / total as f64) * 100.0).min(100.0) as f32
        } else {
            100.0
        };
        (self.on_progress)(FeedbackUploadProgressPayload {
            submission_id: self.submission_id.clone(),
            phase: "uploading".to_string(),
            bytes_sent: sent,
            total_bytes: total,
            percent,
        });

        Poll::Ready(Some(Ok(chunk)))
    }
}

#[derive(Deserialize)]
struct WorkerFeedbackResponse {
    feedback_id: Option<String>,
    submission_id: Option<String>,
    storage_status: Option<String>,
    dispatch_status: Option<String>,
    issue_created: Option<bool>,
    issue_url: Option<String>,
    deduplicated: Option<bool>,
    retryable: Option<bool>,
    message: Option<String>,
}

/// Builds a dedicated HTTP client for feedback uploads that NEVER follows HTTP redirects,
/// preventing feedback bodies, screenshots, or redacted logs from being forwarded to another host.
pub fn build_feedback_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("Aiorila-LHLauncher/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub async fn submit_feedback_request(
    client: &reqwest::Client,
    endpoint_url: &str,
    request: &FeedbackSubmitRequest,
    diagnostics: &FeedbackDiagnosticPreview,
    cancel_flag: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    on_progress: Arc<dyn Fn(FeedbackUploadProgressPayload) + Send + Sync>,
) -> Result<FeedbackSubmitResult, LauncherError> {
    if cancel_flag.load(Ordering::SeqCst) {
        return Err(LauncherError::DownloadCancelled);
    }

    let (content_type, body_bytes) = build_multipart_body(request, diagnostics)?;
    let total_bytes = body_bytes.len() as u64;

    let stream = ProgressUploadStream {
        data: body_bytes,
        offset: 0,
        submission_id: request.submission_id.clone(),
        cancel_flag: cancel_flag.clone(),
        on_progress: on_progress.clone(),
    };

    let req_future = client
        .post(endpoint_url)
        .header(CONTENT_TYPE, content_type)
        .header("X-Submission-Id", request.submission_id.trim())
        .timeout(Duration::from_secs(60))
        .body(Body::wrap_stream(stream))
        .send();

    let resp = tokio::select! {
        _ = cancel_notify.notified() => {
            return Err(LauncherError::DownloadCancelled);
        }
        res = req_future => {
            if cancel_flag.load(Ordering::SeqCst) {
                return Err(LauncherError::DownloadCancelled);
            }
            res.map_err(|e| {
                if cancel_flag.load(Ordering::SeqCst) {
                    LauncherError::DownloadCancelled
                } else {
                    LauncherError::Network(format!("Feedback upload failed: {e}"))
                }
            })?
        }
    };

    let status = resp.status();
    let retry_after = resp
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let text_future = resp.text();
    let raw_text = tokio::select! {
        _ = cancel_notify.notified() => {
            return Err(LauncherError::DownloadCancelled);
        }
        res = text_future => {
            res.map_err(|e| LauncherError::Network(format!("Failed reading feedback response: {e}")))?
        }
    };

    on_progress(FeedbackUploadProgressPayload {
        submission_id: request.submission_id.clone(),
        phase: "done".to_string(),
        bytes_sent: total_bytes,
        total_bytes,
        percent: 100.0,
    });

    if status.is_redirection() {
        return Err(LauncherError::Network(format!(
            "HTTP {}: Redirects are forbidden for feedback uploads.",
            status.as_u16()
        )));
    }
    if status.as_u16() == 429 {
        let wait = retry_after.unwrap_or_else(|| "60".to_string());
        return Err(LauncherError::Network(format!(
            "HTTP 429: Too many feedback submissions. Please retry after {wait}s."
        )));
    }
    if status.as_u16() == 503 {
        return Err(LauncherError::Network(
            "HTTP 503: Feedback service is temporarily unavailable.".to_string(),
        ));
    }

    if !status.is_success() {
        let msg = serde_json::from_str::<WorkerFeedbackResponse>(&raw_text)
            .ok()
            .and_then(|r| r.message)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(LauncherError::Network(format!(
            "HTTP {}: {msg}",
            status.as_u16()
        )));
    }

    let parsed: WorkerFeedbackResponse = serde_json::from_str(&raw_text)
        .map_err(|e| LauncherError::SchemaInvalid(format!("Invalid feedback response: {e}")))?;

    let feedback_id = parsed.feedback_id.unwrap_or_default();
    if feedback_id.is_empty() {
        return Err(LauncherError::SchemaInvalid(
            "Feedback response missing feedback_id".to_string(),
        ));
    }

    Ok(FeedbackSubmitResult {
        feedback_id,
        submission_id: parsed
            .submission_id
            .unwrap_or_else(|| request.submission_id.clone()),
        storage_status: parsed.storage_status.unwrap_or_else(|| "saved".to_string()),
        dispatch_status: parsed.dispatch_status.unwrap_or_else(|| {
            if status.as_u16() == 202 {
                "pending_dispatch"
            } else {
                "awaiting_issue"
            }
            .to_string()
        }),
        issue_created: parsed.issue_created.unwrap_or(false),
        issue_url: parsed.issue_url,
        deduplicated: parsed.deduplicated.unwrap_or(false),
        retryable: parsed.retryable.unwrap_or(status.as_u16() == 202),
        message: parsed.message.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_sensitive_text_masks_tokens_passwords_and_user_paths() {
        let sample = concat!(
            "Authorization: Bearer super_secret_token_12345\n",
            "ghp_abcdefghijklmnopqrstuvwxyz123456\n",
            "github_pat_11ABCDEFG_0123456789abcdef\n",
            "X-OverField-Session: sess-abc-999\n",
            "{\"password\":\"myP@ssw0rd!\",\"access_token\":\"tok_xyz\"}\n",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\n",
            "path=C:\\Users\\AliceSmith\\AppData\\Local\\secret.txt"
        );

        let redacted = redact_sensitive_text(sample);
        assert!(!redacted.contains("super_secret_token_12345"));
        assert!(!redacted.contains("ghp_abcdefghijklmnopqrstuvwxyz123456"));
        assert!(!redacted.contains("github_pat_11ABCDEFG_0123456789abcdef"));
        assert!(!redacted.contains("sess-abc-999"));
        assert!(!redacted.contains("myP@ssw0rd!"));
        assert!(!redacted.contains("tok_xyz"));
        assert!(!redacted.contains("dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"));
        assert!(!redacted.contains("AliceSmith"));
        assert!(redacted.contains("<REDACTED>"));
    }

    #[test]
    fn detect_verified_image_accepts_png_jpeg_webp_and_rejects_spoofs() {
        let png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        let jpg = [0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1];
        let webp = [b'R', b'I', b'F', b'F', 12, 0, 0, 0, b'W', b'E', b'B', b'P'];

        assert_eq!(detect_verified_image(&png).unwrap(), ("png", "image/png"));
        assert_eq!(detect_verified_image(&jpg).unwrap(), ("jpg", "image/jpeg"));
        assert_eq!(
            detect_verified_image(&webp).unwrap(),
            ("webp", "image/webp")
        );

        assert!(detect_verified_image(b"MZ\x90\x00\x03\x00\x00\x00\x04\x00\x00\x00").is_err());
        assert!(detect_verified_image(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>").is_err());
        assert!(detect_verified_image(b"PK\x03\x04\x14\x00\x00\x00\x08\x00\x00\x00").is_err());
        assert!(detect_verified_image(b"#!/bin/bash\necho evil").is_err());
    }

    #[test]
    fn build_multipart_enforces_limits_and_uses_safe_canonical_names() {
        let png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        let diag = FeedbackDiagnosticPreview {
            versions: FeedbackVersions {
                launcher_version: "0.9.0".into(),
                game_version: "W5.0-BetaTest-1.0".into(),
                backend_version: "local".into(),
                release_channel: "stable".into(),
                ui_language: "vi".into(),
            },
            launcher_log: None,
            launcher_log_bytes: 0,
            backend_log: None,
            backend_log_bytes: 0,
            system_info: None,
        };
        let req = FeedbackSubmitRequest {
            submission_id: "sub-12345678".into(),
            category: FeedbackCategory::Bug,
            title: "UI test".into(),
            description: "Details".into(),
            steps_to_reproduce: None,
            expected_result: None,
            attachments: vec![FeedbackAttachmentInput {
                base64_data: format!("data:image/png;base64,{}", BASE64.encode(png)),
            }],
            include_launcher_log: false,
            include_backend_log: false,
            include_system_info: false,
            previous_feedback_id: None,
        };
        let (ct, body) = build_multipart_body(&req, &diag).expect("valid multipart");
        assert!(ct.starts_with("multipart/form-data; boundary="));
        let as_str = String::from_utf8_lossy(&body);
        assert!(as_str.contains("filename=\"screenshot-01.png\""));
        assert!(as_str.contains("sub-12345678"));
    }

    #[test]
    #[cfg(not(feature = "dev-bypass"))]
    fn production_build_locks_feedback_endpoint_to_official_https() {
        let mut json = serde_json::to_value(crate::settings::LauncherConfig::default()).unwrap();
        json["feedbackApiUrl"] = serde_json::json!("https://evil.example/steal-logs");
        json["devFeedbackApiUrl"] = serde_json::json!("http://127.0.0.1:9999/v1/feedback");

        let cfg: crate::settings::LauncherConfig = serde_json::from_value(json).unwrap();
        assert_eq!(cfg.resolve_feedback_api_url(), DEFAULT_FEEDBACK_API_URL);
        assert_eq!(
            cfg.resolve_feedback_api_url(),
            "https://feedback.aiorila.xyz/v1/feedback"
        );
        assert!(!crate::sha_policy::is_dev_bypass_compiled());
    }
}
