import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import {
  Archive,
  AtSign,
  Bookmark,
  CircleDot,
  FilterX,
  FolderGit2,
  Layers,
  LayoutGrid,
  LayoutList,
  Palette,
  Play,
  Plus,
  RefreshCw,
  Search,
  Settings,
  UserCheck,
  UserX,
} from 'lucide-react';
import type { QuickView } from '../lib/types';
import { useBoardStore } from '../store/boardStore';

interface PaletteEntry {
  id: string;
  section: 'Actions' | 'Views' | 'Repositories' | 'Issues';
  label: string;
  meta?: string;
  monoPrefix?: string;
  keywords: string;
  icon: typeof Search;
  onSelect: () => void;
}

const SECTION_ORDER: Array<PaletteEntry['section']> = [
  'Actions',
  'Views',
  'Repositories',
  'Issues',
];

export function CommandPalette() {
  const isOpen = useBoardStore((s) => s.isCommandPaletteOpen);
  const snapshot = useBoardStore((s) => s.snapshot);
  const filter = useBoardStore((s) => s.filter);
  const cardDisplayMode = useBoardStore((s) => s.cardDisplayMode);
  const appearance = useBoardStore((s) => s.appearance);
  const filterPresets = useBoardStore((s) => s.filterPresets);

  const closeCommandPalette = useBoardStore((s) => s.closeCommandPalette);
  const openCreateModal = useBoardStore((s) => s.openCreateModal);
  const openSettingsModal = useBoardStore((s) => s.openSettingsModal);
  const openClosedDrawer = useBoardStore((s) => s.openClosedDrawer);
  const setCardDisplayMode = useBoardStore((s) => s.setCardDisplayMode);
  const setTheme = useBoardStore((s) => s.setTheme);
  const setActiveView = useBoardStore((s) => s.setActiveView);
  const setFilter = useBoardStore((s) => s.setFilter);
  const setAssigneeFilter = useBoardStore((s) => s.setAssigneeFilter);
  const toggleUnassignedFilter = useBoardStore((s) => s.toggleUnassignedFilter);
  const clearQuickFilters = useBoardStore((s) => s.clearQuickFilters);
  const applyFilterPreset = useBoardStore((s) => s.applyFilterPreset);
  const toggleRepoFilter = useBoardStore((s) => s.toggleRepoFilter);
  const selectIssue = useBoardStore((s) => s.selectIssue);
  const triggerSync = useBoardStore((s) => s.triggerSync);

  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    setQuery('');
    setActiveIndex(0);
    window.requestAnimationFrame(() => {
      inputRef.current?.focus();
    });
  }, [isOpen]);

  const allEntries = useMemo<PaletteEntry[]>(() => {
    const entries: PaletteEntry[] = [
      {
        id: 'action-create-issue',
        section: 'Actions',
        label: 'Create new issue',
        meta: 'Open composer',
        keywords: 'create new issue add task bug',
        icon: Plus,
        onSelect: () => {
          closeCommandPalette();
          openCreateModal();
        },
      },
      {
        id: 'action-toggle-card-mode',
        section: 'Actions',
        label:
          cardDisplayMode === 'grouped'
            ? 'Switch to flat issue cards'
            : 'Switch to grouped by repository',
        meta: cardDisplayMode === 'grouped' ? 'Currently grouped' : 'Currently flat',
        keywords: 'card mode flat grouped layout view display',
        icon: cardDisplayMode === 'grouped' ? LayoutList : Layers,
        onSelect: () => {
          setCardDisplayMode(cardDisplayMode === 'grouped' ? 'flat' : 'grouped');
          closeCommandPalette();
        },
      },
      {
        id: 'action-showcase',
        section: 'Actions',
        label: 'Open interactive product walkthrough',
        meta: 'Demo view',
        keywords: 'showcase demo walkthrough stageshow preview',
        icon: Play,
        onSelect: () => {
          closeCommandPalette();
          setActiveView('showcase');
        },
      },
      {
        id: 'action-sync-now',
        section: 'Actions',
        label: 'Sync now with GitHub',
        meta: 'Manual refresh',
        keywords: 'sync refresh pull fetch github',
        icon: RefreshCw,
        onSelect: () => {
          closeCommandPalette();
          void triggerSync();
        },
      },
      {
        id: 'action-settings',
        section: 'Actions',
        label: 'Open workspace settings',
        meta: 'Auth and sync',
        keywords: 'settings auth token pat device flow sync mode project background',
        icon: Settings,
        onSelect: () => {
          closeCommandPalette();
          openSettingsModal();
        },
      },
      {
        id: 'action-theme-obsidian',
        section: 'Actions',
        label: 'Theme: Obsidian',
        meta: appearance.theme === 'obsidian' ? 'Active' : 'Dark workspace',
        keywords: 'theme obsidian dark default color palette appearance',
        icon: Palette,
        onSelect: () => {
          setTheme('obsidian');
          closeCommandPalette();
        },
      },
      {
        id: 'action-theme-cyberpunk',
        section: 'Actions',
        label: 'Theme: Cyberpunk',
        meta: appearance.theme === 'cyberpunk' ? 'Active' : 'Neon cyan',
        keywords: 'theme cyberpunk neon cyan wallpaper color palette appearance',
        icon: Palette,
        onSelect: () => {
          setTheme('cyberpunk');
          closeCommandPalette();
        },
      },
      {
        id: 'action-recently-closed',
        section: 'Actions',
        label: 'Show recently closed',
        meta: 'Reopen drawer',
        keywords: 'recently closed issues archive reopen drawer history',
        icon: Archive,
        onSelect: () => {
          closeCommandPalette();
          void openClosedDrawer();
        },
      },
      {
        id: 'action-clear-filters',
        section: 'Actions',
        label: 'Clear filters',
        meta: 'Reset quick filters',
        keywords: 'clear reset filters labels assignee unassigned search',
        icon: FilterX,
        onSelect: () => {
          closeCommandPalette();
          void clearQuickFilters();
        },
      },
      {
        id: 'action-filter-unassigned',
        section: 'Actions',
        label: 'Filter: Unassigned',
        meta: filter.unassigned ? 'Active' : 'Zero assignees',
        keywords: 'filter unassigned no assignee empty owner',
        icon: UserX,
        onSelect: () => {
          closeCommandPalette();
          void toggleUnassignedFilter();
        },
      },
      {
        id: 'action-filter-assigned-me',
        section: 'Actions',
        label: 'Filter: Assigned to me',
        meta:
          snapshot.currentUser && filter.assignee === snapshot.currentUser
            ? 'Active'
            : snapshot.currentUser
              ? `@${snapshot.currentUser}`
              : 'Current user',
        keywords: 'filter assigned me mine current user assignee',
        icon: UserCheck,
        onSelect: () => {
          closeCommandPalette();
          if (snapshot.currentUser) {
            const next =
              filter.assignee === snapshot.currentUser ? null : snapshot.currentUser;
            void setAssigneeFilter(next);
          } else {
            void setFilter({ quickView: 'assigned' });
          }
        },
      },
      {
        id: 'action-theme-nature',
        section: 'Actions',
        label: 'Theme: Nature',
        meta: appearance.theme === 'nature' ? 'Active' : 'Forest emerald',
        keywords: 'theme nature forest emerald green wallpaper color palette appearance',
        icon: Palette,
        onSelect: () => {
          setTheme('nature');
          closeCommandPalette();
        },
      },
    ];

    for (const preset of filterPresets) {
      entries.push({
        id: `action-preset-${preset.id}`,
        section: 'Actions',
        label: `Apply preset: ${preset.name}`,
        meta: 'Saved filter',
        keywords: `preset filter saved apply ${preset.name}`,
        icon: Bookmark,
        onSelect: () => {
          closeCommandPalette();
          void applyFilterPreset(preset.id);
        },
      });
    }

    const quickViews: Array<{ id: QuickView; label: string; icon: typeof LayoutGrid }> = [
      { id: 'board', label: 'Board', icon: LayoutGrid },
      { id: 'my_issues', label: 'My issues', icon: CircleDot },
      { id: 'assigned', label: 'Assigned to me', icon: UserCheck },
      { id: 'mentions', label: 'Mentions', icon: AtSign },
    ];

    for (const view of quickViews) {
      entries.push({
        id: `view-${view.id}`,
        section: 'Views',
        label: view.label,
        meta: filter.quickView === view.id ? 'Active' : undefined,
        keywords: `view filter ${view.label}`,
        icon: view.icon,
        onSelect: () => {
          closeCommandPalette();
          void setFilter({ quickView: view.id });
        },
      });
    }

    for (const repo of snapshot.repositories) {
      const isFiltered = filter.repoIds.includes(repo.id);
      entries.push({
        id: `repo-${repo.id}`,
        section: 'Repositories',
        label: repo.fullName,
        meta: isFiltered ? 'Filtered' : `${repo.openIssueCount} open`,
        keywords: `repo repository ${repo.fullName} ${repo.owner} ${repo.name}`,
        icon: FolderGit2,
        onSelect: () => {
          closeCommandPalette();
          void toggleRepoFilter(repo.id);
        },
      });
    }

    for (const issue of snapshot.issues) {
      const labelText = issue.labels.map((l) => l.name).join(' ');
      const assigneeText = issue.assignees.map((a) => a.login).join(' ');
      entries.push({
        id: `issue-${issue.id}`,
        section: 'Issues',
        monoPrefix: `#${issue.number}`,
        label: issue.title,
        meta: issue.repoFullName,
        keywords: `#${issue.number} ${issue.number} ${issue.title} ${issue.repoFullName} ${labelText} ${assigneeText}`,
        icon: CircleDot,
        onSelect: () => {
          closeCommandPalette();
          void selectIssue(issue.id);
        },
      });
    }

    return entries;
  }, [
    snapshot.repositories,
    snapshot.issues,
    snapshot.currentUser,
    filter.quickView,
    filter.repoIds,
    filter.unassigned,
    filter.assignee,
    filterPresets,
    cardDisplayMode,
    appearance.theme,
    closeCommandPalette,
    openCreateModal,
    openSettingsModal,
    openClosedDrawer,
    setCardDisplayMode,
    setTheme,
    setActiveView,
    setFilter,
    setAssigneeFilter,
    toggleUnassignedFilter,
    clearQuickFilters,
    applyFilterPreset,
    toggleRepoFilter,
    selectIssue,
    triggerSync,
  ]);

  const filteredEntries = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return allEntries;
    const tokens = q.split(/\s+/).filter(Boolean);
    return allEntries.filter((entry) => {
      const haystack = `${entry.label} ${entry.meta ?? ''} ${entry.keywords}`.toLowerCase();
      return tokens.every((token) => haystack.includes(token));
    });
  }, [allEntries, query]);

  const groupedSections = useMemo(() => {
    const groups: Array<{
      section: PaletteEntry['section'];
      items: Array<{ entry: PaletteEntry; flatIndex: number }>;
    }> = [];

    let cursor = 0;
    for (const section of SECTION_ORDER) {
      const matching = filteredEntries.filter((e) => e.section === section);
      if (matching.length === 0) continue;
      const items = matching.map((entry) => ({ entry, flatIndex: cursor++ }));
      groups.push({ section, items });
    }
    return groups;
  }, [filteredEntries]);

  const flatOrdered = useMemo(
    () => groupedSections.flatMap((g) => g.items.map((item) => item.entry)),
    [groupedSections],
  );

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  useEffect(() => {
    if (!isOpen) return;
    const activeEl = listRef.current?.querySelector<HTMLElement>(
      `[data-palette-index="${activeIndex}"]`,
    );
    activeEl?.scrollIntoView({ block: 'nearest' });
  }, [activeIndex, isOpen]);

  if (!isOpen) return null;

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      closeCommandPalette();
      return;
    }

    if (flatOrdered.length === 0) return;

    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActiveIndex((prev) => (prev + 1) % flatOrdered.length);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActiveIndex((prev) => (prev - 1 + flatOrdered.length) % flatOrdered.length);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const target = flatOrdered[activeIndex];
      target?.onSelect();
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Command palette"
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/65 px-3 pt-[12vh] sm:px-4"
      onClick={closeCommandPalette}
      onKeyDown={handleKeyDown}
    >
      <div
        className="workspace-glass flex max-h-[70vh] w-full max-w-[min(600px,calc(100vw-24px))] flex-col overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Search Input */}
        <div className="flex shrink-0 items-center gap-2.5 border-b border-[var(--border-subtle)] px-3.5 py-2.5">
          <Search className="h-4 w-4 shrink-0 text-[var(--text-muted)]" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search issues, repositories, views, or commands..."
            aria-label="Search commands and issues"
            className="h-8 min-w-0 flex-1 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
          />
          <kbd className="font-mono shrink-0 rounded border border-[var(--border-default)] bg-[var(--bg-surface)] px-1.5 py-0.5 text-[13px] text-[var(--text-muted)]">
            Esc
          </kbd>
        </div>

        {/* Results List */}
        <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto p-2">
          {groupedSections.length === 0 ? (
            <div className="px-3 py-8 text-center text-[13px] text-[var(--text-muted)]">
              No matching issues, repositories, or commands.
            </div>
          ) : (
            <div className="space-y-3">
              {groupedSections.map((group) => (
                <div key={group.section}>
                  <div className="px-2.5 pb-1 text-[13px] font-medium text-[var(--text-muted)]">
                    {group.section}
                  </div>
                  <ul className="space-y-0.5">
                    {group.items.map(({ entry, flatIndex }) => {
                      const Icon = entry.icon;
                      const isActive = flatIndex === activeIndex;
                      return (
                        <li key={entry.id}>
                          <button
                            type="button"
                            data-palette-index={flatIndex}
                            onMouseEnter={() => setActiveIndex(flatIndex)}
                            onClick={entry.onSelect}
                            className={[
                              'flex w-full items-center justify-between gap-3 rounded-md px-2.5 py-2 text-left text-[13px] ui-transition-colors',
                              isActive
                                ? 'bg-[var(--bg-surface-active)] text-[var(--text-primary)]'
                                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)]',
                            ].join(' ')}
                          >
                            <span className="flex min-w-0 items-center gap-2.5">
                              <Icon
                                className={[
                                  'h-4 w-4 shrink-0',
                                  isActive
                                    ? 'text-[var(--accent-hover)]'
                                    : 'text-[var(--text-muted)]',
                                ].join(' ')}
                              />
                              {entry.monoPrefix && (
                                <span className="font-mono shrink-0 text-[var(--text-muted)]">
                                  {entry.monoPrefix}
                                </span>
                              )}
                              <span className="truncate font-medium text-[var(--text-primary)]">
                                {entry.label}
                              </span>
                            </span>

                            {entry.meta && (
                              <span className="shrink-0 text-[13px] text-[var(--text-muted)]">
                                {entry.meta}
                              </span>
                            )}
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Footer Hints */}
        <footer className="flex shrink-0 items-center justify-between border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3.5 py-2 text-[13px] text-[var(--text-muted)]">
          <div className="flex items-center gap-3">
            <span className="flex items-center gap-1">
              <kbd className="font-mono text-[var(--text-secondary)]">↑↓</kbd>
              <span>Navigate</span>
            </span>
            <span className="flex items-center gap-1">
              <kbd className="font-mono text-[var(--text-secondary)]">Enter</kbd>
              <span>Select</span>
            </span>
          </div>
          <span className="tabular-nums">{flatOrdered.length} results</span>
        </footer>
      </div>
    </div>
  );
}
