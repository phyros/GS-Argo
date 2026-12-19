import { useEffect, useState, type FormEvent } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { setPeerClipboardSync, setPeerPolicy, unpairPeer } from "../lib/tauri";
import type { ConflictPolicy, IncomingPolicy, PeerView } from "../types/argo";
import { ModalDialog } from "./ModalDialog";

interface PeerSettingsModalProps {
  peer: PeerView | null;
  onClose: () => void;
  onUpdated: (peer: PeerView) => void;
  onUnpaired: (deviceId: string) => void;
}

export function PeerSettingsModal({
  peer,
  onClose,
  onUpdated,
  onUnpaired,
}: PeerSettingsModalProps) {
  const [incomingPolicy, setIncomingPolicy] = useState<IncomingPolicy>("ask");
  const [conflictPolicy, setConflictPolicy] =
    useState<ConflictPolicy>("auto_rename");
  const [destinationDir, setDestinationDir] = useState("");
  const [clipboardSync, setClipboardSync] = useState(true);
  const [confirmUnpair, setConfirmUnpair] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (peer) {
      setIncomingPolicy(peer.incomingPolicy);
      setConflictPolicy(peer.conflictPolicy);
      setDestinationDir(peer.destinationDir ?? "");
      setClipboardSync(peer.clipboardSync);
      setConfirmUnpair(false);
    }
  }, [peer]);

  const browseDest = async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (typeof dir === "string") {
      setDestinationDir(dir);
    }
  };

  const handleSave = async (e: FormEvent) => {
    e.preventDefault();
    if (!peer) return;
    setSaving(true);
    try {
      let updated = await setPeerPolicy(
        peer.deviceId,
        incomingPolicy,
        destinationDir.trim() ? destinationDir.trim() : null,
        conflictPolicy
      );
      if (clipboardSync !== peer.clipboardSync) {
        updated = await setPeerClipboardSync(peer.deviceId, clipboardSync);
      }
      onUpdated(updated);
      onClose();
    } finally {
      setSaving(false);
    }
  };

  const handleUnpair = async () => {
    if (!peer) return;
    setSaving(true);
    try {
      await unpairPeer(peer.deviceId);
      onUnpaired(peer.deviceId);
      onClose();
    } finally {
      setSaving(false);
    }
  };

  return (
    <ModalDialog
      open={Boolean(peer)}
      title={peer ? `${peer.name} Settings` : "Device Settings"}
      onClose={onClose}
      allowBackdropDismiss
    >
      {peer && (
        <form onSubmit={handleSave} className="space-y-4">
          <div className="space-y-1.5">
            <label htmlFor="peer-policy" className="block text-sm font-medium">
              Incoming Transfer Policy
            </label>
            <select
              id="peer-policy"
              value={incomingPolicy}
              onChange={(e) =>
                setIncomingPolicy(e.target.value as IncomingPolicy)
              }
              className="w-full px-3 py-2 rounded-lg border text-sm"
              style={{
                backgroundColor: "var(--bg-canvas)",
                borderColor: "var(--border-subtle)",
              }}
            >
              <option value="ask">Ask before saving (default)</option>
              <option value="auto_accept">Auto-accept</option>
              <option value="block">Block silently</option>
            </select>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="peer-conflict" className="block text-sm font-medium">
              File Conflict Handling
            </label>
            <select
              id="peer-conflict"
              value={conflictPolicy}
              onChange={(e) =>
                setConflictPolicy(e.target.value as ConflictPolicy)
              }
              className="w-full px-3 py-2 rounded-lg border text-sm"
              style={{
                backgroundColor: "var(--bg-canvas)",
                borderColor: "var(--border-subtle)",
              }}
            >
              <option value="auto_rename">Auto-rename (file (1).ext)</option>
              <option value="overwrite">Overwrite existing</option>
              <option value="skip">Skip existing</option>
            </select>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="peer-dest" className="block text-sm font-medium">
              Custom Destination Folder (optional)
            </label>
            <div className="flex gap-2">
              <input
                id="peer-dest"
                type="text"
                placeholder="Default (Downloads\\Argo\\DeviceName)"
                value={destinationDir}
                onChange={(e) => setDestinationDir(e.target.value)}
                className="flex-1 px-3 py-2 rounded-lg border text-sm"
                style={{
                  backgroundColor: "var(--bg-canvas)",
                  borderColor: "var(--border-subtle)",
                }}
              />
              <button
                type="button"
                onClick={browseDest}
                className="px-3 py-2 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                Browse
              </button>
            </div>
          </div>

          <label className="flex items-center gap-2.5 text-sm cursor-pointer">
            <input
              type="checkbox"
              checked={clipboardSync}
              onChange={(e) => setClipboardSync(e.target.checked)}
              className="w-4 h-4"
            />
            <span>Sync clipboard with this device</span>
          </label>

          <div
            className="pt-3 border-t flex items-center justify-between gap-2"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            {confirmUnpair ? (
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={handleUnpair}
                  disabled={saving}
                  className="px-3 py-1.5 rounded-lg text-xs font-medium bg-rose-600 text-white cursor-pointer"
                >
                  Confirm Unpair
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmUnpair(false)}
                  className="px-2.5 py-1.5 rounded-lg text-xs font-medium border cursor-pointer"
                  style={{ borderColor: "var(--border-subtle)" }}
                >
                  Keep
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmUnpair(true)}
                className="px-3 py-1.5 rounded-lg text-xs font-medium text-rose-500 hover:bg-rose-500/10 cursor-pointer"
              >
                Unpair Device
              </button>
            )}

            <div className="flex gap-2">
              <button
                type="button"
                onClick={onClose}
                className="px-4 py-2 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
                style={{ borderColor: "var(--border-subtle)" }}
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={saving}
                className="px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer"
                style={{ backgroundColor: "var(--brand-accent)" }}
              >
                Save
              </button>
            </div>
          </div>
        </form>
      )}
    </ModalDialog>
  );
}
