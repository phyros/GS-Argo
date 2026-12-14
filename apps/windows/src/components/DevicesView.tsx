import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Wifi } from "lucide-react";
import { isTauri, sendPaths } from "../lib/tauri";
import type { PeerView } from "../types/argo";
import { DeviceCard } from "./DeviceCard";

interface DevicesViewProps {
  peers: PeerView[];
  onPair: (peer: PeerView) => void;
  onOpenFileManager: (peer: PeerView) => void;
  onOpenSettings: (peer: PeerView) => void;
  onNotify: (kind: "success" | "error" | "info", message: string) => void;
}

function findPeerIdAtPoint(physicalX: number, physicalY: number): string | null {
  const scale = window.devicePixelRatio || 1;
  const x = physicalX / scale;
  const y = physicalY / scale;
  const els = document.elementsFromPoint(x, y);
  for (const el of els) {
    const card = (el as HTMLElement).closest?.("[data-peer-id]") as HTMLElement | null;
    if (card?.dataset.peerId) {
      return card.dataset.peerId;
    }
  }
  return null;
}

export function DevicesView({
  peers,
  onPair,
  onOpenFileManager,
  onOpenSettings,
  onNotify,
}: DevicesViewProps) {
  const [dragTargetPeerId, setDragTargetPeerId] = useState<string | null>(null);
  const peersRef = useRef(peers);
  const onNotifyRef = useRef(onNotify);
  const lastDropRef = useRef<{ key: string; at: number } | null>(null);

  useEffect(() => {
    peersRef.current = peers;
  }, [peers]);

  useEffect(() => {
    onNotifyRef.current = onNotify;
  }, [onNotify]);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (cancelled) return;
        const payload = event.payload;
        if (payload.type === "over" || payload.type === "enter") {
          const hit = findPeerIdAtPoint(payload.position.x, payload.position.y);
          setDragTargetPeerId(hit);
        } else if (payload.type === "leave") {
          setDragTargetPeerId(null);
        } else if (payload.type === "drop") {
          const hit = findPeerIdAtPoint(payload.position.x, payload.position.y);
          setDragTargetPeerId(null);
          if (!hit || payload.paths.length === 0) return;

          const dedupeKey = `${hit}::${payload.paths.join("|")}`;
          const now = Date.now();
          if (
            lastDropRef.current &&
            lastDropRef.current.key === dedupeKey &&
            now - lastDropRef.current.at < 500
          ) {
            return;
          }
          lastDropRef.current = { key: dedupeKey, at: now };

          const peer = peersRef.current.find((p) => p.deviceId === hit);
          if (!peer) return;
          if (!peer.paired) {
            onNotifyRef.current("info", `Pair with ${peer.name} before sending files.`);
            return;
          }
          if (!peer.online) {
            onNotifyRef.current("error", `${peer.name} is currently offline.`);
            return;
          }

          onNotifyRef.current(
            "info",
            `Offering ${payload.paths.length} item(s) to ${peer.name}...`
          );
          sendPaths(peer.deviceId, payload.paths).catch((err) => {
            onNotifyRef.current("error", `Send failed: ${String(err)}`);
          });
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
  }, []);

  const handleSendFiles = async (peer: PeerView) => {
    try {
      const selected = await openDialog({ multiple: true, directory: false });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      if (paths.length === 0) return;
      onNotify("info", `Offering ${paths.length} file(s) to ${peer.name}...`);
      await sendPaths(peer.deviceId, paths);
    } catch (err) {
      onNotify("error", `Send failed: ${String(err)}`);
    }
  };

  const handleSendFolder = async (peer: PeerView) => {
    try {
      const selected = await openDialog({ multiple: false, directory: true });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      if (paths.length === 0) return;
      onNotify("info", `Offering folder to ${peer.name}...`);
      await sendPaths(peer.deviceId, paths);
    } catch (err) {
      onNotify("error", `Send failed: ${String(err)}`);
    }
  };

  if (peers.length === 0) {
    return (
      <div
        className="rounded-2xl border border-dashed p-12 text-center flex flex-col items-center justify-center gap-3"
        style={{
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div
          className="w-12 h-12 rounded-2xl flex items-center justify-center"
          style={{ backgroundColor: "var(--bg-elevated)" }}
        >
          <Wifi className="w-6 h-6" style={{ color: "var(--brand-accent)" }} aria-hidden="true" />
        </div>
        <h2 className="text-base font-semibold m-0">Searching for Argo devices on your LAN…</h2>
        <p className="text-sm max-w-md m-0" style={{ color: "var(--text-muted)" }}>
          Open Argo on another Windows PC or Android phone on the same Wi-Fi / LAN, or click{" "}
          <strong>Add by IP</strong> in the header if multicast discovery is filtered.
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-3">
      <p className="text-xs m-0" style={{ color: "var(--text-muted)" }}>
        Drag and drop files or folders directly onto any paired online device card, or click{" "}
        <strong>Send Files</strong> / <strong>Folder</strong>.
      </p>
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {peers.map((peer) => (
          <DeviceCard
            key={peer.deviceId}
            peer={peer}
            isDragTarget={dragTargetPeerId === peer.deviceId}
            onPair={onPair}
            onSendFiles={handleSendFiles}
            onSendFolder={handleSendFolder}
            onOpenFileManager={onOpenFileManager}
            onOpenSettings={onOpenSettings}
          />
        ))}
      </div>
    </div>
  );
}
