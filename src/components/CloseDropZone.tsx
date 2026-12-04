import { useDroppable } from '@dnd-kit/core';
import { XCircle } from 'lucide-react';

export interface CloseDropZoneProps {
  isDragging: boolean;
}

export function CloseDropZone({ isDragging }: CloseDropZoneProps) {
  const { isOver, setNodeRef } = useDroppable({
    id: 'close-issue-dropzone',
    data: { type: 'close-issue-dropzone' },
  });

  return (
    <section
      ref={setNodeRef}
      aria-label="Close issue dropzone"
      className={[
        'workspace-glass flex h-full w-[252px] shrink-0 flex-col rounded-lg border ui-transition-colors',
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

      {/* Drop Target Body */}
      <div className="flex min-h-0 flex-1 p-2.5">
        <div
          className={[
            'flex flex-1 flex-col items-center justify-center gap-2.5 rounded-md border border-dashed px-5 text-center ui-transition-colors',
            isOver
              ? 'border-[var(--status-closed)] bg-[color-mix(in_srgb,var(--status-closed)_12%,transparent)]'
              : isDragging
                ? 'border-[color-mix(in_srgb,var(--status-closed)_52%,transparent)] bg-[color-mix(in_srgb,var(--status-closed)_5%,transparent)]'
                : 'border-[var(--border-default)]',
          ].join(' ')}
        >
          <XCircle
            className={[
              'h-7 w-7 shrink-0 ui-transition-colors',
              isOver
                ? 'text-[var(--status-closed)]'
                : isDragging
                  ? 'text-[color-mix(in_srgb,var(--status-closed)_85%,var(--text-primary))]'
                  : 'text-[var(--text-muted)]',
            ].join(' ')}
          />
          <p
            className={[
              'text-[14px] font-medium ui-transition-colors',
              isOver || isDragging
                ? 'text-[var(--text-primary)]'
                : 'text-[var(--text-secondary)]',
            ].join(' ')}
          >
            {isOver ? 'Release to verify & close' : 'Drop here to close'}
          </p>
          <p className="max-w-[200px] text-[13px] leading-snug text-[var(--text-muted)]">
            {isOver
              ? 'Confirmation is required before closing on GitHub.'
              : 'Asks for confirmation before closing on GitHub.'}
          </p>
        </div>
      </div>
    </section>
  );
}
