import { memo, useEffect, useRef, useState, type MouseEvent } from 'react';
import { useDraggable } from '@dnd-kit/core';
import {
  Check,
  CheckCircle2,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Circle,
  CircleDot,
  EyeOff,
  GitMerge,
  GitPullRequest,
  GitPullRequestClosed,
  GitPullRequestDraft,
  GripVertical,
  Link2,
  MessageSquare,
  Pin,
} from 'lucide-react';
import type { CardDisplayMode, Issue, LinkedPr } from '../lib/types';
import { useBoardStore } from '../store/boardStore';

export interface IssueRowProps {
  issue: Issue;
  mode: CardDisplayMode;
  isOverlay?: boolean;
}

function formatRelativeTime(iso: string): string {
  const diffMs = Date.now() - new Date(iso).getTime();
  if (Number.isNaN(diffMs) || diffMs < 0) return 'now';
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return 'now';
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h`;
  return `${Math.floor(hrs / 24)}d`;
}

function normalizeHex(color: string): string {
  const cleaned = color.replace(/^#/, '').trim();
  if (/^[0-9a-fA-F]{6}$/.test(cleaned) || /^[0-9a-fA-F]{3}$/.test(cleaned)) {
    return `#${cleaned}`;
  }
  return '#8490a0';
}

function getPrVisual(state: LinkedPr['state']) {
  switch (state) {
    case 'MERGED':
      return {
        icon: GitMerge,
        colorClass: 'text-[var(--status-merged)]',
        label: 'Merged',
      };
    case 'DRAFT':
      return {
        icon: GitPullRequestDraft,
        colorClass: 'text-[var(--status-draft)]',
        label: 'Draft',
      };
    case 'CLOSED':
      return {
        icon: GitPullRequestClosed,
        colorClass: 'text-[var(--status-closed)]',
        label: 'Closed',
      };
    case 'OPEN':
    default:
      return {
        icon: GitPullRequest,
        colorClass: 'text-[var(--status-open)]',
        label: 'Open',
      };
  }
}

export const IssueRow = memo(function IssueRow({
  issue,
  mode,
  isOverlay = false,
}: IssueRowProps) {
  const isSelected = useBoardStore((s) => !isOverlay && s.selectedIssueId === issue.id);
  const selectIssue = useBoardStore((s) => s.selectIssue);
  const pinIssue = useBoardStore((s) => s.pinIssue);
  const unpinIssue = useBoardStore((s) => s.unpinIssue);
  const hideIssue = useBoardStore((s) => s.hideIssue);
  const subIssuesExpanded = useBoardStore((s) => Boolean(s.expandedSubIssues[issue.id]));
  const toggleSubIssuesExpanded = useBoardStore((s) => s.toggleSubIssuesExpanded);
  const pushToast = useBoardStore((s) => s.pushToast);

  const [copiedLink, setCopiedLink] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({
    id: issue.id,
    data: { type: 'issue', issue },
    disabled: isOverlay,
  });

  const visibleLabels = issue.labels.filter((l) => !l.name.startsWith('status:'));
  const totalSubs = issue.subIssues.length;
  const closedSubs = issue.subIssues.filter((s) => s.state === 'CLOSED').length;
  const commentsCount = issue.commentsCount ?? 0;
  const newCommentsCount = issue.newCommentsCount ?? 0;
  const hasNewComments = Boolean(issue.hasNewComments) && newCommentsCount > 0;

  const handleHide = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (isOverlay) return;
    void hideIssue(issue.id);
  };

  const handleSelect = () => {
    if (isOverlay) return;
    void selectIssue(issue.id);
  };

  const handleTogglePin = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (isOverlay) return;
    if (issue.isPinned) {
      void unpinIssue(issue.id);
    } else {
      void pinIssue(issue.id);
    }
  };

  const handleToggleSubIssues = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    toggleSubIssuesExpanded(issue.id);
  };

  const handleCopyLink = async (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (isOverlay || !issue.htmlUrl) return;
    try {
      await navigator.clipboard.writeText(issue.htmlUrl);
      setCopiedLink(true);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedLink(false);
        copyTimerRef.current = null;
      }, 1600);
      pushToast({
        kind: 'success',
        title: `Copied #${issue.number} link`,
        durationMs: 2000,
      });
    } catch {
      pushToast({
        kind: 'error',
        title: 'Copy failed',
        message: 'Clipboard access was denied.',
      });
    }
  };

  if (mode === 'flat') {
    const primaryPrs = issue.linkedPrs;
    const progressPct = totalSubs > 0 ? Math.round((closedSubs / totalSubs) * 100) : 0;

    return (
      <article
        ref={setNodeRef}
        {...attributes}
        {...listeners}
        onClick={handleSelect}
        onKeyDown={(e) => {
          listeners?.onKeyDown?.(e);
          if (!e.defaultPrevented && e.key === 'Enter') {
            e.preventDefault();
            handleSelect();
          }
        }}
        className={[
          'group relative select-none rounded-lg border px-3.5 py-3 text-left ui-transition-colors',
          isOverlay
            ? 'cursor-grabbing border-[var(--accent-border)] bg-[var(--bg-surface-elevated)] shadow-2xl'
            : isSelected
              ? 'cursor-pointer border-[var(--accent-border)] bg-[var(--accent-subtle)]'
              : 'cursor-grab border-[var(--border-default)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)]',
          isDragging && !isOverlay ? 'opacity-35' : 'opacity-100',
        ].join(' ')}
      >
        {/* Top line: repo, number, timestamp, actions */}
        <div className="mb-2 flex items-center justify-between gap-2.5 text-[13px] text-[var(--text-muted)]">
          <div className="flex min-w-0 items-center gap-1.5">
            <GripVertical className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)] opacity-50 group-hover:opacity-100" />
            <CircleDot
              className={[
                'h-3.5 w-3.5 shrink-0',
                issue.state === 'OPEN'
                  ? 'text-[var(--status-open)]'
                  : 'text-[var(--status-merged)]',
              ].join(' ')}
            />
            <span className="truncate text-[var(--text-secondary)]">{issue.repoFullName}</span>
            <span className="font-mono shrink-0 text-[var(--text-muted)]">#{issue.number}</span>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <span className="tabular-nums text-[13px] text-[var(--text-muted)]">
              {formatRelativeTime(issue.updatedAt)}
            </span>
            {!isOverlay && (
              <div className="flex items-center gap-0.5">
                <button
                  type="button"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => void handleCopyLink(e)}
                  aria-label={`Copy GitHub link for #${issue.number}`}
                  title={copiedLink ? 'Copied!' : 'Copy GitHub link'}
                  className={[
                    'flex h-6 w-6 items-center justify-center rounded ui-transition-colors',
                    copiedLink
                      ? 'text-[var(--status-open)]'
                      : 'text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100',
                  ].join(' ')}
                >
                  {copiedLink ? <Check className="h-3.5 w-3.5" /> : <Link2 className="h-3.5 w-3.5" />}
                </button>
                <button
                  type="button"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={handleHide}
                  aria-label={`Hide #${issue.number} locally`}
                  title="Hide locally (does not close on GitHub)"
                  className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100 ui-transition-colors"
                >
                  <EyeOff className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={handleTogglePin}
                  aria-label={issue.isPinned ? `Unpin #${issue.number}` : `Pin #${issue.number}`}
                  title={issue.isPinned ? 'Unpin issue' : 'Pin issue'}
                  className={[
                    'flex h-6 w-6 items-center justify-center rounded ui-transition-colors',
                    issue.isPinned
                      ? 'text-[var(--accent-hover)] hover:bg-[var(--bg-surface-active)]'
                      : 'text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100',
                  ].join(' ')}
                >
                  <Pin className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
          </div>
        </div>

        {/* Title */}
        <h4 className="text-[14px] font-medium leading-relaxed text-[var(--text-primary)]">
          {issue.title}
        </h4>

        {/* Labels, Comments & Assignees */}
        {(visibleLabels.length > 0 ||
          issue.assignees.length > 0 ||
          hasNewComments ||
          commentsCount > 0) && (
          <div className="mt-2.5 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
              {hasNewComments ? (
                <span
                  className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-border)] bg-[var(--accent-subtle)] px-2 py-0.5 text-[12px] font-medium text-[var(--accent-hover)]"
                  title={`${newCommentsCount} new ${newCommentsCount === 1 ? 'comment' : 'comments'} (${commentsCount} total)`}
                >
                  <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent)]" aria-hidden="true" />
                  <MessageSquare className="h-3 w-3 shrink-0" />
                  <span className="tabular-nums">+{newCommentsCount} new</span>
                </span>
              ) : commentsCount > 0 ? (
                <span
                  className="inline-flex items-center gap-1 tabular-nums text-[12.5px] text-[var(--text-muted)]"
                  title={`${commentsCount} ${commentsCount === 1 ? 'comment' : 'comments'}`}
                >
                  <MessageSquare className="h-3.5 w-3.5 shrink-0" />
                  <span>{commentsCount}</span>
                </span>
              ) : null}

              {visibleLabels.slice(0, 4).map((label) => (
                <span
                  key={label.name}
                  className="inline-flex items-center gap-1.5 text-[13px] text-[var(--text-secondary)]"
                >
                  <span
                    className="h-2 w-2 shrink-0 rounded-full"
                    style={{ backgroundColor: normalizeHex(label.color) }}
                    aria-hidden="true"
                  />
                  <span>{label.name}</span>
                </span>
              ))}
            </div>

            {issue.assignees.length > 0 && (
              <div className="flex items-center gap-1.5 text-[13px] text-[var(--text-muted)]">
                {issue.assignees.slice(0, 2).map((assignee) => (
                  <span key={assignee.login}>@{assignee.login}</span>
                ))}
                {issue.assignees.length > 2 && (
                  <span className="tabular-nums">+{issue.assignees.length - 2}</span>
                )}
              </div>
            )}
          </div>
        )}

        {/* Linked Pull Requests */}
        {primaryPrs.length > 0 && (
          <div className="mt-2.5 space-y-1 border-t border-[var(--border-subtle)] pt-2">
            {primaryPrs.map((pr) => {
              const visual = getPrVisual(pr.state);
              const PrIcon = visual.icon;
              return (
                <a
                  key={pr.number}
                  href={pr.htmlUrl}
                  target="_blank"
                  rel="noreferrer"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => e.stopPropagation()}
                  className="flex items-center justify-between gap-2 rounded px-1.5 py-1 text-[13px] text-[var(--text-secondary)] hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] ui-transition-colors"
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    <PrIcon className={`h-3.5 w-3.5 shrink-0 ${visual.colorClass}`} />
                    <span className="font-mono shrink-0 text-[var(--text-muted)]">
                      #{pr.number}
                    </span>
                    <span className="truncate">{pr.title}</span>
                  </span>
                  <span className={`shrink-0 text-[13px] font-medium ${visual.colorClass}`}>
                    {visual.label}
                  </span>
                </a>
              );
            })}
          </div>
        )}

        {/* Expandable Sub-issues */}
        {totalSubs > 0 && (
          <div className="mt-2.5 border-t border-[var(--border-subtle)] pt-2">
            <button
              type="button"
              onPointerDown={(e) => e.stopPropagation()}
              onClick={handleToggleSubIssues}
              aria-expanded={subIssuesExpanded}
              className="flex w-full items-center justify-between gap-2 rounded px-1 py-0.5 text-[13px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] ui-transition-colors"
            >
              <span className="flex items-center gap-1.5">
                {subIssuesExpanded ? (
                  <ChevronDown className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                ) : (
                  <ChevronRight className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                )}
                <CheckSquare className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                <span>Sub-issues</span>
              </span>

              <span className="flex items-center gap-2">
                <span className="h-1.5 w-14 overflow-hidden rounded-full bg-[var(--bg-surface-active)]">
                  <span
                    className="block h-full rounded-full bg-[var(--status-open)]"
                    style={{ width: `${progressPct}%` }}
                  />
                </span>
                <span className="tabular-nums text-[13px] text-[var(--text-muted)]">
                  {closedSubs}/{totalSubs}
                </span>
              </span>
            </button>

            {subIssuesExpanded && (
              <ul className="mt-1.5 space-y-1 pl-1">
                {issue.subIssues.map((sub) => {
                  const isClosed = sub.state === 'CLOSED';
                  return (
                    <li
                      key={sub.id}
                      className="flex items-start gap-2 py-0.5 text-[13px]"
                    >
                      {isClosed ? (
                        <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-open)]" />
                      ) : (
                        <Circle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
                      )}
                      <span className="font-mono shrink-0 text-[var(--text-muted)]">
                        #{sub.number}
                      </span>
                      <span
                        className={
                          isClosed
                            ? 'text-[var(--text-muted)] line-through'
                            : 'text-[var(--text-secondary)]'
                        }
                      >
                        {sub.title}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        )}
      </article>
    );
  }

  // Grouped mode: compact nested row separated by 1px hairlines inside RepoGroupCard
  const hasSecondaryMeta =
    visibleLabels.length > 0 ||
    totalSubs > 0 ||
    issue.linkedPrs.length > 0 ||
    issue.assignees.length > 0 ||
    hasNewComments ||
    commentsCount > 0;

  return (
    <div
      ref={setNodeRef}
      {...attributes}
      {...listeners}
      role="button"
      tabIndex={isOverlay ? -1 : 0}
      onClick={handleSelect}
      onKeyDown={(e) => {
        listeners?.onKeyDown?.(e);
        if (!e.defaultPrevented && e.key === 'Enter') {
          e.preventDefault();
          handleSelect();
        }
      }}
      className={[
        'group relative select-none px-3.5 py-3 text-left ui-transition-colors focus:outline-none',
        isOverlay
          ? 'cursor-grabbing rounded-lg border border-[var(--accent-border)] bg-[var(--bg-surface-elevated)] shadow-2xl'
          : isSelected
            ? 'cursor-pointer bg-[var(--accent-subtle)] shadow-[inset_2px_0_0_var(--accent)]'
            : 'cursor-grab hover:bg-[var(--bg-surface-hover)] focus-visible:bg-[var(--bg-surface-hover)]',
        isDragging && !isOverlay ? 'opacity-35' : 'opacity-100',
      ].join(' ')}
    >
      <div className="flex items-start gap-2.5">
        <span className="mt-1 flex shrink-0 items-center gap-1">
          <GripVertical className="h-3.5 w-3.5 text-[var(--text-muted)] opacity-0 group-hover:opacity-75 ui-transition-colors" />
          <CircleDot
            className={[
              'h-3.5 w-3.5',
              issue.state === 'OPEN'
                ? 'text-[var(--status-open)]'
                : 'text-[var(--status-merged)]',
            ].join(' ')}
          />
        </span>

        <div className="min-w-0 flex-1">
          <div className="flex items-start justify-between gap-2.5">
            <p className="min-w-0 flex-1 text-[13.5px] leading-relaxed text-[var(--text-primary)]">
              <span className="font-mono mr-2 text-[12.5px] text-[var(--text-muted)]">
                #{issue.number}
              </span>
              <span className="font-medium">{issue.title}</span>
            </p>

            {!isOverlay && (
              <div className="mt-0.5 flex shrink-0 items-center gap-0.5">
                <button
                  type="button"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => void handleCopyLink(e)}
                  aria-label={`Copy GitHub link for #${issue.number}`}
                  title={copiedLink ? 'Copied!' : 'Copy GitHub link'}
                  className={[
                    'flex h-5 w-5 items-center justify-center rounded ui-transition-colors',
                    copiedLink
                      ? 'text-[var(--status-open)]'
                      : 'text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100',
                  ].join(' ')}
                >
                  {copiedLink ? <Check className="h-3 w-3" /> : <Link2 className="h-3 w-3" />}
                </button>
                <button
                  type="button"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={handleHide}
                  aria-label={`Hide #${issue.number} locally`}
                  title="Hide locally (does not close on GitHub)"
                  className="flex h-5 w-5 items-center justify-center rounded text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100 ui-transition-colors"
                >
                  <EyeOff className="h-3 w-3" />
                </button>
                <button
                  type="button"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={handleTogglePin}
                  aria-label={issue.isPinned ? `Unpin #${issue.number}` : `Pin #${issue.number}`}
                  title={issue.isPinned ? 'Unpin issue' : 'Pin issue'}
                  className={[
                    'flex h-5 w-5 items-center justify-center rounded ui-transition-colors',
                    issue.isPinned
                      ? 'text-[var(--accent-hover)] hover:bg-[var(--bg-surface-active)]'
                      : 'text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100',
                  ].join(' ')}
                >
                  <Pin className="h-3 w-3" />
                </button>
              </div>
            )}
          </div>

          {hasSecondaryMeta && (
            <div className="mt-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 text-[12.5px]">
              <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
                {hasNewComments ? (
                  <span
                    className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-border)] bg-[var(--accent-subtle)] px-2 py-0.5 text-[12px] font-medium text-[var(--accent-hover)]"
                    title={`${newCommentsCount} new ${newCommentsCount === 1 ? 'comment' : 'comments'} (${commentsCount} total)`}
                  >
                    <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent)]" aria-hidden="true" />
                    <MessageSquare className="h-3 w-3 shrink-0" />
                    <span className="tabular-nums">+{newCommentsCount} new</span>
                  </span>
                ) : commentsCount > 0 ? (
                  <span
                    className="inline-flex items-center gap-1 tabular-nums text-[var(--text-muted)]"
                    title={`${commentsCount} ${commentsCount === 1 ? 'comment' : 'comments'}`}
                  >
                    <MessageSquare className="h-3.5 w-3.5 shrink-0" />
                    <span>{commentsCount}</span>
                  </span>
                ) : null}

                {visibleLabels.slice(0, 3).map((label) => (
                  <span
                    key={label.name}
                    className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]"
                  >
                    <span
                      className="h-2 w-2 shrink-0 rounded-full"
                      style={{ backgroundColor: normalizeHex(label.color) }}
                      aria-hidden="true"
                    />
                    <span>{label.name}</span>
                  </span>
                ))}

                {totalSubs > 0 && (
                  <span
                    className="inline-flex items-center gap-1 tabular-nums text-[var(--text-muted)]"
                    title={`${closedSubs} of ${totalSubs} sub-issues closed`}
                  >
                    <CheckSquare className="h-3.5 w-3.5" />
                    <span>
                      {closedSubs}/{totalSubs}
                    </span>
                  </span>
                )}

                {issue.linkedPrs.map((pr) => {
                  const visual = getPrVisual(pr.state);
                  const PrIcon = visual.icon;
                  return (
                    <span
                      key={pr.number}
                      className={`inline-flex items-center gap-1 font-mono ${visual.colorClass}`}
                      title={`PR #${pr.number} (${visual.label}): ${pr.title}`}
                    >
                      <PrIcon className="h-3.5 w-3.5" />
                      <span>#{pr.number}</span>
                    </span>
                  );
                })}
              </div>

              <div className="flex shrink-0 items-center gap-2 text-[var(--text-muted)]">
                {issue.assignees.length > 0 && (
                  <span className="truncate max-w-[110px]">
                    @{issue.assignees[0].login}
                    {issue.assignees.length > 1 ? ` +${issue.assignees.length - 1}` : ''}
                  </span>
                )}
                <span className="tabular-nums">{formatRelativeTime(issue.updatedAt)}</span>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
});
