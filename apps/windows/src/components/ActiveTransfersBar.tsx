import { ArrowDownLeft, ArrowUpRight, X } from "lucide-react";
import { cancelTransfer, formatBytes } from "../lib/tauri";
import type { ActiveTransferProgress } from "../types/argo";

interface ActiveTransfersBarProps {
  transfers: ActiveTransferProgress[];
}

export function ActiveTransfersBar({ transfers }: ActiveTransfersBarProps) {
  if (transfers.length === 0) return null;

  return (
    <section
      aria-label="Active transfers"
      className="px-5 py-3 border-b space-y-2.5"
      style={{
        backgroundColor: "var(--bg-elevated)",
        borderColor: "var(--border-subtle)",
      }}
    >
      {transfers.map((t) => {
        const pct =
          t.totalBytes > 0
            ? Math.min(100, Math.round((t.bytesTransferred / t.totalBytes) * 100))
            : 100;
        const DirIcon = t.direction === "send" ? ArrowUpRight : ArrowDownLeft;

        return (
          <div
            key={t.transferId}
            className="rounded-xl border px-3.5 py-2.5 space-y-1.5"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
            }}
          >
            <div className="flex items-center justify-between gap-3 text-xs">
              <div className="flex items-center gap-2 min-w-0">
                <DirIcon
                  className="w-4 h-4 shrink-0"
                  style={{ color: "var(--brand-accent)" }}
                  aria-hidden="true"
                />
                <span className="font-semibold truncate">{t.rootName}</span>
                <span style={{ color: "var(--text-muted)" }}>
                  {t.direction === "send" ? "to" : "from"} {t.peerName}
                </span>
              </div>
              <div className="flex items-center gap-3 shrink-0" style={{ color: "var(--text-muted)" }}>
                <span>
                  {formatBytes(t.bytesTransferred)} / {formatBytes(t.totalBytes)} ({pct}%)
                </span>
                <span>{formatBytes(t.speedBytesPerSec)}/s</span>
                <button
                  type="button"
                  onClick={() => cancelTransfer(t.transferId).catch(() => {})}
                  aria-label={`Cancel ${t.rootName}`}
                  className="p-1 rounded hover:bg-rose-500/15 text-rose-500 cursor-pointer"
                >
                  <X className="w-3.5 h-3.5" aria-hidden="true" />
                </button>
              </div>
            </div>
            <progress
              value={t.bytesTransferred}
              max={Math.max(1, t.totalBytes)}
              className="w-full h-1.5 rounded-full overflow-hidden"
            />
          </div>
        );
      })}
    </section>
  );
}
