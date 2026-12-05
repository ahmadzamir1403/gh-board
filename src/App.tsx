import { Suspense, lazy, useEffect } from 'react';
import { CommandPalette } from './components/CommandPalette';
import { CreateIssueModal } from './components/CreateIssueModal';
import { IssueInspector } from './components/IssueInspector';
import { KanbanBoard } from './components/KanbanBoard';
import { SettingsModal } from './components/SettingsModal';
import { Sidebar } from './components/Sidebar';
import { ToastStack } from './components/ToastStack';
import { TopBar } from './components/TopBar';
import { resolveBackgroundUrl } from './lib/appearance';
import { isTauriRuntime, openExternalUrl } from './lib/tauri';
import { useBoardStore } from './store/boardStore';

const ShowcaseView = lazy(() =>
  import('./stageshow/ShowcaseView').then((m) => ({ default: m.ShowcaseView })),
);

export function App() {
  const activeView = useBoardStore((s) => s.activeView);
  const appearance = useBoardStore((s) => s.appearance);
  const customBackgroundUrl = useBoardStore((s) => s.customBackgroundUrl);
  const init = useBoardStore((s) => s.init);
  const setActiveView = useBoardStore((s) => s.setActiveView);
  const isCommandPaletteOpen = useBoardStore((s) => s.isCommandPaletteOpen);
  const openCommandPalette = useBoardStore((s) => s.openCommandPalette);
  const closeCommandPalette = useBoardStore((s) => s.closeCommandPalette);

  const resolvedBgUrl = resolveBackgroundUrl(
    appearance.backgroundPreset,
    customBackgroundUrl,
  );

  useEffect(() => {
    void init();
  }, [init]);

  useEffect(() => {
    document.documentElement.dataset.theme = appearance.theme;
    document.documentElement.dataset.hasBg = resolvedBgUrl ? 'true' : 'false';
  }, [appearance.theme, resolvedBgUrl]);

  useEffect(() => {
    if (!isTauriRuntime()) return;

    const handleExternalLinkClick = (event: MouseEvent) => {
      if (event.defaultPrevented) return;
      const target =
        event.target instanceof Element ? event.target.closest('a[href]') : null;
      if (!(target instanceof HTMLAnchorElement)) return;
      if (target.target !== '_blank') return;
      const href = target.href;
      if (href.startsWith('https://') || href.startsWith('http://')) {
        event.preventDefault();
        void openExternalUrl(href);
      }
    };

    document.addEventListener('click', handleExternalLinkClick);
    return () => document.removeEventListener('click', handleExternalLinkClick);
  }, []);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        if (activeView !== 'workspace') {
          setActiveView('workspace');
          openCommandPalette();
          return;
        }
        if (isCommandPaletteOpen) {
          closeCommandPalette();
        } else {
          openCommandPalette();
        }
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [
    activeView,
    isCommandPaletteOpen,
    openCommandPalette,
    closeCommandPalette,
    setActiveView,
  ]);

  if (activeView === 'showcase') {
    return (
      <Suspense
        fallback={
          <div className="flex h-screen w-screen items-center justify-center bg-[var(--bg-canvas)] text-[14px] text-[var(--text-secondary)]">
            Loading interactive showcase...
          </div>
        }
      >
        <ShowcaseView onOpenWorkspace={() => setActiveView('workspace')} />
      </Suspense>
    );
  }

  return (
    <div className="relative flex h-screen w-screen overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {resolvedBgUrl && (
        <div aria-hidden="true" className="pointer-events-none fixed inset-0 z-0 overflow-hidden">
          <div
            className="absolute inset-0 bg-cover bg-center bg-no-repeat"
            style={{
              backgroundImage: `url("${resolvedBgUrl}")`,
              filter:
                appearance.backgroundBlur > 0
                  ? `blur(${appearance.backgroundBlur}px)`
                  : undefined,
              transform: appearance.backgroundBlur > 0 ? 'scale(1.04)' : undefined,
            }}
          />
          <div
            className="absolute inset-0"
            style={{
              backgroundColor: 'var(--bg-scrim)',
              opacity: appearance.backgroundDim / 100,
            }}
          />
        </div>
      )}

      {appearance.theme === 'cyberpunk' && (
        <div
          aria-hidden="true"
          className="cyberpunk-ambient-overlay pointer-events-none fixed inset-0 z-0"
        />
      )}

      <div className="relative z-10 flex h-full w-full min-w-0 overflow-hidden">
        <Sidebar />

        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
          <TopBar />

          <main className="relative flex min-h-0 flex-1 overflow-hidden">
            <KanbanBoard />
            <IssueInspector />
          </main>
        </div>
      </div>

      <CreateIssueModal />
      <SettingsModal />
      <CommandPalette />
      <ToastStack />
    </div>
  );
}

export default App;
