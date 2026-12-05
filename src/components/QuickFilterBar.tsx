import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  Bookmark,
  Check,
  ChevronDown,
  Plus,
  Search,
  Tag,
  Trash2,
  UserX,
  X,
} from 'lucide-react';
import { useBoardStore } from '../store/boardStore';

interface LabelMeta {
  name: string;
  color: string;
  count: number;
}

const MAX_INLINE_LABELS = 8;

function normalizeHex(color: string): string {
  const cleaned = color.replace(/^#/, '').trim();
  if (/^[0-9a-fA-F]{6}$/.test(cleaned) || /^[0-9a-fA-F]{3}$/.test(cleaned)) {
    return `#${cleaned}`;
  }
  return '#8490a0';
}

export function QuickFilterBar() {
  const snapshot = useBoardStore((s) => s.snapshot);
  const filter = useBoardStore((s) => s.filter);
  const filterPresets = useBoardStore((s) => s.filterPresets);

  const toggleLabelFilter = useBoardStore((s) => s.toggleLabelFilter);
  const setAssigneeFilter = useBoardStore((s) => s.setAssigneeFilter);
  const toggleUnassignedFilter = useBoardStore((s) => s.toggleUnassignedFilter);
  const clearQuickFilters = useBoardStore((s) => s.clearQuickFilters);
  const saveFilterPreset = useBoardStore((s) => s.saveFilterPreset);
  const applyFilterPreset = useBoardStore((s) => s.applyFilterPreset);
  const deleteFilterPreset = useBoardStore((s) => s.deleteFilterPreset);

  // Cache seen labels and assignees so selecting a filter does not hide sibling options
  const seenLabelsRef = useRef<Map<string, { color: string; baselineCount: number }>>(new Map());
  const seenAssigneesRef = useRef<Set<string>>(new Set());

  const [moreLabelsOpen, setMoreLabelsOpen] = useState(false);
  const [labelQuery, setLabelQuery] = useState('');
  const [presetsOpen, setPresetsOpen] = useState(false);
  const [isNamingPreset, setIsNamingPreset] = useState(false);
  const [presetName, setPresetName] = useState('');

  const moreLabelsRef = useRef<HTMLDivElement | null>(null);
  const presetsRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!moreLabelsOpen && !presetsOpen) return;

    const handlePointerDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (moreLabelsOpen && moreLabelsRef.current && !moreLabelsRef.current.contains(target)) {
        setMoreLabelsOpen(false);
      }
      if (presetsOpen && presetsRef.current && !presetsRef.current.contains(target)) {
        setPresetsOpen(false);
        setIsNamingPreset(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setMoreLabelsOpen(false);
        setPresetsOpen(false);
        setIsNamingPreset(false);
      }
    };

    document.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [moreLabelsOpen, presetsOpen]);

  const allLabels = useMemo<LabelMeta[]>(() => {
    const currentCounts = new Map<string, { color: string; count: number }>();

    for (const issue of snapshot.issues) {
      for (const lbl of issue.labels) {
        if (lbl.name.startsWith('status:')) continue;
        const prev = currentCounts.get(lbl.name);
        if (prev) {
          prev.count += 1;
        } else {
          currentCounts.set(lbl.name, { color: lbl.color, count: 1 });
        }
      }
    }

    const isUnfilteredLabels =
      filter.labels.length === 0 &&
      !filter.assignee &&
      !filter.unassigned &&
      filter.search.trim().length === 0;

    for (const [name, info] of currentCounts.entries()) {
      const existing = seenLabelsRef.current.get(name);
      if (!existing || isUnfilteredLabels) {
        seenLabelsRef.current.set(name, {
          color: info.color,
          baselineCount: isUnfilteredLabels
            ? info.count
            : Math.max(existing?.baselineCount ?? 0, info.count),
        });
      }
    }

    for (const activeName of filter.labels) {
      if (!seenLabelsRef.current.has(activeName)) {
        seenLabelsRef.current.set(activeName, { color: '8490a0', baselineCount: 0 });
      }
    }

    const list: LabelMeta[] = [];
    for (const [name, cached] of seenLabelsRef.current.entries()) {
      const live = currentCounts.get(name);
      list.push({
        name,
        color: live?.color ?? cached.color,
        count: live?.count ?? cached.baselineCount,
      });
    }

    list.sort((a, b) => {
      if (b.count !== a.count) return b.count - a.count;
      return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
    });

    return list;
  }, [snapshot.issues, filter.labels, filter.assignee, filter.unassigned, filter.search]);

  const { inlineLabels, overflowLabels } = useMemo(() => {
    const activeSet = new Set(filter.labels);
    const chosen: LabelMeta[] = [];
    const chosenNames = new Set<string>();

    // Keep top labels by frequency, ensuring active labels are always reachable
    for (const lbl of allLabels) {
      if (chosen.length >= MAX_INLINE_LABELS) break;
      chosen.push(lbl);
      chosenNames.add(lbl.name);
    }

    for (const lbl of allLabels) {
      if (activeSet.has(lbl.name) && !chosenNames.has(lbl.name)) {
        chosen.push(lbl);
        chosenNames.add(lbl.name);
      }
    }

    const overflow = allLabels.filter((lbl) => !chosenNames.has(lbl.name));
    return { inlineLabels: chosen, overflowLabels: overflow };
  }, [allLabels, filter.labels]);

  const filteredOverflowLabels = useMemo(() => {
    const q = labelQuery.trim().toLowerCase();
    if (!q) return overflowLabels;
    return overflowLabels.filter((lbl) => lbl.name.toLowerCase().includes(q));
  }, [overflowLabels, labelQuery]);

  const assigneeOptions = useMemo(() => {
    if (snapshot.currentUser) {
      seenAssigneesRef.current.add(snapshot.currentUser);
    }
    for (const issue of snapshot.issues) {
      for (const user of issue.assignees) {
        seenAssigneesRef.current.add(user.login);
      }
    }
    if (filter.assignee) {
      seenAssigneesRef.current.add(filter.assignee);
    }

    return Array.from(seenAssigneesRef.current)
      .filter((login) => login !== snapshot.currentUser)
      .sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
  }, [snapshot.issues, snapshot.currentUser, filter.assignee]);

  const hasActiveQuickFilter =
    filter.labels.length > 0 ||
    filter.assignee !== null ||
    Boolean(filter.unassigned) ||
    filter.search.trim().length > 0;

  const handleSavePreset = (event: FormEvent) => {
    event.preventDefault();
    const trimmed = presetName.trim();
    if (!trimmed) return;
    saveFilterPreset(trimmed);
    setPresetName('');
    setIsNamingPreset(false);
    setPresetsOpen(false);
  };

  return (
    <section
      aria-label="Quick filters"
      className="workspace-glass relative z-20 flex min-w-0 shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-sidebar)] px-3 py-1.5 sm:px-4"
    >
      {/* Left: Scrollable Single-Row Label Toggles + More Labels Dropdown */}
      <div className="flex min-w-0 flex-1 items-center gap-1.5">
        <div className="flex min-w-0 items-center gap-1.5 overflow-x-auto py-0.5">
          {inlineLabels.map((lbl) => {
            const isActive = filter.labels.includes(lbl.name);
            return (
              <button
                key={lbl.name}
                type="button"
                aria-pressed={isActive}
                onClick={() => void toggleLabelFilter(lbl.name)}
                className={[
                  'inline-flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 text-[13px] ui-transition-colors',
                  isActive
                    ? 'border-[var(--accent-border)] bg-[var(--accent-subtle)] font-medium text-[var(--text-primary)]'
                    : 'border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]',
                ].join(' ')}
              >
                <span
                  className="h-2 w-2 shrink-0 rounded-full"
                  style={{ backgroundColor: normalizeHex(lbl.color) }}
                  aria-hidden="true"
                />
                <span>{lbl.name}</span>
              </button>
            );
          })}
        </div>

        {overflowLabels.length > 0 && (
          <div ref={moreLabelsRef} className="relative shrink-0">
            <button
              type="button"
              aria-expanded={moreLabelsOpen}
              onClick={() => {
                setMoreLabelsOpen((prev) => !prev);
                setPresetsOpen(false);
                setLabelQuery('');
              }}
              className="inline-flex h-7 items-center gap-1 whitespace-nowrap rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
            >
              <Tag className="h-3.5 w-3.5 text-[var(--text-muted)]" />
              <span>More labels</span>
              <span className="tabular-nums text-[var(--text-muted)]">
                ({overflowLabels.length})
              </span>
              <ChevronDown className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            </button>

            {moreLabelsOpen && (
              <div className="workspace-glass absolute left-0 top-full z-40 mt-1.5 w-[248px] overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl">
                <div className="flex items-center gap-2 border-b border-[var(--border-subtle)] px-2.5 py-2">
                  <Search className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
                  <input
                    type="text"
                    value={labelQuery}
                    onChange={(e) => setLabelQuery(e.target.value)}
                    placeholder="Search labels..."
                    aria-label="Search additional labels"
                    autoFocus
                    className="h-6 min-w-0 flex-1 bg-transparent text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
                  />
                </div>
                <div className="max-h-[240px] overflow-y-auto p-1">
                  {filteredOverflowLabels.length === 0 ? (
                    <p className="px-2.5 py-3 text-center text-[13px] text-[var(--text-muted)]">
                      No matching labels
                    </p>
                  ) : (
                    filteredOverflowLabels.map((lbl) => {
                      const isActive = filter.labels.includes(lbl.name);
                      return (
                        <button
                          key={lbl.name}
                          type="button"
                          onClick={() => void toggleLabelFilter(lbl.name)}
                          className={[
                            'flex w-full items-center justify-between gap-2 rounded px-2 py-1.5 text-left text-[13px] ui-transition-colors',
                            isActive
                              ? 'bg-[var(--accent-subtle)] font-medium text-[var(--text-primary)]'
                              : 'text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)]',
                          ].join(' ')}
                        >
                          <span className="flex min-w-0 items-center gap-2">
                            <span
                              className="h-2 w-2 shrink-0 rounded-full"
                              style={{ backgroundColor: normalizeHex(lbl.color) }}
                              aria-hidden="true"
                            />
                            <span className="truncate">{lbl.name}</span>
                          </span>
                          <span className="flex shrink-0 items-center gap-1.5">
                            <span className="tabular-nums text-[var(--text-muted)]">
                              {lbl.count}
                            </span>
                            {isActive && (
                              <Check className="h-3.5 w-3.5 text-[var(--accent-hover)]" />
                            )}
                          </span>
                        </button>
                      );
                    })
                  )}
                </div>
              </div>
            )}
          </div>
        )}
      </div>

      {/* Right: Assignee Select, Unassigned Toggle, Presets Dropdown, Clear, Count */}
      <div className="flex shrink-0 items-center gap-1.5">
        <label htmlFor="quick-filter-assignee" className="sr-only">
          Filter by assignee
        </label>
        <select
          id="quick-filter-assignee"
          value={filter.assignee ?? ''}
          onChange={(e) => void setAssigneeFilter(e.target.value || null)}
          className={[
            'h-7 max-w-[116px] truncate rounded-md border bg-[var(--bg-surface)] px-2 pr-6 text-[13px] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors sm:max-w-[164px]',
            filter.assignee
              ? 'border-[var(--accent-border)] font-medium text-[var(--text-primary)]'
              : 'border-[var(--border-default)] text-[var(--text-secondary)]',
          ].join(' ')}
        >
          <option value="" className="bg-[#13171e] text-[#eef2f7]">
            Anyone
          </option>
          {snapshot.currentUser && (
            <option
              value={snapshot.currentUser}
              className="bg-[#13171e] text-[#eef2f7]"
            >
              Me (@{snapshot.currentUser})
            </option>
          )}
          {assigneeOptions.map((login) => (
            <option key={login} value={login} className="bg-[#13171e] text-[#eef2f7]">
              @{login}
            </option>
          ))}
        </select>

        <button
          type="button"
          aria-pressed={Boolean(filter.unassigned)}
          onClick={() => void toggleUnassignedFilter()}
          className={[
            'inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 text-[13px] ui-transition-colors',
            filter.unassigned
              ? 'border-[var(--accent-border)] bg-[var(--accent-subtle)] font-medium text-[var(--text-primary)]'
              : 'border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]',
          ].join(' ')}
        >
          <UserX className="h-3.5 w-3.5 shrink-0" />
          <span>Unassigned</span>
        </button>

        {/* Saved Filter Presets Dropdown */}
        <div ref={presetsRef} className="relative shrink-0">
          <button
            type="button"
            aria-expanded={presetsOpen}
            onClick={() => {
              setPresetsOpen((prev) => !prev);
              setMoreLabelsOpen(false);
              setIsNamingPreset(false);
            }}
            className="inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            <Bookmark className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            <span>Presets</span>
            {filterPresets.length > 0 && (
              <span className="tabular-nums text-[var(--text-muted)]">
                ({filterPresets.length})
              </span>
            )}
            <ChevronDown className="h-3.5 w-3.5 text-[var(--text-muted)]" />
          </button>

          {presetsOpen && (
            <div className="workspace-glass absolute right-0 top-full z-40 mt-1.5 w-[272px] overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl">
              <div className="max-h-[220px] overflow-y-auto p-1">
                {filterPresets.length === 0 ? (
                  <p className="px-2.5 py-3 text-center text-[13px] text-[var(--text-muted)]">
                    No saved filter presets yet
                  </p>
                ) : (
                  filterPresets.map((preset) => (
                    <div
                      key={preset.id}
                      className="group flex items-center justify-between gap-1 rounded px-1 py-0.5 hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
                    >
                      <button
                        type="button"
                        onClick={() => {
                          void applyFilterPreset(preset.id);
                          setPresetsOpen(false);
                        }}
                        className="min-w-0 flex-1 truncate px-1.5 py-1 text-left text-[13px] font-medium text-[var(--text-primary)]"
                      >
                        {preset.name}
                      </button>
                      <button
                        type="button"
                        onClick={() => deleteFilterPreset(preset.id)}
                        aria-label={`Delete preset ${preset.name}`}
                        className="flex h-6 w-6 shrink-0 items-center justify-center rounded text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-surface-active)] hover:text-[var(--text-primary)] focus:opacity-100 group-hover:opacity-100 ui-transition-colors"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  ))
                )}
              </div>

              <div className="border-t border-[var(--border-subtle)] p-2">
                {isNamingPreset ? (
                  <form onSubmit={handleSavePreset} className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={presetName}
                      onChange={(e) => setPresetName(e.target.value)}
                      placeholder="Preset name..."
                      aria-label="Filter preset name"
                      autoFocus
                      className="h-7 min-w-0 flex-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                    />
                    <button
                      type="submit"
                      disabled={!presetName.trim()}
                      className="inline-flex h-7 shrink-0 items-center rounded-md bg-[var(--accent)] px-2.5 text-[13px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50 ui-transition-colors"
                    >
                      Save
                    </button>
                  </form>
                ) : (
                  <button
                    type="button"
                    onClick={() => setIsNamingPreset(true)}
                    className="flex w-full items-center gap-1.5 rounded-md px-2 py-1 text-left text-[13px] text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
                  >
                    <Plus className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                    <span>Save current filters...</span>
                  </button>
                )}
              </div>
            </div>
          )}
        </div>

        {hasActiveQuickFilter && (
          <button
            type="button"
            onClick={() => void clearQuickFilters()}
            className="inline-flex h-7 items-center gap-1 whitespace-nowrap rounded-md px-2 text-[13px] font-medium text-[var(--accent-hover)] hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
          >
            <X className="h-3.5 w-3.5" />
            <span>Clear</span>
          </button>
        )}

        <span className="hidden tabular-nums whitespace-nowrap border-l border-[var(--border-subtle)] pl-2.5 text-[13px] text-[var(--text-muted)] md:inline">
          {snapshot.issues.length} {snapshot.issues.length === 1 ? 'issue' : 'issues'}
        </span>
      </div>
    </section>
  );
}
