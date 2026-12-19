import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ActiveHostBrowseSession,
  AppSettings,
  ArgoEvent,
  BrowseListResponse,
  BrowseRootsResponse,
  BrowseSessionResponse,
  ClipboardItem,
  ClipboardSyncResult,
  ConflictPolicy,
  FsEntry,
  IncomingPolicy,
  LocalDeviceInfo,
  PairingStartResult,
  PeerView,
  TransferRecord,
} from "../types/argo";

export const isTauri = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function getLocalInfo(): Promise<LocalDeviceInfo> {
  return invoke("get_local_info");
}

export async function listPeers(): Promise<PeerView[]> {
  return invoke("list_peers");
}

export async function addPeerByIp(host: string, port: number): Promise<PeerView> {
  return invoke("add_peer_by_ip", { host, port });
}

export async function startPairing(deviceId: string): Promise<PairingStartResult> {
  return invoke("start_pairing", { deviceId });
}

export async function submitPairingPin(sessionId: string, pin: string): Promise<PeerView> {
  return invoke("submit_pairing_pin", { sessionId, pin });
}

export async function unpairPeer(deviceId: string): Promise<void> {
  return invoke("unpair_peer", { deviceId });
}

export async function setPeerPolicy(
  deviceId: string,
  incomingPolicy: IncomingPolicy,
  destinationDir: string | null,
  conflictPolicy: ConflictPolicy
): Promise<PeerView> {
  return invoke("set_peer_policy", {
    deviceId,
    incomingPolicy,
    destinationDir,
    conflictPolicy,
  });
}

export async function sendPaths(peerId: string, paths: string[]): Promise<string> {
  return invoke("send_paths", { peerId, paths });
}

export async function respondIncomingTransfer(
  transferId: string,
  accept: boolean,
  destinationOverride: string | null
): Promise<void> {
  return invoke("respond_incoming_transfer", {
    transferId,
    accept,
    destinationOverride,
  });
}

export async function cancelTransfer(transferId: string): Promise<void> {
  return invoke("cancel_transfer", { transferId });
}

export async function listTransfers(limit = 50): Promise<TransferRecord[]> {
  return invoke("list_transfers", { limit });
}

export async function getSettings(): Promise<AppSettings> {
  return invoke("get_settings");
}

export async function updateSettings(settings: AppSettings): Promise<AppSettings> {
  return invoke("update_settings", { settings });
}

export async function openFolder(path: string): Promise<void> {
  return invoke("open_folder", { path });
}

export async function localBrowseRoots(): Promise<BrowseRootsResponse> {
  return invoke("local_browse_roots");
}

export async function localBrowseList(path: string): Promise<BrowseListResponse> {
  return invoke("local_browse_list", { path });
}

export async function localMkdir(
  parentPath: string,
  name: string
): Promise<FsEntry> {
  return invoke("local_mkdir", { parentPath, name });
}

export async function localRename(
  path: string,
  newName: string
): Promise<FsEntry> {
  return invoke("local_rename", { path, newName });
}

export async function localDelete(paths: string[]): Promise<void> {
  return invoke("local_delete", { paths });
}

export async function openBrowseSession(
  peerId: string
): Promise<BrowseSessionResponse> {
  return invoke("open_browse_session", { peerId });
}

export async function closeBrowseSession(peerId: string): Promise<void> {
  return invoke("close_browse_session", { peerId });
}

export async function respondBrowseRequest(
  sessionId: string,
  allow: boolean
): Promise<void> {
  return invoke("respond_browse_request", { sessionId, allow });
}

export async function disconnectHostBrowseSession(
  sessionId: string
): Promise<void> {
  return invoke("disconnect_host_browse_session", { sessionId });
}

export async function listActiveHostBrowseSessions(): Promise<
  ActiveHostBrowseSession[]
> {
  return invoke("list_active_host_browse_sessions");
}

export async function remoteBrowseRoots(
  peerId: string
): Promise<BrowseRootsResponse> {
  return invoke("remote_browse_roots", { peerId });
}

export async function remoteBrowseList(
  peerId: string,
  path: string
): Promise<BrowseListResponse> {
  return invoke("remote_browse_list", { peerId, path });
}

export async function remoteMkdir(
  peerId: string,
  parentPath: string,
  name: string
): Promise<FsEntry> {
  return invoke("remote_mkdir", { peerId, parentPath, name });
}

export async function remoteRename(
  peerId: string,
  path: string,
  newName: string
): Promise<FsEntry> {
  return invoke("remote_rename", { peerId, path, newName });
}

export async function remoteDelete(
  peerId: string,
  paths: string[]
): Promise<void> {
  return invoke("remote_delete", { peerId, paths });
}

export async function browseUpload(
  peerId: string,
  remoteDestDir: string,
  localPaths: string[]
): Promise<string> {
  return invoke("browse_upload", { peerId, remoteDestDir, localPaths });
}

export async function browseDownload(
  peerId: string,
  remotePaths: string[],
  localDestDir: string
): Promise<string> {
  return invoke("browse_download", { peerId, remotePaths, localDestDir });
}

export async function pushClipboard(
  text: string,
  targetPeerId: string | null
): Promise<ClipboardSyncResult> {
  return invoke("push_clipboard", { text, targetPeerId });
}

export async function sendCurrentClipboard(
  targetPeerId: string | null
): Promise<ClipboardSyncResult> {
  return invoke("send_current_clipboard", { targetPeerId });
}

export async function readLocalClipboard(): Promise<string | null> {
  return invoke("read_local_clipboard");
}

export async function writeLocalClipboard(text: string): Promise<void> {
  return invoke("write_local_clipboard", { text });
}

export async function listClipboardHistory(limit = 50): Promise<ClipboardItem[]> {
  return invoke("list_clipboard_history", { limit });
}

export async function deleteClipboardItem(id: string): Promise<void> {
  return invoke("delete_clipboard_item", { id });
}

export async function clearClipboardHistory(): Promise<void> {
  return invoke("clear_clipboard_history");
}

export async function setClipboardSyncEnabled(enabled: boolean): Promise<AppSettings> {
  return invoke("set_clipboard_sync_enabled", { enabled });
}

export async function setPeerClipboardSync(
  deviceId: string,
  enabled: boolean
): Promise<PeerView> {
  return invoke("set_peer_clipboard_sync", { deviceId, enabled });
}

export async function subscribeArgoEvents(
  handler: (event: ArgoEvent) => void
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<ArgoEvent>("argo://event", (ev) => handler(ev.payload));
}

export function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 10 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}
