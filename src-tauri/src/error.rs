use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LauncherError {
    #[error("Invalid launcher state transition from {from} to {to}")]
    InvalidTransition { from: String, to: String },

    #[error("Profile '{0}' is canonical/protected and cannot be modified or deleted")]
    ProtectedProfile(String),

    #[error("Profile display name '{0}' already exists")]
    DuplicateProfileName(String),

    #[error("Invalid profile display name: {0}")]
    InvalidProfileName(String),

    #[error("Profile '{0}' not found")]
    ProfileNotFound(String),

    #[error("Backup '{0}' not found")]
    BackupNotFound(String),

    #[error("Invalid port configuration: {0}")]
    InvalidPort(String),

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error("Backend process is already running")]
    BackendAlreadyRunning,

    #[error("Backend process is not running")]
    BackendNotRunning,

    #[error("Process execution failed: {0}")]
    ProcessFailed(String),

    #[error("Ed25519 signature verification failed: {0}")]
    SignatureVerificationFailed(String),

    #[error("Cannot proceed while conflicting process is running: {0}")]
    ProcessConflict(String),

    #[error("Insufficient disk space: required {required_bytes} bytes, available {available_bytes} bytes")]
    InsufficientDiskSpace {
        required_bytes: u64,
        available_bytes: u64,
    },

    #[error("Download cancelled by user")]
    DownloadCancelled,

    #[error("HTTP 404 Not Found: {url}")]
    HttpNotFound { url: String },

    #[error("Invalid metadata schema: {0}")]
    SchemaInvalid(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("TUF error: {0}")]
    Tuf(#[from] lh_tuf_core::TufError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("{0}")]
    Other(String),
}

impl Serialize for LauncherError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
