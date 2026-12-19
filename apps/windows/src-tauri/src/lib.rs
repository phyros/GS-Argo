mod clipboard;

use argo_core::{
    ActiveHostBrowseSession, AppSettings, ArgoConfig, ArgoEngine, ArgoEvent, BrowseListResponse,
    BrowseRootsResponse, BrowseSessionResponse, ClipboardItem, ClipboardSyncResult, ConflictPolicy,
    FsEntry, IncomingPolicy, LocalDeviceInfo, PairingStartResult, PeerView, TransferRecord,
};
use clipboard::SystemClipboard;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

struct AppState {
    engine: Arc<ArgoEngine>,
    clipboard: Arc<SystemClipboard>,
}

fn err_str<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[tauri::command]
fn get_local_info(state: State<'_, AppState>) -> Result<LocalDeviceInfo, String> {
    state.engine.local_info().map_err(err_str)
}

#[tauri::command]
fn list_peers(state: State<'_, AppState>) -> Vec<PeerView> {
    state.engine.list_peers()
}

#[tauri::command]
async fn add_peer_by_ip(
    state: State<'_, AppState>,
    host: String,
    port: u16,
) -> Result<PeerView, String> {
    state
        .engine
        .add_peer_by_ip(&host, port)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn start_pairing(
    state: State<'_, AppState>,
    device_id: String,
) -> Result<PairingStartResult, String> {
    state
        .engine
        .start_pairing_peer(&device_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn submit_pairing_pin(
    state: State<'_, AppState>,
    session_id: String,
    pin: String,
) -> Result<PeerView, String> {
    state
        .engine
        .submit_pairing_pin(&session_id, &pin)
        .await
        .map_err(err_str)
}

#[tauri::command]
fn unpair_peer(state: State<'_, AppState>, device_id: String) -> Result<(), String> {
    state.engine.unpair_peer(&device_id).map_err(err_str)
}

#[tauri::command]
fn set_peer_policy(
    state: State<'_, AppState>,
    device_id: String,
    incoming_policy: IncomingPolicy,
    destination_dir: Option<String>,
    conflict_policy: ConflictPolicy,
) -> Result<PeerView, String> {
    state
        .engine
        .set_peer_policy(&device_id, incoming_policy, destination_dir, conflict_policy)
        .map_err(err_str)
}

#[tauri::command]
async fn send_paths(
    state: State<'_, AppState>,
    peer_id: String,
    paths: Vec<String>,
) -> Result<String, String> {
    let pb: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    state.engine.send_paths(&peer_id, pb).await.map_err(err_str)
}

#[tauri::command]
async fn respond_incoming_transfer(
    state: State<'_, AppState>,
    transfer_id: String,
    accept: bool,
    destination_override: Option<String>,
) -> Result<(), String> {
    state
        .engine
        .respond_incoming_transfer(
            &transfer_id,
            accept,
            destination_override.map(PathBuf::from),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn cancel_transfer(
    state: State<'_, AppState>,
    transfer_id: String,
) -> Result<(), String> {
    state
        .engine
        .cancel_transfer(&transfer_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
fn list_transfers(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<TransferRecord>, String> {
    state
        .engine
        .list_transfers(limit.unwrap_or(50))
        .map_err(err_str)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.engine.get_settings().map_err(err_str)
}

#[tauri::command]
fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state.engine.update_settings(settings).map_err(err_str)
}

#[tauri::command]
fn open_folder(app: AppHandle, path: String) -> Result<(), String> {
    app.opener().open_path(path, None::<&str>).map_err(err_str)
}

#[tauri::command]
fn local_browse_roots(state: State<'_, AppState>) -> BrowseRootsResponse {
    state.engine.local_browse_roots()
}

#[tauri::command]
async fn local_browse_list(
    state: State<'_, AppState>,
    path: String,
) -> Result<BrowseListResponse, String> {
    state.engine.local_browse_list(path).await.map_err(err_str)
}

#[tauri::command]
async fn local_mkdir(
    state: State<'_, AppState>,
    parent_path: String,
    name: String,
) -> Result<FsEntry, String> {
    state
        .engine
        .local_mkdir(parent_path, name)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn local_rename(
    state: State<'_, AppState>,
    path: String,
    new_name: String,
) -> Result<FsEntry, String> {
    state
        .engine
        .local_rename(path, new_name)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn local_delete(state: State<'_, AppState>, paths: Vec<String>) -> Result<(), String> {
    state.engine.local_delete(paths).await.map_err(err_str)
}

#[tauri::command]
async fn open_browse_session(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<BrowseSessionResponse, String> {
    state
        .engine
        .open_browse_session(&peer_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn close_browse_session(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<(), String> {
    state
        .engine
        .close_browse_session(&peer_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
fn respond_browse_request(
    state: State<'_, AppState>,
    session_id: String,
    allow: bool,
) -> Result<(), String> {
    state
        .engine
        .respond_browse_request(&session_id, allow)
        .map_err(err_str)
}

#[tauri::command]
fn disconnect_host_browse_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), String> {
    state
        .engine
        .disconnect_host_browse_session(&session_id)
        .map_err(err_str)
}

#[tauri::command]
fn list_active_host_browse_sessions(
    state: State<'_, AppState>,
) -> Vec<ActiveHostBrowseSession> {
    state.engine.list_active_host_browse_sessions()
}

#[tauri::command]
async fn remote_browse_roots(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<BrowseRootsResponse, String> {
    state
        .engine
        .remote_browse_roots(&peer_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn remote_browse_list(
    state: State<'_, AppState>,
    peer_id: String,
    path: String,
) -> Result<BrowseListResponse, String> {
    state
        .engine
        .remote_browse_list(&peer_id, &path)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn remote_mkdir(
    state: State<'_, AppState>,
    peer_id: String,
    parent_path: String,
    name: String,
) -> Result<FsEntry, String> {
    state
        .engine
        .remote_mkdir(&peer_id, &parent_path, &name)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn remote_rename(
    state: State<'_, AppState>,
    peer_id: String,
    path: String,
    new_name: String,
) -> Result<FsEntry, String> {
    state
        .engine
        .remote_rename(&peer_id, &path, &new_name)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn remote_delete(
    state: State<'_, AppState>,
    peer_id: String,
    paths: Vec<String>,
) -> Result<(), String> {
    state
        .engine
        .remote_delete(&peer_id, paths)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn browse_upload(
    state: State<'_, AppState>,
    peer_id: String,
    remote_dest_dir: String,
    local_paths: Vec<String>,
) -> Result<String, String> {
    let pb: Vec<PathBuf> = local_paths.into_iter().map(PathBuf::from).collect();
    state
        .engine
        .browse_upload(&peer_id, remote_dest_dir, pb)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn browse_download(
    state: State<'_, AppState>,
    peer_id: String,
    remote_paths: Vec<String>,
    local_dest_dir: String,
) -> Result<String, String> {
    state
        .engine
        .browse_download(&peer_id, remote_paths, PathBuf::from(local_dest_dir))
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn push_clipboard(
    state: State<'_, AppState>,
    text: String,
    target_peer_id: Option<String>,
) -> Result<ClipboardSyncResult, String> {
    state
        .engine
        .push_clipboard(text, target_peer_id, false)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn send_current_clipboard(
    state: State<'_, AppState>,
    target_peer_id: Option<String>,
) -> Result<ClipboardSyncResult, String> {
    let cb = state.clipboard.clone();
    let text = tokio::task::spawn_blocking(move || cb.read_text(false))
        .await
        .map_err(err_str)??
        .ok_or_else(|| "Clipboard does not contain text".to_string())?;
    state
        .engine
        .push_clipboard(text, target_peer_id, false)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn read_local_clipboard(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let cb = state.clipboard.clone();
    tokio::task::spawn_blocking(move || cb.read_text(false))
        .await
        .map_err(err_str)?
}

#[tauri::command]
async fn write_local_clipboard(state: State<'_, AppState>, text: String) -> Result<(), String> {
    state.engine.mark_local_clipboard_hash(&text);
    let cb = state.clipboard.clone();
    tokio::task::spawn_blocking(move || cb.write_text(&text))
        .await
        .map_err(err_str)?
}

#[tauri::command]
fn list_clipboard_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<ClipboardItem>, String> {
    state
        .engine
        .list_clipboard_history(limit.unwrap_or(50))
        .map_err(err_str)
}

#[tauri::command]
fn delete_clipboard_item(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.engine.delete_clipboard_item(&id).map_err(err_str)
}

#[tauri::command]
fn clear_clipboard_history(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.clear_clipboard_history().map_err(err_str)
}

#[tauri::command]
fn set_clipboard_sync_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppSettings, String> {
    state
        .engine
        .set_clipboard_sync_enabled(enabled)
        .map_err(err_str)
}

#[tauri::command]
fn set_peer_clipboard_sync(
    state: State<'_, AppState>,
    device_id: String,
    enabled: bool,
) -> Result<PeerView, String> {
    state
        .engine
        .set_peer_clipboard_sync(&device_id, enabled)
        .map_err(err_str)
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "argo_core=info,mdns_sd=off,warn".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let cfg = ArgoConfig::with_defaults();
            let engine = tauri::async_runtime::block_on(ArgoEngine::start(cfg))
                .expect("failed to start ArgoEngine");

            let clipboard = SystemClipboard::new();
            clipboard.clone().spawn_watcher(engine.clone());

            app.manage(AppState {
                engine: engine.clone(),
                clipboard: clipboard.clone(),
            });

            // Forward engine events to webview + system notifications
            let mut rx = engine.subscribe_events();
            let app_handle = app.handle().clone();
            let clipboard_for_events = clipboard.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let ev = match rx.recv().await {
                        Ok(ev) => ev,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!("Event bridge lagged, skipped {skipped} events");
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    };
                    if let ArgoEvent::ClipboardReceived { ref item } = ev {
                        let cb = clipboard_for_events.clone();
                        let text = item.text.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Err(e) = cb.write_text(&text) {
                                tracing::warn!("Failed to write synced clipboard text: {e}");
                            }
                        })
                        .await;
                    }
                    let _ = app_handle.emit("argo://event", &ev);

                    let should_notify = app_handle
                        .get_webview_window("main")
                        .and_then(|w| w.is_focused().ok())
                        .map(|focused| !focused)
                        .unwrap_or(true);

                    if should_notify {
                        match &ev {
                            ArgoEvent::IncomingTransferRequest {
                                peer_name,
                                root_name,
                                file_count,
                                ..
                            } => {
                                let _ = app_handle
                                    .notification()
                                    .builder()
                                    .title("Incoming Argo transfer")
                                    .body(format!(
                                        "{peer_name} wants to send {root_name} ({file_count} files)"
                                    ))
                                    .show();
                                show_main_window(&app_handle);
                            }
                            ArgoEvent::PairingPinRequired { peer_name, pin, .. } => {
                                let _ = app_handle
                                    .notification()
                                    .builder()
                                    .title("Argo pairing request")
                                    .body(format!("{peer_name} pairing PIN: {pin}"))
                                    .show();
                                show_main_window(&app_handle);
                            }
                            ArgoEvent::IncomingBrowseRequest { peer_name, .. } => {
                                let _ = app_handle
                                    .notification()
                                    .builder()
                                    .title("File Manager access request")
                                    .body(format!("{peer_name} wants to browse your files"))
                                    .show();
                                show_main_window(&app_handle);
                            }
                            _ => {}
                        }
                    }
                }
            });

            // System tray
            let open_item = MenuItem::with_id(app, "open", "Open Argo", true, None::<&str>)?;
            let send_clip_item = MenuItem::with_id(
                app,
                "send_clipboard",
                "Send Clipboard to Devices",
                true,
                None::<&str>,
            )?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &send_clip_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Argo File Transfer")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_main_window(app),
                    "send_clipboard" => {
                        if let Some(st) = app.try_state::<AppState>() {
                            let engine = st.engine.clone();
                            let cb = st.clipboard.clone();
                            tauri::async_runtime::spawn(async move {
                                let text = tokio::task::spawn_blocking(move || cb.read_text(false))
                                    .await
                                    .ok()
                                    .and_then(|r| r.ok())
                                    .flatten();
                                if let Some(t) = text {
                                    let _ = engine.push_clipboard(t, None, false).await;
                                }
                            });
                        }
                    }
                    "quit" => {
                        if let Some(st) = app.try_state::<AppState>() {
                            st.engine.shutdown();
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::DoubleClick { .. } = event {
                        show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_local_info,
            list_peers,
            add_peer_by_ip,
            start_pairing,
            submit_pairing_pin,
            unpair_peer,
            set_peer_policy,
            send_paths,
            respond_incoming_transfer,
            cancel_transfer,
            list_transfers,
            get_settings,
            update_settings,
            open_folder,
            local_browse_roots,
            local_browse_list,
            local_mkdir,
            local_rename,
            local_delete,
            open_browse_session,
            close_browse_session,
            respond_browse_request,
            disconnect_host_browse_session,
            list_active_host_browse_sessions,
            remote_browse_roots,
            remote_browse_list,
            remote_mkdir,
            remote_rename,
            remote_delete,
            browse_upload,
            browse_download,
            push_clipboard,
            send_current_clipboard,
            read_local_clipboard,
            write_local_clipboard,
            list_clipboard_history,
            delete_clipboard_item,
            clear_clipboard_history,
            set_clipboard_sync_enabled,
            set_peer_clipboard_sync,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Argo Tauri application");
}
