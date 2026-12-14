import { useEffect, useState } from "react";
import { ModalDialog } from "./ModalDialog";
import type { PairingPinPrompt } from "../types/argo";

interface PairingPinDisplayModalProps {
  prompt: PairingPinPrompt | null;
  onClose: () => void;
}

export function PairingPinDisplayModal({
  prompt,
  onClose,
}: PairingPinDisplayModalProps) {
  const [secondsLeft, setSecondsLeft] = useState(120);

  useEffect(() => {
    if (!prompt) return;
    const update = () => {
      const rem = Math.max(0, prompt.expiresAt - Math.floor(Date.now() / 1000));
      setSecondsLeft(rem);
    };
    update();
    const id = window.setInterval(update, 1000);
    return () => window.clearInterval(id);
  }, [prompt]);

  return (
    <ModalDialog
      open={Boolean(prompt)}
      title="Pairing Request"
      onClose={onClose}
    >
      {prompt && (
        <div className="space-y-4">
          <p className="text-sm m-0" style={{ color: "var(--text-muted)" }}>
            <strong>{prompt.peerName}</strong> wants to pair with this PC. Enter this
            6-digit PIN on <strong>{prompt.peerName}</strong>:
          </p>
          <div
            className="text-center text-3xl font-mono font-bold tracking-[0.35em] py-4 rounded-xl border"
            style={{
              backgroundColor: "var(--bg-elevated)",
              borderColor: "var(--border-subtle)",
            }}
          >
            {prompt.pin}
          </div>
          <p className="text-xs text-center m-0" style={{ color: "var(--text-muted)" }}>
            Expires in {secondsLeft}s
          </p>
          <div className="flex justify-end">
            <button
              type="button"
              autoFocus
              onClick={onClose}
              className="px-4 py-2 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
              style={{ borderColor: "var(--border-subtle)" }}
            >
              Dismiss
            </button>
          </div>
        </div>
      )}
    </ModalDialog>
  );
}
