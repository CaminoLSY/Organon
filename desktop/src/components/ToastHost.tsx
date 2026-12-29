import { useEffect } from 'react';
import type { ToastItem, ToastKind } from '../types';
import { CheckIcon, CloseIcon, InfoIcon, WarningIcon } from '../icons';

const AUTO_DISMISS_MS = 4500;

function ToastGlyph({ kind }: { kind: ToastKind }) {
  if (kind === 'success') return <CheckIcon size={13} />;
  if (kind === 'warning' || kind === 'error') return <WarningIcon size={13} />;
  return <InfoIcon size={13} />;
}

function ToastCard({ toast, onDismiss }: { toast: ToastItem; onDismiss: (id: string) => void }) {
  useEffect(() => {
    const timer = window.setTimeout(() => onDismiss(toast.id), AUTO_DISMISS_MS);
    return () => window.clearTimeout(timer);
  }, [toast.id, onDismiss]);

  return (
    <div className={`toast toast-${toast.kind}`} role="status">
      <span className="toast-mark" aria-hidden="true">
        <ToastGlyph kind={toast.kind} />
      </span>
      <div className="toast-content">
        <div className="toast-title">{toast.title}</div>
        {toast.message ? <div className="toast-message">{toast.message}</div> : null}
      </div>
      {toast.action ? (
        <button
          type="button"
          className="toast-action"
          onClick={() => {
            toast.action?.onClick();
            onDismiss(toast.id);
          }}
        >
          {toast.action.label}
        </button>
      ) : null}
      <button type="button" className="toast-close" onClick={() => onDismiss(toast.id)} aria-label="Dismiss notification">
        <CloseIcon size={12} />
      </button>
    </div>
  );
}

export function ToastHost({
  toasts,
  onDismiss,
  lifted = false,
}: {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
  lifted?: boolean;
}) {
  return (
    <div
      className={`toast-host ${lifted ? 'is-lifted' : ''}`}
      role="region"
      aria-live="polite"
      aria-label="Notifications"
    >
      {toasts.map((toast) => (
        <ToastCard key={toast.id} toast={toast} onDismiss={onDismiss} />
      ))}
    </div>
  );
}
