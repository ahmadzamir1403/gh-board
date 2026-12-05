import { useMemo, useState } from 'react';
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

export function KanbanBoard() {
  const snapshot = useBoardStore((s) => s.snapshot);
  const cardDisplayMode = useBoardStore((s) => s.cardDisplayMode);
  const moveIssue = useBoardStore((s) => s.moveIssue);
  const pinIssue = useBoardStore((s) => s.pinIssue);
  const requestCloseIssue = useBoardStore((s) => s.requestCloseIssue);

  const [activeIssueId, setActiveIssueId] = useState<string | null>(null);

  const sensors = useSensors(
    useSensor(PointerSensor, {
      activationConstraint: {
        distance: 6,
      },
    }),
    useSensor(KeyboardSensor),
  );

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
    setActiveIssueId(String(event.active.id));
  };

  const handleDragEnd = (event: DragEndEvent) => {
    setActiveIssueId(null);
    if (!event.over) return;

    const issueId = String(event.active.id);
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
            <CloseDropZone isDragging={activeIssue !== null} />
          </div>
        </div>

        <ClosedIssuesDrawer />
      </div>

      <CloseIssueModal />

      <DragOverlay dropAnimation={null}>
        {activeIssue ? (
          <div className="pointer-events-none w-[332px]">
            <IssueRow issue={activeIssue} mode={cardDisplayMode} isOverlay />
          </div>
        ) : null}
      </DragOverlay>
    </DndContext>
  );
}
