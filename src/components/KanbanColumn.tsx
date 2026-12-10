import { memo, useMemo } from 'react';
import { useDroppable } from '@dnd-kit/core';
import { SortableContext, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { Plus } from 'lucide-react';
import type { BoardColumn, CardDisplayMode, Issue } from '../lib/types';
import { useBoardStore } from '../store/boardStore';
import { IssueRow } from './IssueRow';
import { RepoGroupCard, getRepoGroupDragId } from './RepoGroupCard';

export interface KanbanColumnProps {
  column: BoardColumn;
  issues: Issue[];
  cardDisplayMode: CardDisplayMode;
}

function getColumnIndicatorColor(name: string): string {
  const normalized = name.trim().toLowerCase();
  if (normalized.includes('progress') || normalized.includes('doing')) {
    return 'var(--accent)';
  }
  if (normalized.includes('review')) {
    return 'var(--status-warning)';
  }
  if (normalized.includes('done') || normalized.includes('complete')) {
    return 'var(--status-open)';
  }
  return 'var(--text-muted)';
}

export const KanbanColumn = memo(function KanbanColumn({
  column,
  issues,
  cardDisplayMode,
}: KanbanColumnProps) {
  const openCreateModal = useBoardStore((s) => s.openCreateModal);
  const customGroupOrder = useBoardStore((s) => s.repoGroupOrder[column.id]);

  const { isOver, setNodeRef } = useDroppable({
    id: column.id,
    data: { type: 'column', column },
  });

  const repoGroups = useMemo(() => {
    const grouped = new Map<string, Issue[]>();
    for (const issue of issues) {
      const list = grouped.get(issue.repoFullName) ?? [];
      list.push(issue);
      grouped.set(issue.repoFullName, list);
    }

    const orderIndex = new Map<string, number>();
    if (customGroupOrder) {
      customGroupOrder.forEach((repo, idx) => orderIndex.set(repo, idx));
    }

    return Array.from(grouped.entries()).sort((a, b) => {
      const idxA = orderIndex.get(a[0]);
      const idxB = orderIndex.get(b[0]);
      if (idxA !== undefined && idxB !== undefined) {
        return idxA - idxB;
      }
      if (idxA !== undefined) return -1;
      if (idxB !== undefined) return 1;

      const latestA = a[1].reduce(
        (max, item) => (item.updatedAt > max ? item.updatedAt : max),
        '',
      );
      const latestB = b[1].reduce(
        (max, item) => (item.updatedAt > max ? item.updatedAt : max),
        '',
      );
      return latestB.localeCompare(latestA);
    });
  }, [issues, customGroupOrder]);

  const sortableGroupIds = useMemo(
    () => repoGroups.map(([repoFullName]) => getRepoGroupDragId(column.id, repoFullName)),
    [column.id, repoGroups],
  );

  const indicatorColor = getColumnIndicatorColor(column.name);

  return (
    <section
      ref={setNodeRef}
      aria-label={`${column.name} column`}
      className={[
        'workspace-glass flex h-full min-w-[260px] max-w-[480px] flex-1 flex-col rounded-lg border ui-transition-colors',
        isOver
          ? 'border-[var(--accent-border)] bg-[var(--accent-subtle)]'
          : 'border-[var(--border-subtle)] bg-[var(--bg-sidebar)]',
      ].join(' ')}
    >
      {/* Column Header */}
      <header className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-3.5 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <span
            className="h-2.5 w-2.5 shrink-0 rounded-full"
            style={{ backgroundColor: indicatorColor }}
            aria-hidden="true"
          />
          <h2 className="truncate text-[14px] font-semibold tracking-[-0.01em] text-[var(--text-primary)]">
            {column.name}
          </h2>
          <span className="tabular-nums text-[13px] font-medium text-[var(--text-muted)]">
            {issues.length}
          </span>
        </div>

        <button
          type="button"
          onClick={() => openCreateModal(column.id)}
          aria-label={`Add issue to ${column.name}`}
          title={`Create issue in ${column.name}`}
          className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
        >
          <Plus className="h-4 w-4" />
        </button>
      </header>

      {/* Column Cards Body */}
      <div className="min-h-0 flex-1 overflow-y-auto p-3">
        {issues.length === 0 ? (
          <div
            className={[
              'flex h-28 items-center justify-center rounded-md border border-dashed px-4 text-center text-[13px] ui-transition-colors',
              isOver
                ? 'border-[var(--accent-border)] text-[var(--text-primary)]'
                : 'border-[var(--border-default)] text-[var(--text-muted)]',
            ].join(' ')}
          >
            {isOver ? `Drop to move into ${column.name}` : 'No issues in this column'}
          </div>
        ) : cardDisplayMode === 'grouped' ? (
          <SortableContext items={sortableGroupIds} strategy={verticalListSortingStrategy}>
            <div className="space-y-3">
              {repoGroups.map(([repoFullName, repoIssues]) => (
                <RepoGroupCard
                  key={repoFullName}
                  columnId={column.id}
                  repoFullName={repoFullName}
                  issues={repoIssues}
                />
              ))}
            </div>
          </SortableContext>
        ) : (
          <div className="space-y-2.5">
            {issues.map((issue) => (
              <IssueRow key={issue.id} issue={issue} mode="flat" />
            ))}
          </div>
        )}
      </div>
    </section>
  );
});
