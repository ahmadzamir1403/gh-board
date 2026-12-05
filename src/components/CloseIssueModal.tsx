import { useEffect, useState, type FormEvent } from 'react';
import { Loader2, X, XCircle } from 'lucide-react';
import { useBoardStore } from '../store/boardStore';

export function CloseIssueModal() {
  const pendingCloseIssueId = useBoardStore((s) => s.pendingCloseIssueId);
  const snapshot = useBoardStore((s) => s.snapshot);
  const cancelCloseIssue = useBoardStore((s) => s.cancelCloseIssue);
  const confirmCloseIssue = useBoardStore((s) => s.confirmCloseIssue);

  const [comment, setComment] = useState('');
  const [isSubmitting, setIsSubmitting] = useState(false);

  const issue = pendingCloseIssueId
    ? snapshot.issues.find((item) => item.id === pendingCloseIssueId) ?? null
    : null;

  useEffect(() => {
    if (!pendingCloseIssueId) return;
    setComment('');
    setIsSubmitting(false);
  }, [pendingCloseIssueId]);

  useEffect(() => {
    if (!issue) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !isSubmitting) {
        event.preventDefault();
        cancelCloseIssue();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [issue, isSubmitting, cancelCloseIssue]);

  if (!issue) return null;

  const handleConfirm = async (event?: FormEvent) => {
    event?.preventDefault();
    if (isSubmitting) return;
    setIsSubmitting(true);
    await confirmCloseIssue(issue.id, comment);
    setIsSubmitting(false);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="close-issue-modal-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-3 sm:p-4"
      onClick={() => {
        if (!isSubmitting) cancelCloseIssue();
      }}
    >
      <div
        className="workspace-glass flex w-full max-w-[min(480px,calc(100vw-24px))] flex-col overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <header className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-5 py-3.5">
          <div className="flex items-center gap-2">
            <XCircle className="h-4 w-4 shrink-0 text-[var(--status-closed)]" />
            <h2
              id="close-issue-modal-title"
              className="text-[15px] font-semibold tracking-[-0.015em] text-[var(--text-primary)]"
            >
              Verify issue closure
            </h2>
          </div>

          <button
            type="button"
            onClick={cancelCloseIssue}
            disabled={isSubmitting}
            aria-label="Cancel issue closure"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        <form onSubmit={(e) => void handleConfirm(e)}>
          <div className="space-y-4 px-5 py-4 text-[13px]">
            <p className="text-[var(--text-secondary)]">
              This will mark the issue as closed on GitHub.
            </p>

            <div className="rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5 py-2.5">
              <div className="flex items-center gap-1.5 text-[13px] text-[var(--text-muted)]">
                <span className="truncate">{issue.repoFullName}</span>
                <span className="font-mono shrink-0">#{issue.number}</span>
              </div>
              <p className="mt-1 text-[14px] font-medium leading-snug text-[var(--text-primary)]">
                {issue.title}
              </p>
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="close-issue-comment"
                className="block font-medium text-[var(--text-secondary)]"
              >
                Closing comment (optional)
              </label>
              <textarea
                id="close-issue-comment"
                value={comment}
                onChange={(e) => setComment(e.target.value)}
                onKeyDown={(e) => {
                  if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
                    e.preventDefault();
                    void handleConfirm();
                  }
                }}
                rows={3}
                placeholder="Add an optional closing comment..."
                className="w-full resize-y rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 py-2 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
              />
            </div>
          </div>

          <footer className="flex items-center justify-end gap-2 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-5 py-3">
            <button
              type="button"
              onClick={cancelCloseIssue}
              disabled={isSubmitting}
              className="inline-flex h-8 items-center rounded-md px-3 text-[13px] text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={isSubmitting}
              className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[var(--status-closed)] px-3.5 text-[13px] font-medium text-white hover:opacity-90 disabled:opacity-50 transition-opacity duration-150"
            >
              {isSubmitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>Confirm close</span>
            </button>
          </footer>
        </form>
      </div>
    </div>
  );
}
