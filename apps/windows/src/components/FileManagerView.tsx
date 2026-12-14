import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Plug, Unplug } from "lucide-react";
import {
  browseDownload,
  browseUpload,
  closeBrowseSession,
  isTauri,
  localBrowseList,
  localBrowseRoots,
  localDelete,
  localMkdir,
  localRename,
  openBrowseSession,
  remoteBrowseList,
  remoteBrowseRoots,
  remoteDelete,
  remoteMkdir,
  remoteRename,
} from "../lib/tauri";
import type {
  BrowseRootsResponse,
  FsEntry,
  PeerView,
} from "../types/argo";
import { FilePane, type PaneSide } from "./FilePane";
import { ModalDialog } from "./ModalDialog";

interface FileManagerViewProps {
  peers: PeerView[];
  connectedPeerId: string | null;
  connectingPeerId: string | null;
  refreshSignal: number;
  onSessionConnected: (peerId: string) => void;
  onSessionDisconnected: (peerId: string) => void;
  onConnectingChange: (peerId: string | null) => void;
  onNotify: (kind: "success" | "error" | "info", message: string) => void;
}

type PromptAction =
  | { kind: "mkdir"; side: PaneSide; parentPath: string }
  | { kind: "rename"; side: PaneSide; entry: FsEntry }
  | { kind: "delete"; side: PaneSide; entries: FsEntry[] };

export function FileManagerView({
  peers,
  connectedPeerId,
  connectingPeerId,
  refreshSignal,
  onSessionConnected,
  onSessionDisconnected,
  onConnectingChange,
  onNotify,
}: FileManagerViewProps) {
  const pairedOnlinePeers = useMemo(
    () => peers.filter((p) => p.paired && p.online),
    [peers]
  );

  const [selectedPeerId, setSelectedPeerId] = useState<string>(
    connectedPeerId ?? pairedOnlinePeers[0]?.deviceId ?? ""
  );

  // Local pane state
  const [localRoots, setLocalRoots] = useState<BrowseRootsResponse | null>(null);
  const [localPath, setLocalPath] = useState("");
  const [localParent, setLocalParent] = useState<string | null>(null);
  const [localEntries, setLocalEntries] = useState<FsEntry[]>([]);
  const [localSelected, setLocalSelected] = useState<string[]>([]);
  const [localLoading, setLocalLoading] = useState(false);

  // Remote pane state
  const [remoteRoots, setRemoteRoots] = useState<BrowseRootsResponse | null>(null);
  const [remotePath, setRemotePath] = useState("");
  const [remoteParent, setRemoteParent] = useState<string | null>(null);
  const [remoteEntries, setRemoteEntries] = useState<FsEntry[]>([]);
  const [remoteSelected, setRemoteSelected] = useState<string[]>([]);
  const [remoteLoading, setRemoteLoading] = useState(false);

  // Explorer drag-and-drop onto Remote pane
  const [explorerOverRemote, setExplorerOverRemote] = useState(false);
  const lastExplorerDropRef = useRef<{ key: string; at: number } | null>(null);

  // Action modal state
  const [prompt, setPrompt] = useState<PromptAction | null>(null);
  const [nameInput, setNameInput] = useState("");
  const [promptBusy, setPromptBusy] = useState(false);

  useEffect(() => {
    if (connectedPeerId) {
      setSelectedPeerId(connectedPeerId);
    } else if (!selectedPeerId && pairedOnlinePeers.length > 0) {
      setSelectedPeerId(pairedOnlinePeers[0].deviceId);
    }
  }, [connectedPeerId, pairedOnlinePeers, selectedPeerId]);

  const loadLocal = useCallback(
    async (path: string) => {
      if (!isTauri()) return;
      setLocalLoading(true);
      try {
        const res = await localBrowseList(path);
        setLocalPath(res.path);
        setLocalParent(res.parentPath ?? null);
        setLocalEntries(res.entries);
        setLocalSelected([]);
      } catch (err) {
        onNotify("error", `Local browse failed: ${String(err)}`);
      } finally {
        setLocalLoading(false);
      }
    },
    [onNotify]
  );

  const loadRemote = useCallback(
    async (peerId: string, path: string) => {
      if (!isTauri()) return;
      setRemoteLoading(true);
      try {
        const res = await remoteBrowseList(peerId, path);
        setRemotePath(res.path);
        setRemoteParent(res.parentPath ?? null);
        setRemoteEntries(res.entries);
        setRemoteSelected([]);
      } catch (err) {
        onNotify("error", `Remote browse failed: ${String(err)}`);
      } finally {
        setRemoteLoading(false);
      }
    },
    [onNotify]
  );

  // Initialize local roots + starting folder (User Home or Drives)
  useEffect(() => {
    if (!isTauri()) return;
    localBrowseRoots()
      .then((roots) => {
        setLocalRoots(roots);
        const start =
          roots.shortcuts.find((s) => s.label === "Home")?.path ??
          roots.drives[0]?.path ??
          "";
        return loadLocal(start);
      })
      .catch((err) => onNotify("error", `Failed to load local drives: ${String(err)}`));
  }, [loadLocal, onNotify]);

  // Load remote roots & initial folder whenever connectedPeerId becomes active
  useEffect(() => {
    if (!connectedPeerId || !isTauri()) {
      setRemoteRoots(null);
      setRemotePath("");
      setRemoteParent(null);
      setRemoteEntries([]);
      setRemoteSelected([]);
      return;
    }
    remoteBrowseRoots(connectedPeerId)
      .then((roots) => {
        setRemoteRoots(roots);
        const start =
          roots.shortcuts.find((s) => s.label === "Home")?.path ??
          roots.drives[0]?.path ??
          "";
        return loadRemote(connectedPeerId, start);
      })
      .catch((err) => onNotify("error", `Failed to load remote drives: ${String(err)}`));
  }, [connectedPeerId, loadRemote, onNotify]);

  // Refresh both panes when a transfer completes
  useEffect(() => {
    if (refreshSignal === 0) return;
    loadLocal(localPath);
    if (connectedPeerId) {
      loadRemote(connectedPeerId, remotePath);
    }
  }, [refreshSignal]); // eslint-disable-line react-hooks/exhaustive-deps

  const handleConnect = async () => {
    if (!selectedPeerId) return;
    onConnectingChange(selectedPeerId);
    try {
      await openBrowseSession(selectedPeerId);
      onSessionConnected(selectedPeerId);
    } catch (err) {
      onNotify("error", `Could not connect File Manager: ${String(err)}`);
    } finally {
      onConnectingChange(null);
    }
  };

  const handleDisconnect = async () => {
    if (!connectedPeerId) return;
    try {
      await closeBrowseSession(connectedPeerId);
    } finally {
      onSessionDisconnected(connectedPeerId);
    }
  };

  const handleUpload = useCallback(
    async (localPaths: string[], targetRemoteDir?: string) => {
      if (!connectedPeerId) {
        onNotify("info", "Connect to a remote device first.");
        return;
      }
      const dest = targetRemoteDir ?? remotePath;
      if (!dest) {
        onNotify("info", "Open a remote folder or drive before uploading.");
        return;
      }
      try {
        onNotify("info", `Uploading ${localPaths.length} item(s) to ${dest}...`);
        await browseUpload(connectedPeerId, dest, localPaths);
      } catch (err) {
        onNotify("error", `Upload failed: ${String(err)}`);
      }
    },
    [connectedPeerId, remotePath, onNotify]
  );

  const handleDownload = useCallback(
    async (remotePaths: string[], targetLocalDir?: string) => {
      if (!connectedPeerId) return;
      const dest = targetLocalDir ?? localPath;
      if (!dest) {
        onNotify("info", "Open a local folder or drive before downloading.");
        return;
      }
      try {
        onNotify("info", `Downloading ${remotePaths.length} item(s) to ${dest}...`);
        await browseDownload(connectedPeerId, remotePaths, dest);
      } catch (err) {
        onNotify("error", `Download failed: ${String(err)}`);
      }
    },
    [connectedPeerId, localPath, onNotify]
  );

  // Support dragging files/folders from Windows Explorer onto the Remote pane
  const handleUploadRef = useRef(handleUpload);
  useEffect(() => {
    handleUploadRef.current = handleUpload;
  }, [handleUpload]);

  useEffect(() => {
    if (!isTauri() || !connectedPeerId) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    const isOverRemoteZone = (physX: number, physY: number) => {
      const scale = window.devicePixelRatio || 1;
      const els = document.elementsFromPoint(physX / scale, physY / scale);
      return els.some((el) =>
        Boolean((el as HTMLElement).closest?.('[data-drop-zone="remote"]'))
      );
    };

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (cancelled) return;
        const p = event.payload;
        if (p.type === "over" || p.type === "enter") {
          setExplorerOverRemote(isOverRemoteZone(p.position.x, p.position.y));
        } else if (p.type === "leave") {
          setExplorerOverRemote(false);
        } else if (p.type === "drop") {
          const over = isOverRemoteZone(p.position.x, p.position.y);
          setExplorerOverRemote(false);
          if (over && p.paths.length > 0) {
            const key = `${connectedPeerId}::${p.paths.join("|")}`;
            const now = Date.now();
            if (
              lastExplorerDropRef.current &&
              lastExplorerDropRef.current.key === key &&
              now - lastExplorerDropRef.current.at < 500
            ) {
              return;
            }
            lastExplorerDropRef.current = { key, at: now };
            handleUploadRef.current(p.paths);
          }
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [connectedPeerId]);

  const submitPrompt = async (e: FormEvent) => {
    e.preventDefault();
    if (!prompt) return;
    setPromptBusy(true);
    try {
      if (prompt.kind === "mkdir") {
        if (prompt.side === "local") {
          await localMkdir(prompt.parentPath, nameInput.trim());
          await loadLocal(localPath);
        } else if (connectedPeerId) {
          await remoteMkdir(connectedPeerId, prompt.parentPath, nameInput.trim());
          await loadRemote(connectedPeerId, remotePath);
        }
      } else if (prompt.kind === "rename") {
        if (prompt.side === "local") {
          await localRename(prompt.entry.path, nameInput.trim());
          await loadLocal(localPath);
        } else if (connectedPeerId) {
          await remoteRename(connectedPeerId, prompt.entry.path, nameInput.trim());
          await loadRemote(connectedPeerId, remotePath);
        }
      } else if (prompt.kind === "delete") {
        const paths = prompt.entries.map((x) => x.path);
        if (prompt.side === "local") {
          await localDelete(paths);
          await loadLocal(localPath);
        } else if (connectedPeerId) {
          await remoteDelete(connectedPeerId, paths);
          await loadRemote(connectedPeerId, remotePath);
        }
      }
      setPrompt(null);
      setNameInput("");
    } catch (err) {
      onNotify("error", `Operation failed: ${String(err)}`);
    } finally {
      setPromptBusy(false);
    }
  };

  const activePeer = peers.find((p) => p.deviceId === connectedPeerId) ?? null;

  return (
    <div className="space-y-3">
      {/* Connection bar */}
      <div
        className="rounded-2xl border px-4 py-2.5 flex flex-wrap items-center justify-between gap-3"
        style={{
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex items-center gap-2.5 flex-wrap">
          <label htmlFor="fm-peer-select" className="text-xs font-medium">
            Remote Computer:
          </label>
          <select
            id="fm-peer-select"
            disabled={Boolean(connectedPeerId) || Boolean(connectingPeerId)}
            value={selectedPeerId}
            onChange={(e) => setSelectedPeerId(e.target.value)}
            className="px-3 py-1.5 rounded-lg border text-xs min-w-[200px]"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          >
            {pairedOnlinePeers.length === 0 ? (
              <option value="">No paired online devices</option>
            ) : (
              pairedOnlinePeers.map((p) => (
                <option key={p.deviceId} value={p.deviceId}>
                  {p.name} ({p.ip ?? "LAN"})
                </option>
              ))
            )}
          </select>

          {connectedPeerId ? (
            <button
              type="button"
              onClick={handleDisconnect}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border text-rose-500 hover:bg-rose-500/10 cursor-pointer"
              style={{ borderColor: "var(--border-subtle)" }}
            >
              <Unplug className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Disconnect</span>
            </button>
          ) : (
            <button
              type="button"
              disabled={!selectedPeerId || Boolean(connectingPeerId)}
              onClick={handleConnect}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium text-white disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
              style={{ backgroundColor: "var(--brand-accent)" }}
            >
              <Plug className="w-3.5 h-3.5" aria-hidden="true" />
              <span>
                {connectingPeerId ? "Waiting for host approval..." : "Connect"}
              </span>
            </button>
          )}
        </div>

        <div className="text-xs" style={{ color: "var(--text-muted)" }}>
          {activePeer ? (
            <span className="inline-flex items-center gap-1.5 text-emerald-600 dark:text-emerald-400 font-medium">
              <span className="w-2 h-2 rounded-full bg-emerald-500" />
              Connected to {activePeer.name}
            </span>
          ) : (
            "Select a paired device to browse & transfer both ways"
          )}
        </div>
      </div>

      {/* Dual panes */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <FilePane
          side="local"
          title="This Computer (Local)"
          connected={true}
          loading={localLoading}
          currentPath={localPath}
          parentPath={localParent}
          roots={localRoots}
          entries={localEntries}
          selectedPaths={localSelected}
          onSelectPaths={setLocalSelected}
          onNavigate={loadLocal}
          onRefresh={() => loadLocal(localPath)}
          onNewFolder={() => {
            setNameInput("");
            setPrompt({ kind: "mkdir", side: "local", parentPath: localPath });
          }}
          onRename={(entry) => {
            setNameInput(entry.name);
            setPrompt({ kind: "rename", side: "local", entry });
          }}
          onDelete={(entries) => {
            setPrompt({ kind: "delete", side: "local", entries });
          }}
          onTransferAction={(paths) => handleUpload(paths)}
          onDropFromOppositePane={(paths, targetDir) =>
            handleDownload(paths, targetDir)
          }
        />

        <FilePane
          side="remote"
          title={activePeer ? `${activePeer.name} (Remote)` : "Remote Computer"}
          connected={Boolean(connectedPeerId)}
          loading={remoteLoading}
          currentPath={remotePath}
          parentPath={remoteParent}
          roots={remoteRoots}
          entries={remoteEntries}
          selectedPaths={remoteSelected}
          explorerDragOver={explorerOverRemote}
          onSelectPaths={setRemoteSelected}
          onNavigate={(p) => {
            if (connectedPeerId) loadRemote(connectedPeerId, p);
          }}
          onRefresh={() => {
            if (connectedPeerId) loadRemote(connectedPeerId, remotePath);
          }}
          onNewFolder={() => {
            setNameInput("");
            setPrompt({ kind: "mkdir", side: "remote", parentPath: remotePath });
          }}
          onRename={(entry) => {
            setNameInput(entry.name);
            setPrompt({ kind: "rename", side: "remote", entry });
          }}
          onDelete={(entries) => {
            setPrompt({ kind: "delete", side: "remote", entries });
          }}
          onTransferAction={(paths) => handleDownload(paths)}
          onDropFromOppositePane={(paths, targetDir) =>
            handleUpload(paths, targetDir)
          }
        />
      </div>

      {/* Action Modals (New Folder / Rename / Delete) */}
      <ModalDialog
        open={Boolean(prompt)}
        title={
          prompt?.kind === "mkdir"
            ? "New Folder"
            : prompt?.kind === "rename"
              ? `Rename ${prompt.entry.name}`
              : "Confirm Delete"
        }
        onClose={() => {
          setPrompt(null);
          setNameInput("");
        }}
      >
        {prompt && (
          <form onSubmit={submitPrompt} className="space-y-4">
            {prompt.kind === "delete" ? (
              <div className="space-y-2 text-sm">
                <p className="m-0">
                  Permanently delete{" "}
                  <strong>{prompt.entries.length}</strong>{" "}
                  {prompt.entries.length === 1 ? "item" : "items"} on the{" "}
                  <strong>{prompt.side}</strong> computer?
                </p>
                <ul
                  className="text-xs max-h-32 overflow-auto rounded-lg border p-2.5 space-y-1 m-0 list-none"
                  style={{
                    backgroundColor: "var(--bg-canvas)",
                    borderColor: "var(--border-subtle)",
                  }}
                >
                  {prompt.entries.map((item) => (
                    <li key={item.path} className="truncate font-mono">
                      {item.isDir ? "[Folder] " : ""}
                      {item.name}
                    </li>
                  ))}
                </ul>
              </div>
            ) : (
              <div className="space-y-1.5">
                <label htmlFor="fm-name-input" className="block text-sm font-medium">
                  {prompt.kind === "mkdir" ? "Folder name" : "New name"}
                </label>
                <input
                  id="fm-name-input"
                  type="text"
                  required
                  autoFocus
                  value={nameInput}
                  onChange={(e) => setNameInput(e.target.value)}
                  className="w-full px-3 py-2 rounded-lg border text-sm"
                  style={{
                    backgroundColor: "var(--bg-canvas)",
                    borderColor: "var(--border-subtle)",
                  }}
                />
              </div>
            )}

            <div className="flex justify-end gap-2">
              <button
                type="button"
                autoFocus={prompt.kind === "delete"}
                onClick={() => {
                  setPrompt(null);
                  setNameInput("");
                }}
                className="px-4 py-2 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={
                  promptBusy ||
                  (prompt.kind !== "delete" && !nameInput.trim())
                }
                className={`px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer ${
                  prompt.kind === "delete" ? "bg-rose-600" : ""
                }`}
                style={
                  prompt.kind === "delete"
                    ? undefined
                    : { backgroundColor: "var(--brand-accent)" }
                }
              >
                {promptBusy
                  ? "Working..."
                  : prompt.kind === "delete"
                    ? "Delete"
                    : prompt.kind === "mkdir"
                      ? "Create"
                      : "Rename"}
              </button>
            </div>
          </form>
        )}
      </ModalDialog>
    </div>
  );
}
