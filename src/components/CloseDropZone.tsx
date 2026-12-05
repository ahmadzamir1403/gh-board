import { useState } from 'react';
import { useDroppable } from '@dnd-kit/core';
import { Loader2, RefreshCw, RotateCcw, XCircle } from 'lucide-react';
import { useBoardStore } from '../store/boardStore';

export interface CloseDropZoneProps {
  isDragging: boolean;
}

function formatRelativeTime(iso: string): string {
  const diffMs = Date.now() - new Date(iso).getTime();
  if (Number.isNaN(diffMs) || diffMs < 0) return 'now';
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return 'now';
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  return `${Math.floor(hrs / 24)}d ago`;
}

export function CloseDropZone({ isDragging }: CloseDropZoneProps) {
  const closedIssues = useBoardStore((s) => s.closedIssues);
  const isLoadingClosed = useBoardStore((s) => s.isLoadingClosed);
  const refreshClosedIssues = useBoardStore((s) => s.refreshClosedIssues);
  const openClosedDrawer = useBoardStore((s) => s.openClosedDrawer);
  const reopenIssue = useBoardStore((s) => s.reopenIssue);
  const selectIssue = useBoardStore((s) => s.selectIssue);

  const [reopeningIds, setReopeningIds] = useState<Record<string, boolean>>({});

  const { isOver, setNodeRef } = useDroppable({
    id: 'close-issue-dropzone',
    data: { type: 'close-issue-dropzone' },
  });

  const latestClosed = closedIssues.slice(0, 12);

  const handleReopen = async (issueId: string) => {
    if (reopeningIds[issueId]) return;
    setReopeningIds((prev) => ({ ...prev, [issueId]: true }));
    try {
      await reopenIssue(issueId);
    } finally {
      setReopeningIds((prev) => {
        const next = { ...prev };
        delete next[issueId];
        return next;
      });
    }
  };

  return (
    <section
      ref={setNodeRef}
      aria-label="Close issue lane and latest closed issues"
      className={[
        'workspace-glass flex h-full min-w-[250px] max-w-[360px] flex-1 flex-col rounded-lg border ui-transition-colors',
        isOver
          ? 'border-[var(--status-closed)] bg-[color-mix(in_srgb,var(--status-closed)_16%,var(--bg-sidebar))]'
          : isDragging
            ? 'border-[color-mix(in_srgb,var(--status-closed)_46%,transparent)] bg-[color-mix(in_srgb,var(--status-closed)_6%,var(--bg-sidebar))]'
            : 'border-[var(--border-subtle)] bg-[var(--bg-sidebar)]',
      ].join(' ')}
    >
      {/* Lane Header */}
      <header className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-3.5 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <span
            className="h-2.5 w-2.5 shrink-0 rounded-full bg-[var(--status-closed)]"
            aria-hidden="true"
          />
          <h2 className="truncate text-[14px] font-semibold tracking-[-0.01em] text-[var(--text-primary)]">
            Close issue
          </h2>
        </div>
      </header>

      {/* Compact Top Drop Target */}
      <div className="shrink-0 p-2.5">
        <div
          className={[
            'flex min-h-[84px] flex-col items-center justify-center gap-1 rounded-md border border-dashed px-3.5 py-3 text-center ui-transition-colors',
            isOver
              ? 'border-[var(--status-closed)] bg-[color-mix(in_srgb,var(--status-closed)_14%,transparent)]'
              : isDragging
                ? 'border-[color-mix(in_srgb,var(--status-closed)_52%,transparent)] bg-[color-mix(in_srgb,var(--status-closed)_6%,transparent)]'
                : 'border-[var(--border-default)]',
          ].join(' ')}
        >
          <div className="flex items-center gap-1.5">
            <XCircle
              className={[
                'h-4 w-4 shrink-0 ui-transition-colors',
                isOver
                  ? 'text-[var(--status-closed)]'
                  : isDragging
                    ? 'text-[color-mix(in_srgb,var(--status-closed)_85%,var(--text-primary))]'
                    : 'text-[var(--text-muted)]',
              ].join(' ')}
            />
            <p
              className={[
                'text-[13px] font-medium ui-transition-colors',
                isOver || isDragging
                  ? 'text-[var(--text-primary)]'
                  : 'text-[var(--text-secondary)]',
              ].join(' ')}
            >
              {isOver ? 'Release to verify & close' : 'Drop here to close'}
            </p>
          </div>
          <p className="text-[13px] leading-snug text-[var(--text-muted)]">
            Confirms before closing on GitHub.
          </p>
        </div>
      </div>

      {/* Live Latest Closed Issues List */}
      <div className="flex min-h-0 flex-1 flex-col border-t border-[var(--border-subtle)]">
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-3 py-2">
          <div className="flex min-w-0 items-center gap-1.5 text-[13px]">
            <span className="truncate font-medium text-[var(--text-secondary)]">
              Latest closed
            </span>
            <span className="tabular-nums text-[var(--text-muted)]">
              {closedIssues.length}
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={() => void refreshClosedIssues()}
              disabled={isLoadingClosed}
              aria-label="Refresh latest closed issues"
              title="Refresh latest closed issues"
              className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
            >
              <RefreshCw
                className={[
                  'h-3.5 w-3.5',
                  isLoadingClosed ? 'animate-spin text-[var(--accent-hover)]' : '',
                ].join(' ')}
              />
            </button>
            <button
              type="button"
              onClick={() => void openClosedDrawer()}
              className="rounded px-1.5 py-0.5 text-[13px] font-medium text-[var(--accent-hover)] hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
            >
              View all
            </button>
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto">
          {isLoadingClosed && latestClosed.length === 0 ? (
            <div className="flex items-center justify-center gap-2 px-3 py-6 text-[13px] text-[var(--text-muted)]">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-hover)]" />
              <span>Loading closed issues...</span>
            </div>
          ) : latestClosed.length === 0 ? (
            <div className="px-3.5 py-6 text-center text-[13px] text-[var(--text-muted)]">
              No closed issues yet.
            </div>
          ) : (
            <ul className="divide-y divide-[var(--border-subtle)]">
              {latestClosed.map((issue) => {
                const isReopening = Boolean(reopeningIds[issue.id]);
                const repoShort = issue.repoFullName.split('/')[1] ?? issue.repoFullName;

                return (
                  <li
                    key={issue.id}
                    className="px-3 py-2.5 hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
                  >
                    <div className="flex items-center justify-between gap-2 text-[13px] text-[var(--text-muted)]">
                      <span className="flex min-w-0 items-center gap-1.5">
                        <span className="truncate" title={issue.repoFullName}>
                          {repoShort}
                        </span>
                        <span className="font-mono shrink-0">#{issue.number}</span>
                      </span>
                      <span className="tabular-nums shrink-0">
                        {formatRelativeTime(issue.updatedAt)}
                      </span>
                    </div>

                    <button
                      type="button"
                      onClick={() => void selectIssue(issue.id)}
                      className="mt-1 block w-full text-left text-[13px] font-medium leading-snug text-[var(--text-primary)] hover:text-[var(--accent-hover)] ui-transition-colors"
                    >
                      {issue.title}
                    </button>

                    <div className="mt-2 flex items-center justify-end">
                      <button
                        type="button"
                        onClick={() => void handleReopen(issue.id)}
                        disabled={isReopening}
                        className="inline-flex h-6 items-center gap-1 rounded border border-[var(--border-default)] bg-[var(--bg-surface)] px-2 text-[13px] font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
                      >
                        {isReopening ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <RotateCcw className="h-3 w-3 text-[var(--status-open)]" />
                        )}
                        <span>Reopen</span>
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </div>
    </section>
  );
}
