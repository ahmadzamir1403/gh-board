import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  DndContext,
  DragOverlay,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  closestCorners,
  pointerWithin,
  useSensor,
  useSensors,
  type CollisionDetection,
  type DragEndEvent,
  type DragStartEvent,
} from '@dnd-kit/core';
import { arrayMove } from '@dnd-kit/sortable';
import { Link2 } from 'lucide-react';
import {
  isTauriRuntime,
  onExternalDragCompleted,
  onExternalDragState,
  startExternalDragWatch,
  stopExternalDragWatch,
} from '../lib/tauri';
import type { ExternalDragCompletedEvent, Issue } from '../lib/types';
import { useBoardStore } from '../store/boardStore';
import { CloseDropZone } from './CloseDropZone';
import { CloseIssueModal } from './CloseIssueModal';
import { ClosedIssuesDrawer } from './ClosedIssuesDrawer';
import { HiddenIssuesDrawer } from './HiddenIssuesDrawer';
import { IssueRow } from './IssueRow';
import { KanbanColumn } from './KanbanColumn';
import { PinnedBar } from './PinnedBar';
import { QuickFilterBar } from './QuickFilterBar';
import { RepoGroupCard } from './RepoGroupCard';

const EMPTY_ISSUES: Issue[] = [];

const boardCollisionDetection: CollisionDetection = (args) => {
  const activeType = args.active.data.current?.type;
  if (activeType === 'repo-group') {
    const activeColumnId = args.active.data.current?.columnId;
    const sameColumnGroups = args.droppableContainers.filter(
      (container) =>
        container.data.current?.type === 'repo-group' &&
        container.data.current?.columnId === activeColumnId,
    );
    return closestCenter({
      ...args,
      droppableContainers: sameColumnGroups,
    });
  }

  // For individual issue cards, ignore repo-group sortable containers so drops land on columns/dropzones.
  const issueTargets = args.droppableContainers.filter(
    (container) => container.data.current?.type !== 'repo-group',
  );
  const filteredArgs = { ...args, droppableContainers: issueTargets };
  const pointerCollisions = pointerWithin(filteredArgs);
  if (pointerCollisions.length > 0) {
    return pointerCollisions;
  }
  return closestCorners(filteredArgs);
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
  const repoGroupOrder = useBoardStore((s) => s.repoGroupOrder);
  const reorderRepoGroup = useBoardStore((s) => s.reorderRepoGroup);
  const moveIssue = useBoardStore((s) => s.moveIssue);
  const pinIssue = useBoardStore((s) => s.pinIssue);
  const requestCloseIssue = useBoardStore((s) => s.requestCloseIssue);
  const pushToast = useBoardStore((s) => s.pushToast);

  const [activeIssueId, setActiveIssueId] = useState<string | null>(null);
  const [activeGroup, setActiveGroup] = useState<{
    columnId: string;
    repoFullName: string;
  } | null>(null);
  const [isDraggingOutside, setIsDraggingOutside] = useState(false);
  const [isOverValidExternalTarget, setIsOverValidExternalTarget] = useState(false);
  const isDraggingOutsideRef = useRef(false);
  const activeIssueIdRef = useRef<string | null>(null);
  const handledExternalDropRef = useRef<string | null>(null);

  const sensors = useSensors(
    useSensor(PointerSensor, {
      activationConstraint: {
        distance: 6,
      },
    }),
    useSensor(KeyboardSensor),
  );

  const handleExternalDropResult = useCallback(
    async (evt: ExternalDragCompletedEvent) => {
      if (evt.pasted) {
        pushToast({
          kind: 'success',
          title: `Pasted #${evt.issueNumber} link`,
          message: evt.repoFullName,
          durationMs: 2200,
        });
        return;
      }

      if (evt.reason === 'desktop_or_self') {
        return;
      }

      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        try {
          await navigator.clipboard.writeText(evt.url);
          pushToast({
            kind: 'info',
            title: `Copied #${evt.issueNumber} link`,
            message:
              evt.reason === 'unfocused'
                ? 'Target window could not be focused (may be running as Administrator).'
                : evt.url,
            durationMs: 3200,
          });
        } catch {
          // Clipboard unavailable
        }
      }
    },
    [pushToast],
  );

  // Listen to Rust OS-level cursor watcher events (reliable outside WebView2 bounds + native floating pill).
  useEffect(() => {
    if (!isTauriRuntime()) return;

    let cancelled = false;
    let unlistenState: (() => void) | null = null;
    let unlistenCompleted: (() => void) | null = null;

    void onExternalDragState((evt) => {
      if (cancelled) return;
      if (activeIssueIdRef.current && evt.issueId !== activeIssueIdRef.current) return;
      isDraggingOutsideRef.current = evt.outside;
      setIsDraggingOutside(evt.outside);
      setIsOverValidExternalTarget(evt.overValidTarget);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenState = fn;
    });

    void onExternalDragCompleted((evt) => {
      if (cancelled) return;
      handledExternalDropRef.current = evt.issueId;
      window.setTimeout(() => {
        if (handledExternalDropRef.current === evt.issueId) {
          handledExternalDropRef.current = null;
        }
      }, 400);

      isDraggingOutsideRef.current = false;
      setIsDraggingOutside(false);
      setIsOverValidExternalTarget(false);

      // If WebView2 missed `pointerup` outside the window, cancel dnd-kit cleanly via Escape.
      if (activeIssueIdRef.current !== null) {
        activeIssueIdRef.current = null;
        setActiveIssueId(null);
        window.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: 'Escape',
            code: 'Escape',
            bubbles: true,
            cancelable: true,
          }),
        );
      }

      void handleExternalDropResult(evt);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenCompleted = fn;
    });

    return () => {
      cancelled = true;
      unlistenState?.();
      unlistenCompleted?.();
    };
  }, [handleExternalDropResult]);

  // Browser-preview fallback when running outside Tauri desktop runtime.
  useEffect(() => {
    if (isTauriRuntime() || !activeIssueId || !dragOutsideToPasteLink) {
      if (!activeIssueId) {
        isDraggingOutsideRef.current = false;
        setIsDraggingOutside(false);
        setIsOverValidExternalTarget(false);
      }
      return;
    }

    const handlePointerMove = (event: PointerEvent) => {
      const outside = isPointOutsideViewport(event.clientX, event.clientY);
      if (outside !== isDraggingOutsideRef.current) {
        isDraggingOutsideRef.current = outside;
        setIsDraggingOutside(outside);
        setIsOverValidExternalTarget(outside);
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

  const activeGroupIssues = useMemo(() => {
    if (!activeGroup) return EMPTY_ISSUES;
    const colIssues = issuesByColumn.get(activeGroup.columnId) ?? EMPTY_ISSUES;
    return colIssues.filter((i) => i.repoFullName === activeGroup.repoFullName);
  }, [activeGroup, issuesByColumn]);

  const handleDragStart = (event: DragStartEvent) => {
    const activeData = event.active.data.current;
    if (activeData?.type === 'repo-group') {
      setActiveGroup({
        columnId: String(activeData.columnId),
        repoFullName: String(activeData.repoFullName),
      });
      setActiveIssueId(null);
      activeIssueIdRef.current = null;
      return;
    }

    const issueId = String(event.active.id);
    setActiveGroup(null);
    handledExternalDropRef.current = null;
    isDraggingOutsideRef.current = false;
    setIsDraggingOutside(false);
    setIsOverValidExternalTarget(false);
    activeIssueIdRef.current = issueId;
    setActiveIssueId(issueId);

    if (dragOutsideToPasteLink && isTauriRuntime()) {
      const dragged = snapshot.issues.find((i) => i.id === issueId);
      if (dragged?.htmlUrl?.trim()) {
        void startExternalDragWatch({
          issueId: dragged.id,
          issueNumber: dragged.number,
          repoFullName: dragged.repoFullName,
          url: dragged.htmlUrl.trim(),
        });
      }
    }
  };

  const handleDragEnd = (event: DragEndEvent) => {
    const activeData = event.active.data.current;
    if (activeData?.type === 'repo-group') {
      setActiveGroup(null);
      const overData = event.over?.data.current;
      if (
        !overData ||
        overData.type !== 'repo-group' ||
        overData.columnId !== activeData.columnId
      ) {
        return;
      }

      const columnId = String(activeData.columnId);
      const fromRepo = String(activeData.repoFullName);
      const toRepo = String(overData.repoFullName);
      if (fromRepo === toRepo) return;

      const colIssues = issuesByColumn.get(columnId) ?? EMPTY_ISSUES;
      const grouped = new Map<string, Issue[]>();
      for (const issue of colIssues) {
        const list = grouped.get(issue.repoFullName) ?? [];
        list.push(issue);
        grouped.set(issue.repoFullName, list);
      }

      const existingOrder = repoGroupOrder[columnId];
      const orderIndex = new Map<string, number>();
      if (existingOrder) {
        existingOrder.forEach((repo, idx) => orderIndex.set(repo, idx));
      }

      const currentRepos = Array.from(grouped.entries())
        .sort((a, b) => {
          const idxA = orderIndex.get(a[0]);
          const idxB = orderIndex.get(b[0]);
          if (idxA !== undefined && idxB !== undefined) return idxA - idxB;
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
        })
        .map(([repo]) => repo);

      const oldIndex = currentRepos.indexOf(fromRepo);
      const newIndex = currentRepos.indexOf(toRepo);
      if (oldIndex !== -1 && newIndex !== -1 && oldIndex !== newIndex) {
        reorderRepoGroup(columnId, arrayMove(currentRepos, oldIndex, newIndex));
      }
      return;
    }

    const issueId = String(event.active.id);
    const alreadyHandledExternally = handledExternalDropRef.current === issueId;
    const droppedOutside = dragOutsideToPasteLink && isDraggingOutsideRef.current;
    const draggedIssue = snapshot.issues.find((i) => i.id === issueId) ?? null;

    activeIssueIdRef.current = null;
    isDraggingOutsideRef.current = false;
    setIsDraggingOutside(false);
    setIsOverValidExternalTarget(false);
    setActiveIssueId(null);

    if (alreadyHandledExternally) {
      return;
    }

    if (droppedOutside) {
      // In Tauri runtime, the Rust OS watcher handles the release paste and emits `drag-paste:completed`.
      // In browser preview mode, fall back to copying the URL to clipboard.
      if (!isTauriRuntime() && draggedIssue?.htmlUrl?.trim()) {
        void handleExternalDropResult({
          issueId: draggedIssue.id,
          issueNumber: draggedIssue.number,
          repoFullName: draggedIssue.repoFullName,
          url: draggedIssue.htmlUrl.trim(),
          pasted: false,
          reason: 'browser_preview',
        });
      }
      return;
    }

    if (isTauriRuntime()) {
      void stopExternalDragWatch();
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
    setActiveGroup(null);
    const wasExternalHandled =
      activeIssueIdRef.current !== null &&
      handledExternalDropRef.current === activeIssueIdRef.current;
    activeIssueIdRef.current = null;
    isDraggingOutsideRef.current = false;
    setIsDraggingOutside(false);
    setIsOverValidExternalTarget(false);
    setActiveIssueId(null);
    if (isTauriRuntime() && !wasExternalHandled) {
      void stopExternalDragWatch();
    }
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
        <HiddenIssuesDrawer />

        {activeIssue && isDraggingOutside && (
          <div
            role="status"
            aria-live="polite"
            className="pointer-events-none fixed bottom-4 left-1/2 z-50 flex -translate-x-1/2 items-center gap-2 rounded-full border border-[var(--accent-border)] bg-[var(--bg-surface-elevated)]/92 px-3 py-1.5 text-[12px] font-medium text-[var(--text-primary)] shadow-xl backdrop-blur-md"
          >
            <span className="inline-flex items-center gap-1 rounded-full bg-[var(--accent-subtle)] px-2 py-0.5 font-mono text-[11px] font-semibold text-[var(--accent-hover)]">
              <Link2 className="h-3 w-3 shrink-0" />
              #{activeIssue.number}
            </span>
            <span className="text-[var(--text-secondary)]">
              {isOverValidExternalTarget ? 'Release to paste link' : 'Move over target window'}
            </span>
          </div>
        )}
      </div>

      <CloseIssueModal />

      <DragOverlay dropAnimation={null}>
        {activeGroup ? (
          <div className="pointer-events-none w-[332px]">
            <RepoGroupCard
              columnId={activeGroup.columnId}
              repoFullName={activeGroup.repoFullName}
              issues={activeGroupIssues}
              isOverlay
            />
          </div>
        ) : activeIssue && !isDraggingOutside ? (
          <div className="pointer-events-none w-[332px]">
            <IssueRow issue={activeIssue} mode={cardDisplayMode} isOverlay />
          </div>
        ) : null}
      </DragOverlay>
    </DndContext>
  );
}
