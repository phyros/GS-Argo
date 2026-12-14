import { useEffect, useRef } from "react";
import { X, CheckCircle2, AlertCircle, Info } from "lucide-react";

export interface ToastItem {
  id: string;
  kind: "success" | "error" | "info";
  message: string;
}

interface ToastStackProps {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
  modalOpen: boolean;
}

function ToastCard({
  toast,
  index,
  onDismiss,
  modalOpen,
}: {
  toast: ToastItem;
  index: number;
  onDismiss: (id: string) => void;
  modalOpen: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const hoveredOrFocusedRef = useRef(false);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (modalOpen) {
      if (el.matches(":popover-open")) {
        el.hidePopover?.();
      }
      return;
    }
    try {
      if (!el.matches(":popover-open")) {
        el.showPopover?.();
      }
    } catch {
      // Fallback when popover API is polyfilled asynchronously
    }
  }, [modalOpen]);

  useEffect(() => {
    const timer = window.setInterval(() => {
      if (!hoveredOrFocusedRef.current && !modalOpen) {
        onDismiss(toast.id);
      }
    }, 5000);
    return () => window.clearInterval(timer);
  }, [toast.id, onDismiss, modalOpen]);

  const Icon =
    toast.kind === "success"
      ? CheckCircle2
      : toast.kind === "error"
        ? AlertCircle
        : Info;
  const iconColor =
    toast.kind === "success"
      ? "text-emerald-500"
      : toast.kind === "error"
        ? "text-rose-500"
        : "text-blue-500";

  return (
    <div
      ref={ref}
      id={`toast-${toast.id}`}
      {...({ popover: "manual" } as Record<string, string>)}
      className="argo-toast items-center gap-3 px-4 py-3 text-sm"
      style={{
        bottom: `${1.25 + index * 4.25}rem`,
      }}
      onFocus={() => {
        hoveredOrFocusedRef.current = true;
      }}
      onBlur={() => {
        hoveredOrFocusedRef.current = false;
      }}
      onMouseEnter={() => {
        hoveredOrFocusedRef.current = true;
      }}
      onMouseLeave={() => {
        hoveredOrFocusedRef.current = false;
      }}
    >
      <Icon className={`w-4 h-4 shrink-0 ${iconColor}`} aria-hidden="true" />
      <span className="flex-1 leading-snug">{toast.message}</span>
      <button
        type="button"
        aria-label="Close notification"
        onClick={() => onDismiss(toast.id)}
        className="p-1 rounded-md opacity-70 hover:opacity-100 cursor-pointer"
      >
        <X className="w-4 h-4" aria-hidden="true" />
      </button>
    </div>
  );
}

export function ToastStack({ toasts, onDismiss, modalOpen }: ToastStackProps) {
  const liveRef = useRef<HTMLDivElement>(null);
  const announcedIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (modalOpen) return;
    for (const t of toasts) {
      if (!announcedIdsRef.current.has(t.id)) {
        announcedIdsRef.current.add(t.id);
        const doc = document as Document & {
          ariaNotify?: (text: string) => void;
        };
        if (typeof doc.ariaNotify === "function") {
          doc.ariaNotify(t.message);
        } else if (liveRef.current) {
          liveRef.current.textContent = t.message;
        }
      }
    }
  }, [toasts, modalOpen]);

  return (
    <>
      <p className="inclusively-hidden">Screen reader notifications</p>
      <div
        ref={liveRef}
        id="argo-live-notifications"
        aria-live="polite"
        className="inclusively-hidden"
      />
      <div role="region" aria-label="Notifications">
        {toasts.map((t, idx) => (
          <ToastCard
            key={t.id}
            toast={t}
            index={idx}
            onDismiss={onDismiss}
            modalOpen={modalOpen}
          />
        ))}
      </div>
    </>
  );
}
