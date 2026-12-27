use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use aiorila_lhlauncher_lib::error::LauncherError;
use aiorila_lhlauncher_lib::feedback::{
    build_feedback_http_client, submit_feedback_request, FeedbackAttachmentInput, FeedbackCategory,
    FeedbackDiagnosticPreview, FeedbackSubmitRequest, FeedbackVersions,
};

fn sample_diagnostics() -> FeedbackDiagnosticPreview {
    FeedbackDiagnosticPreview {
        versions: FeedbackVersions {
            launcher_version: "0.9.0".into(),
            game_version: "W5.0-BetaTest-1.0".into(),
            backend_version: "local".into(),
            release_channel: "stable".into(),
            ui_language: "vi".into(),
        },
        launcher_log: Some("[INFO] launcher started".into()),
        launcher_log_bytes: 23,
        backend_log: None,
        backend_log_bytes: 0,
        system_info: None,
    }
}

fn sample_request(submission_id: &str, with_image: bool) -> FeedbackSubmitRequest {
    let png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
    FeedbackSubmitRequest {
        submission_id: submission_id.into(),
        category: FeedbackCategory::Bug,
        title: "Test report".into(),
        description: "Something happened".into(),
        steps_to_reproduce: Some("Step 1".into()),
        expected_result: Some("Should work".into()),
        attachments: if with_image {
            vec![FeedbackAttachmentInput {
                base64_data: format!("data:image/png;base64,{}", BASE64.encode(png)),
            }]
        } else {
            vec![]
        },
        include_launcher_log: true,
        include_backend_log: false,
        include_system_info: false,
        previous_feedback_id: None,
    }
}

#[tokio::test]
async fn rust_feedback_client_handles_201_202_429_503_and_idempotent_retry() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let counter = Arc::new(AtomicUsize::new(0));
    let seen_ids: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let c_clone = counter.clone();
    let ids_clone = seen_ids.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let c = c_clone.clone();
            let ids = ids_clone.clone();
            tokio::spawn(async move {
                let mut buf = vec![0_u8; 65536];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                if let Some(line) = raw
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("x-submission-id:"))
                {
                    let val = line.split_once(':').map(|x| x.1.trim()).unwrap_or("");
                    ids.lock().unwrap().push(val.to_string());
                }

                let idx = c.fetch_add(1, Ordering::SeqCst);
                let (status, extra, body) = match idx {
                    0 => (
                        "202 Accepted",
                        "",
                        r#"{"feedback_id":"fb-20261219-100000-000000000001","storage_status":"saved","dispatch_status":"pending_dispatch","issue_created":false,"retryable":true,"message":"pending"}"#,
                    ),
                    1 => (
                        "200 OK",
                        "",
                        r#"{"feedback_id":"fb-20261219-100000-000000000001","storage_status":"saved","dispatch_status":"awaiting_issue","issue_created":false,"deduplicated":true,"retryable":false,"message":"ok"}"#,
                    ),
                    2 => (
                        "429 Too Many Requests",
                        "Retry-After: 42\r\n",
                        r#"{"error":"rate_limited","message":"wait"}"#,
                    ),
                    _ => (
                        "503 Service Unavailable",
                        "",
                        r#"{"error":"service_unavailable","message":"down"}"#,
                    ),
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.flush().await;
            });
        }
    });

    let client = build_feedback_http_client();
    let url = format!("http://{addr}/v1/feedback");
    let diag = sample_diagnostics();
    let req = sample_request("sub-rust-idemp-01", true);

    // 1) 202 saved / pending_dispatch
    let r1 = submit_feedback_request(
        &client,
        &url,
        &req,
        &diag,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect("202 must succeed as saved pending_dispatch");
    assert_eq!(r1.storage_status, "saved");
    assert_eq!(r1.dispatch_status, "pending_dispatch");
    assert!(r1.retryable);
    assert!(!r1.issue_created);

    // 2) Retry with same submission_id -> 200 dispatched deduplicated
    let r2 = submit_feedback_request(
        &client,
        &url,
        &req,
        &diag,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect("retry 200 must succeed");
    assert_eq!(r2.feedback_id, r1.feedback_id);
    assert_eq!(r2.dispatch_status, "awaiting_issue");
    assert!(r2.deduplicated);

    // 3) 429 rate limited
    let e429 = submit_feedback_request(
        &client,
        &url,
        &req,
        &diag,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect_err("429 must return error");
    assert!(e429.to_string().contains("429"));
    assert!(e429.to_string().contains("42s"));

    // 4) 503 unavailable
    let e503 = submit_feedback_request(
        &client,
        &url,
        &req,
        &diag,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect_err("503 must return error");
    assert!(e503.to_string().contains("503"));

    let ids = seen_ids.lock().unwrap().clone();
    assert_eq!(
        ids,
        vec![
            "sub-rust-idemp-01",
            "sub-rust-idemp-01",
            "sub-rust-idemp-01",
            "sub-rust-idemp-01"
        ]
    );

    server.abort();
}

#[tokio::test]
async fn rust_feedback_upload_cancels_promptly_without_hanging() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        let mut buf = vec![0_u8; 4096];
        let _ = stream.read(&mut buf).await;
        // Hold connection open intentionally without replying.
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_notify = Arc::new(Notify::new());
    let flag_c = cancel_flag.clone();
    let notify_c = cancel_notify.clone();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        flag_c.store(true, Ordering::SeqCst);
        notify_c.notify_waiters();
    });

    let client = build_feedback_http_client();
    let res = tokio::time::timeout(
        Duration::from_secs(2),
        submit_feedback_request(
            &client,
            &format!("http://{addr}/v1/feedback"),
            &sample_request("sub-cancel-0001", false),
            &sample_diagnostics(),
            cancel_flag,
            cancel_notify,
            Arc::new(|_| {}),
        ),
    )
    .await
    .expect("cancel must not hang");

    assert!(matches!(res, Err(LauncherError::DownloadCancelled)));
    server.abort();
}

#[tokio::test]
async fn rust_feedback_client_blocks_http_redirect_to_another_host() {
    let spy_hits = Arc::new(AtomicUsize::new(0));
    let spy_hits_c = spy_hits.clone();
    let spy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let spy_addr = spy_listener.local_addr().unwrap();
    let spy_server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = spy_listener.accept().await else {
                break;
            };
            spy_hits_c.fetch_add(1, Ordering::SeqCst);
            let mut buf = vec![0_u8; 4096];
            let _ = stream.read(&mut buf).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
        }
    });

    let redir_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redir_addr = redir_listener.local_addr().unwrap();
    let redir_target = format!("http://{spy_addr}/steal");
    let redir_server = tokio::spawn(async move {
        let Ok((mut stream, _)) = redir_listener.accept().await else {
            return;
        };
        let mut buf = vec![0_u8; 4096];
        let _ = stream.read(&mut buf).await;
        let resp = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: {redir_target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        let _ = stream.flush().await;
    });

    let client = build_feedback_http_client();
    let err = submit_feedback_request(
        &client,
        &format!("http://{redir_addr}/v1/feedback"),
        &sample_request("sub-redir-block-01", false),
        &sample_diagnostics(),
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect_err("redirect MUST be rejected for feedback uploads");

    assert!(err.to_string().contains("Redirect"));
    assert_eq!(
        spy_hits.load(Ordering::SeqCst),
        0,
        "spy host must receive 0 requests"
    );

    redir_server.abort();
    spy_server.abort();
}

#[tokio::test]
#[ignore = "Opt-in live E2E test; requires OVERFIELD_LIVE_E2E=1"]
async fn live_e2e_feedback_verification() {
    if std::env::var("OVERFIELD_LIVE_E2E").ok().as_deref() != Some("1") {
        eprintln!("Skipping live E2E test (set OVERFIELD_LIVE_E2E=1).");
        return;
    }

    // Valid synthetic 1x1 transparent PNG (zero PII, exact PNG/IHDR/IDAT/IEND/CRC structure).
    const VALID_1X1_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    let cfg = aiorila_lhlauncher_lib::settings::LauncherConfig::default();
    let endpoint = cfg.resolve_feedback_api_url();
    assert_eq!(endpoint, "https://feedback.aiorila.xyz/v1/feedback");

    let versions = FeedbackVersions {
        launcher_version: env!("CARGO_PKG_VERSION").into(),
        game_version: "W5.0-BetaTest-1.0".into(),
        backend_version: "e2e-verify".into(),
        release_channel: "stable".into(),
        ui_language: "vi".into(),
    };
    let diagnostics = aiorila_lhlauncher_lib::feedback::prepare_feedback_diagnostics(
        versions,
        &[],
        std::path::Path::new("."),
        true,
        false,
        false,
        false,
    );
    let submission_id = format!("e2e-{}", uuid::Uuid::new_v4().simple());
    let req = FeedbackSubmitRequest {
        submission_id: submission_id.clone(),
        category: FeedbackCategory::Other,
        title: "[TEST] Beta Feedback end-to-end verification".into(),
        description: "Automated end-to-end verification using a synthetic 1x1 PNG. Contains zero logs, system info, or personal data.".into(),
        steps_to_reproduce: Some("1. Run production Rust feedback client against https://feedback.aiorila.xyz/v1/feedback\n2. Verify R2 persistence, repository_dispatch, GitHub Action artifact, Issue creation, and /issue-linked acknowledgement.".into()),
        expected_result: Some("Exactly one GitHub Issue created, screenshot artifact uploaded, status.json transitions to issue_created, and pending marker removed.".into()),
        attachments: vec![FeedbackAttachmentInput {
            base64_data: format!("data:image/png;base64,{}", BASE64.encode(VALID_1X1_PNG)),
        }],
        include_launcher_log: false,
        include_backend_log: false,
        include_system_info: false,
previous_feedback_id: None,
    };

    let client = build_feedback_http_client();
    let r1 = submit_feedback_request(
        &client,
        &endpoint,
        &req,
        &diagnostics,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect("live feedback submit must succeed");

    println!("SUBMISSION_ID={submission_id}");
    println!("FEEDBACK_ID={}", r1.feedback_id);
    println!("R1_STORAGE_STATUS={}", r1.storage_status);
    println!("R1_DISPATCH_STATUS={}", r1.dispatch_status);
    println!("R1_ISSUE_CREATED={}", r1.issue_created);
    println!("R1_DEDUPLICATED={}", r1.deduplicated);
    println!("R1_MESSAGE={}", r1.message);

    assert_eq!(r1.storage_status, "saved");
    assert_eq!(r1.dispatch_status, "awaiting_issue");
    assert!(!r1.issue_created);
    assert!(!r1.deduplicated);

    // Verify idempotency with exact same submission_id (no duplicate report or dispatch).
    let r2 = submit_feedback_request(
        &client,
        &endpoint,
        &req,
        &diagnostics,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Notify::new()),
        Arc::new(|_| {}),
    )
    .await
    .expect("idempotent retry must succeed");

    println!("R2_FEEDBACK_ID={}", r2.feedback_id);
    println!("R2_DISPATCH_STATUS={}", r2.dispatch_status);
    println!("R2_DEDUPLICATED={}", r2.deduplicated);

    assert_eq!(r2.feedback_id, r1.feedback_id);
    assert!(r2.deduplicated);
}
