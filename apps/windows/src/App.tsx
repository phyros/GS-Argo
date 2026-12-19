import { useCallback, useEffect, useRef, useState } from "react";
import { ActiveTransfersBar } from "./components/ActiveTransfersBar";
import { AddByIpModal } from "./components/AddByIpModal";
import { BrowseRequestModal } from "./components/BrowseRequestModal";
import { ClipboardView } from "./components/ClipboardView";
import { DevicesView } from "./components/DevicesView";
import { FileManagerView } from "./components/FileManagerView";
import { Header, type AppTab } from "./components/Header";
import { HistoryView } from "./components/HistoryView";
import { IncomingTransferModal } from "./components/IncomingTransferModal";
import { PairingPinDisplayModal } from "./components/PairingPinDisplayModal";
import { PairingPinEntryModal } from "./components/PairingPinEntryModal";
import { PeerSettingsModal } from "./components/PeerSettingsModal";
import { SettingsView } from "./components/SettingsView";
import { ToastStack, type ToastItem } from "./components/ToastStack";
import {
  disconnectHostBrowseSession,
  getLocalInfo,
  getSettings,
  isTauri,
  listActiveHostBrowseSessions,
  listClipboardHistory,
  listPeers,
  listTransfers,
  openBrowseSession,
  startPairing,
  subscribeArgoEvents,
} from "./lib/tauri";
import {
  checkForAppUpdate,
  downloadAndInstallUpdate,
  getCurrentAppVersion,
  type Update,
} from "./lib/updater";
import type {
  ActiveHostBrowseSession,
  ActiveTransferProgress,
  AppSettings,
  ClipboardItem,
  IncomingBrowsePrompt,
  IncomingTransferPrompt,
  LocalDeviceInfo,
  PairingPinPrompt,
  PairingStartResult,
  PeerView,
  TransferRecord,
} from "./types/argo";

export function App() {
  const [tab, setTab] = useState<AppTab>("devices");
  const [localInfo, setLocalInfo] = useState<LocalDeviceInfo | null>(null);
  const [peers, setPeers] = useState<PeerView[]>([]);
  const [history, setHistory] = useState<TransferRecord[]>([]);
  const [clipboardHistory, setClipboardHistory] = useState<ClipboardItem[]>([]);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [activeTransfers, setActiveTransfers] = useState<
    Record<string, ActiveTransferProgress>
  >({});
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const [addIpOpen, setAddIpOpen] = useState(false);
  const [pinDisplay, setPinDisplay] = useState<PairingPinPrompt | null>(null);
  const [pinEntry, setPinEntry] = useState<PairingStartResult | null>(null);
  const [incomingQueue, setIncomingQueue] = useState<IncomingTransferPrompt[]>([]);
  const [incomingBrowseQueue, setIncomingBrowseQueue] = useState<IncomingBrowsePrompt[]>([]);
  const [hostBrowseSessions, setHostBrowseSessions] = useState<ActiveHostBrowseSession[]>([]);
  const [connectedBrowsePeerId, setConnectedBrowsePeerId] = useState<string | null>(null);
  const [connectingBrowsePeerId, setConnectingBrowsePeerId] = useState<string | null>(null);
  const [fmRefreshSignal, setFmRefreshSignal] = useState(0);
  const [editingPeer, setEditingPeer] = useState<PeerView | null>(null);
  const finishedTransferIdsRef = useRef<Set<string>>(new Set());

  const [appVersion, setAppVersion] = useState("0.1.0");
  const [availableUpdate, setAvailableUpdate] = useState<Update | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<number | null>(null);
  const [updateStatusText, setUpdateStatusText] = useState<string | null>(null);
  const [updateDismissed, setUpdateDismissed] = useState(false);

  const notify = useCallback(
    (kind: ToastItem["kind"], message: string) => {
      const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      setToasts((prev) => [...prev.slice(-3), { id, kind, message }]);
    },
    []
  );

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const refreshAll = useCallback(async () => {
    if (!isTauri()) return;
    try {
      const [info, p, h, ch, s, hbs] = await Promise.all([
        getLocalInfo(),
        listPeers(),
        listTransfers(50),
        listClipboardHistory(50),
        getSettings(),
        listActiveHostBrowseSessions(),
      ]);
      setLocalInfo(info);
      setPeers(p);
      setHistory(h);
      setClipboardHistory(ch);
      setSettings(s);
      setHostBrowseSessions(hbs);
    } catch (err) {
      notify("error", `Failed to load state: ${String(err)}`);
    }
  }, [notify]);

  useEffect(() => {
    refreshAll();
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    subscribeArgoEvents((ev) => {
      if (cancelled) return;
      switch (ev.type) {
        case "peerUpdated":
        case "peerPaired":
          setPeers((prev) => {
            const exists = prev.some((p) => p.deviceId === ev.peer.deviceId);
            const next = exists
              ? prev.map((p) => (p.deviceId === ev.peer.deviceId ? ev.peer : p))
              : [...prev, ev.peer];
            return [...next].sort((a, b) => Number(b.online) - Number(a.online));
          });
          if (ev.type === "peerPaired") {
            setPinDisplay(null);
            notify("success", `Paired with ${ev.peer.name}`);
          }
          break;
        case "peerOffline":
          setPeers((prev) =>
            prev.map((p) =>
              p.deviceId === ev.deviceId ? { ...p, online: false } : p
            )
          );
          break;
        case "peerUnpaired":
          setPeers((prev) =>
            prev.map((p) =>
              p.deviceId === ev.deviceId ? { ...p, paired: false } : p
            )
          );
          notify("info", "Device unpaired.");
          break;
        case "pairingPinRequired":
          setPinDisplay({
            sessionId: ev.sessionId,
            peerId: ev.peerId,
            peerName: ev.peerName,
            peerOs: ev.peerOs,
            pin: ev.pin,
            expiresAt: ev.expiresAt,
          });
          break;
        case "incomingTransferRequest":
          setIncomingQueue((prev) => [
            ...prev,
            {
              transferId: ev.transferId,
              peerId: ev.peerId,
              peerName: ev.peerName,
              rootName: ev.rootName,
              totalBytes: ev.totalBytes,
              fileCount: ev.fileCount,
              destinationDir: ev.destinationDir,
            },
          ]);
          break;
        case "transferProgress":
          if (finishedTransferIdsRef.current.has(ev.transferId)) {
            break;
          }
          setActiveTransfers((prev) => ({
            ...prev,
            [ev.transferId]: {
              transferId: ev.transferId,
              peerId: ev.peerId,
              peerName: ev.peerName,
              direction: ev.direction,
              rootName: ev.rootName,
              bytesTransferred: ev.bytesTransferred,
              totalBytes: ev.totalBytes,
              filesCompleted: ev.filesCompleted,
              fileCount: ev.fileCount,
              speedBytesPerSec: ev.speedBytesPerSec,
            },
          }));
          break;
        case "transferCompleted":
          finishedTransferIdsRef.current.add(ev.transferId);
          setActiveTransfers((prev) => {
            const copy = { ...prev };
            delete copy[ev.transferId];
            return copy;
          });
          notify(
            "success",
            `${ev.direction === "send" ? "Sent" : "Received"} ${ev.rootName}`
          );
          setFmRefreshSignal((n) => n + 1);
          listTransfers(50).then(setHistory).catch(() => {});
          break;
        case "incomingBrowseRequest":
          setIncomingBrowseQueue((prev) => [
            ...prev,
            {
              sessionId: ev.sessionId,
              peerId: ev.peerId,
              peerName: ev.peerName,
            },
          ]);
          break;
        case "browseSessionActive":
          if (ev.role === "host") {
            listActiveHostBrowseSessions()
              .then(setHostBrowseSessions)
              .catch(() => {});
          }
          break;
        case "browseSessionClosed":
          listActiveHostBrowseSessions()
            .then(setHostBrowseSessions)
            .catch(() => {});
          setConnectedBrowsePeerId((cur) =>
            cur === ev.peerId ? null : cur
          );
          break;
        case "transferFailed":
          finishedTransferIdsRef.current.add(ev.transferId);
          setActiveTransfers((prev) => {
            const copy = { ...prev };
            delete copy[ev.transferId];
            return copy;
          });
          notify("error", `Transfer failed (${ev.rootName}): ${ev.error}`);
          listTransfers(50).then(setHistory).catch(() => {});
          break;
        case "transferCancelled":
        case "transferRejected":
          finishedTransferIdsRef.current.add(ev.transferId);
          setActiveTransfers((prev) => {
            const copy = { ...prev };
            delete copy[ev.transferId];
            return copy;
          });
          setIncomingQueue((prev) =>
            prev.filter((item) => item.transferId !== ev.transferId)
          );
          notify(
            "info",
            `${ev.rootName} ${ev.type === "transferRejected" ? "declined" : "cancelled"}`
          );
          listTransfers(50).then(setHistory).catch(() => {});
          break;
        case "clipboardReceived":
          setClipboardHistory((prev) => [
            ev.item,
            ...prev.filter((item) => item.id !== ev.item.id),
          ].slice(0, 50));
          notify("info", `Clipboard synced from ${ev.item.peerName}`);
          break;
        case "clipboardSent":
          setClipboardHistory((prev) => [
            ev.item,
            ...prev.filter((item) => item.id !== ev.item.id),
          ].slice(0, 50));
          break;
      }
    }).then((fn) => {
      if (cancelled) {
        fn();
      } else {
        unlisten = fn;
      }
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [notify, refreshAll]);

  const handleCheckUpdates = useCallback(
    async (silent = false) => {
      if (!isTauri()) return;
      setCheckingUpdate(true);
      try {
        const update = await checkForAppUpdate();
        if (update) {
          setAvailableUpdate(update);
          setUpdateDismissed(false);
          setUpdateStatusText(`Update v${update.version} is available.`);
        } else {
          setAvailableUpdate(null);
          setUpdateStatusText("You are on the latest version.");
          if (!silent) {
            notify("info", "Argo is up to date.");
          }
        }
      } catch (err) {
        if (!silent) {
          const msg = String(err);
          setUpdateStatusText(`Update check failed: ${msg}`);
          notify("error", `Update check failed: ${msg}`);
        }
      } finally {
        setCheckingUpdate(false);
      }
    },
    [notify]
  );

  const handleInstallUpdate = useCallback(async () => {
    if (!availableUpdate) return;
    setInstallingUpdate(true);
    setUpdateProgress(0);
    try {
      await downloadAndInstallUpdate(availableUpdate, setUpdateProgress);
    } catch (err) {
      const msg = String(err);
      setUpdateStatusText(`Install failed: ${msg}`);
      notify("error", `Failed to install update: ${msg}`);
      setInstallingUpdate(false);
    }
  }, [availableUpdate, notify]);

  useEffect(() => {
    getCurrentAppVersion().then(setAppVersion).catch(() => {});
    const timer = window.setTimeout(() => {
      handleCheckUpdates(true).catch(() => {});
    }, 3000);
    return () => window.clearTimeout(timer);
  }, [handleCheckUpdates]);

  const handlePair = async (peer: PeerView) => {
    try {
      const start = await startPairing(peer.deviceId);
      setPinEntry(start);
    } catch (err) {
      notify("error", `Could not start pairing: ${String(err)}`);
    }
  };

  const handleOpenFileManager = async (peer: PeerView) => {
    setTab("files");
    if (connectedBrowsePeerId === peer.deviceId) return;
    setConnectingBrowsePeerId(peer.deviceId);
    try {
      await openBrowseSession(peer.deviceId);
      setConnectedBrowsePeerId(peer.deviceId);
    } catch (err) {
      notify("error", `Could not open File Manager: ${String(err)}`);
    } finally {
      setConnectingBrowsePeerId(null);
    }
  };

  const currentIncoming = incomingQueue[0] ?? null;
  const currentBrowsePrompt = incomingBrowseQueue[0] ?? null;
  const anyModalOpen =
    addIpOpen ||
    Boolean(pinDisplay) ||
    Boolean(pinEntry) ||
    Boolean(currentIncoming) ||
    Boolean(currentBrowsePrompt) ||
    Boolean(editingPeer);

  return (
    <div className="min-h-full flex flex-col">
      <Header
        localInfo={localInfo}
        activeTab={tab}
        hasActiveBrowse={Boolean(connectedBrowsePeerId)}
        clipboardSyncEnabled={settings?.clipboardSyncEnabled ?? true}
        onTabChange={(next) => {
          setTab(next);
          if (next === "history" && isTauri()) {
            listTransfers(50).then(setHistory).catch(() => {});
          } else if (next === "clipboard" && isTauri()) {
            listClipboardHistory(50).then(setClipboardHistory).catch(() => {});
          }
        }}
        onAddByIp={() => setAddIpOpen(true)}
      />

      {hostBrowseSessions.length > 0 && (
        <div
          role="status"
          className="px-5 py-2 border-b bg-amber-500/15 text-amber-800 dark:text-amber-300 flex items-center justify-between gap-3 text-xs"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <span>
            <strong>
              {hostBrowseSessions.map((s) => s.peerName).join(", ")}
            </strong>{" "}
            {hostBrowseSessions.length === 1 ? "is" : "are"} currently browsing
            this computer&apos;s files.
          </span>
          <div className="flex items-center gap-2">
            {hostBrowseSessions.map((s) => (
              <button
                key={s.sessionId}
                type="button"
                onClick={() => {
                  disconnectHostBrowseSession(s.sessionId)
                    .then(() => listActiveHostBrowseSessions())
                    .then(setHostBrowseSessions)
                    .catch(() => {});
                }}
                className="px-2.5 py-1 rounded-md bg-rose-600 text-white font-medium cursor-pointer"
              >
                Disconnect {s.peerName}
              </button>
            ))}
          </div>
        </div>
      )}

      <ActiveTransfersBar transfers={Object.values(activeTransfers)} />

      {availableUpdate && !updateDismissed && (
        <div
          role="status"
          className="px-5 py-2 border-b bg-emerald-500/15 text-emerald-800 dark:text-emerald-300 flex flex-wrap items-center justify-between gap-3 text-xs"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <span>
            <strong>Argo v{availableUpdate.version}</strong> is available (you are on v{appVersion}).
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={installingUpdate}
              onClick={handleInstallUpdate}
              className="px-3 py-1 rounded-md bg-emerald-600 hover:bg-emerald-500 text-white font-medium disabled:opacity-50 cursor-pointer"
            >
              {installingUpdate
                ? updateProgress !== null
                  ? `Downloading (${updateProgress}%)...`
                  : "Installing..."
                : "Install & Restart"}
            </button>
            {!installingUpdate && (
              <button
                type="button"
                onClick={() => setUpdateDismissed(true)}
                className="px-2.5 py-1 rounded-md border font-medium cursor-pointer"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                Later
              </button>
            )}
          </div>
        </div>
      )}

      <main className="flex-1 p-5 max-w-6xl w-full mx-auto">
        {tab === "devices" && (
          <DevicesView
            peers={peers}
            onPair={handlePair}
            onOpenFileManager={handleOpenFileManager}
            onOpenSettings={setEditingPeer}
            onNotify={notify}
          />
        )}
        {tab === "files" && (
          <FileManagerView
            peers={peers}
            connectedPeerId={connectedBrowsePeerId}
            connectingPeerId={connectingBrowsePeerId}
            refreshSignal={fmRefreshSignal}
            onSessionConnected={setConnectedBrowsePeerId}
            onSessionDisconnected={(pid) => {
              setConnectedBrowsePeerId((cur) => (cur === pid ? null : cur));
            }}
            onConnectingChange={setConnectingBrowsePeerId}
            onNotify={notify}
          />
        )}
        {tab === "clipboard" && (
          <ClipboardView
            peers={peers}
            settings={settings}
            items={clipboardHistory}
            onSettingsUpdated={setSettings}
            onPeerUpdated={(updated) =>
              setPeers((prev) =>
                prev.map((p) => (p.deviceId === updated.deviceId ? updated : p))
              )
            }
            onItemsChanged={setClipboardHistory}
            onNotify={notify}
          />
        )}
        {tab === "history" && <HistoryView records={history} />}
        {tab === "settings" && (
          <SettingsView
            settings={settings}
            localInfo={localInfo}
            appVersion={appVersion}
            availableUpdate={availableUpdate}
            checkingUpdate={checkingUpdate}
            installingUpdate={installingUpdate}
            updateProgress={updateProgress}
            updateStatusText={updateStatusText}
            onCheckUpdates={() => handleCheckUpdates(false)}
            onInstallUpdate={handleInstallUpdate}
            onSaved={(s) => {
              setSettings(s);
              getLocalInfo().then(setLocalInfo).catch(() => {});
            }}
            onNotify={notify}
          />
        )}
      </main>

      <AddByIpModal
        open={addIpOpen}
        onClose={() => setAddIpOpen(false)}
        onAdded={(peer) => {
          setPeers((prev) =>
            prev.some((p) => p.deviceId === peer.deviceId)
              ? prev.map((p) => (p.deviceId === peer.deviceId ? peer : p))
              : [...prev, peer]
          );
          notify("success", `Added ${peer.name}`);
        }}
      />

      <PairingPinDisplayModal
        prompt={pinDisplay}
        onClose={() => setPinDisplay(null)}
      />

      <PairingPinEntryModal
        session={pinEntry}
        onClose={() => setPinEntry(null)}
        onPaired={(peer) => {
          setPinEntry(null);
          setPeers((prev) =>
            prev.some((p) => p.deviceId === peer.deviceId)
              ? prev.map((p) => (p.deviceId === peer.deviceId ? peer : p))
              : [...prev, peer]
          );
        }}
      />

      <IncomingTransferModal
        prompt={currentIncoming}
        onResolved={() => {
          setIncomingQueue((prev) => prev.slice(1));
        }}
      />

      <BrowseRequestModal
        prompt={currentBrowsePrompt}
        onResolved={() => {
          setIncomingBrowseQueue((prev) => prev.slice(1));
          listActiveHostBrowseSessions()
            .then(setHostBrowseSessions)
            .catch(() => {});
        }}
      />

      <PeerSettingsModal
        peer={editingPeer}
        onClose={() => setEditingPeer(null)}
        onUpdated={(updated) => {
          setPeers((prev) =>
            prev.map((p) => (p.deviceId === updated.deviceId ? updated : p))
          );
          notify("success", `Updated settings for ${updated.name}`);
        }}
        onUnpaired={(deviceId) => {
          setPeers((prev) =>
            prev.map((p) =>
              p.deviceId === deviceId ? { ...p, paired: false } : p
            )
          );
        }}
      />

      <ToastStack
        toasts={toasts}
        onDismiss={dismissToast}
        modalOpen={anyModalOpen}
      />
    </div>
  );
}
export default App;
