import { useState, type FormEvent } from "react";
import { submitPairingPin } from "../lib/tauri";
import type { PairingStartResult, PeerView } from "../types/argo";
import { ModalDialog } from "./ModalDialog";

interface PairingPinEntryModalProps {
  session: PairingStartResult | null;
  onClose: () => void;
  onPaired: (peer: PeerView) => void;
}

export function PairingPinEntryModal({
  session,
  onClose,
  onPaired,
}: PairingPinEntryModalProps) {
  const [pin, setPin] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const handleClose = () => {
    setPin("");
    setError(null);
    onClose();
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!session) return;
    setSubmitting(true);
    setError(null);
    try {
      const peer = await submitPairingPin(session.sessionId, pin.trim());
      setPin("");
      onPaired(peer);
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <ModalDialog
      open={Boolean(session)}
      title={session ? `Pair with ${session.peerName}` : "Pair Device"}
      onClose={handleClose}
    >
      {session && (
        <form onSubmit={handleSubmit} className="space-y-4">
          <p className="text-sm m-0" style={{ color: "var(--text-muted)" }}>
            Enter the 6-digit PIN displayed on <strong>{session.peerName}</strong>.
          </p>
          <input
            type="text"
            inputMode="numeric"
            pattern="[0-9]{6}"
            maxLength={6}
            required
            autoFocus
            placeholder="000000"
            value={pin}
            onChange={(e) => setPin(e.target.value.replace(/\D/g, "").slice(0, 6))}
            className="w-full text-center text-2xl font-mono tracking-[0.35em] px-4 py-3 rounded-xl border"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          />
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
              disabled={submitting || pin.length !== 6}
              className="px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer"
              style={{ backgroundColor: "var(--brand-accent)" }}
            >
              {submitting ? "Verifying..." : "Pair"}
            </button>
          </div>
        </form>
      )}
    </ModalDialog>
  );
}
