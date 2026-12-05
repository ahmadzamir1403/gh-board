import { useDroppable } from '@dnd-kit/core';
import { Pin, X } from 'lucide-react';
import { useBoardStore } from '../store/boardStore';

export function PinnedBar() {
  const { isOver, setNodeRef } = useDroppable({
    id: 'pinned-dropzone',
    data: { type: 'pinned-dropzone' },
  });

  const snapshot = useBoardStore((s) => s.snapshot);
  const selectedIssueId = useBoardStore((s) => s.selectedIssueId);
  const selectIssue = useBoardStore((s) => s.selectIssue);
  const unpinIssue = useBoardStore((s) => s.unpinIssue);

  const pinnedIssues = snapshot.pinnedIssueIds
    .map((id) => snapshot.issues.find((issue) => issue.id === id))
    .filter((issue): issue is NonNullable<typeof issue> => Boolean(issue));

  return (
    <section
      ref={setNodeRef}
      aria-label="Pinned issues dropzone"
      className={[
        'workspace-glass shrink-0 border-b px-3 py-2 ui-transition-colors sm:px-4 sm:py-2.5',
        isOver
          ? 'border-[var(--accent-border)] bg-[var(--accent-subtle)]'
          : 'border-[var(--border-subtle)] bg-[var(--bg-sidebar)]',
      ].join(' ')}
    >
      <div className="flex flex-wrap items-center gap-2 min-w-0">
        <div
          className={[
            'flex items-center gap-2 text-[13px] ui-transition-colors',
            isOver ? 'text-[var(--text-primary)] font-medium' : 'text-[var(--text-muted)]',
          ].join(' ')}
        >
          <Pin
            className={[
              'h-3.5 w-3.5 shrink-0',
              isOver ? 'text-[var(--accent-hover)]' : 'text-[var(--text-muted)]',
            ].join(' ')}
          />
          <span>
            {isOver
              ? 'Release to pin issue here without changing status.'
              : 'Drop here to pin without changing status.'}
          </span>
        </div>

        {pinnedIssues.length > 0 && (
          <div className="flex min-w-0 flex-wrap items-center gap-1.5 sm:pl-1">
            {pinnedIssues.map((issue) => {
              const isSelected = selectedIssueId === issue.id;
              const repoShort = issue.repoFullName.split('/')[1] ?? issue.repoFullName;

              return (
                <div
                  key={issue.id}
                  className={[
                    'group inline-flex max-w-[min(300px,calc(100vw-48px))] items-center rounded-md border text-[13px] ui-transition-colors',
                    isSelected
                      ? 'border-[var(--accent-border)] bg-[var(--accent-subtle)] text-[var(--text-primary)]'
                      : 'border-[var(--border-default)] bg-[var(--bg-surface-elevated)] text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)]',
                  ].join(' ')}
                >
                  <button
                    type="button"
                    onClick={() => void selectIssue(issue.id)}
                    className="flex min-w-0 items-center gap-1.5 px-2.5 py-1 text-left focus:outline-none"
                    title={`${issue.repoFullName} #${issue.number}: ${issue.title}`}
                  >
                    <span className="font-mono text-[13px] text-[var(--text-muted)] shrink-0">
                      #{issue.number}
                    </span>
                    <span className="truncate font-medium text-[var(--text-primary)]">
                      {issue.title}
                    </span>
                    <span className="hidden shrink-0 text-[13px] text-[var(--text-muted)] sm:inline">
                      {repoShort}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => void unpinIssue(issue.id)}
                    aria-label={`Unpin issue #${issue.number}`}
                    className="mr-1 flex h-5 w-5 shrink-0 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] ui-transition-colors"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
