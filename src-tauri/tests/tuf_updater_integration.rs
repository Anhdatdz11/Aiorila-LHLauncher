use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use lh_tuf_core::{
    compute_bytes_sha256, encode_sig_hex, generate_keypair, parse_game_build_manifest, sign_bytes,
    validate_manifest_rel_path, verify_ed25519_signature, BackendChannelManifest,
    GameBuildManifest, GameChannelManifest, InstalledStateRecord, LauncherChannelManifest,
    ManifestComponent, ManifestFileEntry,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use aiorila_lhlauncher_lib::backend_updater::{
    apply_backend_update, check_backend_update, load_backend_installed_state,
    validate_backend_manifest_urls,
};
use aiorila_lhlauncher_lib::download_engine::{
    build_candidate_urls, download_delta_parallel, BandwidthLimiter, DownloadControl,
    DownloadOptions,
};
use aiorila_lhlauncher_lib::error::LauncherError;
use aiorila_lhlauncher_lib::game_updater::{
    apply_game_manifest_update, check_game_update_from_channel, fetch_verified_bytes_with_policy,
    fetch_verified_json_with_policy, load_installed_state, save_installed_state, CompareMode,
    FetchRetryPolicy,
};
use aiorila_lhlauncher_lib::self_updater::validate_launcher_channel_manifest;

struct MockRouteResponse {
    status: u16,
    body: Vec<u8>,
}

type MockHandler = Arc<dyn Fn(&str, Option<(u64, u64)>, usize) -> MockRouteResponse + Send + Sync>;

async fn spawn_mock_http_server(handler: MockHandler) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let counters: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            let c = counters.clone();
            tokio::spawn(async move {
                let mut buf = vec![0_u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                let range_header = req.lines().find_map(|line| {
                    let lower = line.to_ascii_lowercase();
                    if lower.starts_with("range:") {
                        let val = lower.strip_prefix("range:")?.trim();
                        let bytes = val.strip_prefix("bytes=")?;
                        let (s, e) = bytes.split_once('-')?;
                        let start = s.parse::<u64>().ok()?;
                        let end = e.parse::<u64>().unwrap_or(u64::MAX);
                        Some((start, end))
                    } else {
                        None
                    }
                });

                let attempt = {
                    let mut map = c.lock().unwrap();
                    let entry = map.entry(path.to_string()).or_insert(0);
                    let cur = *entry;
                    *entry += 1;
                    cur
                };

                let resp = h(path, range_header, attempt);
                let (status_text, final_status, payload, content_range) = if resp.status == 200 {
                    if let Some((start, end)) = range_header {
                        let total = resp.body.len() as u64;
                        if start < total {
                            let clamped_end = end.min(total - 1);
                            let slice = resp.body[start as usize..=clamped_end as usize].to_vec();
                            (
                                "Partial Content",
                                206_u16,
                                slice,
                                Some(format!("bytes {start}-{clamped_end}/{total}")),
                            )
                        } else {
                            ("Range Not Satisfiable", 416_u16, Vec::new(), None)
                        }
                    } else {
                        ("OK", 200_u16, resp.body, None)
                    }
                } else {
                    ("Error", resp.status, resp.body, None)
                };

                let mut head = format!(
                    "HTTP/1.1 {final_status} {status_text}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    payload.len()
                );
                if let Some(cr) = content_range {
                    head.push_str(&format!("Content-Range: {cr}\r\n"));
                }
                head.push_str("\r\n");

                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&payload).await;
                let _ = stream.flush().await;
            });
        }
    });

    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn tuf_channel_verification_accepts_valid_and_rejects_tampered_manifest() {
    let (sk, vk) = generate_keypair();
    let pub_bytes = vk.to_bytes();

    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let catalog_dir = tmp.path().join("catalog");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&catalog_dir).unwrap();

    let file_data = b"OVERFIELD_CLIENT_DATA_V1".to_vec();
    let file_sha = compute_bytes_sha256(&file_data);

    let build_manifest = GameBuildManifest {
        schema_version: 1,
        version: "W5.0-BetaTest-1.0".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        base_url: "http://127.0.0.1:1".into(),
        fallback_base_urls: vec![],
        files: vec![ManifestFileEntry {
            path: "bin/test.dat".into(),
            size: file_data.len() as u64,
            sha256: file_sha,
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        }],
    };
    let manifest_bytes = serde_json::to_vec(&build_manifest).unwrap();
    let manifest_sig = encode_sig_hex(&sign_bytes(&sk, &manifest_bytes));

    let channel_url_holder: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let cu_clone = channel_url_holder.clone();
    let tamper_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let tf_clone = tamper_flag.clone();

    let (base_url, server) =
        spawn_mock_http_server(Arc::new(move |path, _range, _attempt| match path {
            "/channels/game-stable.json" => {
                let mut m_url = cu_clone.lock().unwrap().clone();
                if m_url.is_empty() {
                    m_url = "http://127.0.0.1:1/manifest.json".into();
                }
                let ch = GameChannelManifest {
                    schema_version: 1,
                    channel: "stable".into(),
                    version: "W5.0-BetaTest-1.0".into(),
                    published_at: "2026-12-19T00:00:00Z".into(),
                    release_sequence: None,
                    expires_at: None,
                    release_notes: Some("Initial release".into()),
                    manifest_url: m_url,
                    fallback_base_urls: vec![],
                    min_launcher_version: Some("0.9.0".into()),
                    changelog: None,
                    history: vec![],
                    revoked_versions: vec![],
                };
                MockRouteResponse {
                    status: 200,
                    body: serde_json::to_vec(&ch).unwrap(),
                }
            }
            "/channels/game-stable.json.sig" => {
                let m_url = cu_clone.lock().unwrap().clone();
                let ch = GameChannelManifest {
                    schema_version: 1,
                    channel: "stable".into(),
                    version: "W5.0-BetaTest-1.0".into(),
                    published_at: "2026-12-19T00:00:00Z".into(),
                    release_sequence: None,
                    expires_at: None,
                    release_notes: Some("Initial release".into()),
                    manifest_url: m_url,
                    fallback_base_urls: vec![],
                    min_launcher_version: Some("0.9.0".into()),
                    changelog: None,
                    history: vec![],
                    revoked_versions: vec![],
                };
                let body = serde_json::to_vec(&ch).unwrap();
                let sig = encode_sig_hex(&sign_bytes(&sk, &body));
                MockRouteResponse {
                    status: 200,
                    body: sig.into_bytes(),
                }
            }
            "/manifest.json" => {
                let mut bytes = manifest_bytes.clone();
                if tf_clone.load(Ordering::SeqCst) {
                    bytes[2] ^= 0x01;
                }
                MockRouteResponse {
                    status: 200,
                    body: bytes,
                }
            }
            "/manifest.json.sig" => MockRouteResponse {
                status: 200,
                body: manifest_sig.clone().into_bytes(),
            },
            _ => MockRouteResponse {
                status: 404,
                body: b"not found".to_vec(),
            },
        }))
        .await;

    *channel_url_holder.lock().unwrap() = format!("{base_url}/manifest.json");
    let client = reqwest::Client::new();

    let (res, _, _, _) = check_game_update_from_channel(
        &client,
        &format!("{base_url}/channels/game-stable.json"),
        &pub_bytes,
        &game_dir,
        &catalog_dir,
    )
    .await
    .expect("valid signed manifest must succeed");
    assert!(res.update_available);
    assert_eq!(res.delta_file_count, 1);

    // Flip 1 byte in manifest -> MUST fail Ed25519 verification!
    tamper_flag.store(true, Ordering::SeqCst);
    let err = check_game_update_from_channel(
        &client,
        &format!("{base_url}/channels/game-stable.json"),
        &pub_bytes,
        &game_dir,
        &catalog_dir,
    )
    .await
    .expect_err("tampered manifest must be rejected");
    assert!(matches!(err, LauncherError::SignatureVerificationFailed(_)));

    server.abort();
}

#[tokio::test]
async fn parallel_resume_retry_and_cdn_fallback_succeed() {
    let tmp = TempDir::new().unwrap();
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).unwrap();

    // File 1: pre-seed partial .part file to test HTTP Range resume!
    let resume_data = vec![b'R'; 1024];
    let resume_sha = compute_bytes_sha256(&resume_data);
    fs::write(staging.join("resume.bin.part"), &resume_data[..400]).unwrap();
    let saw_range_header = Arc::new(AtomicUsize::new(0));
    let saw_range_clone = saw_range_header.clone();

    // File 2: primary returns HTTP 500 on ALL attempts -> must failover to fallback CDN!
    let fb_data = b"FALLBACK_CDN_PAYLOAD_OK".to_vec();
    let fb_sha = compute_bytes_sha256(&fb_data);
    let fb_data_c = fb_data.clone();

    // File 3: primary returns corrupted bytes once (SHA-256 mismatch), then valid bytes!
    let flaky_data = b"FLAKY_GOOD_DATA_12345".to_vec();
    let flaky_sha = compute_bytes_sha256(&flaky_data);
    let flaky_data_c = flaky_data.clone();

    let (primary_url, primary_srv) =
        spawn_mock_http_server(Arc::new(move |path, range, attempt| {
            match path {
                "/resume.bin" => {
                    if range.is_some() {
                        saw_range_clone.fetch_add(1, Ordering::SeqCst);
                    }
                    MockRouteResponse {
                        status: 200,
                        body: resume_data.clone(),
                    }
                }
                "/fallback.bin" => MockRouteResponse {
                    status: 500,
                    body: b"primary down".to_vec(),
                },
                "/flaky.bin" => {
                    if attempt == 0 {
                        MockRouteResponse {
                            status: 200,
                            body: vec![b'X'; flaky_data_c.len()], // bad SHA-256!
                        }
                    } else {
                        MockRouteResponse {
                            status: 200,
                            body: flaky_data_c.clone(),
                        }
                    }
                }
                _ => MockRouteResponse {
                    status: 404,
                    body: Vec::new(),
                },
            }
        }))
        .await;

    let (fallback_url, fallback_srv) =
        spawn_mock_http_server(Arc::new(move |path, _range, _attempt| {
            if path == "/fallback.bin" {
                MockRouteResponse {
                    status: 200,
                    body: fb_data_c.clone(),
                }
            } else {
                MockRouteResponse {
                    status: 404,
                    body: Vec::new(),
                }
            }
        }))
        .await;

    let entries = vec![
        ManifestFileEntry {
            path: "resume.bin".into(),
            size: 1024,
            sha256: resume_sha,
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        },
        ManifestFileEntry {
            path: "fallback.bin".into(),
            size: fb_data.len() as u64,
            sha256: fb_sha,
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        },
        ManifestFileEntry {
            path: "flaky.bin".into(),
            size: flaky_data.len() as u64,
            sha256: flaky_sha,
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        },
    ];

    let client = reqwest::Client::new();
    let opts = DownloadOptions {
        concurrency: 3,
        max_retries: 2,
        base_backoff_ms: 10,
        verify_sha256: true,
    };

    download_delta_parallel(
        &client,
        &primary_url,
        &[fallback_url],
        &staging,
        &entries,
        opts,
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
    )
    .await
    .expect("parallel download with resume + retry + fallback must succeed");

    assert!(
        saw_range_header.load(Ordering::SeqCst) >= 1,
        "expected HTTP Range resume request"
    );
    assert_eq!(fs::read(staging.join("fallback.bin")).unwrap(), fb_data);
    assert_eq!(fs::read(staging.join("flaky.bin")).unwrap(), flaky_data);

    primary_srv.abort();
    fallback_srv.abort();
}

#[tokio::test]
async fn bandwidth_limiter_throttles_download_rate() {
    let limiter = BandwidthLimiter::new(200_000); // 200 KB/s
    let start = Instant::now();
    // Acquire 200 KB in 4 chunks of 50 KB -> should take meaningful throttling time
    for _ in 0..4 {
        limiter.acquire(50_000).await;
    }
    let elapsed = start.elapsed();
    // Initial burst allows 64KB, remaining ~136KB at 200KB/s -> ~0.68s
    assert!(
        elapsed.as_millis() >= 450,
        "Expected limiter to throttle >= 450ms, actual: {}ms",
        elapsed.as_millis()
    );
}

#[tokio::test]
async fn game_update_rolls_back_cleanly_on_swap_failure() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let catalog_dir = tmp.path().join("catalog");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&catalog_dir).unwrap();

    fs::write(game_dir.join("a.dll"), b"OLD_A").unwrap();
    fs::write(game_dir.join("b.dll"), b"OLD_B").unwrap();
    // User file NOT in manifest MUST remain untouched!
    fs::write(game_dir.join("ReShade.ini"), b"USER_MOD").unwrap();

    let new_a = b"NEW_A_DATA".to_vec();
    let new_b = b"NEW_B_DATA".to_vec();
    let sha_a = compute_bytes_sha256(&new_a);
    let sha_b = compute_bytes_sha256(&new_b);
    let na = new_a.clone();
    let nb = new_b.clone();

    let (base_url, server) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/a.dll" => MockRouteResponse {
            status: 200,
            body: na.clone(),
        },
        "/b.dll" => MockRouteResponse {
            status: 200,
            body: nb.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "W5.0-BetaTest-2.0".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        base_url,
        fallback_base_urls: vec![],
        files: vec![
            ManifestFileEntry {
                path: "a.dll".into(),
                size: new_a.len() as u64,
                sha256: sha_a,
                component: ManifestComponent::Client,
                url: None,
                remote_path: None,
            },
            ManifestFileEntry {
                path: "b.dll".into(),
                size: new_b.len() as u64,
                sha256: sha_b,
                component: ManifestComponent::Client,
                url: None,
                remote_path: None,
            },
        ],
    };

    let fault = |p: &Path| -> std::io::Result<()> {
        if p == Path::new("b.dll") {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated game swap error",
            ))
        } else {
            Ok(())
        }
    };

    let client = reqwest::Client::new();
    let res = apply_game_manifest_update(
        &client,
        &manifest,
        "dummy_manifest_sha",
        &[],
        &game_dir,
        &catalog_dir,
        CompareMode::FastSizeAndExists,
        false,
        DownloadOptions {
            concurrency: 2,
            max_retries: 1,
            base_backoff_ms: 10,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&fault),
    )
    .await;

    assert!(res.is_err(), "expected swap failure");
    assert_eq!(fs::read(game_dir.join("a.dll")).unwrap(), b"OLD_A");
    assert_eq!(fs::read(game_dir.join("b.dll")).unwrap(), b"OLD_B");
    assert_eq!(fs::read(game_dir.join("ReShade.ini")).unwrap(), b"USER_MOD");

    assert!(
        !game_dir
            .join(lh_tuf_core::ownership::OWNERSHIP_FILE)
            .exists(),
        "a rolled back update must not claim any file"
    );

    server.abort();
}

#[tokio::test]
async fn backend_update_follows_302_redirect_verifies_ed25519_sha256_and_rolls_back_on_error() {
    let (sk, vk) = generate_keypair();
    let pub_bytes = vk.to_bytes();

    // Reject api.github.com URLs
    assert!(validate_backend_manifest_urls(&[
        "https://api.github.com/repos/anhdatdz11/overfield-lh/releases/latest".into()
    ])
    .is_err());

    let new_binary = b"MZ_FAKE_LH_SERVER_V2_PAYLOAD_BYTES".to_vec();
    let new_sha = compute_bytes_sha256(&new_binary);
    let bin_for_cdn = new_binary.clone();

    // Server 1: simulated GitHub Releases CDN endpoint serving final bytes
    let (cdn_url, cdn_srv) = spawn_mock_http_server(Arc::new(move |path, _range, _attempt| {
        if path == "/cdn/lh-server.exe" {
            MockRouteResponse {
                status: 200,
                body: bin_for_cdn.clone(),
            }
        } else {
            MockRouteResponse {
                status: 404,
                body: Vec::new(),
            }
        }
    }))
    .await;

    // Server 2: returns 302 Found redirecting to Server 1 (mirrors GitHub Releases download)
    let redirect_target = format!("{cdn_url}/cdn/lh-server.exe");
    let listener_302 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_302 = listener_302.local_addr().unwrap();
    let redir_srv = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener_302.accept().await else {
                break;
            };
            let loc = redirect_target.clone();
            tokio::spawn(async move {
                let mut buf = vec![0_u8; 2048];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.flush().await;
            });
        }
    });
    let github_release_url = format!("http://{addr_302}/releases/download/v1.0/lh-server.exe");

    // Server 3: signed backend-stable.json channel endpoint
    let manifest = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "W5.0-backend-1.1".into(),
        published_at: Some("2026-12-19T00:00:00Z".into()),
        release_sequence: None,
        expires_at: None,
        min_launcher_version: None,
        release_notes: Some("Backend release test".into()),
        filename: "lh-server.exe".into(),
        size: new_binary.len() as u64,
        sha256: new_sha.clone(),
        urls: vec![github_release_url.clone()],
        runtime: None,
        ..Default::default()
    };
    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
    let manifest_sig = encode_sig_hex(&sign_bytes(&sk, &manifest_bytes));
    let mb_clone = manifest_bytes.clone();
    let ms_clone = manifest_sig.clone();
    let tamper_channel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let tc_clone = tamper_channel.clone();

    let (ch_base, ch_srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/channels/backend-stable.json" => {
            let mut b = mb_clone.clone();
            if tc_clone.load(Ordering::SeqCst) {
                b[5] ^= 0x01;
            }
            MockRouteResponse {
                status: 200,
                body: b,
            }
        }
        "/channels/backend-stable.json.sig" => MockRouteResponse {
            status: 200,
            body: ms_clone.clone().into_bytes(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let tmp = TempDir::new().unwrap();
    let backend_dir = tmp.path().join("backend");
    fs::create_dir_all(&backend_dir).unwrap();
    let existing_exe = backend_dir.join("lh-server.exe");
    fs::write(&existing_exe, b"OLD_LH_SERVER_V1").unwrap();

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .unwrap();
    let channel_url = format!("{ch_base}/channels/backend-stable.json");

    // 1. Valid Ed25519 check detects update available
    let (check, verified_manifest) =
        check_backend_update(&client, &channel_url, &pub_bytes, &existing_exe, "")
            .await
            .expect("valid backend channel");
    assert!(check.update_available);
    assert_eq!(check.latest_version, "W5.0-backend-1.1");

    // 2. Tampered backend-stable.json MUST fail Ed25519
    tamper_channel.store(true, Ordering::SeqCst);
    let err_sig = check_backend_update(&client, &channel_url, &pub_bytes, &existing_exe, "")
        .await
        .expect_err("tampered backend channel must fail");
    assert!(matches!(
        err_sig,
        LauncherError::SignatureVerificationFailed(_)
    ));
    tamper_channel.store(false, Ordering::SeqCst);

    // 3a. Placeholder all-zero SHA-256 must be rejected at schema validation before download
    let mut zero_sha_manifest = verified_manifest.clone();
    zero_sha_manifest.sha256 = "0".repeat(64);
    let err_zero = apply_backend_update(
        &client,
        &zero_sha_manifest,
        &backend_dir,
        false,
        DownloadOptions {
            concurrency: 1,
            max_retries: 0,
            base_backoff_ms: 5,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect_err("placeholder all-zero sha256 must fail schema validation");
    assert!(matches!(err_zero, LauncherError::SchemaInvalid(_)));
    assert_eq!(fs::read(&existing_exe).unwrap(), b"OLD_LH_SERVER_V1");

    // 3b. Bad non-zero SHA-256 must fail without touching existing lh-server.exe
    let mut bad_sha_manifest = verified_manifest.clone();
    bad_sha_manifest.sha256 = "e".repeat(64);
    let err_sha = apply_backend_update(
        &client,
        &bad_sha_manifest,
        &backend_dir,
        false,
        DownloadOptions {
            concurrency: 1,
            max_retries: 0,
            base_backoff_ms: 5,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect_err("bad sha256 must fail");
    assert!(matches!(
        err_sha,
        LauncherError::Tuf(lh_tuf_core::TufError::Sha256Mismatch { .. })
    ));
    assert_eq!(fs::read(&existing_exe).unwrap(), b"OLD_LH_SERVER_V1");

    // 4. Simulated swap failure MUST roll back existing lh-server.exe
    let fault = |p: &Path| -> std::io::Result<()> {
        if p == Path::new("lh-server.exe") {
            Err(std::io::Error::other("simulated backend swap error"))
        } else {
            Ok(())
        }
    };
    let err_swap = apply_backend_update(
        &client,
        &verified_manifest,
        &backend_dir,
        false,
        DownloadOptions {
            concurrency: 1,
            max_retries: 1,
            base_backoff_ms: 5,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&fault),
    )
    .await
    .expect_err("simulated swap error must fail");
    assert!(matches!(
        err_swap,
        LauncherError::Tuf(lh_tuf_core::TufError::SwapFailed {
            rollback_ok: true,
            ..
        })
    ));
    assert_eq!(fs::read(&existing_exe).unwrap(), b"OLD_LH_SERVER_V1");

    // 5. Happy path: follows 302 redirect, verifies SHA-256, swaps cleanly & writes state JSON
    let outcome = apply_backend_update(
        &client,
        &verified_manifest,
        &backend_dir,
        false,
        DownloadOptions {
            concurrency: 1,
            max_retries: 1,
            base_backoff_ms: 5,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect("happy path 302 backend update must succeed");
    assert!(outcome.downloaded);
    assert_eq!(outcome.sha256, new_sha);
    assert_eq!(fs::read(&existing_exe).unwrap(), new_binary);
    assert_eq!(
        load_backend_installed_state(&backend_dir).map(|s| s.version),
        Some("W5.0-backend-1.1".to_string())
    );

    cdn_srv.abort();
    redir_srv.abort();
    ch_srv.abort();
}

#[tokio::test]
async fn fetch_verified_retries_json_and_sig_pair_on_race_mismatch_and_recovers() {
    let (sk, vk) = generate_keypair();
    let pub_bytes = vk.to_bytes();

    let v1_json = br#"{"schema_version":1,"version":"1.0"}"#.to_vec();
    let v2_json = br#"{"schema_version":1,"version":"2.0"}"#.to_vec();
    let v2_sig = encode_sig_hex(&sign_bytes(&sk, &v2_json)).into_bytes();

    let v1_c = v1_json.clone();
    let v2_c = v2_json.clone();
    let sig2_c = v2_sig.clone();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, attempt| match path {
        "/channels/test.json" => MockRouteResponse {
            status: 200,
            // First request serves stale v1 JSON while .sig is already v2 (R2 race window).
            body: if attempt == 0 {
                v1_c.clone()
            } else {
                v2_c.clone()
            },
        },
        "/channels/test.json.sig" => MockRouteResponse {
            status: 200,
            body: sig2_c.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let client = reqwest::Client::new();
    let policy = FetchRetryPolicy {
        max_retries: 2,
        base_backoff_ms: 10,
    };
    let got = fetch_verified_bytes_with_policy(
        &client,
        &format!("{base_url}/channels/test.json"),
        &pub_bytes,
        policy,
    )
    .await
    .expect("retry pair must recover once JSON and .sig match");
    assert_eq!(got, v2_json);
    srv.abort();
}

#[tokio::test]
async fn fetch_verified_fails_after_persistent_mismatch_and_preserves_installed_state() {
    let (sk, vk) = generate_keypair();
    let pub_bytes = vk.to_bytes();

    let v1_json = br#"{"schema_version":1,"version":"1.0"}"#.to_vec();
    let v2_json = br#"{"schema_version":1,"version":"2.0"}"#.to_vec();
    let v2_sig = encode_sig_hex(&sign_bytes(&sk, &v2_json)).into_bytes();

    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "W5.0-BetaTest-0.9".into(),
            updated_at: "2026-12-19T00:00:00Z".into(),
            manifest_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                .into(),
            verified_sha256: false,
        },
    )
    .unwrap();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/channels/test.json" => MockRouteResponse {
            status: 200,
            body: v1_json.clone(),
        },
        "/channels/test.json.sig" => MockRouteResponse {
            status: 200,
            body: v2_sig.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let client = reqwest::Client::new();
    let policy = FetchRetryPolicy {
        max_retries: 2,
        base_backoff_ms: 5,
    };
    let err = fetch_verified_bytes_with_policy(
        &client,
        &format!("{base_url}/channels/test.json"),
        &pub_bytes,
        policy,
    )
    .await
    .expect_err("persistent JSON/sig mismatch must fail");
    assert!(matches!(err, LauncherError::SignatureVerificationFailed(_)));
    assert_eq!(
        load_installed_state(&game_dir).map(|s| s.version),
        Some("W5.0-BetaTest-0.9".into())
    );
    srv.abort();
}

#[tokio::test]
async fn fetch_verified_distinguishes_primary_404_and_invalid_schema() {
    let (sk, vk) = generate_keypair();
    let pub_bytes = vk.to_bytes();

    let bad_schema = br#"{"unexpected":"shape"}"#.to_vec();
    let bad_sig = encode_sig_hex(&sign_bytes(&sk, &bad_schema)).into_bytes();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/channels/missing.json" => MockRouteResponse {
            status: 404,
            body: b"not found".to_vec(),
        },
        "/channels/bad-schema.json" => MockRouteResponse {
            status: 200,
            body: bad_schema.clone(),
        },
        "/channels/bad-schema.json.sig" => MockRouteResponse {
            status: 200,
            body: bad_sig.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let client = reqwest::Client::new();
    let policy = FetchRetryPolicy {
        max_retries: 1,
        base_backoff_ms: 5,
    };

    let err_404 = fetch_verified_bytes_with_policy(
        &client,
        &format!("{base_url}/channels/missing.json"),
        &pub_bytes,
        policy,
    )
    .await
    .expect_err("404 must return HttpNotFound");
    assert!(matches!(err_404, LauncherError::HttpNotFound { .. }));

    let err_schema = fetch_verified_json_with_policy::<GameChannelManifest>(
        &client,
        &format!("{base_url}/channels/bad-schema.json"),
        &pub_bytes,
        policy,
    )
    .await
    .expect_err("signed bad JSON must return SchemaInvalid");
    assert!(matches!(err_schema, LauncherError::SchemaInvalid(_)));
    srv.abort();
}

#[tokio::test]
async fn incomplete_download_fails_and_preserves_existing_install() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let catalog_dir = tmp.path().join("catalog");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&catalog_dir).unwrap();

    fs::write(game_dir.join("core.dll"), b"WORKING_OLD_CORE").unwrap();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/core.dll" => MockRouteResponse {
            status: 200,
            body: b"SHORT".to_vec(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "W5.0-BetaTest-1.1".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        base_url,
        fallback_base_urls: vec![],
        files: vec![ManifestFileEntry {
            path: "core.dll".into(),
            size: 1024,
            sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        }],
    };

    let client = reqwest::Client::new();
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        apply_game_manifest_update(
            &client,
            &manifest,
            "manifest_sha",
            &[],
            &game_dir,
            &catalog_dir,
            CompareMode::FastSizeAndExists,
            false,
            DownloadOptions {
                concurrency: 1,
                max_retries: 0,
                base_backoff_ms: 5,
                verify_sha256: true,
            },
            &BandwidthLimiter::new(0),
            &DownloadControl::default(),
            Arc::new(|_| {}),
            None,
        ),
    )
    .await
    .expect("incomplete download test must not hang");
    assert!(res.is_err(), "incomplete download must fail");
    assert_eq!(
        fs::read(game_dir.join("core.dll")).unwrap(),
        b"WORKING_OLD_CORE"
    );
    srv.abort();
}

#[test]
fn duplicate_version_url_rejected_and_remote_path_updater_resolved() {
    let valid_sha = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    let good = LauncherChannelManifest {
        schema_version: 1,
        channel: "stable".into(),
        version: "0.9.0".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        release_notes: None,
        base_url: "https://launcher.aiorila.xyz/releases/0.9.0".into(),
        fallback_base_urls: vec![],
        files: vec![
            ManifestFileEntry {
                path: "AiorilaLH.exe".into(),
                size: 1000,
                sha256: valid_sha.into(),
                component: ManifestComponent::Client,
                url: None,
                remote_path: Some("AiorilaLH.exe".into()),
            },
            ManifestFileEntry {
                path: "0.9.0/Updater.exe".into(),
                size: 500,
                sha256: valid_sha.into(),
                component: ManifestComponent::Client,
                url: None,
                remote_path: Some("Updater.exe".into()),
            },
        ],
        ..Default::default()
    };
    validate_launcher_channel_manifest(&good).expect("good manifest with remote_path must pass");
    let urls = build_candidate_urls(&good.base_url, &good.fallback_base_urls, &good.files[1]);
    assert_eq!(
        urls,
        vec!["https://launcher.aiorila.xyz/releases/0.9.0/Updater.exe"]
    );

    let mut bad = good.clone();
    bad.files[1].remote_path = None; // would produce /releases/0.9.0/0.9.0/Updater.exe!
    let err = validate_launcher_channel_manifest(&bad)
        .expect_err("duplicated /0.9.0/0.9.0/ URL must be rejected");
    assert!(matches!(err, LauncherError::SchemaInvalid(_)));
}

#[tokio::test]
async fn mandatory_verification_cannot_be_bypassed_for_backend_update() {
    let payload = b"TAMPERED_BACKEND_BYTES".to_vec();
    let expected_sha =
        "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd".to_string();
    let payload_c = payload.clone();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| {
        if path == "/lh-server.exe" {
            MockRouteResponse {
                status: 200,
                body: payload_c.clone(),
            }
        } else {
            MockRouteResponse {
                status: 404,
                body: Vec::new(),
            }
        }
    }))
    .await;

    let tmp = TempDir::new().unwrap();
    let backend_dir = tmp.path().join("backend");
    fs::create_dir_all(&backend_dir).unwrap();
    let exe_path = backend_dir.join("lh-server.exe");
    fs::write(&exe_path, b"OLD_GOOD_BACKEND").unwrap();

    let manifest = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "W5.0-test".into(),
        published_at: None,
        release_sequence: None,
        expires_at: None,
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: payload.len() as u64,
        sha256: expected_sha,
        urls: vec![format!("{base_url}/lh-server.exe")],
        runtime: None,
        ..Default::default()
    };

    let client = reqwest::Client::new();
    let err = apply_backend_update(
        &client,
        &manifest,
        &backend_dir,
        false,
        DownloadOptions {
            concurrency: 1,
            max_retries: 0,
            base_backoff_ms: 5,
            verify_sha256: false, // Caller tries to bypass; backend_updater MUST override to true!
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect_err("backend update MUST enforce SHA-256 even when verify_sha256=false");
    assert!(matches!(
        err,
        LauncherError::Tuf(lh_tuf_core::TufError::Sha256Mismatch { .. })
    ));
    assert_eq!(fs::read(&exe_path).unwrap(), b"OLD_GOOD_BACKEND");
    srv.abort();
}

#[tokio::test]
async fn cross_component_rollback_restores_client_when_catalog_swap_fails() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let catalog_dir = tmp.path().join("catalog");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&catalog_dir).unwrap();

    fs::write(game_dir.join("game.dll"), b"OLD_CLIENT").unwrap();
    fs::write(catalog_dir.join("table.json"), b"OLD_CATALOG").unwrap();

    let new_client = b"NEW_CLIENT_V2".to_vec();
    let new_catalog = b"NEW_CATALOG_V2".to_vec();
    let sha_c = compute_bytes_sha256(&new_client);
    let sha_k = compute_bytes_sha256(&new_catalog);
    let nc = new_client.clone();
    let nk = new_catalog.clone();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/client/game.dll" => MockRouteResponse {
            status: 200,
            body: nc.clone(),
        },
        "/catalog/table.json" => MockRouteResponse {
            status: 200,
            body: nk.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "W5.0-BetaTest-2.0".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        base_url,
        fallback_base_urls: vec![],
        files: vec![
            ManifestFileEntry {
                path: "game.dll".into(),
                size: new_client.len() as u64,
                sha256: sha_c,
                component: ManifestComponent::Client,
                url: None,
                remote_path: Some("client/game.dll".into()),
            },
            ManifestFileEntry {
                path: "table.json".into(),
                size: new_catalog.len() as u64,
                sha256: sha_k,
                component: ManifestComponent::Catalog,
                url: None,
                remote_path: Some("catalog/table.json".into()),
            },
        ],
    };

    let fault = |p: &Path| -> std::io::Result<()> {
        if p == Path::new("table.json") {
            Err(std::io::Error::other("simulated catalog swap error"))
        } else {
            Ok(())
        }
    };

    let client = reqwest::Client::new();
    let res = apply_game_manifest_update(
        &client,
        &manifest,
        "dummy_sha",
        &[],
        &game_dir,
        &catalog_dir,
        CompareMode::FastSizeAndExists,
        false,
        DownloadOptions {
            concurrency: 2,
            max_retries: 0,
            base_backoff_ms: 5,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&fault),
    )
    .await;
    assert!(res.is_err(), "catalog swap failure must fail transaction");
    assert_eq!(fs::read(game_dir.join("game.dll")).unwrap(), b"OLD_CLIENT");
    assert_eq!(
        fs::read(catalog_dir.join("table.json")).unwrap(),
        b"OLD_CATALOG"
    );
    srv.abort();
}

#[test]
fn real_game_manifest_read_only_schema_paths_and_ephemeral_raw_signing() {
    // Optional: point LH_TEST_GAME_MANIFEST at a local copy of the published game manifest.
    let Some(manifest_path) = std::env::var_os("LH_TEST_GAME_MANIFEST") else {
        eprintln!("Skipping real manifest test: LH_TEST_GAME_MANIFEST is not set");
        return;
    };
    let manifest_path = Path::new(&manifest_path);

    let raw_bytes = fs::read(manifest_path).expect("read-only read of real manifest");
    let sha_before = compute_bytes_sha256(&raw_bytes);
    assert_eq!(
        sha_before, "18fa237a5835828768226053caa575cc2908f9dd3c475f8ae91d5c3d55a50abe",
        "real manifest SHA-256 baseline mismatch"
    );
    assert_eq!(raw_bytes.len(), 2_266_681);

    // Parse with production parser!
    let parsed = parse_game_build_manifest(&raw_bytes)
        .expect("production parser must deserialize real R2 packaged manifest");
    assert_eq!(parsed.version, "W5.0-BetaTest-1.0");
    assert_eq!(
        parsed.base_url,
        "https://oflh-cdn.aiorila.xyz/W5.0-BetaTest-1.0"
    );
    assert_eq!(parsed.files.len(), 9_354);

    let client_count = parsed
        .files
        .iter()
        .filter(|f| f.component == ManifestComponent::Client)
        .count();
    let catalog_count = parsed
        .files
        .iter()
        .filter(|f| f.component == ManifestComponent::Catalog)
        .count();
    let total_bytes: u64 = parsed.files.iter().map(|f| f.size).sum();

    assert_eq!(client_count, 9_230);
    assert_eq!(catalog_count, 124);
    assert_eq!(total_bytes, 27_129_983_447);

    // Verify all 9,354 entries pass path validation and preserve client/ & catalog/ URL prefixes.
    let tmp = TempDir::new().unwrap();
    for entry in &parsed.files {
        assert!(validate_manifest_rel_path(&entry.path, tmp.path()).is_ok());
        let expected_prefix = match entry.component {
            ManifestComponent::Client => "client/",
            ManifestComponent::Catalog => "catalog/",
        };
        let rp = entry.remote_path.as_deref().expect("remote_path required");
        assert!(
            rp.starts_with(expected_prefix),
            "expected remote_path '{rp}' to start with '{expected_prefix}'"
        );
    }

    // Ephemeral in-memory keypair raw-byte sign & verify check (never touches disk).
    let (sk, vk) = generate_keypair();
    let sig_hex = encode_sig_hex(&sign_bytes(&sk, &raw_bytes));
    verify_ed25519_signature(&raw_bytes, &sig_hex, &vk.to_bytes())
        .expect("ephemeral raw-byte signature verification must succeed");

    // Re-read SHA-256 to guarantee zero bytes modified.
    let sha_after = compute_bytes_sha256(&fs::read(manifest_path).unwrap());
    assert_eq!(sha_before, sha_after);
}

#[tokio::test]
async fn unreleased_launcher_channel_404_returns_not_published_while_missing_sig_fails() {
    let (_, vk) = generate_keypair();
    let pub_bytes = vk.to_bytes();

    let (base_url, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/channels/launcher-stable.json" => MockRouteResponse {
            status: 404,
            body: b"not found".to_vec(),
        },
        "/channels/no-sig.json" => MockRouteResponse {
            status: 200,
            body: br#"{"schema_version":1}"#.to_vec(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let client = reqwest::Client::new();
    let info = aiorila_lhlauncher_lib::self_updater::check_launcher_update(
        &client,
        &format!("{base_url}/channels/launcher-stable.json"),
        "0.9.0",
        &pub_bytes,
    )
    .await
    .expect("404 channel JSON must return channel_published=false");
    assert!(!info.channel_published);
    assert!(!info.update_available);
    assert!(info.channel_manifest.is_none());

    // A 200 JSON whose detached .sig is 404 MUST still fail signature verification!
    let err = fetch_verified_bytes_with_policy(
        &client,
        &format!("{base_url}/channels/no-sig.json"),
        &pub_bytes,
        FetchRetryPolicy {
            max_retries: 0,
            base_backoff_ms: 5,
        },
    )
    .await
    .expect_err("missing .sig must never be bypassed");
    assert!(matches!(err, LauncherError::SignatureVerificationFailed(_)));
    srv.abort();
}

#[tokio::test]
#[ignore = "Live network test against production R2 CDN (launcher.aiorila.xyz & oflh-cdn.aiorila.xyz)"]
async fn live_cdn_game_downloader_preflight() {
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("reqwest client");
    let pubkey = lh_tuf_core::embedded_public_key_bytes().expect("embedded prod pubkey");
    let tmp = TempDir::new().expect("tempdir");
    let game_dir = tmp.path().join("game");
    let catalog_dir = tmp.path().join("catalog");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&catalog_dir).unwrap();

    // 1. Fetch & verify channel + manifest via exact production code path
    let (check, channel, manifest, manifest_sha) =
        aiorila_lhlauncher_lib::game_updater::check_game_update_from_channel(
            &client,
            lh_tuf_core::DEFAULT_GAME_CHANNEL_URL,
            &pubkey,
            &game_dir,
            &catalog_dir,
        )
        .await
        .expect("live game channel + manifest verification must succeed");

    println!("CHANNEL_VERSION={}", channel.version);
    println!("MANIFEST_SHA256={manifest_sha}");
    println!(
        "TOTAL_FILES={} TOTAL_BYTES={}",
        check.total_manifest_files, check.delta_bytes
    );
    assert_eq!(channel.version, "W5.0-BetaTest-1.0");
    assert_eq!(
        manifest_sha,
        "18fa237a5835828768226053caa575cc2908f9dd3c475f8ae91d5c3d55a50abe"
    );
    assert_eq!(check.total_manifest_files, 9_354);
    assert_eq!(check.delta_file_count, 9_354);
    assert_eq!(check.delta_bytes, 27_129_983_447);

    // 2. Download 1 small real client file and 1 small real catalog file via production downloader
    let sample_client = manifest
        .files
        .iter()
        .find(|f| f.component == ManifestComponent::Client && f.path == "version_files.json")
        .expect("client version_files.json entry")
        .clone();
    let sample_catalog = manifest
        .files
        .iter()
        .find(|f| f.component == ManifestComponent::Catalog && f.path == "data/Ability.json")
        .expect("catalog data/Ability.json entry")
        .clone();

    let staging = tmp.path().join("staging");
    aiorila_lhlauncher_lib::download_engine::download_delta_parallel(
        &client,
        &manifest.base_url,
        &manifest.fallback_base_urls,
        &staging,
        &[sample_client.clone(), sample_catalog.clone()],
        DownloadOptions {
            concurrency: 2,
            max_retries: 2,
            base_backoff_ms: 200,
            verify_sha256: true,
        },
        &BandwidthLimiter::new(0),
        &DownloadControl::default(),
        Arc::new(|_| {}),
    )
    .await
    .expect("live sample CDN download must pass SHA-256 and size");

    for entry in [sample_client, sample_catalog] {
        let local = staging.join(validate_manifest_rel_path(&entry.path, &staging).unwrap());
        let actual_size = fs::metadata(&local).unwrap().len();
        let actual_sha = lh_tuf_core::compute_file_sha256(&local).unwrap();
        assert_eq!(actual_size, entry.size);
        assert_eq!(actual_sha, entry.sha256);
        println!(
            "VERIFIED_CDN_FILE={} size={} sha256={}",
            entry.path, actual_size, actual_sha
        );
    }
}

fn runtime_zip(files: &[(&str, &[u8])]) -> (Vec<u8>, u64) {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut total = 0;
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
        total += data.len() as u64;
    }
    (zip.finish().unwrap().into_inner(), total)
}

#[tokio::test]
async fn backend_runtime_package_installs_repairs_and_rolls_back_as_one_unit() {
    const FILES: &[(&str, &[u8])] = &[
        ("runtime/python.exe", b"py"),
        ("broker/lhcore_guest_backend.py", b"broker"),
        ("broker/observe_dispatch.py", b"dispatch"),
        ("broker/launcher_profile_tool.py", b"tool"),
        (
            "control_plane/overfield_control/dispatch_service.py",
            b"svc",
        ),
        ("dispatch/cn-resource-index.json", b"{}"),
    ];
    let (good_zip, unpacked_size) = runtime_zip(FILES);
    let (evil_zip, evil_size) = runtime_zip(&[("save_profiles_v3/a/state_v3.sqlite3", b"gone")]);
    let (escape_zip, escape_size) = runtime_zip(&[("runtime/../../out.txt", b"out")]);
    let server = b"SERVER_V2".to_vec();

    let routes: std::collections::HashMap<String, Vec<u8>> = [
        ("/lh-server.exe", server.clone()),
        ("/good.zip", good_zip.clone()),
        ("/evil.zip", evil_zip.clone()),
        ("/escape.zip", escape_zip.clone()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let (base, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match routes.get(path) {
        Some(body) => MockRouteResponse {
            status: 200,
            body: body.clone(),
        },
        None => MockRouteResponse {
            status: 404,
            body: Vec::new(),
        },
    }))
    .await;

    let package = |name: &str, zip: &[u8], unpacked_size: u64| lh_tuf_core::BackendRuntimePackage {
        filename: name.into(),
        size: zip.len() as u64,
        sha256: compute_bytes_sha256(zip),
        urls: vec![format!("{base}/{name}")],
        unpacked_size,
    };
    let manifest = |runtime| BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "W5.0-test".into(),
        published_at: None,
        release_sequence: None,
        expires_at: None,
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: server.len() as u64,
        sha256: compute_bytes_sha256(&server),
        urls: vec![format!("{base}/lh-server.exe")],
        runtime: Some(runtime),
        ..Default::default()
    };

    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("Backend");
    let save = dir.join("save_profiles_v3/a/state_v3.sqlite3");
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    fs::write(&save, b"PLAYER").unwrap();
    fs::write(dir.join("lh-server.exe"), b"SERVER_V1").unwrap();

    let client = reqwest::Client::new();
    let limiter = BandwidthLimiter::new(0);
    let control = DownloadControl::default();
    let options = DownloadOptions {
        concurrency: 1,
        max_retries: 0,
        base_backoff_ms: 5,
        verify_sha256: true,
    };
    macro_rules! apply {
        ($m:expr, $fault:expr) => {
            apply_backend_update(
                &client,
                $m,
                &dir,
                false,
                options.clone(),
                &limiter,
                &control,
                Arc::new(|_| {}),
                $fault,
            )
            .await
        };
    }

    // Packages that leave the allowed folders, or lie about their size, change nothing.
    for bad in [
        package("evil.zip", &evil_zip, evil_size),
        package("escape.zip", &escape_zip, escape_size),
        package("good.zip", &good_zip, unpacked_size - 1),
        package("good.zip", &good_zip, unpacked_size + 1),
    ] {
        apply!(&manifest(bad), None).expect_err("bad runtime package");
    }
    let good = manifest(package("good.zip", &good_zip, unpacked_size));
    // A failure on the last file restores everything placed before it.
    let fault = |p: &Path| -> std::io::Result<()> {
        if p == Path::new("lh-server.exe") {
            Err(std::io::Error::other("simulated"))
        } else {
            Ok(())
        }
    };
    apply!(&good, Some(&fault)).expect_err("swap fault");
    assert_eq!(fs::read(dir.join("lh-server.exe")).unwrap(), b"SERVER_V1");
    assert!(!dir.join("runtime/python.exe").exists());
    assert!(!tmp.path().join("out.txt").exists());
    assert!(load_backend_installed_state(&dir).is_none());

    let outcome = apply!(&good, None).expect("install");
    assert!(outcome.downloaded);
    for (name, data) in FILES {
        assert_eq!(&fs::read(dir.join(name)).unwrap(), data);
    }
    assert!(!dir.join(".lh-staging").exists() && !dir.join(".lh-backup").exists());
    assert!(!apply!(&good, None).expect("no-op").downloaded);

    // A damaged runtime file or server is detected and repaired.
    let intact = || {
        aiorila_lhlauncher_lib::backend_updater::installed_backend_is_intact(
            &dir.join("lh-server.exe"),
        )
    };
    assert!(intact());
    fs::write(dir.join("lh-server.exe"), b"SERVER_V3").unwrap();
    assert!(!intact());
    assert!(apply!(&good, None).expect("repair server").downloaded);
    assert!(intact());
    fs::write(dir.join("broker/observe_dispatch.py"), b"DAMAGED!").unwrap();
    assert!(!intact());
    assert!(apply!(&good, None).expect("repair").downloaded);
    assert_eq!(
        fs::read(dir.join("broker/observe_dispatch.py")).unwrap(),
        b"dispatch"
    );
    assert_eq!(fs::read(&save).unwrap(), b"PLAYER");

    let mut cfg = aiorila_lhlauncher_lib::settings::LauncherConfig::default();
    aiorila_lhlauncher_lib::backend_updater::adopt_backend_install(&mut cfg, &dir, &outcome);
    assert_eq!(cfg.localplay_dir, dir.to_string_lossy());
    srv.abort();
}

#[tokio::test]
async fn l11_same_size_modified_file_is_detected_and_repaired_even_with_fast_mode() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let cat_dir = game_dir.join("catalog");
    fs::create_dir_all(&cat_dir).unwrap();
    let demo = game_dir.join("demo.txt");
    fs::write(&demo, b"OLD").unwrap();
    let new_bytes = b"NEW".to_vec();
    let new_sha = compute_bytes_sha256(&new_bytes);
    let old_manifest_sha = compute_bytes_sha256(b"old-manifest");

    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "1.0.0".into(),
            updated_at: "2026-12-18T00:00:00Z".into(),
            manifest_sha256: old_manifest_sha,
            verified_sha256: false,
        },
    )
    .unwrap();

    let srv_bytes = new_bytes.clone();
    let (base, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| {
        if path == "/demo.txt" {
            MockRouteResponse {
                status: 200,
                body: srv_bytes.clone(),
            }
        } else {
            MockRouteResponse {
                status: 404,
                body: vec![],
            }
        }
    }))
    .await;

    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "1.0.1".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        base_url: base,
        fallback_base_urls: vec![],
        files: vec![ManifestFileEntry {
            path: "demo.txt".into(),
            size: 3,
            sha256: new_sha,
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        }],
    };
    let manifest_sha = compute_bytes_sha256(b"new-manifest");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let outcome = apply_game_manifest_update(
        &client,
        &manifest,
        &manifest_sha,
        &[],
        &game_dir,
        &cat_dir,
        CompareMode::FastSizeAndExists,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect("same-size update must download and apply");
    assert_eq!(outcome.applied_files, 1);
    assert_eq!(fs::read(&demo).unwrap(), b"NEW");
    let st = load_installed_state(&game_dir).unwrap();
    assert_eq!(st.version, "1.0.1");
    assert!(st.verified_sha256);

    // Simulate legacy 1.0.0 falsely-bumped record (same version & same manifest_sha, verified=false)
    fs::write(&demo, b"OLD").unwrap();
    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "1.0.1".into(),
            updated_at: "2026-12-19T00:00:00Z".into(),
            manifest_sha256: manifest_sha.clone(),
            verified_sha256: false,
        },
    )
    .unwrap();
    let repaired = apply_game_manifest_update(
        &client,
        &manifest,
        &manifest_sha,
        &[],
        &game_dir,
        &cat_dir,
        CompareMode::FastSizeAndExists,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect("unverified state must trigger hash check and repair");
    assert_eq!(repaired.applied_files, 1);
    assert_eq!(fs::read(&demo).unwrap(), b"NEW");
    srv.abort();
}

#[tokio::test]
async fn u01_backend_updater_rejects_downgrade_expiry_and_allows_same_version_repair() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("backend");
    fs::create_dir_all(&dir).unwrap();
    let bin = b"BACKEND_V2".to_vec();
    let bin_sha = compute_bytes_sha256(&bin);
    fs::write(dir.join("lh-server.exe"), &bin).unwrap();
    aiorila_lhlauncher_lib::backend_updater::save_backend_installed_state(
        &dir,
        &lh_tuf_core::BackendInstalledStateRecord {
            version: "2.0.0".into(),
            filename: "lh-server.exe".into(),
            sha256: bin_sha.clone(),
            updated_at: "2026-12-20T00:00:00Z".into(),
            release_sequence: Some(5),
            published_at: Some("2026-12-20T00:00:00Z".into()),
            runtime: None,
            ..Default::default()
        },
    )
    .unwrap();

    let srv_bin = bin.clone();
    let (base, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| {
        if path == "/lh-server.exe" {
            MockRouteResponse {
                status: 200,
                body: srv_bin.clone(),
            }
        } else {
            MockRouteResponse {
                status: 404,
                body: vec![],
            }
        }
    }))
    .await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // Downgrade rejected
    let older = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "1.9.0".into(),
        published_at: Some("2026-12-10T00:00:00Z".into()),
        release_sequence: Some(4),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: bin.len() as u64,
        sha256: compute_bytes_sha256(b"OLD"),
        urls: vec![format!("{base}/lh-server.exe")],
        runtime: None,
        ..Default::default()
    };
    assert!(apply_backend_update(
        &client,
        &older,
        &dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .is_err());

    // Expired manifest rejected
    let expired = BackendChannelManifest {
        version: "2.1.0".into(),
        release_sequence: Some(6),
        expires_at: Some("2020-01-01T00:00:00Z".into()),
        sha256: bin_sha.clone(),
        ..older.clone()
    };
    assert!(apply_backend_update(
        &client,
        &expired,
        &dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .is_err());

    // Same-version same-SHA repair succeeds even after local file corruption
    fs::write(dir.join("lh-server.exe"), b"CORRUPT___").unwrap();
    let repair = BackendChannelManifest {
        version: "2.0.0".into(),
        release_sequence: Some(5),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        sha256: bin_sha,
        ..older
    };
    let out = apply_backend_update(
        &client,
        &repair,
        &dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect("same-version repair must succeed");
    assert!(out.downloaded);
    assert_eq!(fs::read(dir.join("lh-server.exe")).unwrap(), b"BACKEND_V2");

    // U01: Stripping release_sequence after sequenced install must be rejected.
    let stripped = BackendChannelManifest {
        version: "2.2.0".into(),
        release_sequence: None,
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        sha256: compute_bytes_sha256(b"BACKEND_V2_2"),
        ..repair.clone()
    };
    assert!(apply_backend_update(
        &client,
        &stripped,
        &dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .is_err());

    // U01: Runtime-only equivocation (same sequence + same lh-server.exe + different runtime SHA) must be rejected.
    let equiv = BackendChannelManifest {
        version: "2.0.0".into(),
        release_sequence: Some(5),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        runtime: Some(lh_tuf_core::BackendRuntimePackage {
            filename: "backend-runtime.zip".into(),
            size: 123,
            unpacked_size: 256,
            sha256: compute_bytes_sha256(b"DIFFERENT_RUNTIME"),
            urls: vec![format!("{base}/backend-runtime.zip")],
        }),
        ..repair
    };
    assert!(apply_backend_update(
        &client,
        &equiv,
        &dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .is_err());
    srv.abort();
}

#[tokio::test]
async fn l08_game_updater_rolls_back_files_when_metadata_commit_fails() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let cat_dir = game_dir.join("catalog");
    fs::create_dir_all(&cat_dir).unwrap();
    let demo = game_dir.join("demo.txt");
    fs::write(&demo, b"OLD").unwrap();
    let new_bytes = b"NEW".to_vec();
    let new_sha = compute_bytes_sha256(&new_bytes);
    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "1.0.0".into(),
            updated_at: "2026-12-18T00:00:00Z".into(),
            manifest_sha256: compute_bytes_sha256(b"old"),
            verified_sha256: true,
        },
    )
    .unwrap();
    // Deterministically force save_installed_state rename to fail.
    fs::create_dir_all(game_dir.join(".lh-installed.json.tmp")).unwrap();

    let srv_bytes = new_bytes.clone();
    let (base, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| {
        if path == "/demo.txt" {
            MockRouteResponse {
                status: 200,
                body: srv_bytes.clone(),
            }
        } else {
            MockRouteResponse {
                status: 404,
                body: vec![],
            }
        }
    }))
    .await;

    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "1.0.1".into(),
        published_at: "2026-12-19T00:00:00Z".into(),
        base_url: base,
        fallback_base_urls: vec![],
        files: vec![ManifestFileEntry {
            path: "demo.txt".into(),
            size: 3,
            sha256: new_sha,
            component: ManifestComponent::Client,
            url: None,
            remote_path: None,
        }],
    };
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let err = apply_game_manifest_update(
        &client,
        &manifest,
        &compute_bytes_sha256(b"new"),
        &[],
        &game_dir,
        &cat_dir,
        CompareMode::FullSha256,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await;
    assert!(err.is_err(), "metadata commit failure must return error");
    assert_eq!(
        fs::read(&demo).unwrap(),
        b"OLD",
        "game file must roll back to OLD when metadata commit fails"
    );
    assert_eq!(load_installed_state(&game_dir).unwrap().version, "1.0.0");
    srv.abort();
}

#[cfg(windows)]
#[tokio::test]
async fn l08_game_and_catalog_locked_rollback_preserves_backup_and_recovers_on_retry() {
    use aiorila_lhlauncher_lib::game_updater::recover_pending_rollbacks;
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let cat_dir = tmp.path().join("catalog");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&cat_dir).unwrap();
    let client_file = game_dir.join("demo.txt");
    let cat_file = cat_dir.join("table.json");
    let old_client = b"OLD_CLIENT_V1";
    let old_cat = b"OLD_CATALOG_V1";
    fs::write(&client_file, old_client).unwrap();
    fs::write(&cat_file, old_cat).unwrap();
    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "1.0.0".into(),
            updated_at: "2026-12-18T00:00:00Z".into(),
            manifest_sha256: compute_bytes_sha256(b"m-v1"),
            verified_sha256: true,
        },
    )
    .unwrap();

    let new_client = b"NEW_CLIENT_V2".to_vec();
    let new_cat = b"NEW_CATALOG_V2".to_vec();
    let nc = new_client.clone();
    let nk = new_cat.clone();
    let (base, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/demo.txt" => MockRouteResponse {
            status: 200,
            body: nc.clone(),
        },
        "/table.json" => MockRouteResponse {
            status: 200,
            body: nk.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: vec![],
        },
    }))
    .await;

    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "2.0.0".into(),
        published_at: "2026-12-20T00:00:00Z".into(),
        base_url: base,
        fallback_base_urls: vec![],
        files: vec![
            ManifestFileEntry {
                path: "demo.txt".into(),
                size: new_client.len() as u64,
                sha256: compute_bytes_sha256(&new_client),
                component: ManifestComponent::Client,
                url: None,
                remote_path: None,
            },
            ManifestFileEntry {
                path: "table.json".into(),
                size: new_cat.len() as u64,
                sha256: compute_bytes_sha256(&new_cat),
                component: ManifestComponent::Catalog,
                url: None,
                remote_path: None,
            },
        ],
    };

    // Lock the already-swapped client file when the catalog swap faults so rollback MUST fail
    // and preserve both the backup and pending-rollback.json.
    let held_lock = std::sync::Mutex::new(None::<fs::File>);
    let fault = |rel: &Path| -> std::io::Result<()> {
        if rel == Path::new("table.json") {
            let f = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&client_file)?;
            *held_lock.lock().unwrap() = Some(f);
            return Err(std::io::Error::other("simulated catalog swap fault"));
        }
        Ok(())
    };
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let err = apply_game_manifest_update(
        &client,
        &manifest,
        &compute_bytes_sha256(b"m-v2"),
        &[],
        &game_dir,
        &cat_dir,
        CompareMode::FullSha256,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&fault),
    )
    .await;
    assert!(err.is_err());

    // While locked: live client file is still V2, backup exists, and pending-rollback.json blocks next run.
    let mut live_bytes = Vec::new();
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut guard = held_lock.lock().unwrap();
        let locked_file = guard
            .as_mut()
            .expect("locked client file handle must be held");
        locked_file.seek(SeekFrom::Start(0)).unwrap();
        locked_file.read_to_end(&mut live_bytes).unwrap();
    }
    assert_eq!(live_bytes, new_client);
    assert_eq!(fs::read(&cat_file).unwrap(), old_cat);
    assert!(recover_pending_rollbacks(&game_dir).is_err());
    assert!(game_dir.join(".lh-backup").is_dir());

    // Unlock and retry recovery: client & catalog both match V1 SHA-256 and backup dir is cleaned.
    held_lock.lock().unwrap().take();
    let recovered =
        recover_pending_rollbacks(&game_dir).expect("recovery must succeed after unlock");
    assert_eq!(recovered, 1);
    assert_eq!(fs::read(&client_file).unwrap(), old_client);
    assert_eq!(fs::read(&cat_file).unwrap(), old_cat);
    assert_eq!(load_installed_state(&game_dir).unwrap().version, "1.0.0");
    assert!(!game_dir.join(".lh-backup").exists());
    srv.abort();
}

#[cfg(windows)]
#[tokio::test]
async fn l08_backend_locked_rollback_preserves_backup_and_recovers_on_retry() {
    use aiorila_lhlauncher_lib::backend_updater::{
        load_backend_installed_state, save_backend_installed_state,
    };
    use aiorila_lhlauncher_lib::game_updater::{
        persist_pending_rollback, recover_pending_rollbacks,
    };
    use lh_tuf_core::{PendingRollbackEntry, PendingRollbackRecord, PENDING_ROLLBACK_FILE};
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = TempDir::new().unwrap();
    let backend_dir = tmp.path().join("backend");
    fs::create_dir_all(&backend_dir).unwrap();

    // Helper to build a tiny zip in memory.
    let make_zip = |files: &[(&str, &[u8])]| -> (Vec<u8>, u64) {
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        let mut total = 0_u64;
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in files {
                zw.start_file(*name, opts).unwrap();
                zw.write_all(bytes).unwrap();
                total += bytes.len() as u64;
            }
            zw.finish().unwrap();
        }
        (cursor.into_inner(), total)
    };

    let srv_v1 = b"SERVER_V1_BIN".to_vec();
    let rt_v1_files: &[(&str, &[u8])] = &[
        ("broker/a.py", b"BROKER_V1"),
        ("broker/stale_v1.py", b"STALE_V1"),
    ];
    let (rt_v1_zip, rt_v1_unpacked) = make_zip(rt_v1_files);
    let srv_v2 = b"SERVER_V2_BIN_NEW".to_vec();
    let rt_v2_files: &[(&str, &[u8])] = &[("broker/a.py", b"BROKER_V2")];
    let (rt_v2_zip, rt_v2_unpacked) = make_zip(rt_v2_files);

    let sv1 = srv_v1.clone();
    let rv1 = rt_v1_zip.clone();
    let sv2 = srv_v2.clone();
    let rv2 = rt_v2_zip.clone();
    let (base, srv) = spawn_mock_http_server(Arc::new(move |path, _, _| match path {
        "/v1/lh-server.exe" => MockRouteResponse {
            status: 200,
            body: sv1.clone(),
        },
        "/v1/rt.zip" => MockRouteResponse {
            status: 200,
            body: rv1.clone(),
        },
        "/v2/lh-server.exe" => MockRouteResponse {
            status: 200,
            body: sv2.clone(),
        },
        "/v2/rt.zip" => MockRouteResponse {
            status: 200,
            body: rv2.clone(),
        },
        _ => MockRouteResponse {
            status: 404,
            body: vec![],
        },
    }))
    .await;

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let m1 = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "1.0.0".into(),
        published_at: Some("2026-12-19T00:00:00Z".into()),
        release_sequence: Some(1),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: srv_v1.len() as u64,
        sha256: compute_bytes_sha256(&srv_v1),
        urls: vec![format!("{base}/v1/lh-server.exe")],
        runtime: Some(lh_tuf_core::BackendRuntimePackage {
            filename: "rt-v1.zip".into(),
            size: rt_v1_zip.len() as u64,
            unpacked_size: rt_v1_unpacked,
            sha256: compute_bytes_sha256(&rt_v1_zip),
            urls: vec![format!("{base}/v1/rt.zip")],
        }),
        ..Default::default()
    };
    apply_backend_update(
        &client,
        &m1,
        &backend_dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .expect("install backend v1");
    assert_eq!(
        fs::read(backend_dir.join("broker/stale_v1.py")).unwrap(),
        b"STALE_V1"
    );

    // Verify metadata commit failure rolls back server, runtime, AND stale file cleanly.
    let tmp_blocker = backend_dir.join(".lh-backend-installed.json.tmp");
    fs::create_dir_all(&tmp_blocker).unwrap();
    let m2 = BackendChannelManifest {
        version: "2.0.0".into(),
        release_sequence: Some(2),
        size: srv_v2.len() as u64,
        sha256: compute_bytes_sha256(&srv_v2),
        urls: vec![format!("{base}/v2/lh-server.exe")],
        runtime: Some(lh_tuf_core::BackendRuntimePackage {
            filename: "rt-v2.zip".into(),
            size: rt_v2_zip.len() as u64,
            unpacked_size: rt_v2_unpacked,
            sha256: compute_bytes_sha256(&rt_v2_zip),
            urls: vec![format!("{base}/v2/rt.zip")],
        }),
        ..m1.clone()
    };
    assert!(apply_backend_update(
        &client,
        &m2,
        &backend_dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .is_err());
    fs::remove_dir_all(&tmp_blocker).unwrap();
    assert_eq!(fs::read(backend_dir.join("lh-server.exe")).unwrap(), srv_v1);
    assert_eq!(
        fs::read(backend_dir.join("broker/a.py")).unwrap(),
        b"BROKER_V1"
    );
    assert_eq!(
        fs::read(backend_dir.join("broker/stale_v1.py")).unwrap(),
        b"STALE_V1"
    );
    assert_eq!(
        load_backend_installed_state(&backend_dir).unwrap().version,
        "1.0.0"
    );

    // Simulate a locked pending-rollback record for backend server + stale file:
    // next apply_backend_update MUST refuse while locked and preserve backups, then recover after unlock.
    let tx_dir = backend_dir.join(".lh-backup").join("pending-tx");
    let stale_dir = tx_dir.join("stale");
    fs::create_dir_all(stale_dir.join("broker")).unwrap();
    fs::write(tx_dir.join("lh-server.exe"), &srv_v1).unwrap();
    fs::write(stale_dir.join("broker/stale_v1.py"), b"STALE_V1").unwrap();
    fs::write(backend_dir.join("lh-server.exe"), &srv_v2).unwrap();
    fs::remove_file(backend_dir.join("broker/stale_v1.py")).unwrap();
    persist_pending_rollback(
        &tx_dir,
        &PendingRollbackRecord {
            schema_version: lh_tuf_core::PENDING_ROLLBACK_SCHEMA_VERSION,
            reason: "test locked backend rollback".into(),
            entries: vec![
                PendingRollbackEntry {
                    target_root: backend_dir.clone(),
                    backup_root: stale_dir.clone(),
                    actions: vec![lh_tuf_core::RollbackAction::RestoreBackup {
                        rel_path: "broker/stale_v1.py".into(),
                        original_sha256: Some(compute_bytes_sha256(b"STALE_V1")),
                    }],
                    rel_paths: vec![],
                },
                PendingRollbackEntry {
                    target_root: backend_dir.clone(),
                    backup_root: tx_dir.clone(),
                    actions: vec![lh_tuf_core::RollbackAction::RestoreBackup {
                        rel_path: "lh-server.exe".into(),
                        original_sha256: Some(compute_bytes_sha256(&srv_v1)),
                    }],
                    rel_paths: vec![],
                },
            ],
        },
    )
    .unwrap();
    let _ = save_backend_installed_state;

    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(backend_dir.join("lh-server.exe"))
        .unwrap();
    assert!(apply_backend_update(
        &client,
        &m2,
        &backend_dir,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        None,
    )
    .await
    .is_err());
    assert!(tx_dir.join(PENDING_ROLLBACK_FILE).is_file());
    assert_eq!(fs::read(tx_dir.join("lh-server.exe")).unwrap(), srv_v1);
    drop(lock);

    let recovered = recover_pending_rollbacks(&backend_dir).expect("recover backend after unlock");
    assert_eq!(recovered, 1);
    assert_eq!(fs::read(backend_dir.join("lh-server.exe")).unwrap(), srv_v1);
    assert_eq!(
        fs::read(backend_dir.join("broker/stale_v1.py")).unwrap(),
        b"STALE_V1"
    );
    assert!(!backend_dir.join(".lh-backup").exists());
    srv.abort();
}
