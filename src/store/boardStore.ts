import { create } from 'zustand';
import {
  type AppearanceSettings,
  type ThemeId,
  clampAppearance,
  clearCustomBackgroundBlob,
  loadAppearanceSettings,
  loadCustomBackgroundUrl,
  saveAppearanceSettings,
  saveCustomBackgroundBlob,
} from '../lib/appearance';
import { MOCK_AUTH_STATE, createInitialMockSnapshot } from '../lib/mockData';
import * as api from '../lib/tauri';
import type {
  AuthState,
  BoardFilter,
  BoardSnapshot,
  CardDisplayMode,
  CreateIssueInput,
  DeviceCodePrompt,
  FilterPreset,
  Issue,
  IssueComment,
  IssueDetail,
  IssuePatch,
  SyncConfig,
  SyncReport,
  ToastItem,
} from '../lib/types';

export type ActiveView = 'workspace' | 'showcase';

const DEFAULT_FILTER: BoardFilter = {
  search: '',
  quickView: 'board',
  repoIds: [],
  labels: [],
  assignee: null,
  unassigned: false,
  showHiddenRepos: false,
};

function getInitialActiveView(): ActiveView {
  if (typeof window === 'undefined') return 'workspace';
  const params = new URLSearchParams(window.location.search);
  return params.get('mode') === 'showcase' ? 'showcase' : 'workspace';
}

export function extractErrorMessage(err: unknown, fallback: string): string {
  if (typeof err === 'string' && err.trim().length > 0) return err;
  if (err instanceof Error && err.message.trim().length > 0) return err.message;
  if (err && typeof err === 'object' && 'message' in err) {
    const msg = (err as { message?: unknown }).message;
    if (typeof msg === 'string' && msg.trim().length > 0) return msg;
  }
  return fallback;
}

const FILTER_PRESETS_STORAGE_KEY = 'gh-board:filter-presets:v1';

function loadFilterPresets(): FilterPreset[] {
  if (typeof window === 'undefined') return [];
  try {
    const raw = window.localStorage.getItem(FILTER_PRESETS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is FilterPreset =>
        Boolean(
          item &&
            typeof item === 'object' &&
            typeof (item as FilterPreset).id === 'string' &&
            typeof (item as FilterPreset).name === 'string' &&
            (item as FilterPreset).filter &&
            typeof (item as FilterPreset).filter === 'object',
        ),
    ).map((item) => ({
      id: item.id,
      name: item.name,
      filter: {
        labels: Array.isArray(item.filter.labels)
          ? item.filter.labels.filter((l): l is string => typeof l === 'string')
          : [],
        assignee:
          typeof item.filter.assignee === 'string' ? item.filter.assignee : null,
        unassigned: Boolean(item.filter.unassigned),
        repoIds: Array.isArray(item.filter.repoIds)
          ? item.filter.repoIds.filter((r): r is string => typeof r === 'string')
          : [],
        search: typeof item.filter.search === 'string' ? item.filter.search : '',
      },
    }));
  } catch {
    return [];
  }
}

function saveFilterPresets(presets: FilterPreset[]): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(FILTER_PRESETS_STORAGE_KEY, JSON.stringify(presets));
  } catch {
    // Ignore storage quota or private-mode failures
  }
}

const UI_FOLDERS_STORAGE_KEY = 'gh-board:ui-folders:v1';
const LAYOUT_STORAGE_KEY = 'gh-board:layout:v1';
const PREFERENCES_STORAGE_KEY = 'gh-board:preferences:v1';

interface WorkspacePreferences {
  dragOutsideToPasteLink: boolean;
}

const DEFAULT_PREFERENCES: WorkspacePreferences = {
  dragOutsideToPasteLink: true,
};

function loadPreferences(): WorkspacePreferences {
  if (typeof window === 'undefined') return { ...DEFAULT_PREFERENCES };
  try {
    const raw = window.localStorage.getItem(PREFERENCES_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_PREFERENCES };
    const parsed = JSON.parse(raw) as Partial<WorkspacePreferences>;
    return {
      dragOutsideToPasteLink:
        typeof parsed.dragOutsideToPasteLink === 'boolean'
          ? parsed.dragOutsideToPasteLink
          : DEFAULT_PREFERENCES.dragOutsideToPasteLink,
    };
  } catch {
    return { ...DEFAULT_PREFERENCES };
  }
}

function savePreferences(prefs: WorkspacePreferences): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(PREFERENCES_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage quota or private-mode failures
  }
}

interface LayoutState {
  isSidebarOpen: boolean;
  sidebarWidth: number;
  inspectorWidth: number;
}

const DEFAULT_LAYOUT: LayoutState = {
  isSidebarOpen: true,
  sidebarWidth: 248,
  inspectorWidth: 460,
};

function clampSidebarWidth(width: number): number {
  if (!Number.isFinite(width)) return DEFAULT_LAYOUT.sidebarWidth;
  return Math.min(360, Math.max(190, Math.round(width)));
}

function clampInspectorWidth(width: number): number {
  if (!Number.isFinite(width)) return DEFAULT_LAYOUT.inspectorWidth;
  return Math.min(760, Math.max(340, Math.round(width)));
}

function loadLayoutState(): LayoutState {
  if (typeof window === 'undefined') return { ...DEFAULT_LAYOUT };
  try {
    const raw = window.localStorage.getItem(LAYOUT_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_LAYOUT };
    const parsed = JSON.parse(raw) as Partial<LayoutState>;
    return {
      isSidebarOpen:
        typeof parsed.isSidebarOpen === 'boolean'
          ? parsed.isSidebarOpen
          : DEFAULT_LAYOUT.isSidebarOpen,
      sidebarWidth:
        typeof parsed.sidebarWidth === 'number'
          ? clampSidebarWidth(parsed.sidebarWidth)
          : DEFAULT_LAYOUT.sidebarWidth,
      inspectorWidth:
        typeof parsed.inspectorWidth === 'number'
          ? clampInspectorWidth(parsed.inspectorWidth)
          : DEFAULT_LAYOUT.inspectorWidth,
    };
  } catch {
    return { ...DEFAULT_LAYOUT };
  }
}

function saveLayoutState(state: LayoutState): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify(state));
  } catch {
    // Ignore storage quota or private-mode failures
  }
}

interface UiFoldersState {
  collapsedOrgs: Record<string, boolean>;
  collapsedRepos: Record<string, boolean>;
  expandedSubIssues: Record<string, boolean>;
  repoGroupOrder: Record<string, string[]>;
}

function sanitizeBoolMap(input: unknown): Record<string, boolean> {
  if (!input || typeof input !== 'object' || Array.isArray(input)) return {};
  const result: Record<string, boolean> = {};
  for (const [k, v] of Object.entries(input as Record<string, unknown>)) {
    if (typeof v === 'boolean') {
      result[k] = v;
    }
  }
  return result;
}

function sanitizeStringArrayMap(input: unknown): Record<string, string[]> {
  if (!input || typeof input !== 'object' || Array.isArray(input)) return {};
  const result: Record<string, string[]> = {};
  for (const [k, v] of Object.entries(input as Record<string, unknown>)) {
    if (Array.isArray(v)) {
      const cleaned = v.filter((item): item is string => typeof item === 'string');
      if (cleaned.length > 0) {
        result[k] = cleaned;
      }
    }
  }
  return result;
}

function loadUiFoldersState(): UiFoldersState {
  if (typeof window === 'undefined') {
    return { collapsedOrgs: {}, collapsedRepos: {}, expandedSubIssues: {}, repoGroupOrder: {} };
  }
  try {
    const raw = window.localStorage.getItem(UI_FOLDERS_STORAGE_KEY);
    if (!raw) {
      return { collapsedOrgs: {}, collapsedRepos: {}, expandedSubIssues: {}, repoGroupOrder: {} };
    }
    const parsed = JSON.parse(raw) as Partial<UiFoldersState>;
    return {
      collapsedOrgs: sanitizeBoolMap(parsed.collapsedOrgs),
      collapsedRepos: sanitizeBoolMap(parsed.collapsedRepos),
      expandedSubIssues: sanitizeBoolMap(parsed.expandedSubIssues),
      repoGroupOrder: sanitizeStringArrayMap(parsed.repoGroupOrder),
    };
  } catch {
    return { collapsedOrgs: {}, collapsedRepos: {}, expandedSubIssues: {}, repoGroupOrder: {} };
  }
}

function saveUiFoldersState(state: UiFoldersState): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(UI_FOLDERS_STORAGE_KEY, JSON.stringify(state));
  } catch {
    // Ignore storage quota or private-mode failures
  }
}

const initialFolders = loadUiFoldersState();
const initialFilterPresets = loadFilterPresets();
const initialLayout = loadLayoutState();
const initialPreferences = loadPreferences();

let listenersAttached = false;
let hasLoadedClosedOnce = false;
let toastSeq = 0;
const toastTimers = new Map<string, number>();

// Coalesce burst outbox:completed events (3+ within 1.5s -> single summary toast)
const OUTBOX_COALESCE_WINDOW_MS = 1500;
const OUTBOX_COALESCED_TOAST_ID = 'outbox-completed-coalesced';
let outboxBurstCount = 0;
let outboxBurstToastIds: string[] = [];
let outboxBurstResetTimer: number | null = null;

export interface BoardStoreState {
  snapshot: BoardSnapshot;
  auth: AuthState;
  filter: BoardFilter;
  cardDisplayMode: CardDisplayMode;
  activeView: ActiveView;
  selectedIssueId: string | null;
  selectedIssueDetail: IssueDetail | null;
  isCreateModalOpen: boolean;
  createModalDefaultColumnId: string | null;
  isSettingsModalOpen: boolean;
  isCommandPaletteOpen: boolean;
  isClosedDrawerOpen: boolean;
  isHiddenDrawerOpen: boolean;
  isSidebarOpen: boolean;
  sidebarWidth: number;
  inspectorWidth: number;
  closedIssues: Issue[];
  isLoadingClosed: boolean;
  hiddenIssues: Issue[];
  isLoadingHidden: boolean;
  filterPresets: FilterPreset[];
  pendingCloseIssueId: string | null;
  collapsedOrgs: Record<string, boolean>;
  collapsedRepos: Record<string, boolean>;
  expandedSubIssues: Record<string, boolean>;
  repoGroupOrder: Record<string, string[]>;
  toasts: ToastItem[];
  isLoadingDetail: boolean;
  isRefreshingCatalog: boolean;
  isDemoMode: boolean;
  deviceCodePrompt: DeviceCodePrompt | null;
  appearance: AppearanceSettings;
  customBackgroundUrl: string | null;
  dragOutsideToPasteLink: boolean;

  init: () => Promise<void>;
  refreshSnapshot: () => Promise<void>;
  refreshRemoteCatalog: () => Promise<void>;
  setTheme: (theme: ThemeId) => void;
  updateAppearance: (patch: Partial<AppearanceSettings>) => void;
  importCustomBackground: (file: File) => Promise<void>;
  removeCustomBackground: () => Promise<void>;
  setDragOutsideToPasteLink: (enabled: boolean) => void;
  setFilter: (patch: Partial<BoardFilter>) => Promise<void>;
  toggleLabelFilter: (label: string) => Promise<void>;
  setAssigneeFilter: (login: string | null) => Promise<void>;
  toggleUnassignedFilter: () => Promise<void>;
  clearQuickFilters: () => Promise<void>;
  saveFilterPreset: (name: string) => FilterPreset | null;
  applyFilterPreset: (id: string) => Promise<void>;
  deleteFilterPreset: (id: string) => void;
  openClosedDrawer: () => Promise<void>;
  closeClosedDrawer: () => void;
  refreshClosedIssues: () => Promise<void>;
  openHiddenDrawer: () => Promise<void>;
  closeHiddenDrawer: () => void;
  refreshHiddenIssues: () => Promise<void>;
  hideIssue: (issueId: string) => Promise<void>;
  unhideIssue: (issueId: string) => Promise<void>;
  reopenIssue: (issueId: string) => Promise<void>;
  toggleSidebar: () => void;
  setSidebarOpen: (open: boolean) => void;
  setSidebarWidth: (width: number) => void;
  setInspectorWidth: (width: number) => void;
  toggleRepoFilter: (repoId: string) => Promise<void>;
  toggleRepoHidden: (repoId: string) => Promise<void>;
  toggleOrgCollapsed: (owner: string) => void;
  toggleRepoCardCollapsed: (key: string) => void;
  toggleSubIssuesExpanded: (issueId: string) => void;
  reorderRepoGroup: (columnId: string, orderedRepos: string[]) => void;
  setCardDisplayMode: (mode: CardDisplayMode) => void;
  setActiveView: (view: ActiveView) => void;
  selectIssue: (issueId: string | null) => Promise<void>;
  moveIssue: (issueId: string, targetColumnId: string) => Promise<void>;
  pinIssue: (issueId: string) => Promise<void>;
  unpinIssue: (issueId: string) => Promise<void>;
  requestCloseIssue: (issueId: string) => void;
  cancelCloseIssue: () => void;
  confirmCloseIssue: (issueId: string, closingComment?: string) => Promise<void>;
  createIssue: (input: CreateIssueInput) => Promise<Issue | null>;
  updateIssue: (issueId: string, patch: IssuePatch) => Promise<Issue | null>;
  addComment: (issueId: string, body: string) => Promise<IssueComment | null>;
  triggerSync: () => Promise<SyncReport | null>;
  updateSyncConfig: (config: SyncConfig) => Promise<void>;
  importGhCliAuth: () => Promise<AuthState | null>;
  setPatAuth: (token: string) => Promise<AuthState | null>;
  startDeviceFlowAuth: () => Promise<DeviceCodePrompt | null>;
  logoutAuth: () => Promise<void>;
  openCreateModal: (columnId?: string | null) => void;
  closeCreateModal: () => void;
  openSettingsModal: () => void;
  closeSettingsModal: () => void;
  openCommandPalette: () => void;
  closeCommandPalette: () => void;
  pushToast: (toast: Omit<ToastItem, 'id'> & { id?: string }) => string;
  dismissToast: (id: string) => void;
}

export const useBoardStore = create<BoardStoreState>((set, get) => ({
  snapshot: createInitialMockSnapshot(),
  auth: api.isTauriRuntime()
    ? { authenticated: false, method: 'none', username: null, avatarUrl: null, scopes: [] }
    : { ...MOCK_AUTH_STATE },
  filter: { ...DEFAULT_FILTER },
  cardDisplayMode: 'grouped',
  activeView: getInitialActiveView(),
  selectedIssueId: null,
  selectedIssueDetail: null,
  isCreateModalOpen: false,
  createModalDefaultColumnId: null,
  isSettingsModalOpen: false,
  isCommandPaletteOpen: false,
  isClosedDrawerOpen: false,
  isHiddenDrawerOpen: false,
  isSidebarOpen: initialLayout.isSidebarOpen,
  sidebarWidth: initialLayout.sidebarWidth,
  inspectorWidth: initialLayout.inspectorWidth,
  closedIssues: [],
  isLoadingClosed: false,
  hiddenIssues: [],
  isLoadingHidden: false,
  filterPresets: initialFilterPresets,
  pendingCloseIssueId: null,
  collapsedOrgs: initialFolders.collapsedOrgs,
  collapsedRepos: initialFolders.collapsedRepos,
  expandedSubIssues: initialFolders.expandedSubIssues,
  repoGroupOrder: initialFolders.repoGroupOrder,
  toasts: [],
  isLoadingDetail: false,
  isRefreshingCatalog: false,
  isDemoMode: !api.isTauriRuntime(),
  deviceCodePrompt: null,
  appearance: loadAppearanceSettings(),
  customBackgroundUrl: null,
  dragOutsideToPasteLink: initialPreferences.dragOutsideToPasteLink,

  init: async () => {
    if (!listenersAttached) {
      listenersAttached = true;
      void api.onSyncStatus((status) => {
        set((state) => ({
          snapshot: {
            ...state.snapshot,
            syncStatus: status,
          },
        }));
      });
      void api.onBoardUpdated(() => {
        void get().refreshSnapshot();
      });
      void api.onOutboxFailed((evt) => {
        get().pushToast({
          kind: 'error',
          title: `Sync failed (${evt.actionType})`,
          message: evt.rolledBack
            ? `${evt.error}. Local change was rolled back.`
            : evt.error,
          retryLabel: 'Sync now',
          onRetry: () => {
            void get().triggerSync();
          },
        });
        void get().refreshSnapshot();
      });
      void api.onOutboxCompleted((evt) => {
        outboxBurstCount += 1;
        if (typeof window !== 'undefined') {
          if (outboxBurstResetTimer !== null) {
            window.clearTimeout(outboxBurstResetTimer);
          }
          outboxBurstResetTimer = window.setTimeout(() => {
            outboxBurstCount = 0;
            outboxBurstToastIds = [];
            outboxBurstResetTimer = null;
          }, OUTBOX_COALESCE_WINDOW_MS);
        }

        if (outboxBurstCount >= 3) {
          for (const prevId of outboxBurstToastIds) {
            get().dismissToast(prevId);
          }
          outboxBurstToastIds = [];
          get().pushToast({
            id: OUTBOX_COALESCED_TOAST_ID,
            kind: 'success',
            title: `Synced ${outboxBurstCount} changes to GitHub`,
            durationMs: 3200,
          });
        } else {
          const id = get().pushToast({
            kind: 'success',
            title: evt.summary,
            message: evt.repoFullName ?? undefined,
            durationMs: 3200,
          });
          outboxBurstToastIds.push(id);
        }
      });
    }

    try {
      const [auth, snapshot, savedBgUrl] = await Promise.all([
        api.authStatus(),
        api.getBoardSnapshot(get().filter),
        loadCustomBackgroundUrl(),
      ]);
      const prevBgUrl = get().customBackgroundUrl;
      if (prevBgUrl && prevBgUrl !== savedBgUrl) {
        URL.revokeObjectURL(prevBgUrl);
      }
      const currentAppearance = loadAppearanceSettings();
      const nextAppearance: AppearanceSettings =
        currentAppearance.backgroundPreset === 'custom' && !savedBgUrl
          ? { ...currentAppearance, backgroundPreset: 'none', customBackgroundName: null }
          : currentAppearance;
      if (nextAppearance !== currentAppearance) {
        saveAppearanceSettings(nextAppearance);
      }
      set({
        auth,
        snapshot,
        appearance: nextAppearance,
        customBackgroundUrl: savedBgUrl,
      });
      if (auth.authenticated && snapshot.repositories.length === 0) {
        void get().refreshRemoteCatalog();
      }
      if (auth.authenticated || get().isDemoMode) {
        void get().refreshClosedIssues();
      }
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to load workspace snapshot');
      get().pushToast({
        kind: 'error',
        title: 'Workspace load failed',
        message,
      });
    }
  },

  refreshSnapshot: async () => {
    try {
      const snapshot = await api.getBoardSnapshot(get().filter);
      set({ snapshot });
      if (get().deviceCodePrompt !== null || snapshot.currentUser !== get().auth.username) {
        const wasAuthenticated = get().auth.authenticated;
        const auth = await api.authStatus();
        set((state) => ({
          auth,
          deviceCodePrompt: auth.authenticated ? null : state.deviceCodePrompt,
        }));
        if (!wasAuthenticated && auth.authenticated) {
          void get().refreshRemoteCatalog();
          void get().refreshClosedIssues();
        }
      } else if (
        (get().auth.authenticated || get().isDemoMode) &&
        !hasLoadedClosedOnce &&
        get().closedIssues.length === 0 &&
        !get().isLoadingClosed
      ) {
        void get().refreshClosedIssues();
      }
      const selectedId = get().selectedIssueId;
      if (selectedId) {
        const updatedIssue = snapshot.issues.find((i) => i.id === selectedId);
        const currentDetail = get().selectedIssueDetail;
        if (updatedIssue && currentDetail && currentDetail.issue.id === selectedId) {
          set({
            selectedIssueDetail: {
              ...currentDetail,
              issue: updatedIssue,
            },
          });
        }
      }
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to refresh board');
      get().pushToast({
        kind: 'error',
        title: 'Refresh failed',
        message,
      });
    }
  },

  refreshRemoteCatalog: async () => {
    if (get().isRefreshingCatalog) return;
    set({ isRefreshingCatalog: true });
    try {
      await Promise.allSettled([
        api.listAvailableRepos(),
        api.listAvailableProjects(),
      ]);
      await get().refreshSnapshot();
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to refresh GitHub repositories and projects');
      get().pushToast({
        kind: 'error',
        title: 'Catalog refresh failed',
        message,
      });
    } finally {
      set({ isRefreshingCatalog: false });
    }
  },

  setTheme: (theme) => {
    const current = get().appearance;
    let nextPreset = current.backgroundPreset;
    if (current.backgroundPreset !== 'custom') {
      if (theme === 'cyberpunk' && (current.backgroundPreset === 'none' || current.backgroundPreset === 'nature')) {
        nextPreset = 'cyberpunk';
      } else if (theme === 'nature' && (current.backgroundPreset === 'none' || current.backgroundPreset === 'cyberpunk')) {
        nextPreset = 'nature';
      } else if (theme === 'obsidian' && (current.backgroundPreset === 'cyberpunk' || current.backgroundPreset === 'nature')) {
        nextPreset = 'none';
      }
    }
    const next = clampAppearance({ theme, backgroundPreset: nextPreset }, current);
    saveAppearanceSettings(next);
    set({ appearance: next });
  },

  updateAppearance: (patch) => {
    const current = get().appearance;
    const next = clampAppearance(patch, current);
    saveAppearanceSettings(next);
    set({ appearance: next });
  },

  importCustomBackground: async (file) => {
    try {
      const nextUrl = await saveCustomBackgroundBlob(file);
      const prevUrl = get().customBackgroundUrl;
      if (prevUrl && prevUrl !== nextUrl) {
        URL.revokeObjectURL(prevUrl);
      }
      const next = clampAppearance(
        {
          backgroundPreset: 'custom',
          customBackgroundName: file.name,
        },
        get().appearance,
      );
      saveAppearanceSettings(next);
      set({
        customBackgroundUrl: nextUrl,
        appearance: next,
      });
      get().pushToast({
        kind: 'success',
        title: 'Background imported',
        message: file.name,
      });
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to import background image');
      get().pushToast({
        kind: 'error',
        title: 'Background import failed',
        message,
      });
    }
  },

  removeCustomBackground: async () => {
    try {
      await clearCustomBackgroundBlob();
      const prevUrl = get().customBackgroundUrl;
      if (prevUrl) {
        URL.revokeObjectURL(prevUrl);
      }
      const current = get().appearance;
      const next = clampAppearance(
        {
          backgroundPreset: current.backgroundPreset === 'custom' ? 'none' : current.backgroundPreset,
          customBackgroundName: null,
        },
        current,
      );
      saveAppearanceSettings(next);
      set({
        customBackgroundUrl: null,
        appearance: next,
      });
      get().pushToast({
        kind: 'info',
        title: 'Custom background removed',
      });
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to remove custom background');
      get().pushToast({
        kind: 'error',
        title: 'Background removal failed',
        message,
      });
    }
  },

  setDragOutsideToPasteLink: (enabled) => {
    savePreferences({ dragOutsideToPasteLink: enabled });
    set({ dragOutsideToPasteLink: enabled });
  },

  setFilter: async (patch) => {
    const nextFilter: BoardFilter = {
      ...get().filter,
      ...patch,
    };
    set({ filter: nextFilter });
    try {
      const snapshot = await api.getBoardSnapshot(nextFilter);
      set({ snapshot });
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to apply filter');
      get().pushToast({ kind: 'error', title: 'Filter error', message });
    }
  },

  toggleLabelFilter: async (label) => {
    const current = get().filter.labels;
    const lower = label.toLowerCase();
    const exists = current.some((l) => l.toLowerCase() === lower);
    const nextLabels = exists
      ? current.filter((l) => l.toLowerCase() !== lower)
      : [...current, label];
    await get().setFilter({ labels: nextLabels });
  },

  setAssigneeFilter: async (login) => {
    const trimmed = login?.trim() || null;
    await get().setFilter({
      assignee: trimmed,
      unassigned: trimmed ? false : get().filter.unassigned,
    });
  },

  toggleUnassignedFilter: async () => {
    const nextUnassigned = !get().filter.unassigned;
    await get().setFilter({
      unassigned: nextUnassigned,
      assignee: nextUnassigned ? null : get().filter.assignee,
    });
  },

  clearQuickFilters: async () => {
    await get().setFilter({
      labels: [],
      assignee: null,
      unassigned: false,
      search: '',
    });
  },

  saveFilterPreset: (name) => {
    const trimmed = name.trim();
    if (!trimmed) return null;
    const { filter, filterPresets } = get();
    const preset: FilterPreset = {
      id: `preset-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      name: trimmed,
      filter: {
        labels: [...filter.labels],
        assignee: filter.assignee,
        unassigned: Boolean(filter.unassigned),
        repoIds: [...filter.repoIds],
        search: filter.search,
      },
    };
    const nextPresets = [...filterPresets, preset];
    saveFilterPresets(nextPresets);
    set({ filterPresets: nextPresets });
    get().pushToast({
      kind: 'success',
      title: `Saved preset "${trimmed}"`,
      durationMs: 3200,
    });
    return preset;
  },

  applyFilterPreset: async (id) => {
    const preset = get().filterPresets.find((p) => p.id === id);
    if (!preset) return;
    await get().setFilter({
      labels: [...preset.filter.labels],
      assignee: preset.filter.assignee ?? null,
      unassigned: Boolean(preset.filter.unassigned),
      repoIds: [...preset.filter.repoIds],
      search: preset.filter.search,
    });
  },

  deleteFilterPreset: (id) => {
    const nextPresets = get().filterPresets.filter((p) => p.id !== id);
    saveFilterPresets(nextPresets);
    set({ filterPresets: nextPresets });
  },

  openClosedDrawer: async () => {
    set({ isClosedDrawerOpen: true, isHiddenDrawerOpen: false });
    await get().refreshClosedIssues();
  },

  closeClosedDrawer: () => {
    set({ isClosedDrawerOpen: false });
  },

  openHiddenDrawer: async () => {
    set({ isHiddenDrawerOpen: true, isClosedDrawerOpen: false });
    await get().refreshHiddenIssues();
  },

  closeHiddenDrawer: () => {
    set({ isHiddenDrawerOpen: false });
  },

  refreshHiddenIssues: async () => {
    set({ isLoadingHidden: true });
    try {
      const hiddenIssues = await api.getHiddenIssues();
      set({ hiddenIssues, isLoadingHidden: false });
    } catch (err) {
      set({ isLoadingHidden: false });
      const message = extractErrorMessage(err, 'Unable to load hidden issues');
      get().pushToast({
        kind: 'error',
        title: 'Hidden issues load failed',
        message,
      });
    }
  },

  hideIssue: async (issueId) => {
    const prevSnapshot = get().snapshot;
    const target =
      prevSnapshot.issues.find((i) => i.id === issueId) ??
      (get().selectedIssueDetail?.issue.id === issueId
        ? get().selectedIssueDetail?.issue ?? null
        : null);
    if (!target) return;

    set((state) => ({
      snapshot: {
        ...state.snapshot,
        issues: state.snapshot.issues.filter((i) => i.id !== issueId),
        pinnedIssueIds: state.snapshot.pinnedIssueIds.filter((id) => id !== issueId),
        hiddenIssueCount: (state.snapshot.hiddenIssueCount ?? 0) + 1,
      },
      selectedIssueId: state.selectedIssueId === issueId ? null : state.selectedIssueId,
      selectedIssueDetail:
        state.selectedIssueDetail?.issue.id === issueId ? null : state.selectedIssueDetail,
      hiddenIssues: [{ ...target, isHidden: true }, ...state.hiddenIssues.filter((i) => i.id !== issueId)],
    }));

    try {
      await api.hideIssue(issueId);
      get().pushToast({
        kind: 'info',
        title: `Hidden #${target.number}`,
        message: 'Hidden locally only — still open on GitHub.',
        durationMs: 3000,
      });
    } catch (err) {
      set({ snapshot: prevSnapshot });
      const message = extractErrorMessage(err, 'Unable to hide issue');
      get().pushToast({ kind: 'error', title: 'Hide failed', message });
      await get().refreshSnapshot();
    }
  },

  unhideIssue: async (issueId) => {
    const prevHidden = get().hiddenIssues;
    const target = prevHidden.find((i) => i.id === issueId);

    set((state) => ({
      hiddenIssues: state.hiddenIssues.filter((i) => i.id !== issueId),
      snapshot: {
        ...state.snapshot,
        hiddenIssueCount: Math.max(0, (state.snapshot.hiddenIssueCount ?? 1) - 1),
      },
    }));

    try {
      await api.unhideIssue(issueId);
      await get().refreshSnapshot();
      if (target) {
        get().pushToast({
          kind: 'success',
          title: `Restored #${target.number}`,
          message: target.repoFullName,
          durationMs: 2400,
        });
      }
    } catch (err) {
      set({ hiddenIssues: prevHidden });
      const message = extractErrorMessage(err, 'Unable to unhide issue');
      get().pushToast({ kind: 'error', title: 'Unhide failed', message });
      await get().refreshSnapshot();
    }
  },

  refreshClosedIssues: async () => {
    hasLoadedClosedOnce = true;
    set({ isLoadingClosed: true });
    try {
      const closedIssues = await api.getRecentlyClosedIssues(
        get().filter.repoIds,
        50,
      );
      set({ closedIssues, isLoadingClosed: false });
    } catch (err) {
      set({ isLoadingClosed: false });
      const message = extractErrorMessage(err, 'Unable to load recently closed issues');
      get().pushToast({
        kind: 'error',
        title: 'Closed issues load failed',
        message,
      });
    }
  },

  reopenIssue: async (issueId) => {
    const updated = await get().updateIssue(issueId, { state: 'OPEN' });
    if (!updated) return;
    set((state) => ({
      closedIssues: state.closedIssues.filter((i) => i.id !== issueId),
    }));
    await get().refreshSnapshot();
  },

  toggleSidebar: () => {
    set((state) => {
      const isSidebarOpen = !state.isSidebarOpen;
      saveLayoutState({
        isSidebarOpen,
        sidebarWidth: state.sidebarWidth,
        inspectorWidth: state.inspectorWidth,
      });
      return { isSidebarOpen };
    });
  },

  setSidebarOpen: (open) => {
    set((state) => {
      if (state.isSidebarOpen === open) return state;
      saveLayoutState({
        isSidebarOpen: open,
        sidebarWidth: state.sidebarWidth,
        inspectorWidth: state.inspectorWidth,
      });
      return { isSidebarOpen: open };
    });
  },

  setSidebarWidth: (width) => {
    const clamped = clampSidebarWidth(width);
    set((state) => {
      if (state.sidebarWidth === clamped) return state;
      saveLayoutState({
        isSidebarOpen: state.isSidebarOpen,
        sidebarWidth: clamped,
        inspectorWidth: state.inspectorWidth,
      });
      return { sidebarWidth: clamped };
    });
  },

  setInspectorWidth: (width) => {
    const clamped = clampInspectorWidth(width);
    set((state) => {
      if (state.inspectorWidth === clamped) return state;
      saveLayoutState({
        isSidebarOpen: state.isSidebarOpen,
        sidebarWidth: state.sidebarWidth,
        inspectorWidth: clamped,
      });
      return { inspectorWidth: clamped };
    });
  },

  toggleRepoFilter: async (repoId) => {
    const current = get().filter.repoIds;
    const exists = current.includes(repoId);
    const nextRepoIds = exists
      ? current.filter((id) => id !== repoId)
      : [...current, repoId];
    await get().setFilter({ repoIds: nextRepoIds });
  },

  toggleRepoHidden: async (repoId) => {
    const { snapshot } = get();
    const target = snapshot.repositories.find((r) => r.id === repoId);
    if (!target) return;
    const nextHidden = !target.isHidden;

    // Optimistic local repository visibility update
    const nextRepos = snapshot.repositories.map((r) =>
      r.id === repoId ? { ...r, isHidden: nextHidden } : r,
    );
    const baseTracked =
      snapshot.syncConfig.trackedRepoIds.length > 0
        ? snapshot.syncConfig.trackedRepoIds
        : snapshot.repositories.filter((r) => !r.isHidden).map((r) => r.id);
    const nextTracked = nextHidden
      ? baseTracked.filter((id) => id !== repoId)
      : Array.from(new Set([...baseTracked, repoId]));

    set({
      snapshot: {
        ...snapshot,
        repositories: nextRepos,
        syncConfig: {
          ...snapshot.syncConfig,
          trackedRepoIds: nextTracked,
        },
      },
    });

    if (!api.isTauriRuntime()) {
      api.setMockRepoHidden(repoId, nextHidden);
    }

    try {
      await api.setSyncConfig({
        ...snapshot.syncConfig,
        trackedRepoIds: nextTracked,
      });
      await get().refreshSnapshot();
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to update repository visibility');
      get().pushToast({ kind: 'error', title: 'Repository update failed', message });
      await get().refreshSnapshot();
    }
  },

  toggleOrgCollapsed: (owner) => {
    set((state) => {
      const collapsedOrgs = {
        ...state.collapsedOrgs,
        [owner]: !state.collapsedOrgs[owner],
      };
      saveUiFoldersState({
        collapsedOrgs,
        collapsedRepos: state.collapsedRepos,
        expandedSubIssues: state.expandedSubIssues,
        repoGroupOrder: state.repoGroupOrder,
      });
      return { collapsedOrgs };
    });
  },

  toggleRepoCardCollapsed: (key) => {
    set((state) => {
      const collapsedRepos = {
        ...state.collapsedRepos,
        [key]: !state.collapsedRepos[key],
      };
      saveUiFoldersState({
        collapsedOrgs: state.collapsedOrgs,
        collapsedRepos,
        expandedSubIssues: state.expandedSubIssues,
        repoGroupOrder: state.repoGroupOrder,
      });
      return { collapsedRepos };
    });
  },

  toggleSubIssuesExpanded: (issueId) => {
    set((state) => {
      const expandedSubIssues = {
        ...state.expandedSubIssues,
        [issueId]: !state.expandedSubIssues[issueId],
      };
      saveUiFoldersState({
        collapsedOrgs: state.collapsedOrgs,
        collapsedRepos: state.collapsedRepos,
        expandedSubIssues,
        repoGroupOrder: state.repoGroupOrder,
      });
      return { expandedSubIssues };
    });
  },

  reorderRepoGroup: (columnId, orderedRepos) => {
    set((state) => {
      const repoGroupOrder = {
        ...state.repoGroupOrder,
        [columnId]: orderedRepos,
      };
      saveUiFoldersState({
        collapsedOrgs: state.collapsedOrgs,
        collapsedRepos: state.collapsedRepos,
        expandedSubIssues: state.expandedSubIssues,
        repoGroupOrder,
      });
      return { repoGroupOrder };
    });
  },

  setCardDisplayMode: (mode) => {
    set({ cardDisplayMode: mode });
  },

  setActiveView: (view) => {
    set({ activeView: view });
    if (typeof window !== 'undefined') {
      const url = new URL(window.location.href);
      if (view === 'showcase') {
        url.searchParams.set('mode', 'showcase');
      } else {
        url.searchParams.delete('mode');
      }
      window.history.replaceState({}, '', url.toString());
    }
  },

  selectIssue: async (issueId) => {
    if (!issueId) {
      set({ selectedIssueId: null, selectedIssueDetail: null, isLoadingDetail: false });
      return;
    }

    const existing =
      get().snapshot.issues.find((i) => i.id === issueId) ??
      get().hiddenIssues.find((i) => i.id === issueId) ??
      null;
    const hadNewComments = Boolean(existing?.hasNewComments);
    const clearedExisting = existing
      ? { ...existing, hasNewComments: false, newCommentsCount: 0 }
      : null;

    set((state) => ({
      selectedIssueId: issueId,
      isLoadingDetail: true,
      snapshot: hadNewComments
        ? {
            ...state.snapshot,
            issues: state.snapshot.issues.map((i) =>
              i.id === issueId ? { ...i, hasNewComments: false, newCommentsCount: 0 } : i,
            ),
          }
        : state.snapshot,
      selectedIssueDetail: clearedExisting
        ? {
            issue: clearedExisting,
            comments:
              state.selectedIssueDetail?.issue.id === issueId
                ? state.selectedIssueDetail?.comments ?? []
                : [],
          }
        : null,
    }));

    if (hadNewComments) {
      void api.markIssueCommentsRead(issueId).catch(() => {
        // Non-fatal: getIssueDetail below will also mark comments as read.
      });
    }

    try {
      const detail = await api.getIssueDetail(issueId);
      if (get().selectedIssueId === issueId) {
        set({ selectedIssueDetail: detail, isLoadingDetail: false });
      }
    } catch (err) {
      if (get().selectedIssueId === issueId) {
        set({ isLoadingDetail: false });
      }
      const message = extractErrorMessage(err, 'Unable to load issue details');
      get().pushToast({ kind: 'error', title: 'Issue load failed', message });
    }
  },

  moveIssue: async (issueId, targetColumnId) => {
    const prevSnapshot = get().snapshot;
    const targetIssue = prevSnapshot.issues.find((i) => i.id === issueId);
    if (!targetIssue || targetIssue.columnId === targetColumnId) return;

    const targetCol = prevSnapshot.columns.find((c) => c.id === targetColumnId);
    const nowIso = new Date().toISOString();

    const optimisticIssues = prevSnapshot.issues.map((issue) => {
      if (issue.id !== issueId) return issue;
      const filteredLabels = issue.labels.filter((l) => !l.name.startsWith('status:'));
      const nextLabels =
        targetCol?.mappedLabel && prevSnapshot.syncConfig.mode !== 'projects_v2'
          ? [...filteredLabels, { name: targetCol.mappedLabel, color: '3b4252' }]
          : filteredLabels;
      return {
        ...issue,
        columnId: targetColumnId,
        labels: nextLabels,
        updatedAt: nowIso,
      };
    });

    const prevDetail = get().selectedIssueDetail;
    const optimisticIssue = optimisticIssues.find((i) => i.id === issueId);

    set({
      snapshot: {
        ...prevSnapshot,
        issues: optimisticIssues,
      },
      selectedIssueDetail:
        prevDetail && prevDetail.issue.id === issueId && optimisticIssue
          ? { ...prevDetail, issue: optimisticIssue }
          : prevDetail,
    });

    try {
      await api.moveIssueColumn(issueId, targetColumnId);
    } catch (err) {
      set({ snapshot: prevSnapshot, selectedIssueDetail: prevDetail });
      const message = extractErrorMessage(err, 'GitHub rejected status move');
      get().pushToast({
        kind: 'error',
        title: `Could not move #${targetIssue.number}`,
        message,
        retryLabel: 'Retry',
        onRetry: () => {
          void get().moveIssue(issueId, targetColumnId);
        },
      });
    }
  },

  pinIssue: async (issueId) => {
    const prevSnapshot = get().snapshot;
    if (prevSnapshot.pinnedIssueIds.includes(issueId)) return;

    const nextPinned = [...prevSnapshot.pinnedIssueIds, issueId];
    const nextIssues = prevSnapshot.issues.map((i) =>
      i.id === issueId ? { ...i, isPinned: true } : i,
    );
    const prevDetail = get().selectedIssueDetail;

    set({
      snapshot: {
        ...prevSnapshot,
        pinnedIssueIds: nextPinned,
        issues: nextIssues,
      },
      selectedIssueDetail:
        prevDetail && prevDetail.issue.id === issueId
          ? { ...prevDetail, issue: { ...prevDetail.issue, isPinned: true } }
          : prevDetail,
    });

    try {
      await api.pinIssue(issueId);
    } catch (err) {
      set({ snapshot: prevSnapshot, selectedIssueDetail: prevDetail });
      const message = extractErrorMessage(err, 'Unable to pin issue');
      get().pushToast({ kind: 'error', title: 'Pin failed', message });
    }
  },

  unpinIssue: async (issueId) => {
    const prevSnapshot = get().snapshot;
    if (!prevSnapshot.pinnedIssueIds.includes(issueId)) return;

    const nextPinned = prevSnapshot.pinnedIssueIds.filter((id) => id !== issueId);
    const nextIssues = prevSnapshot.issues.map((i) =>
      i.id === issueId ? { ...i, isPinned: false } : i,
    );
    const prevDetail = get().selectedIssueDetail;

    set({
      snapshot: {
        ...prevSnapshot,
        pinnedIssueIds: nextPinned,
        issues: nextIssues,
      },
      selectedIssueDetail:
        prevDetail && prevDetail.issue.id === issueId
          ? { ...prevDetail, issue: { ...prevDetail.issue, isPinned: false } }
          : prevDetail,
    });

    try {
      await api.unpinIssue(issueId);
    } catch (err) {
      set({ snapshot: prevSnapshot, selectedIssueDetail: prevDetail });
      const message = extractErrorMessage(err, 'Unable to unpin issue');
      get().pushToast({ kind: 'error', title: 'Unpin failed', message });
    }
  },

  requestCloseIssue: (issueId) => {
    set({ pendingCloseIssueId: issueId });
  },

  cancelCloseIssue: () => {
    set({ pendingCloseIssueId: null });
  },

  confirmCloseIssue: async (issueId, closingComment) => {
    const prevSnapshot = get().snapshot;
    const prevSelectedId = get().selectedIssueId;
    const prevDetail = get().selectedIssueDetail;
    const prevClosedIssues = get().closedIssues;
    const targetIssue = prevSnapshot.issues.find((i) => i.id === issueId);

    set({ pendingCloseIssueId: null });
    if (!targetIssue) return;

    const wasPinned =
      targetIssue.isPinned || prevSnapshot.pinnedIssueIds.includes(issueId);
    const includeClosed = Boolean(get().filter.includeClosed);
    const nowIso = new Date().toISOString();
    const closedCopy: Issue = {
      ...targetIssue,
      state: 'CLOSED',
      isPinned: false,
      updatedAt: nowIso,
    };
    const nextClosedIssues = [
      closedCopy,
      ...prevClosedIssues.filter((i) => i.id !== issueId),
    ];

    try {
      if (closingComment && closingComment.trim().length > 0) {
        await api.addIssueComment(issueId, closingComment.trim());
      }

      if (!includeClosed) {
        const nextIssues = prevSnapshot.issues.filter((i) => i.id !== issueId);
        const nextPinned = prevSnapshot.pinnedIssueIds.filter((id) => id !== issueId);
        set({
          snapshot: {
            ...prevSnapshot,
            issues: nextIssues,
            pinnedIssueIds: nextPinned,
          },
          closedIssues: nextClosedIssues,
          selectedIssueId: prevSelectedId === issueId ? null : prevSelectedId,
          selectedIssueDetail: prevSelectedId === issueId ? null : prevDetail,
        });
      } else {
        const nextIssues = prevSnapshot.issues.map((i) =>
          i.id === issueId ? closedCopy : i,
        );
        const updatedTarget = nextIssues.find((i) => i.id === issueId);
        set({
          snapshot: {
            ...prevSnapshot,
            issues: nextIssues,
          },
          closedIssues: nextClosedIssues,
          selectedIssueDetail:
            prevDetail && prevDetail.issue.id === issueId && updatedTarget
              ? { ...prevDetail, issue: updatedTarget }
              : prevDetail,
        });
      }

      await api.updateIssue(issueId, { state: 'CLOSED' });
      if (wasPinned) {
        try {
          await api.unpinIssue(issueId);
        } catch {
          // Best-effort unpin after closing issue
        }
      }
      await get().refreshSnapshot();
    } catch (err) {
      set({
        snapshot: prevSnapshot,
        closedIssues: prevClosedIssues,
        selectedIssueId: prevSelectedId,
        selectedIssueDetail: prevDetail,
      });
      const message = extractErrorMessage(err, 'Unable to close issue');
      get().pushToast({ kind: 'error', title: 'Close issue failed', message });
    }
  },

  createIssue: async (input) => {
    try {
      const created = await api.createIssue(input);
      await get().refreshSnapshot();
      set({ isCreateModalOpen: false, createModalDefaultColumnId: null });
      return created;
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to create issue');
      get().pushToast({ kind: 'error', title: 'Issue creation failed', message });
      return null;
    }
  },

  updateIssue: async (issueId, patch) => {
    const prevSnapshot = get().snapshot;
    const prevDetail = get().selectedIssueDetail;
    const nowIso = new Date().toISOString();

    const mappedIssues = prevSnapshot.issues.map((issue) => {
      if (issue.id !== issueId) return issue;
      return {
        ...issue,
        title: patch.title !== undefined ? patch.title : issue.title,
        body: patch.body !== undefined ? patch.body : issue.body,
        state: patch.state !== undefined ? patch.state : issue.state,
        columnId: patch.columnId !== undefined ? patch.columnId : issue.columnId,
        labels:
          patch.labels !== undefined
            ? patch.labels.map((name) => {
                const existing = issue.labels.find((l) => l.name === name);
                return existing ?? { name, color: '1d76db' };
              })
            : issue.labels,
        assignees:
          patch.assignees !== undefined
            ? patch.assignees.map((login) => ({ login }))
            : issue.assignees,
        updatedAt: nowIso,
      };
    });

    const hideClosedNow = patch.state === 'CLOSED' && !get().filter.includeClosed;
    const optimisticIssues = hideClosedNow
      ? mappedIssues.filter((i) => i.id !== issueId)
      : mappedIssues;
    const optimisticTarget = mappedIssues.find((i) => i.id === issueId);

    set({
      snapshot: { ...prevSnapshot, issues: optimisticIssues },
      selectedIssueDetail:
        prevDetail && prevDetail.issue.id === issueId && optimisticTarget
          ? { ...prevDetail, issue: optimisticTarget }
          : prevDetail,
    });

    try {
      const updated = await api.updateIssue(issueId, patch);
      await get().refreshSnapshot();
      if (get().selectedIssueId === issueId) {
        const currentDetail = get().selectedIssueDetail;
        set({
          selectedIssueDetail: currentDetail
            ? { ...currentDetail, issue: updated }
            : { issue: updated, comments: [] },
        });
      }
      return updated;
    } catch (err) {
      set({ snapshot: prevSnapshot, selectedIssueDetail: prevDetail });
      const message = extractErrorMessage(err, 'Unable to save issue changes');
      get().pushToast({ kind: 'error', title: 'Update failed', message });
      return null;
    }
  },

  addComment: async (issueId, body) => {
    const trimmed = body.trim();
    if (!trimmed) return null;
    try {
      const comment = await api.addIssueComment(issueId, trimmed);
      const currentDetail = get().selectedIssueDetail;
      if (currentDetail && currentDetail.issue.id === issueId) {
        set({
          selectedIssueDetail: {
            ...currentDetail,
            comments: [...currentDetail.comments, comment],
          },
        });
      }
      return comment;
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to post comment');
      get().pushToast({ kind: 'error', title: 'Comment failed', message });
      return null;
    }
  },

  triggerSync: async () => {
    set((state) => ({
      snapshot: {
        ...state.snapshot,
        syncStatus: {
          ...state.snapshot.syncStatus,
          state: 'syncing',
          message: 'Syncing with GitHub',
        },
      },
    }));
    try {
      const report = await api.triggerManualSync();
      await get().refreshSnapshot();
      void get().refreshClosedIssues();
      return report;
    } catch (err) {
      const message = extractErrorMessage(err, 'Manual sync failed');
      set((state) => ({
        snapshot: {
          ...state.snapshot,
          syncStatus: {
            ...state.snapshot.syncStatus,
            state: 'error',
            message,
          },
        },
      }));
      get().pushToast({ kind: 'error', title: 'Sync error', message });
      return null;
    }
  },

  updateSyncConfig: async (config) => {
    const prevSnapshot = get().snapshot;
    set({
      snapshot: {
        ...prevSnapshot,
        syncConfig: config,
        projects: prevSnapshot.projects.map((p) => ({
          ...p,
          isActive: p.id === config.activeProjectId,
        })),
      },
    });
    try {
      await api.setSyncConfig(config);
      await get().refreshSnapshot();
      get().pushToast({
        kind: 'success',
        title: 'Sync settings saved',
        message: `Mode set to ${
          config.mode === 'projects_v2'
            ? 'Projects v2'
            : config.mode === 'labels'
              ? 'Labels'
              : 'Hybrid'
        }`,
      });
    } catch (err) {
      set({ snapshot: prevSnapshot });
      const message = extractErrorMessage(err, 'Unable to save sync config');
      get().pushToast({ kind: 'error', title: 'Settings error', message });
    }
  },

  importGhCliAuth: async () => {
    try {
      const auth = await api.authImportGhCli();
      set({ auth, deviceCodePrompt: null });
      await get().refreshRemoteCatalog();
      void get().refreshClosedIssues();
      get().pushToast({
        kind: 'success',
        title: 'Imported GitHub CLI token',
        message: auth.username ? `Signed in as @${auth.username}` : undefined,
      });
      return auth;
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to read gh auth token');
      get().pushToast({ kind: 'error', title: 'GitHub CLI import failed', message });
      return null;
    }
  },

  setPatAuth: async (token) => {
    try {
      const auth = await api.authSetPat(token);
      set({ auth, deviceCodePrompt: null });
      await get().refreshRemoteCatalog();
      void get().refreshClosedIssues();
      get().pushToast({
        kind: 'success',
        title: 'Personal Access Token saved',
        message: auth.username ? `Signed in as @${auth.username}` : undefined,
      });
      return auth;
    } catch (err) {
      const message = extractErrorMessage(err, 'Invalid token');
      get().pushToast({ kind: 'error', title: 'Token validation failed', message });
      return null;
    }
  },

  startDeviceFlowAuth: async () => {
    try {
      const prompt = await api.authStartDeviceFlow();
      set({ deviceCodePrompt: prompt });
      get().pushToast({
        kind: 'info',
        title: `Enter code ${prompt.userCode}`,
        message: `Authorize at ${prompt.verificationUri}`,
      });
      return prompt;
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to start device flow');
      get().pushToast({ kind: 'error', title: 'Device login failed', message });
      return null;
    }
  },

  logoutAuth: async () => {
    try {
      await api.authLogout();
      hasLoadedClosedOnce = false;
      set({
        auth: {
          authenticated: false,
          method: 'none',
          username: null,
          avatarUrl: null,
          scopes: [],
        },
        closedIssues: [],
        deviceCodePrompt: null,
      });
      await get().refreshSnapshot();
      get().pushToast({ kind: 'info', title: 'Signed out' });
    } catch (err) {
      const message = extractErrorMessage(err, 'Unable to clear credentials');
      get().pushToast({ kind: 'error', title: 'Sign out failed', message });
    }
  },

  openCreateModal: (columnId = null) => {
    set({
      isCreateModalOpen: true,
      createModalDefaultColumnId: columnId ?? null,
    });
  },

  closeCreateModal: () => {
    set({ isCreateModalOpen: false, createModalDefaultColumnId: null });
  },

  openSettingsModal: () => {
    set({ isSettingsModalOpen: true });
    if (get().auth.authenticated) {
      void get().refreshRemoteCatalog();
    }
  },

  closeSettingsModal: () => {
    set({ isSettingsModalOpen: false });
  },

  openCommandPalette: () => {
    set({ isCommandPaletteOpen: true });
  },

  closeCommandPalette: () => {
    set({ isCommandPaletteOpen: false });
  },

  pushToast: (toast) => {
    const id = toast.id ?? `toast-${++toastSeq}-${Date.now()}`;
    const durationMs =
      toast.durationMs ??
      (toast.kind === 'error'
        ? undefined
        : toast.kind === 'success'
          ? 3200
          : 4500);
    const item: ToastItem = { ...toast, id, durationMs };
    set((state) => {
      const withoutDup = state.toasts.filter((t) => t.id !== id);
      return {
        toasts: [...withoutDup.slice(-4), item],
      };
    });
    if (typeof window !== 'undefined') {
      const prevTimer = toastTimers.get(id);
      if (prevTimer !== undefined) {
        window.clearTimeout(prevTimer);
        toastTimers.delete(id);
      }
      if (durationMs !== undefined && durationMs > 0) {
        const timerId = window.setTimeout(() => {
          toastTimers.delete(id);
          get().dismissToast(id);
        }, durationMs);
        toastTimers.set(id, timerId);
      }
    }
    return id;
  },

  dismissToast: (id) => {
    if (typeof window !== 'undefined') {
      const prevTimer = toastTimers.get(id);
      if (prevTimer !== undefined) {
        window.clearTimeout(prevTimer);
        toastTimers.delete(id);
      }
    }
    set((state) => ({
      toasts: state.toasts.filter((t) => t.id !== id),
    }));
  },
}));
