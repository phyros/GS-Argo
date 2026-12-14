import { useState, type FormEvent } from "react";
import { addPeerByIp } from "../lib/tauri";
import type { PeerView } from "../types/argo";
import { ModalDialog } from "./ModalDialog";

interface AddByIpModalProps {
  open: boolean;
  onClose: () => void;
  onAdded: (peer: PeerView) => void;
}

export function AddByIpModal({ open, onClose, onAdded }: AddByIpModalProps) {
  const [host, setHost] = useState("");
  const [port, setPort] = useState("53318");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const handleClose = () => {
    setError(null);
    onClose();
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setLoading(true);
    setError(null);
    try {
      const peer = await addPeerByIp(host.trim(), Number(port) || 53318);
      setHost("");
      onAdded(peer);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  return (
    <ModalDialog
      open={open}
      title="Add Device by IP"
      onClose={handleClose}
      allowBackdropDismiss
    >
      <form onSubmit={handleSubmit} className="space-y-4">
        <div className="space-y-1.5">
          <label htmlFor="manual-host" className="block text-sm font-medium">
            IP Address or Hostname
          </label>
          <input
            id="manual-host"
            type="text"
            required
            autoFocus
            placeholder="192.168.1.42"
            value={host}
            onChange={(e) => setHost(e.target.value)}
            className="w-full px-3 py-2 rounded-lg border text-sm"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          />
        </div>
        <div className="space-y-1.5">
          <label htmlFor="manual-port" className="block text-sm font-medium">
            Port
          </label>
          <input
            id="manual-port"
            type="number"
            min={1}
            max={65535}
            value={port}
            onChange={(e) => setPort(e.target.value)}
            className="w-full px-3 py-2 rounded-lg border text-sm"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          />
        </div>
        {error && (
          <p className="text-xs text-rose-500 m-0" role="alert">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={handleClose}
            className="px-4 py-2 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={loading || !host.trim()}
            className="px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer"
            style={{ backgroundColor: "var(--brand-accent)" }}
          >
            {loading ? "Connecting..." : "Connect"}
          </button>
        </div>
      </form>
    </ModalDialog>
  );
}
