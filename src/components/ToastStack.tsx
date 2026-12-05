import { useEffect, useRef } from 'react';
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  Info,
  RotateCw,
  X,
} from 'lucide-react';
import type { ToastItem } from '../lib/types';
import { useBoardStore } from '../store/boardStore';

const DEFAULT_SUCCESS_DURATION_MS = 3200;

function getToastVisual(kind: ToastItem['kind']) {
  switch (kind) {
    case 'success':
      return {
        icon: CheckCircle2,
        iconClass: 'text-[var(--status-open)]',
        borderClass: 'border-[var(--border-default)]',
      };
    case 'warning':
      return {
        icon: AlertTriangle,
        iconClass: 'text-[var(--status-warning)]',
        borderClass: 'border-[var(--border-default)]',
      };
    case 'error':
      return {
        icon: AlertCircle,
        iconClass: 'text-[var(--status-closed)]',
        borderClass: 'border-[color-mix(in_srgb,var(--status-closed)_45%,transparent)]',
      };
    case 'info':
    default:
      return {
        icon: Info,
        iconClass: 'text-[var(--accent-hover)]',
        borderClass: 'border-[var(--border-default)]',
      };
  }
}

export function ToastStack() {
  const toasts = useBoardStore((s) => s.toasts);
  const dismissToast = useBoardStore((s) => s.dismissToast);
  const timersRef = useRef<Map<string, { handle: number; sig: string }>>(new Map());

  useEffect(() => {
    const activeIds = new Set(toasts.map((t) => t.id));

    for (const [id, entry] of timersRef.current.entries()) {
      if (!activeIds.has(id)) {
        window.clearTimeout(entry.handle);
        timersRef.current.delete(id);
      }
    }

    for (const toast of toasts) {
      const sig = `${toast.title}|${toast.message ?? ''}|${toast.durationMs ?? ''}`;
      const existing = timersRef.current.get(toast.id);
      if (existing && existing.sig === sig) continue;
      if (existing) {
        window.clearTimeout(existing.handle);
        timersRef.current.delete(toast.id);
      }

      const duration =
        toast.durationMs !== undefined
          ? toast.durationMs
          : toast.kind === 'success'
            ? DEFAULT_SUCCESS_DURATION_MS
            : undefined;
      if (duration !== undefined && duration > 0) {
        const handle = window.setTimeout(() => {
          timersRef.current.delete(toast.id);
          dismissToast(toast.id);
        }, duration);
        timersRef.current.set(toast.id, { handle, sig });
      }
    }
  }, [toasts, dismissToast]);

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      for (const entry of timers.values()) {
        window.clearTimeout(entry.handle);
      }
      timers.clear();
    };
  }, []);

  if (toasts.length === 0) return null;

  return (
    <div
      aria-live="polite"
      aria-label="Notifications"
      className="pointer-events-none fixed right-4 bottom-4 z-50 flex w-[360px] max-w-[calc(100vw-2rem)] flex-col gap-2"
    >
      {toasts.map((toast) => {
        const visual = getToastVisual(toast.kind);
        const Icon = visual.icon;

        return (
          <div
            key={toast.id}
            role={toast.kind === 'error' ? 'alert' : 'status'}
            className={[
              'pointer-events-auto flex items-start gap-2.5 rounded-lg border bg-[var(--bg-surface-elevated)] px-3.5 py-3 shadow-xl',
              visual.borderClass,
            ].join(' ')}
          >
            <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${visual.iconClass}`} />

            <div className="min-w-0 flex-1 text-[13px]">
              <p className="font-medium text-[var(--text-primary)]">{toast.title}</p>
              {toast.message && (
                <p className="mt-0.5 break-words text-[var(--text-secondary)]">
                  {toast.message}
                </p>
              )}

              {toast.onRetry && (
                <button
                  type="button"
                  onClick={() => {
                    toast.onRetry?.();
                    dismissToast(toast.id);
                  }}
                  className="mt-2 inline-flex h-7 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
                >
                  <RotateCw className="h-3.5 w-3.5" />
                  <span>{toast.retryLabel ?? 'Retry'}</span>
                </button>
              )}
            </div>

            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              aria-label={`Dismiss ${toast.title}`}
              className="flex h-6 w-6 shrink-0 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
