import {
  Laptop,
  Smartphone,
  Monitor,
  ShieldCheck,
  Link2,
  Send,
  FolderUp,
  FolderSync,
  SlidersHorizontal,
} from "lucide-react";
import type { PeerView } from "../types/argo";

interface DeviceCardProps {
  peer: PeerView;
  isDragTarget: boolean;
  onPair: (peer: PeerView) => void;
  onSendFiles: (peer: PeerView) => void;
  onSendFolder: (peer: PeerView) => void;
  onOpenFileManager: (peer: PeerView) => void;
  onOpenSettings: (peer: PeerView) => void;
}

export function DeviceCard({
  peer,
  isDragTarget,
  onPair,
  onSendFiles,
  onSendFolder,
  onOpenFileManager,
  onOpenSettings,
}: DeviceCardProps) {
  const OsIcon =
    peer.os === "android"
      ? Smartphone
      : peer.os === "windows"
        ? Laptop
        : Monitor;

  const policyLabel =
    peer.incomingPolicy === "auto_accept"
      ? "Auto-accept"
      : peer.incomingPolicy === "block"
        ? "Blocked"
        : "Ask";

  return (
    <article
      data-peer-id={peer.deviceId}
      className={`rounded-2xl border p-4 transition-all flex flex-col justify-between gap-4 ${
        isDragTarget ? "ring-2 scale-[1.01]" : ""
      }`}
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: isDragTarget ? "var(--brand-accent)" : "var(--border-subtle)",
        boxShadow: isDragTarget
          ? "0 0 0 3px color-mix(in srgb, var(--brand-accent) 20%, transparent)"
          : undefined,
      }}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-3 min-w-0">
          <div
            className="w-11 h-11 rounded-xl flex items-center justify-center shrink-0"
            style={{ backgroundColor: "var(--bg-elevated)" }}
          >
            <OsIcon className="w-5 h-5" style={{ color: "var(--brand-accent)" }} aria-hidden="true" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h2 className="text-base font-semibold truncate m-0">{peer.name}</h2>
              <span
                className={`inline-flex items-center gap-1 text-xs px-2 py-0.5 rounded-full font-medium ${
                  peer.online
                    ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
                    : "bg-slate-500/15 text-slate-500 dark:text-slate-400"
                }`}
              >
                <span
                  className={`w-1.5 h-1.5 rounded-full ${
                    peer.online ? "bg-emerald-500" : "bg-slate-400"
                  }`}
                />
                {peer.online ? "Online" : "Offline"}
              </span>
            </div>
            <p className="text-xs font-mono truncate mt-0.5 mb-0" style={{ color: "var(--text-muted)" }}>
              {peer.displayId}
              {peer.ip ? ` • ${peer.ip}:${peer.port ?? 53318}` : ""}
            </p>
          </div>
        </div>

        {peer.paired && (
          <button
            type="button"
            onClick={() => onOpenSettings(peer)}
            aria-label={`Settings for ${peer.name}`}
            className="p-1.5 rounded-lg hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
            style={{ color: "var(--text-muted)" }}
          >
            <SlidersHorizontal className="w-4 h-4" aria-hidden="true" />
          </button>
        )}
      </div>

      {isDragTarget && (
        <div
          className="text-xs font-medium text-center py-2 rounded-lg border border-dashed"
          style={{
            borderColor: "var(--brand-accent)",
            color: "var(--brand-accent)",
          }}
        >
          {peer.paired
            ? `Drop files or folders to send to ${peer.name}`
            : `Pair with ${peer.name} first before sending`}
        </div>
      )}

      <div className="flex items-center justify-between gap-2 flex-wrap pt-1">
        <div className="flex items-center gap-2 text-xs">
          {peer.paired ? (
            <>
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-blue-500/10 text-blue-600 dark:text-blue-400 font-medium">
                <ShieldCheck className="w-3.5 h-3.5" aria-hidden="true" />
                Paired
              </span>
              <span
                className="px-2 py-0.5 rounded-md font-medium"
                style={{
                  backgroundColor: "var(--bg-elevated)",
                  color: "var(--text-muted)",
                }}
              >
                Incoming: {policyLabel}
              </span>
            </>
          ) : (
            <span
              className="px-2 py-0.5 rounded-md font-medium"
              style={{
                backgroundColor: "var(--bg-elevated)",
                color: "var(--text-muted)",
              }}
            >
              Not paired
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {peer.paired ? (
            <>
              <button
                type="button"
                disabled={!peer.online}
                onClick={() => onSendFiles(peer)}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium text-white disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
                style={{ backgroundColor: "var(--brand-accent)" }}
              >
                <Send className="w-3.5 h-3.5" aria-hidden="true" />
                <span>Send Files</span>
              </button>
              <button
                type="button"
                disabled={!peer.online}
                onClick={() => onSendFolder(peer)}
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border disabled:opacity-45 hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer disabled:cursor-not-allowed"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                <FolderUp className="w-3.5 h-3.5" aria-hidden="true" />
                <span>Folder</span>
              </button>
              <button
                type="button"
                disabled={!peer.online}
                onClick={() => onOpenFileManager(peer)}
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border disabled:opacity-45 hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer disabled:cursor-not-allowed"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                <FolderSync className="w-3.5 h-3.5" aria-hidden="true" />
                <span>Browse</span>
              </button>
            </>
          ) : (
            <button
              type="button"
              disabled={!peer.online}
              onClick={() => onPair(peer)}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium text-white disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
              style={{ backgroundColor: "var(--brand-accent)" }}
            >
              <Link2 className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Pair</span>
            </button>
          )}
        </div>
      </div>
    </article>
  );
}
