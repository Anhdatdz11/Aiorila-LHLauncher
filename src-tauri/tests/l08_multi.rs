#![cfg(windows)]

use std::collections::HashMap;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fs, io::Cursor};

use aiorila_lhlauncher_lib::backend_updater::{apply_backend_update, load_backend_installed_state};
use aiorila_lhlauncher_lib::download_engine::{BandwidthLimiter, DownloadControl, DownloadOptions};
use aiorila_lhlauncher_lib::game_updater::{
    apply_game_manifest_update, load_installed_state, persist_pending_rollback,
    recover_pending_rollbacks, save_installed_state, CompareMode,
};
use lh_tuf_core::{
    compute_bytes_sha256, compute_file_sha256, BackendChannelManifest, BackendRuntimePackage,
    GameBuildManifest, InstalledStateRecord, ManifestComponent, ManifestFileEntry,
    PendingRollbackEntry, PendingRollbackRecord, RollbackAction, PENDING_ROLLBACK_FILE,
    PENDING_ROLLBACK_SCHEMA_VERSION,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_static_server(
    routes: HashMap<String, Vec<u8>>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let routes = Arc::new(routes);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, body) = match routes.get(path) {
                    Some(b) => ("200 OK", b.as_slice()),
                    None => ("404 Not Found", &[][..]),
                };
                let hdr = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

fn make_zip(files: &[(&str, &[u8])]) -> (Vec<u8>, u64) {
    let mut cursor = Cursor::new(Vec::<u8>::new());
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
}

#[test]
fn l08_partial_swap_recovery_preserves_untouched_files() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let tmp = TempDir::new().unwrap();
            let root = tmp.path().join("game");
            let stage = root.join(".lh-staging/2.0.0");
            fs::create_dir_all(&stage).unwrap();
            let files: Vec<PathBuf> = ["a.txt", "b.txt", "c.txt"]
                .into_iter()
                .map(PathBuf::from)
                .collect();
            for f in &files {
                fs::write(root.join(f), b"old").unwrap();
                fs::write(stage.join(f), b"new").unwrap();
            }
            save_installed_state(
                &root,
                &InstalledStateRecord {
                    version: "1.0.0".into(),
                    updated_at: "2026-12-20T00:00:00Z".into(),
                    manifest_sha256: compute_bytes_sha256(b"m1"),
                    verified_sha256: true,
                },
            )
            .unwrap();
            let manifest = GameBuildManifest {
                schema_version: 1,
                version: "2.0.0".into(),
                published_at: "2026-12-20T00:00:00Z".into(),
                base_url: "http://127.0.0.1:1".into(),
                fallback_base_urls: vec![],
                files: files
                    .iter()
                    .map(|p| ManifestFileEntry {
                        path: p.to_string_lossy().into_owned(),
                        size: 3,
                        sha256: compute_bytes_sha256(b"new"),
                        component: ManifestComponent::Client,
                        url: None,
                        remote_path: None,
                    })
                    .collect(),
            };
            let lock = Mutex::new(None);
            let hook = |p: &Path| {
                if p == files[1] {
                    *lock.lock().unwrap() = Some(
                        fs::OpenOptions::new()
                            .read(true)
                            .share_mode(0)
                            .open(root.join(&files[0]))?,
                    );
                    return Err(std::io::Error::other("simulated interruption"));
                }
                Ok(())
            };
            let res = apply_game_manifest_update(
                &reqwest::Client::builder().no_proxy().build().unwrap(),
                &manifest,
                &compute_bytes_sha256(b"m2"),
                &[],
                &root,
                &root.join("catalog"),
                CompareMode::FullSha256,
                false,
                DownloadOptions::default(),
                &BandwidthLimiter::default(),
                &DownloadControl::default(),
                Arc::new(|_| {}),
                Some(&hook),
            )
            .await;
            assert!(res.is_err());
            drop(lock);

            let state = || {
                files
                    .iter()
                    .map(|p| fs::read_to_string(root.join(p)).unwrap_or_else(|_| "MISSING".into()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(state(), vec!["new", "old", "old"]);
            assert_eq!(recover_pending_rollbacks(&root).unwrap(), 1);
            assert_eq!(state(), vec!["old", "old", "old"]);
            assert_eq!(load_installed_state(&root).unwrap().version, "1.0.0");
            assert!(!root.join(".lh-backup").exists());
            // Repeat retry after clean recovery must remain a safe no-op.
            assert_eq!(recover_pending_rollbacks(&root).unwrap(), 0);
            assert_eq!(state(), vec!["old", "old", "old"]);
        });
}

#[tokio::test]
async fn l08_client_multifile_with_new_file_interrupted_retries_and_repeat_retry() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("game");
    let cat_dir = tmp.path().join("catalog");
    let stage = root.join(".lh-staging/2.0.0");
    fs::create_dir_all(&stage).unwrap();
    fs::create_dir_all(&cat_dir).unwrap();

    fs::write(root.join("a.txt"), b"OLD_A").unwrap();
    fs::write(root.join("b.txt"), b"OLD_B").unwrap();
    fs::write(root.join("c.txt"), b"OLD_C").unwrap();
    fs::write(stage.join("a.txt"), b"NEW_A").unwrap();
    fs::write(stage.join("added.txt"), b"NEW_ADDED").unwrap();
    fs::write(stage.join("b.txt"), b"NEW_B").unwrap();
    fs::write(stage.join("c.txt"), b"NEW_C").unwrap();
    save_installed_state(
        &root,
        &InstalledStateRecord {
            version: "1.0.0".into(),
            updated_at: "2026-12-20T00:00:00Z".into(),
            manifest_sha256: compute_bytes_sha256(b"m1"),
            verified_sha256: true,
        },
    )
    .unwrap();

    let entries = [
        ("a.txt", b"NEW_A".as_slice()),
        ("added.txt", b"NEW_ADDED".as_slice()),
        ("b.txt", b"NEW_B".as_slice()),
        ("c.txt", b"NEW_C".as_slice()),
    ];
    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "2.0.0".into(),
        published_at: "2026-12-20T00:00:00Z".into(),
        base_url: "http://127.0.0.1:1".into(),
        fallback_base_urls: vec![],
        files: entries
            .iter()
            .map(|(p, b)| ManifestFileEntry {
                path: (*p).into(),
                size: b.len() as u64,
                sha256: compute_bytes_sha256(b),
                component: ManifestComponent::Client,
                url: None,
                remote_path: None,
            })
            .collect(),
    };

    let locks = Mutex::new(Vec::new());
    let hook = |p: &Path| {
        if p == Path::new("b.txt") {
            let mut g = locks.lock().unwrap();
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(root.join("a.txt"))?,
            );
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(root.join("added.txt"))?,
            );
            return Err(std::io::Error::other("simulated fault on b.txt"));
        }
        Ok(())
    };

    let err = apply_game_manifest_update(
        &reqwest::Client::builder().no_proxy().build().unwrap(),
        &manifest,
        &compute_bytes_sha256(b"m2"),
        &[],
        &root,
        &cat_dir,
        CompareMode::FullSha256,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&hook),
    )
    .await;
    assert!(err.is_err());

    // Verify marker recorded ONLY the 2 unfinished actions (a.txt and added.txt), NOT b.txt/c.txt.
    let tx_dir = fs::read_dir(root.join(".lh-backup"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let rec: PendingRollbackRecord =
        serde_json::from_str(&fs::read_to_string(tx_dir.join(PENDING_ROLLBACK_FILE)).unwrap())
            .unwrap();
    assert_eq!(rec.schema_version, PENDING_ROLLBACK_SCHEMA_VERSION);
    assert_eq!(rec.entries[0].actions.len(), 2);

    // Release ONLY added.txt, keep a.txt locked -> partial retry removes added.txt, keeps a.txt pending.
    let a_lock = locks.lock().unwrap().remove(0);
    drop(locks);
    assert!(recover_pending_rollbacks(&root).is_err());
    assert!(!root.join("added.txt").exists());
    assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"OLD_B");
    assert_eq!(fs::read(root.join("c.txt")).unwrap(), b"OLD_C");
    assert!(tx_dir.join("a.txt").is_file());

    // Simulate interruption after restoring a.txt but before clearing marker:
    // move backup manually to live a.txt (original hash matches OLD_A) and keep marker.
    drop(a_lock);
    let stale_rec = rec;
    persist_pending_rollback(&tx_dir, &stale_rec).unwrap();
    fs::rename(tx_dir.join("a.txt"), root.join("a.txt")).unwrap();
    assert_eq!(recover_pending_rollbacks(&root).unwrap(), 1);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"OLD_A");
    assert_eq!(
        compute_file_sha256(&root.join("a.txt")).unwrap(),
        compute_bytes_sha256(b"OLD_A")
    );
    assert!(!root.join("added.txt").exists());
    assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"OLD_B");
    assert_eq!(fs::read(root.join("c.txt")).unwrap(), b"OLD_C");
    assert_eq!(load_installed_state(&root).unwrap().version, "1.0.0");
    assert!(!root.join(".lh-backup").exists());

    // Repeat retry must stay clean and keep every file intact.
    assert_eq!(recover_pending_rollbacks(&root).unwrap(), 0);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"OLD_A");
    assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"OLD_B");
    assert_eq!(fs::read(root.join("c.txt")).unwrap(), b"OLD_C");
}

#[tokio::test]
async fn l08_catalog_multifile_partial_swap_and_cross_component_recovery() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("game");
    let cat_dir = tmp.path().join("catalog");
    let game_stage = game_dir.join(".lh-staging/2.0.0");
    let cat_stage = cat_dir.join(".lh-staging/2.0.0");
    fs::create_dir_all(&game_stage).unwrap();
    fs::create_dir_all(&cat_stage).unwrap();

    fs::write(game_dir.join("c1.bin"), b"G_OLD_1").unwrap();
    fs::write(game_dir.join("c2.bin"), b"G_OLD_2").unwrap();
    fs::write(game_stage.join("c1.bin"), b"G_NEW_1").unwrap();
    fs::write(game_stage.join("c2.bin"), b"G_NEW_2").unwrap();

    fs::write(cat_dir.join("t1.json"), b"CAT_OLD_1").unwrap();
    fs::write(cat_dir.join("t2.json"), b"CAT_OLD_2").unwrap();
    fs::write(cat_dir.join("t3.json"), b"CAT_OLD_3").unwrap();
    fs::write(cat_stage.join("t1.json"), b"CAT_NEW_1").unwrap();
    fs::write(cat_stage.join("t_new.json"), b"CAT_ADDED").unwrap();
    fs::write(cat_stage.join("t2.json"), b"CAT_NEW_2").unwrap();
    fs::write(cat_stage.join("t3.json"), b"CAT_NEW_3").unwrap();

    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "1.0.0".into(),
            updated_at: "2026-12-20T00:00:00Z".into(),
            manifest_sha256: compute_bytes_sha256(b"m1"),
            verified_sha256: true,
        },
    )
    .unwrap();

    let mk = |path: &str, bytes: &[u8], component: ManifestComponent| ManifestFileEntry {
        path: path.into(),
        size: bytes.len() as u64,
        sha256: compute_bytes_sha256(bytes),
        component,
        url: None,
        remote_path: None,
    };
    let manifest = GameBuildManifest {
        schema_version: 1,
        version: "2.0.0".into(),
        published_at: "2026-12-20T00:00:00Z".into(),
        base_url: "http://127.0.0.1:1".into(),
        fallback_base_urls: vec![],
        files: vec![
            mk("c1.bin", b"G_NEW_1", ManifestComponent::Client),
            mk("c2.bin", b"G_NEW_2", ManifestComponent::Client),
            mk("t1.json", b"CAT_NEW_1", ManifestComponent::Catalog),
            mk("t_new.json", b"CAT_ADDED", ManifestComponent::Catalog),
            mk("t2.json", b"CAT_NEW_2", ManifestComponent::Catalog),
            mk("t3.json", b"CAT_NEW_3", ManifestComponent::Catalog),
        ],
    };

    let locks = Mutex::new(Vec::new());
    let hook = |p: &Path| {
        if p == Path::new("t2.json") {
            let mut g = locks.lock().unwrap();
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(game_dir.join("c1.bin"))?,
            );
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(cat_dir.join("t1.json"))?,
            );
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(cat_dir.join("t_new.json"))?,
            );
            return Err(std::io::Error::other("simulated catalog fault"));
        }
        Ok(())
    };

    assert!(apply_game_manifest_update(
        &reqwest::Client::builder().no_proxy().build().unwrap(),
        &manifest,
        &compute_bytes_sha256(b"m2"),
        &[],
        &game_dir,
        &cat_dir,
        CompareMode::FullSha256,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&hook),
    )
    .await
    .is_err());

    assert!(recover_pending_rollbacks(&game_dir).is_err());
    assert!(recover_pending_rollbacks(&cat_dir).is_err());
    drop(locks);

    assert_eq!(recover_pending_rollbacks(&game_dir).unwrap(), 1);
    assert_eq!(recover_pending_rollbacks(&cat_dir).unwrap(), 1);

    assert_eq!(fs::read(game_dir.join("c1.bin")).unwrap(), b"G_OLD_1");
    assert_eq!(fs::read(game_dir.join("c2.bin")).unwrap(), b"G_OLD_2");
    assert_eq!(fs::read(cat_dir.join("t1.json")).unwrap(), b"CAT_OLD_1");
    assert_eq!(fs::read(cat_dir.join("t2.json")).unwrap(), b"CAT_OLD_2");
    assert_eq!(fs::read(cat_dir.join("t3.json")).unwrap(), b"CAT_OLD_3");
    assert!(!cat_dir.join("t_new.json").exists());
    assert_eq!(load_installed_state(&game_dir).unwrap().version, "1.0.0");
    assert!(!game_dir.join(".lh-backup").exists());
    assert!(!cat_dir.join(".lh-backup").exists());
}

#[tokio::test]
async fn l08_backend_multifile_partial_swap_with_new_file_and_retry() {
    let tmp = TempDir::new().unwrap();
    let backend_dir = tmp.path().join("backend");
    fs::create_dir_all(&backend_dir).unwrap();

    let srv_v1 = b"SERVER_V1".to_vec();
    let (rt_v1, rt_v1_unpacked) = make_zip(&[
        ("broker/a.py", b"RT_OLD_A"),
        ("broker/b.py", b"RT_OLD_B"),
        ("broker/c.py", b"RT_OLD_C"),
    ]);
    let srv_v2 = b"SERVER_V2".to_vec();
    let (rt_v2, rt_v2_unpacked) = make_zip(&[
        ("broker/a.py", b"RT_NEW_A"),
        ("broker/added.py", b"RT_ADDED"),
        ("broker/b.py", b"RT_NEW_B"),
        ("broker/c.py", b"RT_NEW_C"),
    ]);

    let mut routes = HashMap::new();
    routes.insert("/v1/lh-server.exe".into(), srv_v1.clone());
    routes.insert("/v1/rt.zip".into(), rt_v1.clone());
    routes.insert("/v2/lh-server.exe".into(), srv_v2.clone());
    routes.insert("/v2/rt.zip".into(), rt_v2.clone());
    let (base, srv) = spawn_static_server(routes).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    let m1 = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "1.0.0".into(),
        published_at: Some("2026-12-20T00:00:00Z".into()),
        release_sequence: Some(1),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: srv_v1.len() as u64,
        sha256: compute_bytes_sha256(&srv_v1),
        urls: vec![format!("{base}/v1/lh-server.exe")],
        runtime: Some(BackendRuntimePackage {
            filename: "rt-v1.zip".into(),
            size: rt_v1.len() as u64,
            unpacked_size: rt_v1_unpacked,
            sha256: compute_bytes_sha256(&rt_v1),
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

    let m2 = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "2.0.0".into(),
        published_at: Some("2026-12-20T01:00:00Z".into()),
        release_sequence: Some(2),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: srv_v2.len() as u64,
        sha256: compute_bytes_sha256(&srv_v2),
        urls: vec![format!("{base}/v2/lh-server.exe")],
        runtime: Some(BackendRuntimePackage {
            filename: "rt-v2.zip".into(),
            size: rt_v2.len() as u64,
            unpacked_size: rt_v2_unpacked,
            sha256: compute_bytes_sha256(&rt_v2),
            urls: vec![format!("{base}/v2/rt.zip")],
        }),
        ..Default::default()
    };

    let locks = Mutex::new(Vec::new());
    let hook = |p: &Path| {
        if p == Path::new("broker/c.py") || p == Path::new("broker\\c.py") {
            let mut g = locks.lock().unwrap();
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(backend_dir.join("broker/a.py"))?,
            );
            g.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(backend_dir.join("broker/added.py"))?,
            );
            return Err(std::io::Error::other("simulated backend fault"));
        }
        Ok(())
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
        Some(&hook),
    )
    .await
    .is_err());

    assert!(recover_pending_rollbacks(&backend_dir).is_err());
    drop(locks);

    assert_eq!(recover_pending_rollbacks(&backend_dir).unwrap(), 1);
    assert_eq!(fs::read(backend_dir.join("lh-server.exe")).unwrap(), srv_v1);
    assert_eq!(
        fs::read(backend_dir.join("broker/a.py")).unwrap(),
        b"RT_OLD_A"
    );
    assert_eq!(
        fs::read(backend_dir.join("broker/b.py")).unwrap(),
        b"RT_OLD_B"
    );
    assert_eq!(
        fs::read(backend_dir.join("broker/c.py")).unwrap(),
        b"RT_OLD_C"
    );
    assert!(!backend_dir.join("broker/added.py").exists());
    assert_eq!(
        load_backend_installed_state(&backend_dir).unwrap().version,
        "1.0.0"
    );
    assert!(!backend_dir.join(".lh-backup").exists());
    assert_eq!(recover_pending_rollbacks(&backend_dir).unwrap(), 0);
    srv.abort();
}

#[tokio::test]
async fn l08_marker_write_failure_and_legacy_marker_missing_backup_fail_closed() {
    let tmp = TempDir::new().unwrap();

    // Case 1: Unmarked non-empty backup dir fails closed and preserves files.
    let unmarked_root = tmp.path().join("unmarked");
    let orphan_tx = unmarked_root.join(".lh-backup/tx-orphan");
    fs::create_dir_all(&orphan_tx).unwrap();
    fs::write(orphan_tx.join("a.txt"), b"BACKUP_A").unwrap();
    assert!(recover_pending_rollbacks(&unmarked_root).is_err());
    assert_eq!(fs::read(orphan_tx.join("a.txt")).unwrap(), b"BACKUP_A");

    // Case 2: Marker write failure during partial retry (block pending-rollback.json.tmp with a dir).
    let marker_fail_root = tmp.path().join("marker_fail");
    let mf_tx = marker_fail_root.join(".lh-backup/tx-1");
    fs::create_dir_all(&mf_tx).unwrap();
    fs::write(marker_fail_root.join("a.txt"), b"NEW_A").unwrap();
    fs::write(mf_tx.join("a.txt"), b"OLD_A").unwrap();
    persist_pending_rollback(
        &mf_tx,
        &PendingRollbackRecord {
            schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
            reason: "locked test".into(),
            entries: vec![PendingRollbackEntry {
                target_root: marker_fail_root.clone(),
                backup_root: mf_tx.clone(),
                actions: vec![RollbackAction::RestoreBackup {
                    rel_path: "a.txt".into(),
                    original_sha256: Some(compute_bytes_sha256(b"OLD_A")),
                }],
                rel_paths: vec![],
            }],
        },
    )
    .unwrap();
    fs::create_dir_all(mf_tx.join(format!("{PENDING_ROLLBACK_FILE}.tmp"))).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(marker_fail_root.join("a.txt"))
        .unwrap();
    let err = recover_pending_rollbacks(&marker_fail_root).unwrap_err();
    assert!(
        err.to_string().contains("marker"),
        "expected marker write error in message, got: {err}"
    );
    assert_eq!(fs::read(mf_tx.join("a.txt")).unwrap(), b"OLD_A");
    drop(lock);
    fs::remove_dir(mf_tx.join(format!("{PENDING_ROLLBACK_FILE}.tmp"))).unwrap();
    assert_eq!(recover_pending_rollbacks(&marker_fail_root).unwrap(), 1);
    assert_eq!(fs::read(marker_fail_root.join("a.txt")).unwrap(), b"OLD_A");

    // Case 3: Legacy v1 marker (rel_paths only) missing backups MUST preserve ALL live files.
    let legacy_root = tmp.path().join("legacy");
    let legacy_tx = legacy_root.join(".lh-backup/tx-v1");
    fs::create_dir_all(&legacy_tx).unwrap();
    fs::write(legacy_root.join("a.txt"), b"old").unwrap();
    fs::write(legacy_root.join("b.txt"), b"old").unwrap();
    fs::write(legacy_root.join("c.txt"), b"old").unwrap();
    persist_pending_rollback(
        &legacy_tx,
        &PendingRollbackRecord {
            schema_version: 1,
            reason: "legacy v1 marker".into(),
            entries: vec![PendingRollbackEntry {
                target_root: legacy_root.clone(),
                backup_root: legacy_tx.clone(),
                actions: vec![],
                rel_paths: vec!["a.txt".into(), "b.txt".into(), "c.txt".into()],
            }],
        },
    )
    .unwrap();
    assert!(recover_pending_rollbacks(&legacy_root).is_err());
    assert_eq!(fs::read(legacy_root.join("a.txt")).unwrap(), b"old");
    assert_eq!(fs::read(legacy_root.join("b.txt")).unwrap(), b"old");
    assert_eq!(fs::read(legacy_root.join("c.txt")).unwrap(), b"old");
    assert!(legacy_root.join(".lh-backup").is_dir());

    // Case 4: v2 RestoreBackup missing backup with mismatched live hash MUST fail and preserve live file.
    let mismatch_root = tmp.path().join("mismatch");
    let mismatch_tx = mismatch_root.join(".lh-backup/tx-v2");
    fs::create_dir_all(&mismatch_tx).unwrap();
    fs::write(mismatch_root.join("a.txt"), b"CORRUPTED_OR_NEW").unwrap();
    persist_pending_rollback(
        &mismatch_tx,
        &PendingRollbackRecord {
            schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
            reason: "hash mismatch test".into(),
            entries: vec![PendingRollbackEntry {
                target_root: mismatch_root.clone(),
                backup_root: mismatch_tx.clone(),
                actions: vec![RollbackAction::RestoreBackup {
                    rel_path: "a.txt".into(),
                    original_sha256: Some(compute_bytes_sha256(b"EXPECTED_OLD")),
                }],
                rel_paths: vec![],
            }],
        },
    )
    .unwrap();
    assert!(recover_pending_rollbacks(&mismatch_root).is_err());
    assert_eq!(
        fs::read(mismatch_root.join("a.txt")).unwrap(),
        b"CORRUPTED_OR_NEW"
    );
    assert!(mismatch_root.join(".lh-backup").is_dir());
}

#[test]
fn rollback_corrupt_backup() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let tmp = TempDir::new().unwrap();
            let root = tmp.path().join("game");
            let stage = root.join(".lh-staging/2.0.0");
            fs::create_dir_all(&stage).unwrap();
            let files: Vec<PathBuf> = ["a.txt", "b.txt", "c.txt"]
                .into_iter()
                .map(PathBuf::from)
                .collect();
            for f in &files {
                fs::write(root.join(f), b"old").unwrap();
                fs::write(stage.join(f), b"new").unwrap();
            }
            save_installed_state(
                &root,
                &InstalledStateRecord {
                    version: "1.0.0".into(),
                    updated_at: "2026-12-20T00:00:00Z".into(),
                    manifest_sha256: compute_bytes_sha256(b"m1"),
                    verified_sha256: true,
                },
            )
            .unwrap();
            let manifest = GameBuildManifest {
                schema_version: 1,
                version: "2.0.0".into(),
                published_at: "2026-12-20T00:00:00Z".into(),
                base_url: "http://127.0.0.1:1".into(),
                fallback_base_urls: vec![],
                files: files
                    .iter()
                    .map(|p| ManifestFileEntry {
                        path: p.to_string_lossy().into_owned(),
                        size: 3,
                        sha256: compute_bytes_sha256(b"new"),
                        component: ManifestComponent::Client,
                        url: None,
                        remote_path: None,
                    })
                    .collect(),
            };
            let lock = Mutex::new(None);
            let hook = |p: &Path| {
                if p == files[1] {
                    *lock.lock().unwrap() = Some(
                        fs::OpenOptions::new()
                            .read(true)
                            .share_mode(0)
                            .open(root.join(&files[0]))?,
                    );
                    return Err(std::io::Error::other("simulated interruption"));
                }
                Ok(())
            };
            let res = apply_game_manifest_update(
                &reqwest::Client::builder().no_proxy().build().unwrap(),
                &manifest,
                &compute_bytes_sha256(b"m2"),
                &[],
                &root,
                &root.join("catalog"),
                CompareMode::FullSha256,
                false,
                DownloadOptions::default(),
                &BandwidthLimiter::default(),
                &DownloadControl::default(),
                Arc::new(|_| {}),
                Some(&hook),
            )
            .await;
            assert!(res.is_err());
            drop(lock);

            let tx_dir = fs::read_dir(root.join(".lh-backup"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            let backup = tx_dir.join(&files[0]);
            assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
            // Simulate same-size backup corruption while waiting for retry.
            fs::write(&backup, b"bad").unwrap();

            let state = || {
                files
                    .iter()
                    .map(|p| fs::read_to_string(root.join(p)).unwrap_or_else(|_| "MISSING".into()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(state(), vec!["new", "old", "old"]);
            assert!(recover_pending_rollbacks(&root).is_err());
            assert_eq!(state(), vec!["new", "old", "old"]);
            assert_eq!(fs::read_to_string(&backup).unwrap(), "bad");
            assert!(tx_dir.join(PENDING_ROLLBACK_FILE).is_file());
            assert_eq!(load_installed_state(&root).unwrap().version, "1.0.0");

            // Supplying a valid backup matching original_sha256 recovers cleanly.
            fs::write(&backup, b"old").unwrap();
            assert_eq!(recover_pending_rollbacks(&root).unwrap(), 1);
            assert_eq!(state(), vec!["old", "old", "old"]);
            assert_eq!(load_installed_state(&root).unwrap().version, "1.0.0");
            assert!(!root.join(".lh-backup").exists());
            assert_eq!(recover_pending_rollbacks(&root).unwrap(), 0);
            assert_eq!(state(), vec!["old", "old", "old"]);
        });
}

#[tokio::test]
async fn l08_corrupt_backup_blocked_for_catalog_and_backend_until_repaired() {
    let tmp = TempDir::new().unwrap();

    // 1. Catalog path via real apply_game_manifest_update.
    let game_dir = tmp.path().join("game");
    let cat_dir = tmp.path().join("catalog");
    let cat_stage = cat_dir.join(".lh-staging/2.0.0");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&cat_stage).unwrap();
    for f in ["t1.json", "t2.json", "t3.json"] {
        fs::write(cat_dir.join(f), b"old").unwrap();
        fs::write(cat_stage.join(f), b"new").unwrap();
    }
    save_installed_state(
        &game_dir,
        &InstalledStateRecord {
            version: "1.0.0".into(),
            updated_at: "2026-12-20T00:00:00Z".into(),
            manifest_sha256: compute_bytes_sha256(b"m1"),
            verified_sha256: true,
        },
    )
    .unwrap();
    let cat_manifest = GameBuildManifest {
        schema_version: 1,
        version: "2.0.0".into(),
        published_at: "2026-12-20T00:00:00Z".into(),
        base_url: "http://127.0.0.1:1".into(),
        fallback_base_urls: vec![],
        files: ["t1.json", "t2.json", "t3.json"]
            .into_iter()
            .map(|p| ManifestFileEntry {
                path: p.into(),
                size: 3,
                sha256: compute_bytes_sha256(b"new"),
                component: ManifestComponent::Catalog,
                url: None,
                remote_path: None,
            })
            .collect(),
    };
    let cat_lock = Mutex::new(None);
    let cat_hook = |p: &Path| {
        if p == Path::new("t2.json") {
            *cat_lock.lock().unwrap() = Some(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(cat_dir.join("t1.json"))?,
            );
            return Err(std::io::Error::other("simulated catalog fault"));
        }
        Ok(())
    };
    assert!(apply_game_manifest_update(
        &reqwest::Client::builder().no_proxy().build().unwrap(),
        &cat_manifest,
        &compute_bytes_sha256(b"m2"),
        &[],
        &game_dir,
        &cat_dir,
        CompareMode::FullSha256,
        false,
        DownloadOptions::default(),
        &BandwidthLimiter::default(),
        &DownloadControl::default(),
        Arc::new(|_| {}),
        Some(&cat_hook),
    )
    .await
    .is_err());
    drop(cat_lock);
    let cat_tx = fs::read_dir(cat_dir.join(".lh-backup"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let cat_bak = cat_tx.join("t1.json");
    assert_eq!(fs::read(&cat_bak).unwrap(), b"old");
    fs::write(&cat_bak, b"bad").unwrap();
    assert!(recover_pending_rollbacks(&cat_dir).is_err());
    assert_eq!(fs::read(cat_dir.join("t1.json")).unwrap(), b"new");
    assert_eq!(fs::read(cat_dir.join("t2.json")).unwrap(), b"old");
    assert_eq!(fs::read(cat_dir.join("t3.json")).unwrap(), b"old");
    assert_eq!(fs::read(&cat_bak).unwrap(), b"bad");
    assert!(cat_tx.join(PENDING_ROLLBACK_FILE).is_file());
    fs::write(&cat_bak, b"old").unwrap();
    assert_eq!(recover_pending_rollbacks(&cat_dir).unwrap(), 1);
    assert_eq!(fs::read(cat_dir.join("t1.json")).unwrap(), b"old");
    assert_eq!(fs::read(cat_dir.join("t2.json")).unwrap(), b"old");
    assert_eq!(fs::read(cat_dir.join("t3.json")).unwrap(), b"old");
    assert!(!cat_dir.join(".lh-backup").exists());
    assert_eq!(recover_pending_rollbacks(&cat_dir).unwrap(), 0);

    // 2. Backend path via real apply_backend_update.
    let backend_dir = tmp.path().join("backend");
    fs::create_dir_all(&backend_dir).unwrap();
    let srv_v1 = b"SERVER_V1".to_vec();
    let (rt_v1, rt_v1_unpacked) = make_zip(&[
        ("broker/a.py", b"old"),
        ("broker/b.py", b"old"),
        ("broker/c.py", b"old"),
    ]);
    let srv_v2 = b"SERVER_V2".to_vec();
    let (rt_v2, rt_v2_unpacked) = make_zip(&[
        ("broker/a.py", b"new"),
        ("broker/b.py", b"new"),
        ("broker/c.py", b"new"),
    ]);
    let mut routes = HashMap::new();
    routes.insert("/v1/lh-server.exe".into(), srv_v1.clone());
    routes.insert("/v1/rt.zip".into(), rt_v1.clone());
    routes.insert("/v2/lh-server.exe".into(), srv_v2.clone());
    routes.insert("/v2/rt.zip".into(), rt_v2.clone());
    let (base, srv) = spawn_static_server(routes).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let m1 = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "1.0.0".into(),
        published_at: Some("2026-12-20T00:00:00Z".into()),
        release_sequence: Some(1),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: srv_v1.len() as u64,
        sha256: compute_bytes_sha256(&srv_v1),
        urls: vec![format!("{base}/v1/lh-server.exe")],
        runtime: Some(BackendRuntimePackage {
            filename: "rt-v1.zip".into(),
            size: rt_v1.len() as u64,
            unpacked_size: rt_v1_unpacked,
            sha256: compute_bytes_sha256(&rt_v1),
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
    let m2 = BackendChannelManifest {
        schema_version: 1,
        channel: Some("stable".into()),
        version: "2.0.0".into(),
        published_at: Some("2026-12-20T01:00:00Z".into()),
        release_sequence: Some(2),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        min_launcher_version: None,
        release_notes: None,
        filename: "lh-server.exe".into(),
        size: srv_v2.len() as u64,
        sha256: compute_bytes_sha256(&srv_v2),
        urls: vec![format!("{base}/v2/lh-server.exe")],
        runtime: Some(BackendRuntimePackage {
            filename: "rt-v2.zip".into(),
            size: rt_v2.len() as u64,
            unpacked_size: rt_v2_unpacked,
            sha256: compute_bytes_sha256(&rt_v2),
            urls: vec![format!("{base}/v2/rt.zip")],
        }),
        ..Default::default()
    };
    let be_lock = Mutex::new(None);
    let be_hook = |p: &Path| {
        if p == Path::new("broker/b.py") || p == Path::new("broker\\b.py") {
            *be_lock.lock().unwrap() = Some(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(backend_dir.join("broker/a.py"))?,
            );
            return Err(std::io::Error::other("simulated backend fault"));
        }
        Ok(())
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
        Some(&be_hook),
    )
    .await
    .is_err());
    drop(be_lock);
    let be_tx = fs::read_dir(backend_dir.join(".lh-backup"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let be_bak = be_tx.join("broker/a.py");
    assert_eq!(fs::read(&be_bak).unwrap(), b"old");
    fs::write(&be_bak, b"bad").unwrap();
    assert!(recover_pending_rollbacks(&backend_dir).is_err());
    assert_eq!(fs::read(backend_dir.join("broker/a.py")).unwrap(), b"new");
    assert_eq!(fs::read(backend_dir.join("broker/b.py")).unwrap(), b"old");
    assert_eq!(fs::read(backend_dir.join("broker/c.py")).unwrap(), b"old");
    assert_eq!(fs::read(&be_bak).unwrap(), b"bad");
    assert!(be_tx.join(PENDING_ROLLBACK_FILE).is_file());
    assert_eq!(
        load_backend_installed_state(&backend_dir).unwrap().version,
        "1.0.0"
    );
    fs::write(&be_bak, b"old").unwrap();
    assert_eq!(recover_pending_rollbacks(&backend_dir).unwrap(), 1);
    assert_eq!(fs::read(backend_dir.join("lh-server.exe")).unwrap(), srv_v1);
    assert_eq!(fs::read(backend_dir.join("broker/a.py")).unwrap(), b"old");
    assert_eq!(fs::read(backend_dir.join("broker/b.py")).unwrap(), b"old");
    assert_eq!(fs::read(backend_dir.join("broker/c.py")).unwrap(), b"old");
    assert_eq!(
        load_backend_installed_state(&backend_dir).unwrap().version,
        "1.0.0"
    );
    assert!(!backend_dir.join(".lh-backup").exists());
    assert_eq!(recover_pending_rollbacks(&backend_dir).unwrap(), 0);
    srv.abort();
}

#[tokio::test]
async fn l08_remove_new_file_without_staged_sha_refuses_to_delete_live_file() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("game");
    let tx_dir = root.join(".lh-backup/tx-unverified");
    fs::create_dir_all(&tx_dir).unwrap();
    fs::write(root.join("maybe_user.txt"), b"important-content").unwrap();
    persist_pending_rollback(
        &tx_dir,
        &PendingRollbackRecord {
            schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
            reason: "unverified remove test".into(),
            entries: vec![PendingRollbackEntry {
                target_root: root.clone(),
                backup_root: tx_dir.clone(),
                actions: vec![RollbackAction::RemoveNewFile {
                    rel_path: "maybe_user.txt".into(),
                    staged_sha256: None,
                }],
                rel_paths: vec![],
            }],
        },
    )
    .unwrap();

    assert!(recover_pending_rollbacks(&root).is_err());
    assert_eq!(
        fs::read(root.join("maybe_user.txt")).unwrap(),
        b"important-content"
    );
    assert!(tx_dir.join(PENDING_ROLLBACK_FILE).is_file());
    assert!(root.join(".lh-backup").is_dir());
}

#[test]
fn legacy_backup_without_original_digest_never_replaces_live_file() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let tx = root.join(".lh-backup/legacy");
    fs::create_dir_all(&tx).unwrap();
    fs::write(root.join("a.txt"), b"new").unwrap();
    fs::write(tx.join("a.txt"), b"bad").unwrap();
    let marker = tx.join(PENDING_ROLLBACK_FILE);
    fs::write(
        &marker,
        serde_json::to_vec(&serde_json::json!({
            "schema_version":1, "reason":"legacy", "entries":[{
                "target_root":root, "backup_root":tx, "rel_paths":["a.txt"]
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    for _ in 0..2 {
        assert!(recover_pending_rollbacks(root).is_err());
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"new");
        assert_eq!(fs::read(tx.join("a.txt")).unwrap(), b"bad");
        assert!(marker.is_file());
    }
}
