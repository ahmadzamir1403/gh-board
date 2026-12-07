import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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

  const handleDragStart = (event: DragStartEvent) => {
    const issueId = String(event.active.id);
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

        {activeIssue && isDraggingOutside && (
          <div
            role="status"
            aria-live="polite"
            className="pointer-events-none fixed bottom-5 left-1/2 z-50 flex -translate-x-1/2 items-center gap-2 rounded-full border border-[var(--accent-border)] bg-[var(--bg-surface-elevated)] px-4 py-2 text-[13px] font-medium text-[var(--text-primary)] shadow-2xl"
          >
            <Link2 className="h-4 w-4 shrink-0 text-[var(--accent-hover)]" />
            <span>
              {isOverValidExternalTarget ? (
                <>
                  Release over target window to paste{' '}
                  <span className="font-mono text-[var(--accent-hover)]">
                    #{activeIssue.number}
                  </span>{' '}
                  link
                </>
              ) : (
                <>
                  Move over Orca, a terminal, or an editor to paste{' '}
                  <span className="font-mono text-[var(--accent-hover)]">
                    #{activeIssue.number}
                  </span>
                </>
              )}
            </span>
          </div>
        )}
      </div>

      <CloseIssueModal />

      <DragOverlay dropAnimation={null}>
        {activeIssue && !isDraggingOutside ? (
          <div className="pointer-events-none w-[332px]">
            <IssueRow issue={activeIssue} mode={cardDisplayMode} isOverlay />
          </div>
        ) : null}
      </DragOverlay>
    </DndContext>
  );
}
