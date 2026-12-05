import { memo, useMemo } from 'react';
import { ChevronDown, ChevronRight, FolderGit2 } from 'lucide-react';
import type { Issue } from '../lib/types';
import { useBoardStore } from '../store/boardStore';
import { IssueRow } from './IssueRow';

export interface RepoGroupCardProps {
  columnId: string;
  repoFullName: string;
  issues: Issue[];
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

export const RepoGroupCard = memo(function RepoGroupCard({
  columnId,
  repoFullName,
  issues,
}: RepoGroupCardProps) {
  const collapseKey = `${columnId}::${repoFullName}`;
  const isCollapsed = useBoardStore((s) => Boolean(s.collapsedRepos[collapseKey]));
  const toggleRepoCardCollapsed = useBoardStore((s) => s.toggleRepoCardCollapsed);

  const latestUpdatedAt = useMemo(() => {
    let latest = issues[0]?.updatedAt ?? '';
    for (const issue of issues) {
      if (issue.updatedAt > latest) {
        latest = issue.updatedAt;
      }
    }
    return latest;
  }, [issues]);

  const [owner, repoName] = repoFullName.includes('/')
    ? repoFullName.split('/', 2)
    : ['', repoFullName];

  return (
    <section
      aria-label={`${repoFullName} issues`}
      className="overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-surface)]"
    >
      <button
        type="button"
        onClick={() => toggleRepoCardCollapsed(collapseKey)}
        aria-expanded={!isCollapsed}
        className="flex w-full items-center justify-between gap-2 bg-[var(--bg-surface-elevated)] px-3 py-2 text-left hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
      >
        <span className="flex min-w-0 items-center gap-1.5 text-[13px]">
          {isCollapsed ? (
            <ChevronRight className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
          ) : (
            <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
          )}
          <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
          <span className="truncate">
            {owner && <span className="text-[var(--text-muted)]">{owner}/</span>}
            <span className="font-medium text-[var(--text-primary)]">{repoName}</span>
          </span>
        </span>

        <span className="flex shrink-0 items-center gap-2.5 text-[13px] text-[var(--text-muted)]">
          {latestUpdatedAt && (
            <span className="tabular-nums">{formatRelativeTime(latestUpdatedAt)}</span>
          )}
          <span className="tabular-nums font-medium text-[var(--text-secondary)]">
            {issues.length}
          </span>
        </span>
      </button>

      {!isCollapsed && (
        <div className="divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)]">
          {issues.map((issue) => (
            <IssueRow key={issue.id} issue={issue} mode="grouped" />
          ))}
        </div>
      )}
    </section>
  );
});
