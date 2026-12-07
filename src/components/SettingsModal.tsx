import { useEffect, useMemo, useRef, useState, type ChangeEvent, type DragEvent, type FormEvent } from 'react';
import {
  Check,
  Copy,
  ExternalLink,
  Image as ImageIcon,
  KeyRound,
  Loader2,
  LogOut,
  RefreshCw,
  Search,
  ShieldCheck,
  Terminal,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type { BackgroundPreset, ThemeId } from '../lib/appearance';
import { openExternalUrl } from '../lib/tauri';
import type { Repository, SyncConfig, SyncMode } from '../lib/types';
import { useBoardStore } from '../store/boardStore';

const THEME_OPTIONS: Array<{
  id: ThemeId;
  label: string;
  swatch: string;
  ground: string;
}> = [
  { id: 'obsidian', label: 'Obsidian', swatch: '#3b82f6', ground: '#0b0d10' },
  { id: 'cyberpunk', label: 'Cyberpunk', swatch: '#06d6f0', ground: '#070812' },
  { id: 'nature', label: 'Nature', swatch: '#34d399', ground: '#09120e' },
];

const BACKGROUND_TILES: Array<{
  id: BackgroundPreset;
  label: string;
  previewUrl?: string;
}> = [
  { id: 'none', label: 'None' },
  { id: 'cyberpunk', label: 'Cyberpunk', previewUrl: '/backgrounds/cyberpunk.png' },
  { id: 'nature', label: 'Nature', previewUrl: '/backgrounds/nature.png' },
  { id: 'custom', label: 'Custom' },
];

const SYNC_MODE_OPTIONS: Array<{
  id: SyncMode;
  label: string;
  description: string;
}> = [
  {
    id: 'projects_v2',
    label: 'Projects v2',
    description: 'Syncs board columns directly with a GitHub Project v2 Status single-select field.',
  },
  {
    id: 'labels',
    label: 'Labels',
    description: 'Maps board columns to repository status:* labels via the GitHub Issues API.',
  },
  {
    id: 'hybrid',
    label: 'Hybrid',
    description: 'Updates both the GitHub Project v2 Status field and matching status:* labels.',
  },
];

const POLL_INTERVAL_OPTIONS = [
  { value: 15, label: 'Every 15 seconds' },
  { value: 30, label: 'Every 30 seconds' },
  { value: 45, label: 'Every 45 seconds (Default)' },
  { value: 60, label: 'Every 60 seconds' },
  { value: 120, label: 'Every 2 minutes' },
  { value: 300, label: 'Every 5 minutes' },
];

function formatAuthMethod(method: string): string {
  switch (method) {
    case 'gh_cli':
      return 'GitHub CLI (gh auth token)';
    case 'pat':
      return 'Personal Access Token';
    case 'device_flow':
      return 'GitHub OAuth Device Flow';
    default:
      return 'Not connected';
  }
}

export function SettingsModal() {
  const isOpen = useBoardStore((s) => s.isSettingsModalOpen);
  const snapshot = useBoardStore((s) => s.snapshot);
  const auth = useBoardStore((s) => s.auth);
  const isDemoMode = useBoardStore((s) => s.isDemoMode);
  const deviceCodePrompt = useBoardStore((s) => s.deviceCodePrompt);
  const isRefreshingCatalog = useBoardStore((s) => s.isRefreshingCatalog);
  const appearance = useBoardStore((s) => s.appearance);
  const customBackgroundUrl = useBoardStore((s) => s.customBackgroundUrl);
  const dragOutsideToPasteLink = useBoardStore((s) => s.dragOutsideToPasteLink);

  const closeSettingsModal = useBoardStore((s) => s.closeSettingsModal);
  const updateSyncConfig = useBoardStore((s) => s.updateSyncConfig);
  const refreshRemoteCatalog = useBoardStore((s) => s.refreshRemoteCatalog);
  const setTheme = useBoardStore((s) => s.setTheme);
  const updateAppearance = useBoardStore((s) => s.updateAppearance);
  const importCustomBackground = useBoardStore((s) => s.importCustomBackground);
  const removeCustomBackground = useBoardStore((s) => s.removeCustomBackground);
  const setDragOutsideToPasteLink = useBoardStore((s) => s.setDragOutsideToPasteLink);
  const importGhCliAuth = useBoardStore((s) => s.importGhCliAuth);
  const setPatAuth = useBoardStore((s) => s.setPatAuth);
  const startDeviceFlowAuth = useBoardStore((s) => s.startDeviceFlowAuth);
  const logoutAuth = useBoardStore((s) => s.logoutAuth);

  const [draftConfig, setDraftConfig] = useState<SyncConfig>(snapshot.syncConfig);
  const [repoSearch, setRepoSearch] = useState('');
  const [patInput, setPatInput] = useState('');
  const [authBusy, setAuthBusy] = useState<'gh_cli' | 'pat' | 'device' | 'logout' | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);
  const [copiedCode, setCopiedCode] = useState(false);
  const [isImportingBg, setIsImportingBg] = useState(false);
  const [isDraggingImage, setIsDraggingImage] = useState(false);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const wasOpenRef = useRef(false);

  // Initialize draft settings only on closed -> open transition so background syncs
  // or remote catalog refreshes do not wipe unsaved edits, repo search, or PAT input.
  useEffect(() => {
    if (!isOpen) {
      wasOpenRef.current = false;
      return;
    }
    if (wasOpenRef.current) return;
    wasOpenRef.current = true;

    setDraftConfig({
      ...snapshot.syncConfig,
      trackedRepoIds: [...snapshot.syncConfig.trackedRepoIds],
    });
    setRepoSearch('');
    setPatInput('');
    setCopiedCode(false);
  }, [isOpen, snapshot.syncConfig]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeSettingsModal();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, closeSettingsModal]);

  const effectiveTrackedSet = useMemo(() => {
    if (draftConfig.trackedRepoIds.length > 0) {
      return new Set(draftConfig.trackedRepoIds);
    }
    return new Set(
      snapshot.repositories.filter((r) => !r.isHidden).map((r) => r.id),
    );
  }, [draftConfig.trackedRepoIds, snapshot.repositories]);

  const groupedRepos = useMemo(() => {
    const query = repoSearch.trim().toLowerCase();
    const filtered = query
      ? snapshot.repositories.filter(
          (repo) =>
            repo.fullName.toLowerCase().includes(query) ||
            repo.owner.toLowerCase().includes(query) ||
            repo.name.toLowerCase().includes(query),
        )
      : snapshot.repositories;

    const byOwner = new Map<string, Repository[]>();
    for (const repo of filtered) {
      const list = byOwner.get(repo.owner) ?? [];
      list.push(repo);
      byOwner.set(repo.owner, list);
    }

    return Array.from(byOwner.entries())
      .sort((a, b) => a[0].toLowerCase().localeCompare(b[0].toLowerCase()))
      .map(([owner, repos]) => [
        owner,
        [...repos].sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase())),
      ] as const);
  }, [snapshot.repositories, repoSearch]);

  if (!isOpen) return null;

  const activeModeInfo =
    SYNC_MODE_OPTIONS.find((opt) => opt.id === draftConfig.mode) ?? SYNC_MODE_OPTIONS[2];

  const handleImportGhCli = async () => {
    setAuthBusy('gh_cli');
    await importGhCliAuth();
    setAuthBusy(null);
  };

  const handleSavePat = async (event: FormEvent) => {
    event.preventDefault();
    const trimmed = patInput.trim();
    if (!trimmed) return;
    setAuthBusy('pat');
    const result = await setPatAuth(trimmed);
    setAuthBusy(null);
    if (result?.authenticated) {
      setPatInput('');
    }
  };

  const handleStartDeviceFlow = async () => {
    setAuthBusy('device');
    await startDeviceFlowAuth();
    setAuthBusy(null);
  };

  const handleLogout = async () => {
    setAuthBusy('logout');
    await logoutAuth();
    setAuthBusy(null);
  };

  const handleCopyDeviceCode = async () => {
    if (!deviceCodePrompt) return;
    try {
      await navigator.clipboard.writeText(deviceCodePrompt.userCode);
      setCopiedCode(true);
      window.setTimeout(() => setCopiedCode(false), 2000);
    } catch {
      // Clipboard API unavailable in restricted context
    }
  };

  const toggleTrackedRepo = (repoId: string) => {
    setDraftConfig((prev) => {
      const base =
        prev.trackedRepoIds.length > 0
          ? prev.trackedRepoIds
          : snapshot.repositories.filter((r) => !r.isHidden).map((r) => r.id);
      const exists = base.includes(repoId);
      return {
        ...prev,
        trackedRepoIds: exists
          ? base.filter((id) => id !== repoId)
          : [...base, repoId],
      };
    });
  };

  const toggleOrgRepos = (repos: Repository[], selectAll: boolean) => {
    const orgIds = new Set(repos.map((r) => r.id));
    setDraftConfig((prev) => {
      const base =
        prev.trackedRepoIds.length > 0
          ? prev.trackedRepoIds
          : snapshot.repositories.filter((r) => !r.isHidden).map((r) => r.id);
      const next = selectAll
        ? Array.from(new Set([...base, ...repos.map((r) => r.id)]))
        : base.filter((id) => !orgIds.has(id));
      return {
        ...prev,
        trackedRepoIds: next,
      };
    });
  };

  const handleSaveConfig = async () => {
    setSavingConfig(true);
    await updateSyncConfig(draftConfig);
    setSavingConfig(false);
    closeSettingsModal();
  };

  const handleImportImageFile = async (file: File | null) => {
    if (!file || isImportingBg) return;
    setIsImportingBg(true);
    await importCustomBackground(file);
    setIsImportingBg(false);
  };

  const handleFileInputChange = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0] ?? null;
    event.target.value = '';
    void handleImportImageFile(file);
  };

  const handleBackgroundDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setIsDraggingImage(false);
    const file = event.dataTransfer.files?.[0] ?? null;
    void handleImportImageFile(file);
  };

  const handleSelectBackgroundTile = (preset: BackgroundPreset) => {
    if (preset === 'custom' && !customBackgroundUrl) {
      fileInputRef.current?.click();
      return;
    }
    updateAppearance({ backgroundPreset: preset });
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="settings-modal-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-3 sm:p-4"
      onClick={closeSettingsModal}
    >
      <div
        className="workspace-glass flex max-h-[88vh] w-full max-w-[min(640px,calc(100vw-24px))] flex-col overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <header className="flex shrink-0 items-center justify-between border-b border-[var(--border-subtle)] px-5 py-3.5">
          <h2
            id="settings-modal-title"
            className="text-[15px] font-semibold tracking-[-0.015em] text-[var(--text-primary)]"
          >
            Workspace settings
          </h2>
          <button
            type="button"
            onClick={closeSettingsModal}
            aria-label="Close settings dialog"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        <div className="min-h-0 flex-1 space-y-6 overflow-y-auto px-5 py-4 text-[13px]">
          {/* Section 1: GitHub Authentication */}
          <section aria-label="GitHub authentication" className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
                GitHub authentication
              </h3>
              {isDemoMode && (
                <span className="text-[13px] text-[var(--text-muted)]">
                  Browser preview mode
                </span>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5 py-2.5">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <ShieldCheck
                    className={[
                      'h-4 w-4 shrink-0',
                      auth.authenticated
                        ? 'text-[var(--status-open)]'
                        : 'text-[var(--text-muted)]',
                    ].join(' ')}
                  />
                  <span className="font-medium text-[var(--text-primary)]">
                    {auth.authenticated && auth.username
                      ? `Signed in as @${auth.username}`
                      : 'Not connected to GitHub'}
                  </span>
                </div>
                <p className="mt-0.5 text-[13px] text-[var(--text-muted)]">
                  {formatAuthMethod(auth.method)}
                  {auth.scopes.length > 0 ? ` · Scopes: ${auth.scopes.join(', ')}` : ''}
                </p>
              </div>

              {auth.authenticated && (
                <button
                  type="button"
                  onClick={() => void handleLogout()}
                  disabled={authBusy !== null}
                  className="inline-flex h-8 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface-elevated)] px-2.5 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
                >
                  {authBusy === 'logout' ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <LogOut className="h-3.5 w-3.5" />
                  )}
                  <span>Sign out</span>
                </button>
              )}
            </div>

            {/* Quick Auth Actions */}
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <button
                type="button"
                onClick={() => void handleImportGhCli()}
                disabled={authBusy !== null}
                className="inline-flex h-9 items-center justify-center gap-2 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)] disabled:opacity-50 ui-transition-colors"
              >
                {authBusy === 'gh_cli' ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Terminal className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                )}
                <span>Import gh auth token</span>
              </button>

              <button
                type="button"
                onClick={() => void handleStartDeviceFlow()}
                disabled={authBusy !== null}
                className="inline-flex h-9 items-center justify-center gap-2 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)] disabled:opacity-50 ui-transition-colors"
              >
                {authBusy === 'device' ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <KeyRound className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                )}
                <span>GitHub OAuth Device Flow</span>
              </button>
            </div>

            {/* Active Device Flow Code Display */}
            {deviceCodePrompt && (
              <div className="rounded-md border border-[var(--accent-border)] bg-[var(--accent-subtle)] px-3.5 py-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <p className="text-[13px] font-medium text-[var(--text-primary)]">
                      Enter this one-time code on GitHub
                    </p>
                    <p className="mt-1 font-mono text-[16px] font-semibold tracking-[0.08em] text-[var(--text-primary)]">
                      {deviceCodePrompt.userCode}
                    </p>
                    <p className="mt-1 select-all font-mono text-[13px] text-[var(--text-secondary)]">
                      {deviceCodePrompt.verificationUri}
                    </p>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void handleCopyDeviceCode()}
                      className="inline-flex h-8 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] hover:border-[var(--border-strong)] ui-transition-colors"
                    >
                      {copiedCode ? (
                        <Check className="h-3.5 w-3.5 text-[var(--status-open)]" />
                      ) : (
                        <Copy className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                      )}
                      <span>{copiedCode ? 'Copied' : 'Copy code'}</span>
                    </button>
                    <a
                      href={deviceCodePrompt.verificationUri}
                      target="_blank"
                      rel="noreferrer"
                      onClick={(e) => {
                        e.preventDefault();
                        e.stopPropagation();
                        void openExternalUrl(deviceCodePrompt.verificationUri);
                      }}
                      className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[var(--accent)] px-3 text-[13px] font-medium text-white hover:bg-[var(--accent-hover)] ui-transition-colors"
                    >
                      <span>Open GitHub</span>
                      <ExternalLink className="h-3.5 w-3.5" />
                    </a>
                  </div>
                </div>
              </div>
            )}

            {/* Personal Access Token Form */}
            <form onSubmit={(e) => void handleSavePat(e)} className="space-y-1.5">
              <label htmlFor="settings-pat-input" className="block text-[var(--text-secondary)]">
                Personal Access Token (stored in OS Credential Manager / Keychain)
              </label>
              <div className="flex items-center gap-2">
                <input
                  id="settings-pat-input"
                  type="password"
                  value={patInput}
                  onChange={(e) => setPatInput(e.target.value)}
                  placeholder="github_pat_... or ghp_..."
                  autoComplete="off"
                  className="h-8 min-w-0 flex-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 font-mono text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                />
                <button
                  type="submit"
                  disabled={!patInput.trim() || authBusy !== null}
                  className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface-elevated)] px-3 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)] disabled:opacity-50 ui-transition-colors"
                >
                  {authBusy === 'pat' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  <span>Save token</span>
                </button>
              </div>
            </form>
          </section>

          {/* Section 2: Appearance & Background */}
          <section
            aria-label="Appearance and background"
            className="space-y-3.5 border-t border-[var(--border-subtle)] pt-5"
          >
            <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
              Appearance & background
            </h3>

            {/* Theme Segmented Control */}
            <div className="space-y-1.5">
              <span className="block font-medium text-[var(--text-secondary)]">Theme</span>
              <div
                role="radiogroup"
                aria-label="Color theme"
                className="grid grid-cols-3 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] p-0.5"
              >
                {THEME_OPTIONS.map((option) => {
                  const isSelected = appearance.theme === option.id;
                  return (
                    <button
                      key={option.id}
                      type="button"
                      role="radio"
                      aria-checked={isSelected}
                      onClick={() => setTheme(option.id)}
                      className={[
                        'inline-flex h-8 items-center justify-center gap-2 rounded px-3 text-[13px] ui-transition-colors',
                        isSelected
                          ? 'bg-[var(--bg-surface-active)] font-medium text-[var(--text-primary)]'
                          : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]',
                      ].join(' ')}
                    >
                      <span
                        className="flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border border-white/20"
                        style={{ backgroundColor: option.ground }}
                        aria-hidden="true"
                      >
                        <span
                          className="h-1.5 w-1.5 rounded-full"
                          style={{ backgroundColor: option.swatch }}
                        />
                      </span>
                      <span>{option.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Workspace Background Picker */}
            <div className="space-y-2">
              <span className="block font-medium text-[var(--text-secondary)]">
                Workspace background
              </span>

              <div
                role="radiogroup"
                aria-label="Workspace background preset"
                className="grid grid-cols-2 gap-2 sm:grid-cols-4"
              >
                {BACKGROUND_TILES.map((tile) => {
                  const isSelected = appearance.backgroundPreset === tile.id;
                  const bgImageUrl =
                    tile.id === 'custom' ? customBackgroundUrl : (tile.previewUrl ?? null);

                  return (
                    <button
                      key={tile.id}
                      type="button"
                      role="radio"
                      aria-checked={isSelected}
                      onClick={() => handleSelectBackgroundTile(tile.id)}
                      className={[
                        'group overflow-hidden rounded-md border text-left ui-transition-colors',
                        isSelected
                          ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                          : 'border-[var(--border-default)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)]',
                      ].join(' ')}
                    >
                      <div
                        className="relative flex h-14 w-full items-center justify-center bg-[var(--bg-canvas)] bg-cover bg-center"
                        style={
                          bgImageUrl
                            ? { backgroundImage: `url("${bgImageUrl}")` }
                            : undefined
                        }
                      >
                        {tile.id === 'none' && (
                          <span className="text-[13px] text-[var(--text-muted)]">Solid</span>
                        )}
                        {tile.id === 'custom' && !customBackgroundUrl && (
                          <Upload className="h-4 w-4 text-[var(--text-muted)] group-hover:text-[var(--text-primary)] ui-transition-colors" />
                        )}
                      </div>
                      <div className="flex items-center justify-between gap-1.5 border-t border-[var(--border-subtle)] px-2.5 py-1.5 text-[13px]">
                        <span
                          className={
                            isSelected
                              ? 'font-medium text-[var(--text-primary)]'
                              : 'text-[var(--text-secondary)]'
                          }
                        >
                          {tile.label}
                        </span>
                        {isSelected && (
                          <Check className="h-3.5 w-3.5 shrink-0 text-[var(--accent-hover)]" />
                        )}
                      </div>
                    </button>
                  );
                })}
              </div>

              {/* Custom Image Dropzone & Import Controls */}
              <div
                onDragOver={(e) => {
                  e.preventDefault();
                  setIsDraggingImage(true);
                }}
                onDragLeave={() => setIsDraggingImage(false)}
                onDrop={handleBackgroundDrop}
                className={[
                  'flex flex-wrap items-center justify-between gap-2.5 rounded-md border border-dashed px-3 py-2.5 ui-transition-colors',
                  isDraggingImage
                    ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                    : 'border-[var(--border-default)] bg-[var(--bg-surface)]',
                ].join(' ')}
              >
                <input
                  ref={fileInputRef}
                  type="file"
                  accept="image/png,image/jpeg,image/webp,image/gif"
                  onChange={handleFileInputChange}
                  className="hidden"
                  aria-label="Import custom background image"
                />

                <div className="flex min-w-0 flex-1 items-center gap-2 text-[13px]">
                  <ImageIcon className="h-4 w-4 shrink-0 text-[var(--text-muted)]" />
                  <span className="truncate text-[var(--text-secondary)]">
                    {isDraggingImage
                      ? 'Drop image to set as workspace background'
                      : customBackgroundUrl && appearance.customBackgroundName
                        ? appearance.customBackgroundName
                        : 'Drop an image here or import PNG, JPG, WebP, or GIF'}
                  </span>
                </div>

                <div className="flex shrink-0 items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => fileInputRef.current?.click()}
                    disabled={isImportingBg}
                    className="inline-flex h-7 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface-elevated)] px-2.5 text-[13px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)] disabled:opacity-50 ui-transition-colors"
                  >
                    {isImportingBg ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Upload className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                    )}
                    <span>Import image</span>
                  </button>

                  {customBackgroundUrl && (
                    <button
                      type="button"
                      onClick={() => void removeCustomBackground()}
                      className="inline-flex h-7 items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface-elevated)] px-2 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
                      title="Remove custom background image"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      <span>Remove</span>
                    </button>
                  )}
                </div>
              </div>
            </div>

            {/* Backdrop Dim & Blur Sliders (shown when a background image is active) */}
            {appearance.backgroundPreset !== 'none' && (
              <div className="grid grid-cols-1 gap-3 pt-1 sm:grid-cols-2">
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2 text-[13px]">
                    <label
                      htmlFor="settings-bg-dim"
                      className="font-medium text-[var(--text-secondary)]"
                    >
                      Backdrop dim
                    </label>
                    <span className="tabular-nums text-[var(--text-muted)]">
                      {appearance.backgroundDim}%
                    </span>
                  </div>
                  <input
                    id="settings-bg-dim"
                    type="range"
                    min={30}
                    max={90}
                    step={1}
                    value={appearance.backgroundDim}
                    onChange={(e) =>
                      updateAppearance({ backgroundDim: Number(e.target.value) })
                    }
                    className="w-full cursor-pointer accent-[var(--accent)]"
                  />
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2 text-[13px]">
                    <label
                      htmlFor="settings-bg-blur"
                      className="font-medium text-[var(--text-secondary)]"
                    >
                      Backdrop blur
                    </label>
                    <span className="tabular-nums text-[var(--text-muted)]">
                      {appearance.backgroundBlur}px
                    </span>
                  </div>
                  <input
                    id="settings-bg-blur"
                    type="range"
                    min={0}
                    max={20}
                    step={1}
                    value={appearance.backgroundBlur}
                    onChange={(e) =>
                      updateAppearance({ backgroundBlur: Number(e.target.value) })
                    }
                    className="w-full cursor-pointer accent-[var(--accent)]"
                  />
                </div>
              </div>
            )}
          </section>

          {/* Section 3: Workflow & Interactions */}
          <section
            aria-label="Workflow and interactions"
            className="space-y-3 border-t border-[var(--border-subtle)] pt-5"
          >
            <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
              Workflow & interactions
            </h3>

            <label className="flex cursor-pointer items-start justify-between gap-4 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5 py-2.5 hover:border-[var(--border-strong)] ui-transition-colors">
              <div className="min-w-0">
                <span className="block font-medium text-[var(--text-primary)]">
                  Drag issue outside window to paste link
                </span>
                <p className="mt-0.5 text-[13px] leading-snug text-[var(--text-muted)]">
                  Drag any issue card out of gh-board and drop it onto Orca, a terminal, or an editor to paste its GitHub URL directly without touching your clipboard.
                </p>
              </div>
              <input
                type="checkbox"
                checked={dragOutsideToPasteLink}
                onChange={(e) => setDragOutsideToPasteLink(e.target.checked)}
                aria-label="Drag issue outside window to paste link"
                className="mt-1 h-4 w-4 shrink-0 cursor-pointer rounded accent-[var(--accent)]"
              />
            </label>
          </section>

          {/* Section 4: Sync Mode & Schedule */}
          <section
            aria-label="Sync mode configuration"
            className="space-y-3 border-t border-[var(--border-subtle)] pt-5"
          >
            <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
              Sync mode
            </h3>

            <div
              role="radiogroup"
              aria-label="GitHub status sync mode"
              className="grid grid-cols-3 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] p-0.5"
            >
              {SYNC_MODE_OPTIONS.map((option) => {
                const isSelected = draftConfig.mode === option.id;
                return (
                  <button
                    key={option.id}
                    type="button"
                    role="radio"
                    aria-checked={isSelected}
                    onClick={() =>
                      setDraftConfig((prev) => ({
                        ...prev,
                        mode: option.id,
                        activeProjectId:
                          option.id === 'labels'
                            ? null
                            : prev.activeProjectId ?? snapshot.projects[0]?.id ?? null,
                      }))
                    }
                    className={[
                      'h-8 rounded px-3 text-[13px] ui-transition-colors',
                      isSelected
                        ? 'bg-[var(--bg-surface-active)] font-medium text-[var(--text-primary)]'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]',
                    ].join(' ')}
                  >
                    {option.label}
                  </button>
                );
              })}
            </div>

            <p className="text-[13px] text-[var(--text-muted)]">{activeModeInfo.description}</p>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor="settings-active-project"
                  className="block font-medium text-[var(--text-secondary)]"
                >
                  Active Project v2
                </label>
                <select
                  id="settings-active-project"
                  value={draftConfig.activeProjectId ?? ''}
                  disabled={draftConfig.mode === 'labels'}
                  onChange={(e) =>
                    setDraftConfig((prev) => ({
                      ...prev,
                      activeProjectId: e.target.value || null,
                    }))
                  }
                  className="h-9 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none disabled:opacity-45 ui-transition-colors"
                >
                  <option value="" className="bg-[#13171e] text-[#eef2f7]">
                    No project selected
                  </option>
                  {snapshot.projects.map((proj) => (
                    <option
                      key={proj.id}
                      value={proj.id}
                      className="bg-[#13171e] text-[#eef2f7]"
                    >
                      {proj.owner} / {proj.title} (#{proj.number})
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="settings-poll-interval"
                  className="block font-medium text-[var(--text-secondary)]"
                >
                  Background poll interval
                </label>
                <select
                  id="settings-poll-interval"
                  value={draftConfig.pollIntervalSecs}
                  onChange={(e) =>
                    setDraftConfig((prev) => ({
                      ...prev,
                      pollIntervalSecs: Number(e.target.value),
                    }))
                  }
                  className="h-9 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                >
                  {POLL_INTERVAL_OPTIONS.map((opt) => (
                    <option
                      key={opt.value}
                      value={opt.value}
                      className="bg-[#13171e] text-[#eef2f7]"
                    >
                      {opt.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>
          </section>

          {/* Section 3: Tracked Repositories */}
          <section
            aria-label="Tracked repositories"
            className="space-y-2.5 border-t border-[var(--border-subtle)] pt-5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2.5">
                <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
                  Tracked repositories
                </h3>
                <span className="tabular-nums text-[13px] text-[var(--text-muted)]">
                  {effectiveTrackedSet.size} of {snapshot.repositories.length} active
                </span>
              </div>

              <button
                type="button"
                onClick={() => void refreshRemoteCatalog()}
                disabled={isRefreshingCatalog || !auth.authenticated}
                className="inline-flex h-7 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
                title="Fetch latest organizations, repositories, and Projects v2 from GitHub"
              >
                <RefreshCw
                  className={[
                    'h-3.5 w-3.5 shrink-0',
                    isRefreshingCatalog ? 'animate-spin text-[var(--accent-hover)]' : '',
                  ].join(' ')}
                />
                <span>{isRefreshingCatalog ? 'Refreshing...' : 'Refresh repos & projects'}</span>
              </button>
            </div>

            {snapshot.repositories.length > 8 && (
              <div className="relative flex items-center">
                <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-[var(--text-muted)]" />
                <input
                  type="text"
                  value={repoSearch}
                  onChange={(e) => setRepoSearch(e.target.value)}
                  placeholder="Filter repositories or organizations..."
                  aria-label="Filter tracked repositories"
                  className="h-8 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] pl-8 pr-7 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                />
                {repoSearch && (
                  <button
                    type="button"
                    onClick={() => setRepoSearch('')}
                    aria-label="Clear repository filter"
                    className="absolute right-1.5 flex h-5 w-5 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            )}

            <div className="max-h-[260px] overflow-y-auto rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)]">
              {snapshot.repositories.length === 0 ? (
                <div className="px-3.5 py-5 text-center text-[13px] text-[var(--text-muted)]">
                  {auth.authenticated
                    ? 'No repositories loaded yet. Click Refresh repos & projects to discover your GitHub repositories.'
                    : 'Sign in to GitHub above to load your organizations and repositories.'}
                </div>
              ) : groupedRepos.length === 0 ? (
                <div className="px-3.5 py-5 text-center text-[13px] text-[var(--text-muted)]">
                  No repositories match "{repoSearch.trim()}".
                </div>
              ) : (
                <div className="divide-y divide-[var(--border-subtle)]">
                  {groupedRepos.map(([owner, repos]) => {
                    const activeInOrg = repos.filter((r) => effectiveTrackedSet.has(r.id)).length;
                    const allSelected = activeInOrg === repos.length;

                    return (
                      <div key={owner}>
                        <div className="flex items-center justify-between gap-2 bg-[var(--bg-surface-elevated)] px-3 py-1.5 text-[13px]">
                          <span className="truncate font-medium text-[var(--text-secondary)]">
                            {owner}
                          </span>
                          <div className="flex shrink-0 items-center gap-3">
                            <span className="tabular-nums text-[var(--text-muted)]">
                              {activeInOrg}/{repos.length}
                            </span>
                            <button
                              type="button"
                              onClick={() => toggleOrgRepos(repos, !allSelected)}
                              className="text-[13px] font-medium text-[var(--accent-hover)] hover:underline"
                            >
                              {allSelected ? 'Clear' : 'Select all'}
                            </button>
                          </div>
                        </div>

                        <div className="divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)]">
                          {repos.map((repo) => {
                            const isTracked = effectiveTrackedSet.has(repo.id);
                            return (
                              <label
                                key={repo.id}
                                className="flex cursor-pointer items-center justify-between gap-3 px-3 py-2 hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
                              >
                                <span className="flex min-w-0 items-center gap-2.5">
                                  <input
                                    type="checkbox"
                                    checked={isTracked}
                                    onChange={() => toggleTrackedRepo(repo.id)}
                                    className="h-4 w-4 rounded accent-[var(--accent)]"
                                  />
                                  <span className="truncate">
                                    <span className="text-[var(--text-muted)]">{repo.owner} / </span>
                                    <span className="font-medium text-[var(--text-primary)]">
                                      {repo.name}
                                    </span>
                                  </span>
                                </span>
                                <span className="tabular-nums shrink-0 text-[13px] text-[var(--text-muted)]">
                                  {repo.openIssueCount} open
                                </span>
                              </label>
                            );
                          })}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </section>
        </div>

        <footer className="flex shrink-0 items-center justify-end gap-2 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-5 py-3">
          <button
            type="button"
            onClick={closeSettingsModal}
            className="inline-flex h-8 items-center rounded-md px-3 text-[13px] text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => void handleSaveConfig()}
            disabled={savingConfig}
            className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 text-[13px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50 ui-transition-colors"
          >
            {savingConfig && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            <span>Save settings</span>
          </button>
        </footer>
      </div>
    </div>
  );
}
