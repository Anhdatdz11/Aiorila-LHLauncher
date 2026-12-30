use std::collections::VecDeque;
use std::fmt;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::LauncherError;

pub const EVENT_STATE_CHANGED: &str = "launcher://state-changed";
pub const EVENT_PROGRESS: &str = "launcher://progress";
pub const EVENT_LOG_LINE: &str = "launcher://log-line";
pub const EVENT_UPDATE_PROGRESS: &str = "launcher://update-progress";
pub const EVENT_LAUNCHER_UPDATE: &str = "launcher://self-update-available";
pub const EVENT_DISCOVERY_PROGRESS: &str = "launcher://discovery-progress";
/// The player tried to close the window while the game runs.
pub const EVENT_CLOSE_REQUESTED: &str = "launcher://close-requested";
pub const EVENT_FEEDBACK_UPLOAD_PROGRESS: &str = "launcher://feedback-upload-progress";

const MAX_LOG_LINES: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LauncherState {
    NotInstalled,
    Downloading,
    Installing,
    UpdateAvailable,
    Ready,
    StartingBackend,
    Playing,
    Corrupted,
}

impl fmt::Display for LauncherState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::NotInstalled => "not_installed",
            Self::Downloading => "downloading",
            Self::Installing => "installing",
            Self::UpdateAvailable => "update_available",
            Self::Ready => "ready",
            Self::StartingBackend => "starting_backend",
            Self::Playing => "playing",
            Self::Corrupted => "corrupted",
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAuthContext {
    pub profile_id: String,
    pub display_name: String,
    pub auto_login: bool,
}

impl LaunchAuthContext {
    pub fn to_env_vars(&self) -> Vec<(String, String)> {
        vec![
            ("OVERFIELD_PROFILE_ID".to_string(), self.profile_id.clone()),
            (
                "OVERFIELD_PROFILE_NAME".to_string(),
                self.display_name.clone(),
            ),
            (
                "OVERFIELD_AUTO_LOGIN".to_string(),
                if self.auto_login {
                    "1".to_string()
                } else {
                    "0".to_string()
                },
            ),
        ]
    }

    pub fn to_cli_args(&self) -> Vec<String> {
        vec![
            "--profile-id".to_string(),
            self.profile_id.clone(),
            "--profile-name".to_string(),
            self.display_name.clone(),
            if self.auto_login {
                "--auto-login".to_string()
            } else {
                "--manual-login".to_string()
            },
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChangedPayload {
    pub previous_state: LauncherState,
    pub state: LauncherState,
    pub reason: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressPayload {
    pub state: LauncherState,
    pub step_index: Option<u8>,
    pub total_steps: Option<u8>,
    pub step_label: String,
    pub percent: f32,
    pub speed_mbps: Option<f32>,
    pub eta_seconds: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryStage {
    CheckingExistingEverything,
    DownloadingEverything,
    Indexing,
    Querying,
    ScanningFallback,
    Verifying,
    Complete,
    NeedsSelection,
    NotFound,
    /// Not found yet. Searching further needs a tool the player has not agreed to download.
    NeedsTool,
    /// Not found, and the search tool could not be downloaded or was not the published file.
    ToolFailed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryProgressPayload {
    pub stage: DiscoveryStage,
    pub message: String,
    pub percent: Option<f32>,
    pub using_existing_everything: bool,
    pub selected_path: Option<String>,
    pub candidates: Vec<crate::orchestrator::ClientCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackUploadProgressPayload {
    pub submission_id: String,
    pub phase: String,
    pub bytes_sent: u64,
    pub total_bytes: u64,
    pub percent: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLinePayload {
    pub id: u64,
    pub timestamp: String,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
}

#[derive(Debug)]
pub struct LauncherStateMachine {
    current: LauncherState,
    last_progress: Option<ProgressPayload>,
    logs: VecDeque<LogLinePayload>,
    next_log_id: u64,
}

impl Default for LauncherStateMachine {
    fn default() -> Self {
        Self::new(LauncherState::Ready)
    }
}

impl LauncherStateMachine {
    pub fn new(initial: LauncherState) -> Self {
        Self {
            current: initial,
            last_progress: None,
            logs: VecDeque::with_capacity(MAX_LOG_LINES),
            next_log_id: 1,
        }
    }

    pub fn current(&self) -> LauncherState {
        self.current
    }

    pub fn last_progress(&self) -> Option<&ProgressPayload> {
        self.last_progress.as_ref()
    }

    pub fn set_progress(&mut self, progress: Option<ProgressPayload>) {
        self.last_progress = progress;
    }

    pub fn can_transition(from: LauncherState, to: LauncherState) -> bool {
        if from == to {
            return true;
        }
        matches!(
            (from, to),
            (LauncherState::NotInstalled, LauncherState::Downloading)
                | (LauncherState::NotInstalled, LauncherState::Ready)
                | (LauncherState::Downloading, LauncherState::Installing)
                | (LauncherState::Downloading, LauncherState::Corrupted)
                | (LauncherState::Downloading, LauncherState::NotInstalled)
                | (LauncherState::Downloading, LauncherState::UpdateAvailable)
                | (LauncherState::Installing, LauncherState::Ready)
                | (LauncherState::Installing, LauncherState::Corrupted)
                | (LauncherState::Installing, LauncherState::UpdateAvailable)
                | (LauncherState::UpdateAvailable, LauncherState::Downloading)
                | (LauncherState::UpdateAvailable, LauncherState::Ready)
                | (LauncherState::Ready, LauncherState::StartingBackend)
                | (LauncherState::Ready, LauncherState::UpdateAvailable)
                | (LauncherState::Ready, LauncherState::Installing)
                | (LauncherState::Ready, LauncherState::Corrupted)
                | (LauncherState::Ready, LauncherState::NotInstalled)
                | (LauncherState::StartingBackend, LauncherState::Playing)
                | (LauncherState::StartingBackend, LauncherState::Ready)
                | (LauncherState::StartingBackend, LauncherState::Corrupted)
                | (
                    LauncherState::StartingBackend,
                    LauncherState::UpdateAvailable
                )
                | (LauncherState::Playing, LauncherState::Ready)
                | (LauncherState::Playing, LauncherState::Corrupted)
                | (LauncherState::Corrupted, LauncherState::Installing)
                | (LauncherState::Corrupted, LauncherState::Downloading)
                | (LauncherState::Corrupted, LauncherState::Ready)
        )
    }

    pub fn transition(
        &mut self,
        to: LauncherState,
        reason: Option<String>,
    ) -> Result<StateChangedPayload, LauncherError> {
        let from = self.current;
        if !Self::can_transition(from, to) {
            return Err(LauncherError::InvalidTransition {
                from: from.to_string(),
                to: to.to_string(),
            });
        }
        self.current = to;
        if matches!(
            to,
            LauncherState::Ready
                | LauncherState::NotInstalled
                | LauncherState::UpdateAvailable
                | LauncherState::Corrupted
        ) {
            self.last_progress = None;
        }
        Ok(StateChangedPayload {
            previous_state: from,
            state: to,
            reason,
            timestamp: Utc::now().to_rfc3339(),
        })
    }

    pub fn force_state(
        &mut self,
        to: LauncherState,
        reason: Option<String>,
    ) -> StateChangedPayload {
        let from = self.current;
        self.current = to;
        self.last_progress = None;
        StateChangedPayload {
            previous_state: from,
            state: to,
            reason,
            timestamp: Utc::now().to_rfc3339(),
        }
    }

    pub fn push_log(
        &mut self,
        level: LogLevel,
        source: impl Into<String>,
        message: impl Into<String>,
    ) -> LogLinePayload {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        let line = LogLinePayload {
            id: self.next_log_id,
            timestamp: Utc::now().format("%H:%M:%S%.3f").to_string(),
            level,
            source: source.into(),
            message: message.into(),
        };
        self.next_log_id += 1;
        self.logs.push_back(line.clone());
        line
    }

    pub fn recent_logs(&self) -> Vec<LogLinePayload> {
        self.logs.iter().cloned().collect()
    }

    pub fn clear_logs(&mut self) {
        self.logs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_all_8_states_and_valid_lifecycle_transitions() {
        let mut sm = LauncherStateMachine::new(LauncherState::NotInstalled);
        assert_eq!(sm.current(), LauncherState::NotInstalled);

        sm.transition(LauncherState::Downloading, Some("Install".into()))
            .expect("not_installed -> downloading");
        sm.transition(LauncherState::Installing, Some("Extract".into()))
            .expect("downloading -> installing");
        sm.transition(LauncherState::Ready, Some("Installed".into()))
            .expect("installing -> ready");

        sm.transition(LauncherState::UpdateAvailable, Some("Patch found".into()))
            .expect("ready -> update_available");
        sm.transition(LauncherState::Downloading, Some("Update".into()))
            .expect("update_available -> downloading");
        sm.transition(LauncherState::Installing, None)
            .expect("downloading -> installing");
        sm.transition(LauncherState::Ready, None)
            .expect("installing -> ready");

        sm.transition(LauncherState::StartingBackend, Some("Play".into()))
            .expect("ready -> starting_backend");
        sm.transition(LauncherState::Playing, Some("Client launched".into()))
            .expect("starting_backend -> playing");
        sm.transition(LauncherState::Ready, Some("Game exited".into()))
            .expect("playing -> ready");

        sm.transition(LauncherState::Corrupted, Some("Hash mismatch".into()))
            .expect("ready -> corrupted");
        sm.transition(LauncherState::Installing, Some("Repairing".into()))
            .expect("corrupted -> installing");
        sm.transition(LauncherState::Ready, Some("Repaired".into()))
            .expect("installing -> ready");
    }

    #[test]
    fn rejects_invalid_direct_jumps() {
        let mut sm = LauncherStateMachine::new(LauncherState::NotInstalled);
        let err = sm
            .transition(LauncherState::Playing, None)
            .expect_err("cannot jump from not_installed to playing");
        assert!(matches!(err, LauncherError::InvalidTransition { .. }));

        let mut sm2 = LauncherStateMachine::new(LauncherState::Corrupted);
        let err2 = sm2
            .transition(LauncherState::Playing, None)
            .expect_err("cannot jump from corrupted to playing");
        assert!(matches!(err2, LauncherError::InvalidTransition { .. }));
    }

    #[test]
    fn log_ring_buffer_caps_at_max_lines() {
        let mut sm = LauncherStateMachine::default();
        for i in 0..1050 {
            sm.push_log(LogLevel::Info, "test", format!("line {i}"));
        }
        let logs = sm.recent_logs();
        assert_eq!(logs.len(), MAX_LOG_LINES);
        assert_eq!(logs.first().map(|l| l.id), Some(51));
        assert_eq!(logs.last().map(|l| l.id), Some(1050));
    }

    #[test]
    fn launch_auth_context_serializes_auto_login_and_manual_login_contracts() {
        let ctx_auto = LaunchAuthContext {
            profile_id: "aiorilaa".into(),
            display_name: "Aiorilaa".into(),
            auto_login: true,
        };
        assert!(ctx_auto
            .to_env_vars()
            .contains(&("OVERFIELD_AUTO_LOGIN".into(), "1".into())));
        assert!(ctx_auto.to_cli_args().contains(&"--auto-login".into()));

        let ctx_manual = LaunchAuthContext {
            profile_id: "aiorilaa".into(),
            display_name: "Aiorilaa".into(),
            auto_login: false,
        };
        assert!(ctx_manual
            .to_env_vars()
            .contains(&("OVERFIELD_AUTO_LOGIN".into(), "0".into())));
        assert!(ctx_manual.to_cli_args().contains(&"--manual-login".into()));
    }
}
