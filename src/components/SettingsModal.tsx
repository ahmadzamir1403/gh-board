import { useEffect, useState, type FormEvent } from 'react';
import {
  Check,
  Copy,
  ExternalLink,
  KeyRound,
  Loader2,
  LogOut,
  ShieldCheck,
  Terminal,
  X,
} from 'lucide-react';
import { openExternalUrl } from '../lib/tauri';
import type { SyncConfig, SyncMode } from '../lib/types';
import { useBoardStore } from '../store/boardStore';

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

  const closeSettingsModal = useBoardStore((s) => s.closeSettingsModal);
  const updateSyncConfig = useBoardStore((s) => s.updateSyncConfig);
  const importGhCliAuth = useBoardStore((s) => s.importGhCliAuth);
  const setPatAuth = useBoardStore((s) => s.setPatAuth);
  const startDeviceFlowAuth = useBoardStore((s) => s.startDeviceFlowAuth);
  const logoutAuth = useBoardStore((s) => s.logoutAuth);

  const [draftConfig, setDraftConfig] = useState<SyncConfig>(snapshot.syncConfig);
  const [patInput, setPatInput] = useState('');
  const [authBusy, setAuthBusy] = useState<'gh_cli' | 'pat' | 'device' | 'logout' | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);
  const [copiedCode, setCopiedCode] = useState(false);

  useEffect(() => {
    if (!isOpen) return;
    setDraftConfig({
      ...snapshot.syncConfig,
      trackedRepoIds: [...snapshot.syncConfig.trackedRepoIds],
    });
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
      const exists = prev.trackedRepoIds.includes(repoId);
      return {
        ...prev,
        trackedRepoIds: exists
          ? prev.trackedRepoIds.filter((id) => id !== repoId)
          : [...prev.trackedRepoIds, repoId],
      };
    });
  };

  const handleSaveConfig = async () => {
    setSavingConfig(true);
    await updateSyncConfig(draftConfig);
    setSavingConfig(false);
    closeSettingsModal();
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="settings-modal-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4"
      onClick={closeSettingsModal}
    >
      <div
        className="flex max-h-[88vh] w-full max-w-[640px] flex-col overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl"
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
                Personal Access Token (stored in Windows Credential Manager)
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

          {/* Section 2: Sync Mode & Schedule */}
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
            <div className="flex items-center justify-between gap-2">
              <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
                Tracked repositories
              </h3>
              <span className="tabular-nums text-[13px] text-[var(--text-muted)]">
                {draftConfig.trackedRepoIds.length} of {snapshot.repositories.length} active
              </span>
            </div>

            <div className="divide-y divide-[var(--border-subtle)] rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)]">
              {snapshot.repositories.map((repo) => {
                const isTracked = draftConfig.trackedRepoIds.includes(repo.id);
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
                      <span className="truncate font-medium text-[var(--text-primary)]">
                        {repo.fullName}
                      </span>
                    </span>
                    <span className="tabular-nums shrink-0 text-[13px] text-[var(--text-muted)]">
                      {repo.openIssueCount} open
                    </span>
                  </label>
                );
              })}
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
