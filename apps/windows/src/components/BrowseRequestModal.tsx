import { useState } from "react";
import { respondBrowseRequest } from "../lib/tauri";
import type { IncomingBrowsePrompt } from "../types/argo";
import { ModalDialog } from "./ModalDialog";

interface BrowseRequestModalProps {
  prompt: IncomingBrowsePrompt | null;
  onResolved: (allowed: boolean) => void;
}

export function BrowseRequestModal({
  prompt,
  onResolved,
}: BrowseRequestModalProps) {
  const [busy, setBusy] = useState(false);

  const handleDecision = async (allow: boolean) => {
    if (!prompt) return;
    setBusy(true);
    try {
      await respondBrowseRequest(prompt.sessionId, allow);
      onResolved(allow);
    } finally {
      setBusy(false);
    }
  };

  return (
    <ModalDialog
      open={Boolean(prompt)}
      title="Remote File Manager Request"
      onClose={() => {
        if (prompt && !busy) {
          handleDecision(false).catch(() => {});
        }
      }}
    >
      {prompt && (
        <div className="space-y-4">
          <p className="text-sm m-0">
            <strong>{prompt.peerName}</strong> wants to open File Manager to browse,
            upload, and download files on this computer.
          </p>
          <p className="text-xs m-0" style={{ color: "var(--text-muted)" }}>
            You can disconnect their session at any time from the top banner, or set
            this device&apos;s incoming policy to <em>Auto-accept</em> in device
            settings to skip this prompt.
          </p>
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
              Allow
            </button>
          </div>
        </div>
      )}
    </ModalDialog>
  );
}
