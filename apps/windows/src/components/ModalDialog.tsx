import { useEffect, useId, useRef, type ReactNode } from "react";

interface ModalDialogProps {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  allowBackdropDismiss?: boolean;
  preventEscDismiss?: boolean;
}

/**
 * Accessible native <dialog> wrapper following Modern Web Guidance:
 * - Opens via showModal() (no manual role="dialog", aria-modal, focus trap, or Esc handler)
 * - Resets dialog.returnValue on close so stale return values never leak
 */
export function ModalDialog({
  open,
  title,
  onClose,
  children,
  allowBackdropDismiss = false,
  preventEscDismiss = false,
}: ModalDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    const handleClose = () => {
      dialog.returnValue = "";
      onClose();
    };

    const handleCancel = (e: Event) => {
      if (preventEscDismiss) {
        e.preventDefault();
      }
    };

    dialog.addEventListener("close", handleClose);
    dialog.addEventListener("cancel", handleCancel);
    return () => {
      dialog.removeEventListener("close", handleClose);
      dialog.removeEventListener("cancel", handleCancel);
    };
  }, [onClose, preventEscDismiss]);

  // Fallback light-dismiss when closedby="any" is unavailable
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog || !allowBackdropDismiss || "closedBy" in HTMLDialogElement.prototype) {
      return;
    }
    const outside = (e: PointerEvent) => {
      const r = dialog.getBoundingClientRect();
      return (
        e.clientX < r.left ||
        e.clientX > r.right ||
        e.clientY < r.top ||
        e.clientY > r.bottom
      );
    };
    let pressedOutside = false;
    const onDown = (e: PointerEvent) => {
      pressedOutside = outside(e);
    };
    const onUp = (e: PointerEvent) => {
      if (pressedOutside && outside(e)) {
        dialog.close();
      }
    };
    dialog.addEventListener("pointerdown", onDown);
    dialog.addEventListener("pointerup", onUp);
    return () => {
      dialog.removeEventListener("pointerdown", onDown);
      dialog.removeEventListener("pointerup", onUp);
    };
  }, [allowBackdropDismiss]);

  const closedByValue = preventEscDismiss
    ? "none"
    : allowBackdropDismiss
      ? "any"
      : "closerequest";

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby={titleId}
      className="argo-dialog"
      {...({ closedby: closedByValue } as Record<string, string>)}
    >
      <div
        className="flex items-center justify-between px-5 py-4 border-b"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        <h1 id={titleId} className="text-base font-semibold m-0">
          {title}
        </h1>
      </div>
      <div className="p-5">{children}</div>
    </dialog>
  );
}
