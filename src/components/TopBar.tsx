import {
  LayoutList,
  Layers,
  Plus,
  RefreshCw,
  Search,
  Settings,
  X,
} from 'lucide-react';
import { useBoardStore } from '../store/boardStore';

function formatRelativeSync(iso: string | null): string {
  if (!iso) return 'Not synced';
  const diffMs = Date.now() - new Date(iso).getTime();
  if (Number.isNaN(diffMs) || diffMs < 0) return 'Just now';
  const secs = Math.floor(diffMs / 1000);
  if (secs < 45) return 'Just now';
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  return `${Math.floor(hrs / 24)}d ago`;
}

export function TopBar() {
  const snapshot = useBoardStore((s) => s.snapshot);
  const filter = useBoardStore((s) => s.filter);
  const cardDisplayMode = useBoardStore((s) => s.cardDisplayMode);
  const setFilter = useBoardStore((s) => s.setFilter);
  const setCardDisplayMode = useBoardStore((s) => s.setCardDisplayMode);
  const triggerSync = useBoardStore((s) => s.triggerSync);
  const updateSyncConfig = useBoardStore((s) => s.updateSyncConfig);
  const openCreateModal = useBoardStore((s) => s.openCreateModal);
  const openSettingsModal = useBoardStore((s) => s.openSettingsModal);

  const { syncConfig, syncStatus, projects } = snapshot;
  const isSyncing = syncStatus.state === 'syncing';
  const hasSyncError = syncStatus.state === 'error';

  const boardSelectValue =
    syncConfig.mode === 'labels'
      ? '__labels__'
      : syncConfig.activeProjectId ?? projects[0]?.id ?? '__labels__';

  const handleBoardSwitch = (value: string) => {
    if (value === '__labels__') {
      void updateSyncConfig({
        ...syncConfig,
        mode: 'labels',
        activeProjectId: null,
      });
    } else {
      void updateSyncConfig({
        ...syncConfig,
        mode: syncConfig.mode === 'labels' ? 'hybrid' : syncConfig.mode,
        activeProjectId: value,
      });
    }
  };

  return (
    <header className="workspace-glass flex h-[52px] shrink-0 items-center justify-between gap-3 border-b border-[var(--border-subtle)] bg-[var(--bg-sidebar)] px-4">
      {/* Left: Board Switcher */}
      <div className="flex min-w-0 items-center gap-2.5">
        <label htmlFor="board-switcher" className="sr-only">
          Active board
        </label>
        <select
          id="board-switcher"
          value={boardSelectValue}
          onChange={(e) => handleBoardSwitch(e.target.value)}
          className="h-8 max-w-[260px] truncate rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 pr-7 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
        >
          {projects.map((proj) => (
            <option key={proj.id} value={proj.id} className="bg-[#13171e] text-[#eef2f7]">
              {proj.owner} / {proj.title} (#{proj.number})
            </option>
          ))}
          <option value="__labels__" className="bg-[#13171e] text-[#eef2f7]">
            Multi-repo label board (status:*)
          </option>
        </select>
      </div>

      {/* Center: Instant Local Filter Bar */}
      <div className="relative flex min-w-[180px] max-w-[380px] flex-1 items-center">
        <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-[var(--text-muted)]" />
        <input
          type="text"
          value={filter.search}
          onChange={(e) => void setFilter({ search: e.target.value })}
          placeholder="Filter by title, #number, repo, or label..."
          aria-label="Filter board issues"
          className="h-8 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] pl-8 pr-7 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
        />
        {filter.search && (
          <button
            type="button"
            onClick={() => void setFilter({ search: '' })}
            aria-label="Clear filter"
            className="absolute right-1.5 flex h-5 w-5 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        )}
      </div>

      {/* Right: Display Mode Segmented Control, Sync Pill, Primary Action, Settings */}
      <div className="flex shrink-0 items-center gap-2">
        {/* Connected Segmented Toggle for Card Display Mode */}
        <div
          role="radiogroup"
          aria-label="Card display mode"
          className="inline-flex h-8 items-center rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] p-0.5"
        >
          <button
            type="button"
            role="radio"
            aria-checked={cardDisplayMode === 'grouped'}
            onClick={() => setCardDisplayMode('grouped')}
            className={[
              'inline-flex h-full items-center gap-1.5 rounded px-2 text-[13px] ui-transition-colors',
              cardDisplayMode === 'grouped'
                ? 'bg-[var(--bg-surface-active)] font-medium text-[var(--text-primary)]'
                : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]',
            ].join(' ')}
            title="Group issues by repository"
          >
            <Layers className="h-3.5 w-3.5" />
            <span className="hidden lg:inline">Grouped</span>
          </button>
          <button
            type="button"
            role="radio"
            aria-checked={cardDisplayMode === 'flat'}
            onClick={() => setCardDisplayMode('flat')}
            className={[
              'inline-flex h-full items-center gap-1.5 rounded px-2 text-[13px] ui-transition-colors',
              cardDisplayMode === 'flat'
                ? 'bg-[var(--bg-surface-active)] font-medium text-[var(--text-primary)]'
                : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]',
            ].join(' ')}
            title="Show individual issue cards"
          >
            <LayoutList className="h-3.5 w-3.5" />
            <span className="hidden lg:inline">Flat</span>
          </button>
        </div>

        {/* Interactive Sync Status Control */}
        <button
          type="button"
          onClick={() => void triggerSync()}
          disabled={isSyncing}
          title={
            hasSyncError && syncStatus.message
              ? syncStatus.message
              : 'Sync now with GitHub'
          }
          className="inline-flex h-8 items-center gap-2 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-60 ui-transition-colors"
        >
          <RefreshCw
            className={[
              'h-3.5 w-3.5 shrink-0',
              isSyncing
                ? 'animate-spin text-[var(--accent-hover)]'
                : hasSyncError
                  ? 'text-[var(--status-closed)]'
                  : 'text-[var(--status-open)]',
            ].join(' ')}
          />
          <span className="whitespace-nowrap">
            {isSyncing
              ? 'Syncing...'
              : hasSyncError
                ? 'Sync error'
                : formatRelativeSync(syncStatus.lastSyncedAt)}
          </span>
          {syncStatus.rateLimitRemaining !== null && syncStatus.rateLimitTotal !== null && (
            <span className="hidden tabular-nums border-l border-[var(--border-subtle)] pl-2 text-[13px] text-[var(--text-muted)] xl:inline">
              {syncStatus.rateLimitRemaining.toLocaleString()}/
              {syncStatus.rateLimitTotal.toLocaleString()}
            </span>
          )}
        </button>

        {/* Primary CTA */}
        <button
          type="button"
          onClick={() => openCreateModal()}
          className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[var(--accent)] px-3 text-[13px] font-medium text-white hover:bg-[var(--accent-hover)] ui-transition-colors"
        >
          <Plus className="h-4 w-4 shrink-0" />
          <span className="hidden sm:inline">New issue</span>
        </button>

        {/* Settings Trigger */}
        <button
          type="button"
          onClick={openSettingsModal}
          aria-label="Open workspace settings"
          title="Settings and sync configuration"
          className="flex h-8 w-8 items-center justify-center rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
        >
          <Settings className="h-4 w-4" />
        </button>
      </div>
    </header>
  );
}
