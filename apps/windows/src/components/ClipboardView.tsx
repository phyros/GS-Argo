import { useState } from "react";
import {
  ArrowDownLeft,
  ArrowUpRight,
  Check,
  Clipboard,
  Copy,
  Laptop,
  Monitor,
  Send,
  Shield,
  Smartphone,
  Trash2,
} from "lucide-react";
import {
  clearClipboardHistory,
  deleteClipboardItem,
  pushClipboard,
  sendCurrentClipboard,
  setClipboardSyncEnabled,
  setPeerClipboardSync,
  writeLocalClipboard,
} from "../lib/tauri";
import type { AppSettings, ClipboardItem, PeerView } from "../types/argo";

interface ClipboardViewProps {
  peers: PeerView[];
  settings: AppSettings | null;
  items: ClipboardItem[];
  onSettingsUpdated: (settings: AppSettings) => void;
  onPeerUpdated: (peer: PeerView) => void;
  onItemsChanged: (items: ClipboardItem[]) => void;
  onNotify: (kind: "success" | "error" | "info", message: string) => void;
}

function formatTime(unixSec: number): string {
  const date = new Date(unixSec * 1000);
  return date.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function formatLength(text: string): string {
  if (text.length >= 1024) {
    return `${(text.length / 1024).toFixed(1)} KB`;
  }
  return `${text.length} chars`;
}

export function ClipboardView({
  peers,
  settings,
  items,
  onSettingsUpdated,
  onPeerUpdated,
  onItemsChanged,
  onNotify,
}: ClipboardViewProps) {
  const [draftText, setDraftText] = useState("");
  const [targetPeerId, setTargetPeerId] = useState<string>("");
  const [sending, setSending] = useState(false);
  const [togglingGlobal, setTogglingGlobal] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  const pairedPeers = peers.filter((p) => p.paired);
  const onlineSyncedCount = pairedPeers.filter((p) => p.online && p.clipboardSync).length;
  const syncEnabled = settings?.clipboardSyncEnabled ?? true;

  const handleToggleGlobal = async () => {
    setTogglingGlobal(true);
    try {
      const next = await setClipboardSyncEnabled(!syncEnabled);
      onSettingsUpdated(next);
      onNotify(
        "info",
        next.clipboardSyncEnabled
          ? "Automatic clipboard sync enabled."
          : "Automatic clipboard sync paused."
      );
    } catch (err) {
      onNotify("error", `Failed to update clipboard setting: ${String(err)}`);
    } finally {
      setTogglingGlobal(false);
    }
  };

  const handleTogglePeer = async (peer: PeerView) => {
    try {
      const updated = await setPeerClipboardSync(peer.deviceId, !peer.clipboardSync);
      onPeerUpdated(updated);
      onNotify(
        "info",
        `${updated.name} clipboard sync ${updated.clipboardSync ? "enabled" : "disabled"}.`
      );
    } catch (err) {
      onNotify("error", `Failed to update peer clipboard sync: ${String(err)}`);
    }
  };

  const reportSyncResult = (
    deliveredTo: string[],
    failedPeers: string[],
    emptyLabel: string
  ) => {
    if (deliveredTo.length > 0 && failedPeers.length === 0) {
      onNotify("success", `Clipboard sent to ${deliveredTo.join(", ")}.`);
    } else if (deliveredTo.length > 0) {
      onNotify(
        "info",
        `Sent to ${deliveredTo.join(", ")}; failed: ${failedPeers.join(", ")}`
      );
    } else if (failedPeers.length > 0) {
      onNotify("error", `Clipboard send failed: ${failedPeers.join(", ")}`);
    } else {
      onNotify("info", emptyLabel);
    }
  };

  const handleSendCurrent = async () => {
    setSending(true);
    try {
      const res = await sendCurrentClipboard(targetPeerId || null);
      reportSyncResult(
        res.deliveredTo,
        res.failedPeers,
        "No online paired devices with clipboard sync enabled."
      );
    } catch (err) {
      onNotify("error", `Could not send clipboard: ${String(err)}`);
    } finally {
      setSending(false);
    }
  };

  const handlePushDraft = async () => {
    const trimmed = draftText;
    if (!trimmed.length) return;
    setSending(true);
    try {
      const res = await pushClipboard(trimmed, targetPeerId || null);
      reportSyncResult(
        res.deliveredTo,
        res.failedPeers,
        "No online paired devices with clipboard sync enabled."
      );
      if (res.deliveredTo.length > 0) {
        setDraftText("");
      }
    } catch (err) {
      onNotify("error", `Could not push text: ${String(err)}`);
    } finally {
      setSending(false);
    }
  };

  const handleCopyItem = async (item: ClipboardItem) => {
    try {
      await writeLocalClipboard(item.text);
      setCopiedId(item.id);
      window.setTimeout(() => setCopiedId((cur) => (cur === item.id ? null : cur)), 1600);
    } catch (err) {
      onNotify("error", `Failed to copy: ${String(err)}`);
    }
  };

  const handleResendItem = async (item: ClipboardItem) => {
    setSending(true);
    try {
      const res = await pushClipboard(item.text, targetPeerId || null);
      reportSyncResult(
        res.deliveredTo,
        res.failedPeers,
        "No online paired devices with clipboard sync enabled."
      );
    } catch (err) {
      onNotify("error", `Failed to re-send: ${String(err)}`);
    } finally {
      setSending(false);
    }
  };

  const handleDeleteItem = async (id: string) => {
    try {
      await deleteClipboardItem(id);
      onItemsChanged(items.filter((i) => i.id !== id));
    } catch (err) {
      onNotify("error", `Failed to delete entry: ${String(err)}`);
    }
  };

  const handleClearAll = async () => {
    try {
      await clearClipboardHistory();
      onItemsChanged([]);
      onNotify("info", "Clipboard history cleared.");
    } catch (err) {
      onNotify("error", `Failed to clear history: ${String(err)}`);
    }
  };

  return (
    <div className="space-y-5">
      {/* Status & Master Toggle Card */}
      <section
        className="rounded-2xl border p-5 flex flex-wrap items-center justify-between gap-4"
        style={{
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="space-y-1">
          <div className="flex items-center gap-2.5">
            <div
              className="w-9 h-9 rounded-xl flex items-center justify-center"
              style={{ backgroundColor: "var(--bg-elevated)" }}
            >
              <Clipboard
                className="w-5 h-5"
                style={{ color: "var(--brand-accent)" }}
                aria-hidden="true"
              />
            </div>
            <div>
              <h2 className="text-base font-semibold m-0">Clipboard Synchronization</h2>
              <p className="text-xs m-0" style={{ color: "var(--text-muted)" }}>
                {syncEnabled
                  ? `Auto-sync is on • ${onlineSyncedCount} online device${onlineSyncedCount === 1 ? "" : "s"} synced`
                  : "Auto-sync is paused • manual send still works"}
              </p>
            </div>
          </div>
          <p
            className="flex items-center gap-1.5 text-xs pt-1 m-0"
            style={{ color: "var(--text-muted)" }}
          >
            <Shield className="w-3.5 h-3.5 text-emerald-500 shrink-0" aria-hidden="true" />
            <span>
              Encrypted over mTLS. Password-manager and sensitive clips are automatically skipped.
            </span>
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-3">
          <button
            type="button"
            disabled={togglingGlobal}
            onClick={handleToggleGlobal}
            role="switch"
            aria-checked={syncEnabled}
            className="inline-flex items-center gap-2 px-3 py-1.5 rounded-lg border text-xs font-medium cursor-pointer disabled:opacity-50"
            style={{
              borderColor: "var(--border-subtle)",
              backgroundColor: "var(--bg-canvas)",
            }}
          >
            <span
              className={`w-7 h-4 rounded-full relative transition-colors ${
                syncEnabled ? "bg-emerald-500" : "bg-slate-400"
              }`}
            >
              <span
                className={`absolute top-0.5 w-3 h-3 rounded-full bg-white transition-transform ${
                  syncEnabled ? "translate-x-3.5" : "translate-x-0.5"
                }`}
              />
            </span>
            <span>Auto-Sync {syncEnabled ? "On" : "Off"}</span>
          </button>

          <button
            type="button"
            disabled={sending}
            onClick={handleSendCurrent}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer"
            style={{ backgroundColor: "var(--brand-accent)" }}
          >
            <Send className="w-4 h-4" aria-hidden="true" />
            <span>{sending ? "Sending..." : "Send Current Clipboard"}</span>
          </button>
        </div>
      </section>

      {/* Synced Devices Bar */}
      <section
        className="rounded-2xl border p-4 space-y-3"
        style={{
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex items-center justify-between">
          <h3 className="text-sm font-semibold m-0">Paired Devices</h3>
          <span className="text-xs" style={{ color: "var(--text-muted)" }}>
            Toggle which devices sync clipboard content
          </span>
        </div>

        {pairedPeers.length === 0 ? (
          <p className="text-xs m-0" style={{ color: "var(--text-muted)" }}>
            No paired devices yet. Pair a device in the Devices tab to sync clipboards.
          </p>
        ) : (
          <div className="flex flex-wrap gap-2">
            {pairedPeers.map((peer) => {
              const OsIcon =
                peer.os === "android"
                  ? Smartphone
                  : peer.os === "windows"
                    ? Laptop
                    : Monitor;
              return (
                <button
                  key={peer.deviceId}
                  type="button"
                  role="switch"
                  aria-checked={peer.clipboardSync}
                  onClick={() => handleTogglePeer(peer)}
                  className={`inline-flex items-center gap-2 px-3 py-1.5 rounded-xl border text-xs font-medium transition-colors cursor-pointer ${
                    peer.clipboardSync ? "border-emerald-500/50 bg-emerald-500/10" : "opacity-70"
                  }`}
                  style={
                    peer.clipboardSync
                      ? undefined
                      : {
                          borderColor: "var(--border-subtle)",
                          backgroundColor: "var(--bg-canvas)",
                        }
                  }
                >
                  <span
                    className={`w-2 h-2 rounded-full ${
                      peer.online ? "bg-emerald-500" : "bg-slate-400"
                    }`}
                  />
                  <OsIcon className="w-3.5 h-3.5" aria-hidden="true" />
                  <span>{peer.name}</span>
                  <span
                    className="text-[11px] px-1.5 py-0.5 rounded bg-black/10 dark:bg-white/10"
                  >
                    {peer.clipboardSync ? "On" : "Off"}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </section>

      {/* Quick Send Text Box */}
      <section
        className="rounded-2xl border p-4 space-y-3"
        style={{
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label htmlFor="clipboard-quick-send" className="text-sm font-semibold">
            Quick Send Text
          </label>
          <select
            aria-label="Target device"
            value={targetPeerId}
            onChange={(e) => setTargetPeerId(e.target.value)}
            className="px-2.5 py-1 rounded-lg border text-xs"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          >
            <option value="">All synced online devices</option>
            {pairedPeers.map((p) => (
              <option key={p.deviceId} value={p.deviceId}>
                {p.name} {p.online ? "(Online)" : "(Offline)"}
              </option>
            ))}
          </select>
        </div>

        <textarea
          id="clipboard-quick-send"
          rows={3}
          value={draftText}
          onChange={(e) => setDraftText(e.target.value)}
          placeholder="Paste or type text, URLs, or snippets to push directly to another device's clipboard..."
          className="w-full px-3 py-2 rounded-xl border text-sm resize-y font-mono"
          style={{
            backgroundColor: "var(--bg-canvas)",
            borderColor: "var(--border-subtle)",
          }}
        />

        <div className="flex items-center justify-between gap-3">
          <span className="text-xs" style={{ color: "var(--text-muted)" }}>
            {draftText.length > 0 ? `${formatLength(draftText)} • max 1 MB` : "Plain UTF-8 text"}
          </span>
          <button
            type="button"
            disabled={sending || draftText.length === 0}
            onClick={handlePushDraft}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg text-xs font-medium text-white disabled:opacity-45 cursor-pointer"
            style={{ backgroundColor: "var(--brand-accent)" }}
          >
            <Send className="w-3.5 h-3.5" aria-hidden="true" />
            <span>Push to Clipboard</span>
          </button>
        </div>
      </section>

      {/* Clipboard History List */}
      <section className="space-y-3">
        <div className="flex items-center justify-between">
          <h3 className="text-sm font-semibold m-0">
            Recent History ({items.length})
          </h3>
          {items.length > 0 && (
            <button
              type="button"
              onClick={handleClearAll}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium text-rose-500 hover:bg-rose-500/10 cursor-pointer"
            >
              <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Clear All</span>
            </button>
          )}
        </div>

        {items.length === 0 ? (
          <div
            className="rounded-2xl border border-dashed p-8 text-center text-sm"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-muted)",
            }}
          >
            No synced clipboard items yet. Copy text on any synced device or use Quick Send above.
          </div>
        ) : (
          <div className="space-y-2.5">
            {items.map((item) => {
              const expanded = Boolean(expandedIds[item.id]);
              const isLong = item.text.length > 260 || item.text.split("\n").length > 4;
              const isReceived = item.direction === "receive";
              return (
                <article
                  key={item.id}
                  className="rounded-xl border p-3.5 space-y-2"
                  style={{
                    backgroundColor: "var(--bg-surface)",
                    borderColor: "var(--border-subtle)",
                  }}
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex items-center gap-2">
                      <span
                        className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full font-medium ${
                          isReceived
                            ? "bg-blue-500/15 text-blue-600 dark:text-blue-400"
                            : "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
                        }`}
                      >
                        {isReceived ? (
                          <ArrowDownLeft className="w-3 h-3" aria-hidden="true" />
                        ) : (
                          <ArrowUpRight className="w-3 h-3" aria-hidden="true" />
                        )}
                        {isReceived ? `From ${item.peerName}` : `To ${item.peerName}`}
                      </span>
                      <span style={{ color: "var(--text-muted)" }}>
                        {formatTime(item.createdAt)}
                      </span>
                      <span
                        className="px-1.5 py-0.5 rounded font-mono"
                        style={{
                          backgroundColor: "var(--bg-elevated)",
                          color: "var(--text-muted)",
                        }}
                      >
                        {formatLength(item.text)}
                      </span>
                    </div>

                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => handleCopyItem(item)}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-md border text-xs font-medium hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
                        style={{ borderColor: "var(--border-subtle)" }}
                      >
                        {copiedId === item.id ? (
                          <>
                            <Check className="w-3 h-3 text-emerald-500" aria-hidden="true" />
                            <span>Copied</span>
                          </>
                        ) : (
                          <>
                            <Copy className="w-3 h-3" aria-hidden="true" />
                            <span>Copy</span>
                          </>
                        )}
                      </button>
                      <button
                        type="button"
                        disabled={sending}
                        onClick={() => handleResendItem(item)}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-md border text-xs font-medium hover:bg-black/5 dark:hover:bg-white/5 disabled:opacity-50 cursor-pointer"
                        style={{ borderColor: "var(--border-subtle)" }}
                      >
                        <Send className="w-3 h-3" aria-hidden="true" />
                        <span>Re-send</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => handleDeleteItem(item.id)}
                        aria-label="Delete clipboard entry"
                        className="p-1 rounded-md text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                      >
                        <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
                      </button>
                    </div>
                  </div>

                  <pre
                    className={`m-0 text-xs font-mono whitespace-pre-wrap break-words rounded-lg p-2.5 ${
                      !expanded && isLong ? "line-clamp-4 overflow-hidden" : ""
                    }`}
                    style={{
                      backgroundColor: "var(--bg-canvas)",
                    }}
                  >
                    {item.text}
                  </pre>

                  {isLong && (
                    <button
                      type="button"
                      onClick={() =>
                        setExpandedIds((prev) => ({
                          ...prev,
                          [item.id]: !prev[item.id],
                        }))
                      }
                      className="text-xs font-medium hover:underline cursor-pointer"
                      style={{ color: "var(--brand-accent)" }}
                    >
                      {expanded ? "Show less" : "Show full text"}
                    </button>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
