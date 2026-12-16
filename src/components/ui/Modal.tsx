import { type ReactNode, useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";

interface ModalProps {
  isOpen: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  maxWidthClassName?: string;
  compact?: boolean;
  backdropClassName?: string;
}

export function Modal({
  isOpen,
  onClose,
  title,
  children,
  footer,
  maxWidthClassName = "max-w-lg",
  compact = false,
  backdropClassName = "bg-black/25 backdrop-blur-sm",
}: ModalProps) {
  const overlayRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!isOpen) return;

    const handleEscape = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };

    document.addEventListener("keydown", handleEscape);
    return () => document.removeEventListener("keydown", handleEscape);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  const modalContent = (
    <div
      ref={overlayRef}
      className={`fixed inset-0 z-50 flex items-center justify-center transition-all ${backdropClassName}`}
      style={{ zIndex: 50 }}
      onClick={(e) => {
        if (e.target === overlayRef.current) onClose();
      }}
    >
      <div className={`flex ${compact ? "max-h-[96vh]" : "max-h-[90vh]"} w-full ${maxWidthClassName} flex-col rounded-lg bg-surface shadow-2xl`}>
        <div className={`flex items-center justify-between border-b border-border ${compact ? "px-5 py-3" : "px-6 py-4"}`}>
          <h2 className="text-lg font-semibold text-text-primary">{title}</h2>
          <button
            onClick={onClose}
            className="rounded-md p-1 text-text-muted transition-colors hover:bg-secondary-bg hover:text-text-primary"
          >
            <X size={18} />
          </button>
        </div>
        <div className={`flex-1 overflow-y-auto overflow-x-hidden ${compact ? "px-5 py-3" : "px-6 py-4"}`}>{children}</div>
        {footer && (
          <div className={`flex shrink-0 items-center justify-end gap-3 border-t border-border ${compact ? "px-5 py-3" : "px-6 py-4"}`}>
            {footer}
          </div>
        )}
      </div>
    </div>
  );

  return typeof document !== "undefined"
    ? createPortal(modalContent, document.body)
    : modalContent;
}
