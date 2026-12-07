import { useEffect, useMemo, useRef, useState } from 'react';
import {
  DndContext,
  DragOverlay,
  KeyboardSensor,
  PointerSensor,
  closestCorners,
  pointerWithin,
  useSensor,
  useSensors,
  type CollisionDetection,
  type DragEndEvent,
  type DragStartEvent,
} from '@dnd-kit/core';
import { Link2 } from 'lucide-react';
import { dropIssueLinkAtCursor } from '../lib/tauri';
import type { Issue } from '../lib/types';
import { useBoardStore } from '../store/boardStore';
import { CloseDropZone } from './CloseDropZone';
import { CloseIssueModal } from './CloseIssueModal';
import { ClosedIssuesDrawer } from './ClosedIssuesDrawer';
import { IssueRow } from './IssueRow';
import { KanbanColumn } from './KanbanColumn';
import { PinnedBar } from './PinnedBar';
import { QuickFilterBar } from './QuickFilterBar';

const EMPTY_ISSUES: Issue[] = [];

const boardCollisionDetection: CollisionDetection = (args) => {
  const pointerCollisions = pointerWithin(args);
  if (pointerCollisions.length > 0) {
    return pointerCollisions;
  }
  return closestCorners(args);
};

function isPointOutsideViewport(clientX: number, clientY: number): boolean {
  return (
    clientX < 0 ||
    clientY < 0 ||
    clientX > window.innerWidth ||
    clientY > window.innerHeight
  );
}

export function KanbanBoard() {
  const snapshot = useBoardStore((s) => s.snapshot);
  const cardDisplayMode = useBoardStore((s) => s.cardDisplayMode);
  const dragOutsideToPasteLink = useBoardStore((s) => s.dragOutsideToPasteLink);
  const moveIssue = useBoardStore((s) => s.moveIssue);
  const pinIssue = useBoardStore((s) => s.pinIssue);
  const requestCloseIssue = useBoardStore((s) => s.requestCloseIssue);
  const pushToast = useBoardStore((s) => s.pushToast);

  const [activeIssueId, setActiveIssueId] = useState<string | null>(null);
  const [isDraggingOutside, setIsDraggingOutside] = useState(false);
  const isDraggingOutsideRef = useRef(false);

  const sensors = useSensors(
    useSensor(PointerSensor, {
      activationConstraint: {
        distance: 6,
      },
    }),
    useSensor(KeyboardSensor),
  );

  useEffect(() => {
    if (!activeIssueId || !dragOutsideToPasteLink) {
      isDraggingOutsideRef.current = false;
      setIsDraggingOutside(false);
      return;
    }

    const handlePointerMove = (event: PointerEvent) => {
      const outside = isPointOutsideViewport(event.clientX, event.clientY);
      if (outside !== isDraggingOutsideRef.current) {
        isDraggingOutsideRef.current = outside;
        setIsDraggingOutside(outside);
      }
    };

    const handlePointerUpCapture = (event: PointerEvent) => {
      isDraggingOutsideRef.current = isPointOutsideViewport(event.clientX, event.clientY);
    };

    window.addEventListener('pointermove', handlePointerMove, { passive: true });
    window.addEventListener('pointerup', handlePointerUpCapture, { capture: true, passive: true });
    return () => {
      window.removeEventListener('pointermove', handlePointerMove);
      window.removeEventListener('pointerup', handlePointerUpCapture, { capture: true });
    };
  }, [activeIssueId, dragOutsideToPasteLink]);

  const sortedColumns = useMemo(
    () => [...snapshot.columns].sort((a, b) => a.position - b.position),
    [snapshot.columns],
  );

  const issuesByColumn = useMemo(() => {
    const map = new Map<string, Issue[]>();
    for (const col of sortedColumns) {
      map.set(col.id, []);
    }

    const fallbackColumnId = sortedColumns[0]?.id ?? null;
    for (const issue of snapshot.issues) {
      const targetId =
        issue.columnId && map.has(issue.columnId) ? issue.columnId : fallbackColumnId;
      if (!targetId) continue;
      const bucket = map.get(targetId);
      if (bucket) {
        bucket.push(issue);
      }
    }

    for (const list of map.values()) {
      list.sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
    }

    return map;
  }, [snapshot.issues, sortedColumns]);

  const activeIssue = useMemo(
    () => (activeIssueId ? snapshot.issues.find((i) => i.id === activeIssueId) ?? null : null),
    [activeIssueId, snapshot.issues],
  );

  const handleDragStart = (event: DragStartEvent) => {
    isDraggingOutsideRef.current = false;
    setIsDraggingOutside(false);
    setActiveIssueId(String(event.active.id));
  };

  const handleExternalDropPaste = async (issue: Issue) => {
    const url = issue.htmlUrl?.trim();
    if (!url) return;

    try {
      const result = await dropIssueLinkAtCursor(url);
      if (result.pasted) {
        pushToast({
          kind: 'success',
          title: `Pasted #${issue.number} link`,
          message: issue.repoFullName,
          durationMs: 2200,
        });
        return;
      }

      if (result.reason === 'desktop_or_self') {
        return;
      }

      // Graceful clipboard fallback when the target window is elevated (Admin/UIPI) or in browser preview.
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(url);
        pushToast({
          kind: 'info',
          title: `Copied #${issue.number} link`,
          message:
            result.reason === 'unfocused'
              ? 'Target window could not be focused (may be running as Administrator).'
              : url,
          durationMs: 3200,
        });
      }
    } catch {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        try {
          await navigator.clipboard.writeText(url);
          pushToast({
            kind: 'info',
            title: `Copied #${issue.number} link to clipboard`,
            durationMs: 2500,
          });
        } catch {
          // Clipboard unavailable
        }
      }
    }
  };

  const handleDragEnd = (event: DragEndEvent) => {
    const droppedOutside = dragOutsideToPasteLink && isDraggingOutsideRef.current;
    const issueId = String(event.active.id);
    const draggedIssue = snapshot.issues.find((i) => i.id === issueId) ?? null;

    isDraggingOutsideRef.current = false;
    setIsDraggingOutside(false);
    setActiveIssueId(null);

    if (droppedOutside) {
      if (draggedIssue) {
        void handleExternalDropPaste(draggedIssue);
      }
      return;
    }

    if (!event.over) return;

    const overId = String(event.over.id);

    if (overId === 'pinned-dropzone') {
      void pinIssue(issueId);
      return;
    }

    if (overId === 'close-issue-dropzone') {
      requestCloseIssue(issueId);
      return;
    }

    const isColumnTarget = sortedColumns.some((col) => col.id === overId);
    if (isColumnTarget) {
      void moveIssue(issueId, overId);
    }
  };

  const handleDragCancel = () => {
    isDraggingOutsideRef.current = false;
    setIsDraggingOutside(false);
    setActiveIssueId(null);
  };

  return (
    <DndContext
      sensors={sensors}
      collisionDetection={boardCollisionDetection}
      onDragStart={handleDragStart}
      onDragEnd={handleDragEnd}
      onDragCancel={handleDragCancel}
    >
      <div className="relative flex min-w-0 flex-1 flex-col overflow-hidden bg-[var(--bg-canvas)]">
        <PinnedBar />
        <QuickFilterBar />

        <div className="min-h-0 flex-1 overflow-x-auto overflow-y-hidden px-3 py-3 sm:px-4 sm:py-3.5">
          <div className="flex h-full min-w-full gap-3.5">
            {sortedColumns.map((column) => (
              <KanbanColumn
                key={column.id}
                column={column}
                issues={issuesByColumn.get(column.id) ?? EMPTY_ISSUES}
                cardDisplayMode={cardDisplayMode}
              />
            ))}
            <CloseDropZone isDragging={activeIssue !== null && !isDraggingOutside} />
          </div>
        </div>

        <ClosedIssuesDrawer />

        {activeIssue && isDraggingOutside && (
          <div
            role="status"
            aria-live="polite"
            className="pointer-events-none fixed bottom-5 left-1/2 z-50 flex -translate-x-1/2 items-center gap-2 rounded-full border border-[var(--accent-border)] bg-[var(--bg-surface-elevated)] px-4 py-2 text-[13px] font-medium text-[var(--text-primary)] shadow-2xl"
          >
            <Link2 className="h-4 w-4 shrink-0 text-[var(--accent-hover)]" />
            <span>
              Release over target window to paste{' '}
              <span className="font-mono text-[var(--accent-hover)]">#{activeIssue.number}</span>{' '}
              link
            </span>
          </div>
        )}
      </div>

      <CloseIssueModal />

      <DragOverlay dropAnimation={null}>
        {activeIssue ? (
          isDraggingOutside ? (
            <div className="pointer-events-none inline-flex items-center gap-2 rounded-full border border-[var(--accent-border)] bg-[var(--bg-surface-elevated)] px-3.5 py-1.5 text-[13px] font-medium text-[var(--text-primary)] shadow-2xl">
              <Link2 className="h-3.5 w-3.5 shrink-0 text-[var(--accent-hover)]" />
              <span className="font-mono text-[var(--accent-hover)]">#{activeIssue.number}</span>
              <span>Drop to paste link</span>
            </div>
          ) : (
            <div className="pointer-events-none w-[332px]">
              <IssueRow issue={activeIssue} mode={cardDisplayMode} isOverlay />
            </div>
          )
        ) : null}
      </DragOverlay>
    </DndContext>
  );
}
