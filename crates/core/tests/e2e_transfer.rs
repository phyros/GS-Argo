use argo_core::{
    ArgoConfig, ArgoEngine, ArgoError, ArgoEvent, ConflictPolicy, IncomingPolicy, TransferStatus,
};
use std::path::PathBuf;
use tempfile::tempdir;
use tokio::time::{timeout, Duration};

fn test_config(dir: &std::path::Path, name: &str) -> ArgoConfig {
    ArgoConfig {
        data_dir: dir.join("data"),
        default_download_dir: dir.join("downloads"),
        device_name: Some(name.to_string()),
        listen_port: 0,
        enable_discovery: false,
        allow_non_lan: true,
    }
}

async fn pair_engines(sender: &ArgoEngine, receiver: &ArgoEngine) {
    let mut rx_events = receiver.subscribe_events();
    let recv_port = receiver.local_info().unwrap().port;

    let start = sender.start_pairing("127.0.0.1", recv_port).await.unwrap();

    let pin = loop {
        let ev = timeout(Duration::from_secs(5), rx_events.recv())
            .await
            .expect("timeout waiting for PairingPinRequired")
            .unwrap();
        if let ArgoEvent::PairingPinRequired {
            session_id, pin, ..
        } = ev
        {
            if session_id == start.session_id {
                break pin;
            }
        }
    };

    sender.submit_pairing_pin(&start.session_id, &pin).await.unwrap();
}

#[tokio::test]
async fn e2e_unpaired_rejected_and_pin_attempts_enforced() {
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();

    let a = ArgoEngine::start(test_config(dir_a.path(), "SenderA"))
        .await
        .unwrap();
    let b = ArgoEngine::start(test_config(dir_b.path(), "ReceiverB"))
        .await
        .unwrap();

    let b_info = b.local_info().unwrap();
    let src_file = dir_a.path().join("hello.txt");
    std::fs::write(&src_file, b"secret").unwrap();

    // Unpaired device cannot send
    let err = a
        .send_paths_to_addr("127.0.0.1", b_info.port, vec![src_file.clone()])
        .await
        .unwrap_err();
    assert!(matches!(err, ArgoError::PeerNotPaired(_)));

    // Also direct HTTP call without mTLS cert must return 401
    let captured = std::sync::Arc::new(std::sync::Mutex::new(None));
    let id_a = argo_core::identity::DeviceIdentity::load_or_create(
        dir_a.path().join("data"),
        &argo_core::identity::FileKeyStore::new(dir_a.path().join("data")),
    )
    .unwrap();
    let tls_cfg = argo_core::tls::build_pairing_client_config(&id_a, captured).unwrap();
    let raw_client = argo_core::tls::build_reqwest_client(tls_cfg).unwrap();
    let resp = raw_client
        .post(format!("https://127.0.0.1:{}/v1/transfers", b_info.port))
        .json(&serde_json::json!({
            "transferId": "t1",
            "root": "hello.txt",
            "totalBytes": 6,
            "entries": []
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Wrong PIN 3 times -> expires session
    let start = a.start_pairing("127.0.0.1", b_info.port).await.unwrap();
    let e1 = a
        .submit_pairing_pin(&start.session_id, "000000")
        .await
        .unwrap_err();
    let e2 = a
        .submit_pairing_pin(&start.session_id, "000001")
        .await
        .unwrap_err();
    let e3 = a
        .submit_pairing_pin(&start.session_id, "000002")
        .await
        .unwrap_err();
    assert!(matches!(e1, ArgoError::InvalidPin { attempts_remaining: 2 }));
    assert!(matches!(e2, ArgoError::InvalidPin { attempts_remaining: 1 }));
    assert!(matches!(e3, ArgoError::PinExpired));

    a.shutdown();
    b.shutdown();
}

#[tokio::test]
async fn e2e_folder_transfer_empty_dir_mtime_and_policies() {
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();

    let a = ArgoEngine::start(test_config(dir_a.path(), "SenderA"))
        .await
        .unwrap();
    let b = ArgoEngine::start(test_config(dir_b.path(), "ReceiverB"))
        .await
        .unwrap();

    pair_engines(&a, &b).await;

    let a_id = a.local_info().unwrap().device_id;
    let b_id = b.local_info().unwrap().device_id;
    let b_port = b.local_info().unwrap().port;

    // Set AutoAccept on B for A
    b.set_peer_policy(&a_id, IncomingPolicy::AutoAccept, None, ConflictPolicy::AutoRename)
        .unwrap();

    // Build nested folder with binary file, text file, and empty subfolder
    let root_src = dir_a.path().join("Photos 2026");
    let sub_src = root_src.join("Trip");
    let empty_src = root_src.join("Empty");
    std::fs::create_dir_all(&sub_src).unwrap();
    std::fs::create_dir_all(&empty_src).unwrap();

    let bin_data: Vec<u8> = (0..300_000).map(|i| (i % 251) as u8).collect();
    let bin_path = sub_src.join("img001.bin");
    std::fs::write(&bin_path, &bin_data).unwrap();
    let fixed_mtime = filetime::FileTime::from_unix_time(1700000000, 0);
    filetime::set_file_mtime(&bin_path, fixed_mtime).unwrap();
    std::fs::write(root_src.join("notes.txt"), b"hello argo").unwrap();

    a.add_peer_by_ip("127.0.0.1", b_port).await.unwrap();
    a.send_paths(&b_id, vec![root_src.clone()]).await.unwrap();

    let dest_root = dir_b
        .path()
        .join("downloads")
        .join("SenderA")
        .join("Photos 2026");
    let recv_bin = dest_root.join("Trip").join("img001.bin");
    assert_eq!(std::fs::read(&recv_bin).unwrap(), bin_data);
    assert_eq!(
        std::fs::read(dest_root.join("notes.txt")).unwrap(),
        b"hello argo"
    );
    assert!(dest_root.join("Empty").is_dir());
    let got_mtime = filetime::FileTime::from_last_modification_time(
        &std::fs::metadata(&recv_bin).unwrap(),
    );
    assert_eq!(got_mtime.unix_seconds(), 1700000000);

    // Send again with AutoRename -> notes (1).txt
    a.send_paths(&b_id, vec![root_src.clone()]).await.unwrap();
    assert!(dest_root.join("notes (1).txt").exists());

    // Set Skip and send a single file -> does not overwrite
    let single = dir_a.path().join("single.txt");
    std::fs::write(&single, b"v1").unwrap();
    b.set_peer_policy(&a_id, IncomingPolicy::AutoAccept, None, ConflictPolicy::Skip)
        .unwrap();
    a.send_paths(&b_id, vec![single.clone()]).await.unwrap();
    std::fs::write(&single, b"v2").unwrap();
    a.send_paths(&b_id, vec![single.clone()]).await.unwrap();
    let recv_single = dir_b
        .path()
        .join("downloads")
        .join("SenderA")
        .join("single.txt");
    assert_eq!(std::fs::read(&recv_single).unwrap(), b"v1");

    // Set Overwrite -> updates to v2
    b.set_peer_policy(
        &a_id,
        IncomingPolicy::AutoAccept,
        None,
        ConflictPolicy::Overwrite,
    )
    .unwrap();
    a.send_paths(&b_id, vec![single.clone()]).await.unwrap();
    assert_eq!(std::fs::read(&recv_single).unwrap(), b"v2");

    // Test Ask policy (long-poll accept with custom destination)
    let custom_dest = dir_b.path().join("custom_dest");
    b.set_peer_policy(&a_id, IncomingPolicy::Ask, None, ConflictPolicy::AutoRename)
        .unwrap();
    let mut b_ev = b.subscribe_events();
    let a_clone = a.clone();
    let single_c = single.clone();
    let b_id_c = b_id.clone();
    let send_task = tokio::spawn(async move { a_clone.send_paths(&b_id_c, vec![single_c]).await });

    let req_tid = loop {
        let ev = timeout(Duration::from_secs(5), b_ev.recv())
            .await
            .unwrap()
            .unwrap();
        if let ArgoEvent::IncomingTransferRequest { transfer_id, .. } = ev {
            break transfer_id;
        }
    };
    b.respond_incoming_transfer(&req_tid, true, Some(custom_dest.clone()))
        .await
        .unwrap();
    send_task.await.unwrap().unwrap();
    assert_eq!(
        std::fs::read(custom_dest.join("single.txt")).unwrap(),
        b"v2"
    );

    // Test Block policy
    b.set_peer_policy(&a_id, IncomingPolicy::Block, None, ConflictPolicy::AutoRename)
        .unwrap();
    let rej_err = a.send_paths(&b_id, vec![single]).await.unwrap_err();
    assert!(matches!(rej_err, ArgoError::TransferRejected(_)));

    let hist = b.list_transfers(10).unwrap();
    assert!(hist.iter().any(|r| r.status == TransferStatus::Rejected));

    // Unpair revokes future transfers
    b.unpair_peer(&a_id).unwrap();
    let unpair_err = a
        .send_paths(&b_id, vec![root_src])
        .await
        .unwrap_err();
    assert!(matches!(unpair_err, ArgoError::Protocol(_)));

    a.shutdown();
    b.shutdown();
}

#[tokio::test]
async fn e2e_resume_from_partial_file() {
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();

    let a = ArgoEngine::start(test_config(dir_a.path(), "SenderA"))
        .await
        .unwrap();
    let b = ArgoEngine::start(test_config(dir_b.path(), "ReceiverB"))
        .await
        .unwrap();

    pair_engines(&a, &b).await;
    let a_id = a.local_info().unwrap().device_id;
    let b_id = b.local_info().unwrap().device_id;
    let b_port = b.local_info().unwrap().port;
    b.set_peer_policy(&a_id, IncomingPolicy::AutoAccept, None, ConflictPolicy::Overwrite)
        .unwrap();

    let payload: Vec<u8> = (0..500_000).map(|i| (i % 239) as u8).collect();
    let src_file = dir_a.path().join("big.bin");
    std::fs::write(&src_file, &payload).unwrap();

    // Seed first 200_000 bytes as .argo-part on receiver
    let dest_dir = dir_b.path().join("downloads").join("SenderA");
    std::fs::create_dir_all(&dest_dir).unwrap();
    std::fs::write(dest_dir.join("big.bin.argo-part"), &payload[..200_000]).unwrap();

    a.add_peer_by_ip("127.0.0.1", b_port).await.unwrap();
    a.send_paths(&b_id, vec![src_file]).await.unwrap();

    let final_path: PathBuf = dest_dir.join("big.bin");
    assert_eq!(std::fs::read(&final_path).unwrap(), payload);
    assert!(!dest_dir.join("big.bin.argo-part").exists());

    a.shutdown();
    b.shutdown();
}

#[tokio::test]
async fn e2e_dual_pane_browse_and_bidirectional_transfer() {
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();

    let a = ArgoEngine::start(test_config(dir_a.path(), "ClientA"))
        .await
        .unwrap();
    let b = ArgoEngine::start(test_config(dir_b.path(), "HostB"))
        .await
        .unwrap();

    pair_engines(&a, &b).await;
    let a_id = a.local_info().unwrap().device_id;
    let b_id = b.local_info().unwrap().device_id;
    let b_port = b.local_info().unwrap().port;
    a.add_peer_by_ip("127.0.0.1", b_port).await.unwrap();

    // 1. Block policy rejects browse
    b.set_peer_policy(&a_id, IncomingPolicy::Block, None, ConflictPolicy::AutoRename)
        .unwrap();
    let block_err = a.open_browse_session(&b_id).await.unwrap_err();
    assert!(matches!(block_err, ArgoError::TransferRejected(_)));

    // 2. Ask policy emits IncomingBrowseRequest and waits for host approval
    b.set_peer_policy(&a_id, IncomingPolicy::Ask, None, ConflictPolicy::AutoRename)
        .unwrap();
    let mut b_ev = b.subscribe_events();
    let a_c = a.clone();
    let b_id_c = b_id.clone();
    let open_task = tokio::spawn(async move { a_c.open_browse_session(&b_id_c).await });

    let req_sid = loop {
        let ev = timeout(Duration::from_secs(5), b_ev.recv())
            .await
            .unwrap()
            .unwrap();
        if let ArgoEvent::IncomingBrowseRequest { session_id, .. } = ev {
            break session_id;
        }
    };
    b.respond_browse_request(&req_sid, true).unwrap();
    let sess = open_task.await.unwrap().unwrap();
    assert_eq!(b.list_active_host_browse_sessions().len(), 1);
    assert_eq!(b.list_active_host_browse_sessions()[0].session_id, sess.session_id);

    // 3. Roots, list, mkdir, rename, delete, root protection
    let roots = a.remote_browse_roots(&b_id).await.unwrap();
    assert!(!roots.drives.is_empty());

    let remote_root = dir_b.path().join("browse_sandbox");
    std::fs::create_dir_all(&remote_root).unwrap();
    let created = a
        .remote_mkdir(&b_id, &remote_root.to_string_lossy(), "Alpha")
        .await
        .unwrap();
    assert!(created.is_dir);

    let renamed = a
        .remote_rename(&b_id, &created.path, "Beta")
        .await
        .unwrap();
    assert!(remote_root.join("Beta").is_dir());

    let listed = a
        .remote_browse_list(&b_id, &remote_root.to_string_lossy())
        .await
        .unwrap();
    assert!(listed.entries.iter().any(|e| e.name == "Beta" && e.is_dir));

    // Root deletion must fail
    #[cfg(windows)]
    let root_del = a.remote_delete(&b_id, vec!["C:\\".into()]).await;
    #[cfg(not(windows))]
    let root_del = a.remote_delete(&b_id, vec!["/".into()]).await;
    assert!(root_del.is_err());

    // 4. Upload local folder -> remote Beta folder
    let local_up = dir_a.path().join("UploadPkg");
    std::fs::create_dir_all(local_up.join("Sub")).unwrap();
    std::fs::create_dir_all(local_up.join("EmptyUp")).unwrap();
    std::fs::write(local_up.join("Sub").join("up.txt"), b"from client A").unwrap();

    a.browse_upload(&b_id, renamed.path.clone(), vec![local_up])
        .await
        .unwrap();

    let remote_uploaded = remote_root.join("Beta").join("UploadPkg");
    assert_eq!(
        std::fs::read(remote_uploaded.join("Sub").join("up.txt")).unwrap(),
        b"from client A"
    );
    assert!(remote_uploaded.join("EmptyUp").is_dir());

    // 5. Download remote folder -> local downloads folder
    let remote_dl_src = remote_root.join("RemotePkg");
    std::fs::create_dir_all(remote_dl_src.join("Deep")).unwrap();
    std::fs::create_dir_all(remote_dl_src.join("EmptyDown")).unwrap();
    let remote_file = remote_dl_src.join("Deep").join("down.bin");
    let dl_bytes: Vec<u8> = (0..120_000).map(|i| (i % 199) as u8).collect();
    std::fs::write(&remote_file, &dl_bytes).unwrap();
    filetime::set_file_mtime(
        &remote_file,
        filetime::FileTime::from_unix_time(1710000000, 0),
    )
    .unwrap();

    let local_dl_dest = dir_a.path().join("local_recv");
    a.browse_download(
        &b_id,
        vec![remote_dl_src.to_string_lossy().to_string()],
        local_dl_dest.clone(),
    )
    .await
    .unwrap();

    let got_dl_file = local_dl_dest.join("RemotePkg").join("Deep").join("down.bin");
    assert_eq!(std::fs::read(&got_dl_file).unwrap(), dl_bytes);
    assert!(local_dl_dest.join("RemotePkg").join("EmptyDown").is_dir());
    let got_mtime =
        filetime::FileTime::from_last_modification_time(&std::fs::metadata(&got_dl_file).unwrap());
    assert_eq!(got_mtime.unix_seconds(), 1710000000);

    // 6. Remote delete item
    a.remote_delete(&b_id, vec![renamed.path]).await.unwrap();
    assert!(!remote_root.join("Beta").exists());

    // 7. Host disconnects active session -> subsequent browse calls fail
    b.disconnect_host_browse_session(&sess.session_id).unwrap();
    assert!(b.list_active_host_browse_sessions().is_empty());
    let after_close = a
        .remote_browse_list(&b_id, &remote_root.to_string_lossy())
        .await;
    assert!(after_close.is_err());

    // 8. AutoAccept policy opens browse immediately without prompt
    b.set_peer_policy(
        &a_id,
        IncomingPolicy::AutoAccept,
        None,
        ConflictPolicy::AutoRename,
    )
    .unwrap();
    let auto_sess = a.open_browse_session(&b_id).await.unwrap();
    assert_eq!(auto_sess.status, argo_core::BrowseSessionStatus::Active);
    a.close_browse_session(&b_id).await.unwrap();

    a.shutdown();
    b.shutdown();
}

#[tokio::test]
async fn stale_receive_transfer_swept_and_marked_failed() {
    use argo_core::db::StateStore;
    use argo_core::storage::LocalFsStorage;
    use argo_core::transfer::ReceiveManager;
    use argo_core::{AppSettings, DeviceOs, EntryType, ManifestEntry, TransferManifest};
    use tokio::sync::broadcast;

    let dir = tempdir().unwrap();
    let settings = AppSettings {
        device_name: "Host".into(),
        default_download_dir: dir.path().to_string_lossy().to_string(),
        default_conflict_policy: ConflictPolicy::AutoRename,
        listen_port: 0,
        launch_at_login: false,
        clipboard_sync_enabled: true,
    };
    let db = StateStore::open(dir.path().join("argo.db"), &settings).unwrap();
    db.upsert_paired_peer(
        "PEER1",
        "Sender",
        DeviceOs::Windows,
        &[1u8; 32],
        &[2u8; 32],
        "fp",
        None,
        None,
    )
    .unwrap();
    db.update_peer_policy("PEER1", IncomingPolicy::AutoAccept, None, ConflictPolicy::AutoRename)
        .unwrap();
    let peer = db.get_peer("PEER1").unwrap().unwrap();

    let (tx, mut rx) = broadcast::channel(16);
    let mgr = ReceiveManager::new(db.clone(), LocalFsStorage::new(), tx);

    let offer = mgr
        .handle_offer(
            &peer,
            TransferManifest {
                transfer_id: "stale-t1".into(),
                root: "Folder".into(),
                total_bytes: 100,
                entries: vec![ManifestEntry {
                    id: 1,
                    path: "Folder/a.bin".into(),
                    entry_type: EntryType::File,
                    size: Some(100),
                    mtime: None,
                    blake3: None,
                }],
            },
        )
        .await
        .unwrap();
    assert_eq!(offer.status, TransferStatus::Accepted);

    tokio::time::sleep(Duration::from_millis(30)).await;
    mgr.sweep_stale_transfers(Duration::from_millis(10));

    let ev = timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        ev,
        ArgoEvent::TransferFailed { transfer_id, .. } if transfer_id == "stale-t1"
    ));

    let hist = db.list_transfers(10).unwrap();
    assert_eq!(hist[0].status, TransferStatus::Failed);
}

#[tokio::test]
async fn e2e_clipboard_sync_and_dedupe_and_policies() {
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();

    let a = ArgoEngine::start(test_config(dir_a.path(), "ClipA"))
        .await
        .unwrap();
    let b = ArgoEngine::start(test_config(dir_b.path(), "ClipB"))
        .await
        .unwrap();

    let a_info = a.local_info().unwrap();
    let b_info = b.local_info().unwrap();

    pair_engines(&a, &b).await;
    a.add_peer_by_ip("127.0.0.1", b_info.port).await.unwrap();
    b.add_peer_by_ip("127.0.0.1", a_info.port).await.unwrap();

    let mut b_events = b.subscribe_events();

    // 1. Auto-push from A -> B receives event and stores history
    let res = a
        .push_clipboard("hello from A".into(), None, true)
        .await
        .unwrap();
    assert_eq!(res.delivered_to, vec!["ClipB".to_string()]);
    assert!(res.failed_peers.is_empty());

    let got_item = loop {
        let ev = timeout(Duration::from_secs(5), b_events.recv())
            .await
            .expect("timeout waiting for ClipboardReceived")
            .unwrap();
        if let ArgoEvent::ClipboardReceived { item } = ev {
            break item;
        }
    };
    assert_eq!(got_item.text, "hello from A");
    assert_eq!(got_item.peer_id, a_info.device_id);
    assert_eq!(got_item.content_hash.len(), 64);

    let b_hist = b.list_clipboard_history(10).unwrap();
    assert_eq!(b_hist.len(), 1);
    assert_eq!(b_hist[0].text, "hello from A");

    // 2. Duplicate auto-push from A is suppressed (anti-loop)
    let dup_a = a
        .push_clipboard("hello from A".into(), None, true)
        .await
        .unwrap();
    assert!(dup_a.delivered_to.is_empty());
    assert!(dup_a.item.is_none());

    // 3. Bounce auto-push from B with same content is suppressed (anti-loop)
    let dup_b = b
        .push_clipboard("hello from A".into(), None, true)
        .await
        .unwrap();
    assert!(dup_b.delivered_to.is_empty());
    assert!(dup_b.item.is_none());

    // 4. Manual re-push (auto = false) succeeds
    let manual = a
        .push_clipboard("hello from A".into(), None, false)
        .await
        .unwrap();
    assert_eq!(manual.delivered_to, vec!["ClipB".to_string()]);

    // 5. Per-peer toggle disables incoming clipboard on B
    let updated_peer = b.set_peer_clipboard_sync(&a_info.device_id, false).unwrap();
    assert!(!updated_peer.clipboard_sync);

    let rejected_peer = a
        .push_clipboard("blocked by peer toggle".into(), Some(b_info.device_id.clone()), false)
        .await
        .unwrap();
    assert!(rejected_peer.delivered_to.is_empty());
    assert_eq!(rejected_peer.failed_peers.len(), 1);

    // 6. Re-enable peer toggle, disable global setting on B
    b.set_peer_clipboard_sync(&a_info.device_id, true).unwrap();
    let s = b.set_clipboard_sync_enabled(false).unwrap();
    assert!(!s.clipboard_sync_enabled);

    let rejected_global = a
        .push_clipboard("blocked by global toggle".into(), Some(b_info.device_id.clone()), false)
        .await
        .unwrap();
    assert!(rejected_global.delivered_to.is_empty());
    assert_eq!(rejected_global.failed_peers.len(), 1);

    // 7. Re-enable global toggle, push succeeds again
    b.set_clipboard_sync_enabled(true).unwrap();
    let ok_again = a
        .push_clipboard("second clip".into(), None, true)
        .await
        .unwrap();
    assert_eq!(ok_again.delivered_to, vec!["ClipB".to_string()]);

    // 8. Delete & clear history
    let b_hist_2 = b.list_clipboard_history(10).unwrap();
    assert_eq!(b_hist_2.len(), 2);
    b.delete_clipboard_item(&b_hist_2[0].id).unwrap();
    assert_eq!(b.list_clipboard_history(10).unwrap().len(), 1);
    b.clear_clipboard_history().unwrap();
    assert!(b.list_clipboard_history(10).unwrap().is_empty());

    a.shutdown();
    b.shutdown();
}
