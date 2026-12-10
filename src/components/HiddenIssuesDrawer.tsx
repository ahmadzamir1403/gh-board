import { useEffect, useState } from 'react';
import { Eye, EyeOff, Loader2, RefreshCw, X } from 'lucide-react';
import { useBoardStore } from '../store/boardStore';

function formatRelativeTime(iso: string): string {
  const diffMs = Date.now() - new Date(iso).getTime();
  if (Number.isNaN(diffMs) || diffMs < 0) return 'just now';
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return 'just now';
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  return `${Math.floor(hrs / 24)}d ago`;
}

function normalizeHex(color: string): string {
  const cleaned = color.replace(/^#/, '').trim();
  if (/^[0-9a-fA-F]{6}$/.test(cleaned) || /^[0-9a-fA-F]{3}$/.test(cleaned)) {
    return `#${cleaned}`;
  }
  return '#8490a0';
}

export function HiddenIssuesDrawer() {
  const isOpen = useBoardStore((s) => s.isHiddenDrawerOpen);
  const hiddenIssues = useBoardStore((s) => s.hiddenIssues);
  const isLoadingHidden = useBoardStore((s) => s.isLoadingHidden);

  const closeHiddenDrawer = useBoardStore((s) => s.closeHiddenDrawer);
  const refreshHiddenIssues = useBoardStore((s) => s.refreshHiddenIssues);
  const unhideIssue = useBoardStore((s) => s.unhideIssue);
  const selectIssue = useBoardStore((s) => s.selectIssue);

  const [restoringIds, setRestoringIds] = useState<Record<string, boolean>>({});

  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT')
      ) {
        return;
      }
      event.preventDefault();
      closeHiddenDrawer();
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, closeHiddenDrawer]);

  if (!isOpen) return null;

  const handleUnhide = async (issueId: string) => {
    if (restoringIds[issueId]) return;
    setRestoringIds((prev) => ({ ...prev, [issueId]: true }));
    try {
      await unhideIssue(issueId);
    } finally {
      setRestoringIds((prev) => {
        const next = { ...prev };
        delete next[issueId];
        return next;
      });
    }
  };

  return (
    <aside
      aria-label="Hidden issues"
      className="workspace-glass absolute inset-y-0 right-0 z-30 flex h-full w-full max-w-[min(440px,calc(100vw-24px))] flex-col border-l border-[var(--border-subtle)] bg-[var(--bg-sidebar)] shadow-2xl"
    >
      {/* Drawer Header */}
      <header className="flex h-[52px] shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-4">
        <div className="flex min-w-0 items-center gap-2">
          <EyeOff className="h-4 w-4 shrink-0 text-[var(--text-muted)]" />
          <h2 className="truncate text-[15px] font-semibold tracking-[-0.015em] text-[var(--text-primary)]">
            Hidden issues
          </h2>
          <span className="tabular-nums text-[13px] text-[var(--text-muted)]">
            {hiddenIssues.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <button
            type="button"
            onClick={() => void refreshHiddenIssues()}
            disabled={isLoadingHidden}
            aria-label="Refresh hidden issues"
            title="Refresh hidden issues"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
          >
            <RefreshCw
              className={[
                'h-3.5 w-3.5',
                isLoadingHidden ? 'animate-spin text-[var(--accent-hover)]' : '',
              ].join(' ')}
            />
          </button>

          <button
            type="button"
            onClick={closeHiddenDrawer}
            aria-label="Close hidden issues drawer"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </header>

      <div className="shrink-0 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]/50 px-4 py-2 text-[12px] text-[var(--text-muted)]">
        Hidden issues stay open on GitHub and are only hidden on your local board.
      </div>

      {/* Drawer Body */}
      <div className="min-h-0 flex-1 overflow-y-auto">
        {isLoadingHidden && hiddenIssues.length === 0 ? (
          <div className="flex h-48 flex-col items-center justify-center gap-2.5 px-6 text-center text-[13px] text-[var(--text-muted)]">
            <Loader2 className="h-5 w-5 animate-spin text-[var(--accent-hover)]" />
            <span>Loading hidden issues...</span>
          </div>
        ) : hiddenIssues.length === 0 ? (
          <div className="flex h-48 flex-col items-center justify-center gap-1.5 px-6 text-center text-[13px]">
            <p className="font-medium text-[var(--text-secondary)]">No hidden issues</p>
            <p className="max-w-[280px] text-[var(--text-muted)]">
              Hover any issue card or open the inspector and click Hide to tuck it away without
              closing it on GitHub.
            </p>
          </div>
        ) : (
          <ul className="divide-y divide-[var(--border-subtle)]">
            {hiddenIssues.map((issue) => {
              const visibleLabels = issue.labels.filter(
                (lbl) => !lbl.name.startsWith('status:'),
              );
              const isRestoring = Boolean(restoringIds[issue.id]);

              return (
                <li
                  key={issue.id}
                  className="px-4 py-3.5 hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
                >
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 text-[13px] text-[var(--text-muted)]">
                        <span className="truncate">{issue.repoFullName}</span>
                        <span className="font-mono shrink-0">#{issue.number}</span>
                        <span aria-hidden="true">·</span>
                        <span className="tabular-nums shrink-0">
                          {formatRelativeTime(issue.updatedAt)}
                        </span>
                      </div>

                      <button
                        type="button"
                        onClick={() => void selectIssue(issue.id)}
                        className="mt-1.5 block w-full text-left text-[14px] font-medium leading-relaxed text-[var(--text-primary)] hover:text-[var(--accent-hover)] ui-transition-colors"
                      >
                        {issue.title}
                      </button>

                      {visibleLabels.length > 0 && (
                        <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-[13px]">
                          {visibleLabels.slice(0, 4).map((lbl) => (
                            <span
                              key={lbl.name}
                              className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]"
                            >
                              <span
                                className="h-2 w-2 shrink-0 rounded-full"
                                style={{ backgroundColor: normalizeHex(lbl.color) }}
                                aria-hidden="true"
                              />
                              <span>{lbl.name}</span>
                            </span>
                          ))}
                        </div>
                      )}
                    </div>

                    <button
                      type="button"
                      onClick={() => void handleUnhide(issue.id)}
                      disabled={isRestoring}
                      className="mt-0.5 inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-active)] disabled:opacity-50 ui-transition-colors"
                    >
                      {isRestoring ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Eye className="h-3.5 w-3.5 text-[var(--accent-hover)]" />
                      )}
                      <span>Unhide</span>
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </aside>
  );
}
