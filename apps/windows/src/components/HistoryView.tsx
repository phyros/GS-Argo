import { ArrowDownLeft, ArrowUpRight, FolderOpen } from "lucide-react";
import { formatBytes, openFolder } from "../lib/tauri";
import type { TransferRecord } from "../types/argo";

interface HistoryViewProps {
  records: TransferRecord[];
}

export function HistoryView({ records }: HistoryViewProps) {
  if (records.length === 0) {
    return (
      <div
        className="rounded-2xl border p-10 text-center text-sm"
        style={{
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
          color: "var(--text-muted)",
        }}
      >
        No transfer history yet.
      </div>
    );
  }

  const badgeStyle = (status: TransferRecord["status"]) => {
    switch (status) {
      case "completed":
        return "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400";
      case "rejected":
      case "failed":
        return "bg-rose-500/15 text-rose-600 dark:text-rose-400";
      case "cancelled":
        return "bg-amber-500/15 text-amber-600 dark:text-amber-400";
      default:
        return "bg-blue-500/15 text-blue-600 dark:text-blue-400";
    }
  };

  return (
    <div
      className="rounded-2xl border overflow-hidden"
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="divide-y" style={{ borderColor: "var(--border-subtle)" }}>
        {records.map((rec) => {
          const Icon = rec.direction === "send" ? ArrowUpRight : ArrowDownLeft;
          const date = new Date(rec.createdAt * 1000).toLocaleString();
          return (
            <div
              key={rec.transferId}
              className="flex items-center justify-between gap-4 px-4 py-3 text-sm"
            >
              <div className="flex items-center gap-3 min-w-0">
                <div
                  className="w-9 h-9 rounded-lg flex items-center justify-center shrink-0"
                  style={{ backgroundColor: "var(--bg-elevated)" }}
                >
                  <Icon
                    className="w-4 h-4"
                    style={{ color: "var(--brand-accent)" }}
                    aria-hidden="true"
                  />
                </div>
                <div className="min-w-0">
                  <div className="font-medium truncate">{rec.rootName}</div>
                  <div className="text-xs truncate" style={{ color: "var(--text-muted)" }}>
                    {rec.direction === "send" ? "Sent to" : "From"} {rec.peerName} •{" "}
                    {rec.fileCount} file(s) • {formatBytes(rec.totalBytes)} • {date}
                  </div>
                  {rec.errorMessage && (
                    <div className="text-xs text-rose-500 truncate">{rec.errorMessage}</div>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-2 shrink-0">
                <span
                  className={`text-xs px-2 py-0.5 rounded-full font-medium capitalize ${badgeStyle(
                    rec.status
                  )}`}
                >
                  {rec.status.replace("_", " ")}
                </span>
                {rec.destinationDir && rec.status === "completed" && (
                  <button
                    type="button"
                    onClick={() => openFolder(rec.destinationDir!).catch(() => {})}
                    aria-label={`Open folder for ${rec.rootName}`}
                    className="p-1.5 rounded-lg border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
                    style={{ borderColor: "var(--border-subtle)" }}
                  >
                    <FolderOpen className="w-4 h-4" aria-hidden="true" />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
