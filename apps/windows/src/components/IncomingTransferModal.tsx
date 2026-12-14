import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { formatBytes, respondIncomingTransfer } from "../lib/tauri";
import type { IncomingTransferPrompt } from "../types/argo";
import { ModalDialog } from "./ModalDialog";

interface IncomingTransferModalProps {
  prompt: IncomingTransferPrompt | null;
  onResolved: (accepted: boolean) => void;
}

export function IncomingTransferModal({
  prompt,
  onResolved,
}: IncomingTransferModalProps) {
  const [destDir, setDestDir] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (prompt) {
      setDestDir(prompt.destinationDir);
    }
  }, [prompt]);

  const handleDecision = async (accept: boolean) => {
    if (!prompt) return;
    setBusy(true);
    try {
      const override =
        accept && destDir && destDir !== prompt.destinationDir ? destDir : null;
      await respondIncomingTransfer(prompt.transferId, accept, override);
      onResolved(accept);
    } finally {
      setBusy(false);
    }
  };

  const changeDest = async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (typeof dir === "string") {
      setDestDir(dir);
    }
  };

  return (
    <ModalDialog
      open={Boolean(prompt)}
      title="Incoming Transfer"
      onClose={() => {
        if (prompt && !busy) {
          handleDecision(false).catch(() => {});
        }
      }}
    >
      {prompt && (
        <div className="space-y-4">
          <p className="text-sm m-0">
            <strong>{prompt.peerName}</strong> wants to send{" "}
            <strong>{prompt.rootName}</strong> ({formatBytes(prompt.totalBytes)},{" "}
            {prompt.fileCount} file{prompt.fileCount === 1 ? "" : "s"}).
          </p>

          <div className="space-y-1.5">
            <span className="block text-xs font-medium" style={{ color: "var(--text-muted)" }}>
              Destination folder
            </span>
            <div className="flex items-center gap-2">
              <code
                className="flex-1 text-xs px-3 py-2 rounded-lg border truncate"
                style={{
                  backgroundColor: "var(--bg-canvas)",
                  borderColor: "var(--border-subtle)",
                }}
              >
                {destDir}
              </code>
              <button
                type="button"
                onClick={changeDest}
                className="px-3 py-2 rounded-lg text-xs font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                Change
              </button>
            </div>
          </div>

          <div className="flex justify-end gap-2">
            <button
              type="button"
              autoFocus
              disabled={busy}
              onClick={() => handleDecision(false)}
              className="px-4 py-2 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
              style={{ borderColor: "var(--border-subtle)" }}
            >
              Decline
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => handleDecision(true)}
              className="px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer"
              style={{ backgroundColor: "var(--brand-accent)" }}
            >
              Accept
            </button>
          </div>
        </div>
      )}
    </ModalDialog>
  );
}
