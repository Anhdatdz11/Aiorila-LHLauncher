//! "My reports": what this player sent, and whether it is fixed in the versions on this PC.
//! "Known issues": every issue the author published, whoever reported it.
//!
//! Reports themselves stay private. The author publishes a signed list that names each issue in
//! their own words and refers to reports only by a hash of the feedback code, so nobody can see
//! who reported what. The list is matched against the codes kept on this PC.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lh_tuf_core::{compute_bytes_sha256, is_version_newer};
use serde::{Deserialize, Serialize};

use crate::error::LauncherError;
use crate::feedback::{FeedbackCategory, FeedbackSubmitRequest, FeedbackVersions};
use crate::game_updater::{fetch_verified_json_with_policy, FetchRetryPolicy};

const HISTORY_FILE: &str = "feedback-history.json";
const LAST_LIST_FILE: &str = "known-issues-cache.json";
const MAX_HISTORY: usize = 200;

static HISTORY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentReport {
    pub feedback_id: String,
    /// Empty for a code the player typed in, because only the code is known then.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: Option<FeedbackCategory>,
    pub submitted_at: String,
    #[serde(default)]
    pub launcher_version: Option<String>,
    #[serde(default)]
    pub backend_version: Option<String>,
    /// The earlier report this one follows up on ("still happens").
    #[serde(default)]
    pub previous_feedback_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocalizedText {
    #[serde(default)]
    pub vi: String,
    #[serde(default)]
    pub en: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Received,
    Confirmed,
    Fixed,
    NeedInfo,
    NotABug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixedComponent {
    Launcher,
    Backend,
    Game,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixedIn {
    pub component: FixedComponent,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownIssue {
    pub id: String,
    pub title: LocalizedText,
    #[serde(default)]
    pub description: LocalizedText,
    pub status: IssueStatus,
    #[serde(default)]
    pub fixed_in: Option<FixedIn>,
    /// `report_hash` of every feedback code that describes this issue.
    pub reports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownIssuesFile {
    pub schema_version: u32,
    #[serde(default)]
    pub published_at: Option<String>,
    pub issues: Vec<KnownIssue>,
}

/// Where a report stands for the versions installed on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportState {
    Received,
    Confirmed,
    FixedHere,
    UpdateNeeded,
    NeedInfo,
    NotABug,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportWithState {
    #[serde(flatten)]
    pub report: SentReport,
    pub state: ReportState,
    pub issue_title: Option<LocalizedText>,
    pub issue_description: Option<LocalizedText>,
    pub fixed_in: Option<FixedIn>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MyReports {
    pub reports: Vec<ReportWithState>,
    /// The list could not be refreshed, so states may be out of date.
    pub offline: bool,
    pub signature_error: bool,
}

/// A published issue without anything about its reports.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicIssue {
    pub id: String,
    pub title: LocalizedText,
    pub description: LocalizedText,
    pub state: ReportState,
    pub fixed_in: Option<FixedIn>,
    /// This player reported it too.
    pub mine: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicIssues {
    pub issues: Vec<PublicIssue>,
    pub offline: bool,
    pub signature_error: bool,
}

/// Must stay equal to `report_hash` in `scripts/build_known_issues.py`.
pub fn report_hash(feedback_id: &str) -> String {
    compute_bytes_sha256(format!("overfield-feedback:{feedback_id}").as_bytes())
}

fn history_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(HISTORY_FILE)
}

pub fn load_history(app_data_dir: &Path) -> Vec<SentReport> {
    fs::read(history_path(app_data_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), LauncherError> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn add(app_data_dir: &Path, report: SentReport) -> Result<(), LauncherError> {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = history_path(app_data_dir);
    let mut history = load_history(app_data_dir);
    if path.is_file() && history.is_empty() {
        // Unreadable rather than empty: keep it aside instead of overwriting it.
        let _ = fs::rename(&path, path.with_extension("json.damaged"));
    }
    // Resending the same report returns the same code.
    history.retain(|r| r.feedback_id != report.feedback_id);
    history.insert(0, report);
    history.truncate(MAX_HISTORY);
    write_json(&path, &history)
}

/// Remembers a report that the server accepted.
pub fn remember_report(
    app_data_dir: &Path,
    feedback_id: &str,
    request: &FeedbackSubmitRequest,
    versions: &FeedbackVersions,
) -> Result<(), LauncherError> {
    add(
        app_data_dir,
        SentReport {
            feedback_id: feedback_id.to_string(),
            title: request.title.clone(),
            description: request.description.clone(),
            category: Some(request.category),
            submitted_at: chrono::Utc::now().to_rfc3339(),
            launcher_version: Some(versions.launcher_version.clone()),
            backend_version: Some(versions.backend_version.clone()),
            previous_feedback_id: request.previous_feedback_id.clone(),
        },
    )
}

/// Adds a code from a report sent before the launcher kept this list, or from another PC.
pub fn add_code(app_data_dir: &Path, code: &str) -> Result<(), LauncherError> {
    let code = code.trim().to_ascii_lowercase();
    let valid = (6..=80).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if !valid {
        return Err(LauncherError::Other("Invalid feedback code".to_string()));
    }
    if load_history(app_data_dir)
        .iter()
        .any(|r| r.feedback_id == code)
    {
        return Ok(());
    }
    add(
        app_data_dir,
        SentReport {
            feedback_id: code,
            title: String::new(),
            description: String::new(),
            category: None,
            submitted_at: chrono::Utc::now().to_rfc3339(),
            launcher_version: None,
            backend_version: None,
            previous_feedback_id: None,
        },
    )
}

fn state_of(issue: &KnownIssue, installed: &FeedbackVersions) -> ReportState {
    match (issue.status, &issue.fixed_in) {
        (IssueStatus::Received, _) => ReportState::Received,
        (IssueStatus::Confirmed, _) | (IssueStatus::Fixed, None) => ReportState::Confirmed,
        (IssueStatus::NeedInfo, _) => ReportState::NeedInfo,
        (IssueStatus::NotABug, _) => ReportState::NotABug,
        (IssueStatus::Fixed, Some(fix)) => {
            let version = match fix.component {
                FixedComponent::Launcher => &installed.launcher_version,
                FixedComponent::Backend => &installed.backend_version,
                FixedComponent::Game => &installed.game_version,
            };
            let unknown = matches!(version.as_str(), "" | "unknown" | "local");
            if unknown || is_version_newer(version, &fix.version) {
                ReportState::UpdateNeeded
            } else {
                ReportState::FixedHere
            }
        }
    }
}

fn match_reports(
    history: Vec<SentReport>,
    list: Option<&KnownIssuesFile>,
    installed: &FeedbackVersions,
) -> Vec<ReportWithState> {
    history
        .into_iter()
        .map(|report| {
            let hash = report_hash(&report.feedback_id);
            let issue = list.and_then(|l| {
                l.issues
                    .iter()
                    .find(|i| i.reports.iter().any(|r| r.eq_ignore_ascii_case(&hash)))
            });
            ReportWithState {
                state: issue.map_or(ReportState::Received, |i| state_of(i, installed)),
                issue_title: issue.map(|i| i.title.clone()),
                issue_description: issue.map(|i| i.description.clone()),
                fixed_in: issue.and_then(|i| i.fixed_in.clone()),
                report,
            }
        })
        .collect()
}

/// What still affects this PC comes first, what is settled last.
fn list_issues(
    history: &[SentReport],
    list: KnownIssuesFile,
    installed: &FeedbackVersions,
) -> Vec<PublicIssue> {
    let sent: Vec<String> = history
        .iter()
        .map(|r| report_hash(&r.feedback_id))
        .collect();
    let mut issues: Vec<PublicIssue> = list
        .issues
        .into_iter()
        .map(|issue| PublicIssue {
            state: state_of(&issue, installed),
            mine: issue
                .reports
                .iter()
                .any(|r| sent.iter().any(|s| s.eq_ignore_ascii_case(r))),
            id: issue.id,
            title: issue.title,
            description: issue.description,
            fixed_in: issue.fixed_in,
        })
        .collect();
    issues.sort_by_key(|issue| match issue.state {
        ReportState::UpdateNeeded => 0,
        ReportState::Confirmed | ReportState::NeedInfo | ReportState::Received => 1,
        ReportState::FixedHere => 2,
        ReportState::NotABug => 3,
    });
    issues
}

struct IssueList {
    file: Option<KnownIssuesFile>,
    offline: bool,
    signature_error: bool,
}

/// The published list, or the last verified one when the server cannot be reached or sends
/// something that is not signed by the author.
async fn load_issue_list(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    app_data_dir: &Path,
) -> IssueList {
    let cache = app_data_dir.join(LAST_LIST_FILE);
    let policy = FetchRetryPolicy {
        max_retries: 1,
        base_backoff_ms: 250,
    };
    let (mut offline, mut signature_error) = (false, false);
    let fetched =
        fetch_verified_json_with_policy::<KnownIssuesFile>(client, url, pubkey, policy).await;
    let file = match fetched {
        Ok((fresh, _)) => {
            let _ = write_json(&cache, &fresh);
            Some(fresh)
        }
        // Nothing has been published yet.
        Err(LauncherError::HttpNotFound { .. }) => None,
        Err(err) => {
            signature_error = matches!(err, LauncherError::SignatureVerificationFailed(_));
            offline = !signature_error;
            fs::read(&cache)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        }
    };
    IssueList {
        file,
        offline,
        signature_error,
    }
}

/// Everything the author published, for the "Known issues" tab.
pub async fn public_issues(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    app_data_dir: &Path,
    installed: &FeedbackVersions,
) -> PublicIssues {
    let list = load_issue_list(client, url, pubkey, app_data_dir).await;
    let history = load_history(app_data_dir);
    PublicIssues {
        issues: list
            .file
            .map(|file| list_issues(&history, file, installed))
            .unwrap_or_default(),
        offline: list.offline,
        signature_error: list.signature_error,
    }
}

/// The player's reports with their current state.
pub async fn my_reports(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    app_data_dir: &Path,
    installed: &FeedbackVersions,
) -> MyReports {
    let history = load_history(app_data_dir);
    let list = if history.is_empty() {
        IssueList {
            file: None,
            offline: false,
            signature_error: false,
        }
    } else {
        load_issue_list(client, url, pubkey, app_data_dir).await
    };
    MyReports {
        reports: match_reports(history, list.file.as_ref(), installed),
        offline: list.offline,
        signature_error: list.signature_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(launcher: &str, backend: &str) -> FeedbackVersions {
        FeedbackVersions {
            launcher_version: launcher.into(),
            game_version: "unknown".into(),
            backend_version: backend.into(),
            release_channel: "stable".into(),
            ui_language: "vi".into(),
        }
    }

    fn list(status: &str, fixed_in: serde_json::Value, code: &str) -> KnownIssuesFile {
        serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "issues": [{
                "id": "shop-sold-out",
                "title": {"vi": "Cửa hàng", "en": "Shop"},
                "status": status,
                "fixed_in": fixed_in,
                "reports": [report_hash(code)],
            }],
        }))
        .unwrap()
    }

    #[test]
    fn state_follows_the_versions_on_this_pc() {
        let tmp = tempfile::TempDir::new().unwrap();
        add_code(tmp.path(), " FB-2026-0001 ").unwrap();
        add_code(tmp.path(), "FB-2026-0001").unwrap();
        add_code(tmp.path(), "FB-2026-0002").unwrap();
        assert!(add_code(tmp.path(), "../etc/x").is_err());
        let history = load_history(tmp.path());
        assert_eq!(history.len(), 2, "the same code is kept once");

        let fix = serde_json::json!({"component": "backend", "version": "W5.0-BetaTest-1.1"});
        let list = list("fixed", fix, "fb-2026-0001");
        let state = |backend: &str| {
            let all = match_reports(history.clone(), Some(&list), &versions("1.1.0", backend));
            assert_eq!(all[0].state, ReportState::Received, "unknown code");
            assert!(all[0].issue_title.is_none());
            all[1].state
        };
        assert_eq!(state("W5.0-BetaTest-1.0"), ReportState::UpdateNeeded);
        assert_eq!(state("W5.0-BetaTest-1.1"), ReportState::FixedHere);
        assert_eq!(state("W5.0-BetaTest-1.2"), ReportState::FixedHere);
        assert_eq!(state("local"), ReportState::UpdateNeeded);
    }

    #[test]
    fn public_list_shows_every_issue_without_its_reports() {
        let tmp = tempfile::TempDir::new().unwrap();
        add_code(tmp.path(), "FB-2026-0001").unwrap();
        let fix = serde_json::json!({"component": "backend", "version": "W5.0-BetaTest-1.1"});
        let mut file = list("fixed", fix, "fb-2026-0001");
        let other = list("confirmed", serde_json::Value::Null, "fb-2026-0002");
        file.issues.extend(other.issues);

        let show = |backend: &str| {
            let history = load_history(tmp.path());
            list_issues(&history, file.clone(), &versions("1.1.0", backend))
        };
        let states = |issues: &[PublicIssue]| -> Vec<_> {
            issues.iter().map(|i| (i.state, i.mine)).collect()
        };
        assert_eq!(
            states(&show("W5.0-BetaTest-1.0")),
            [
                (ReportState::UpdateNeeded, true),
                (ReportState::Confirmed, false)
            ]
        );
        let settled = show("W5.0-BetaTest-1.1");
        assert_eq!(
            states(&settled),
            [
                (ReportState::Confirmed, false),
                (ReportState::FixedHere, true)
            ]
        );
        let json = serde_json::to_string(&settled).unwrap();
        assert!(!json.contains(&report_hash("fb-2026-0002")));
    }

    #[test]
    fn a_damaged_history_is_kept_aside() {
        let tmp = tempfile::TempDir::new().unwrap();
        fs::write(tmp.path().join(HISTORY_FILE), b"{broken").unwrap();
        add_code(tmp.path(), "FB-2026-0003").unwrap();
        assert_eq!(load_history(tmp.path()).len(), 1);
        assert!(tmp.path().join("feedback-history.json.damaged").is_file());
    }

    #[test]
    fn report_hash_matches_the_author_script() {
        assert_eq!(
            report_hash("FB-TEST-000001"),
            "d24b8c49712211ab0949a68691dcd225dc98ea88c579c56f146b34858aae48ca"
        );
    }
}
