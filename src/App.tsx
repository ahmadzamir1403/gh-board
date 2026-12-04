import { useEffect } from 'react';
import { CommandPalette } from './components/CommandPalette';
import { CreateIssueModal } from './components/CreateIssueModal';
import { IssueInspector } from './components/IssueInspector';
import { KanbanBoard } from './components/KanbanBoard';
import { SettingsModal } from './components/SettingsModal';
import { Sidebar } from './components/Sidebar';
import { ToastStack } from './components/ToastStack';
import { TopBar } from './components/TopBar';
import { isTauriRuntime, openExternalUrl } from './lib/tauri';
import { ShowcaseView } from './stageshow/ShowcaseView';
import { useBoardStore } from './store/boardStore';

export function App() {
  const activeView = useBoardStore((s) => s.activeView);
  const init = useBoardStore((s) => s.init);
  const setActiveView = useBoardStore((s) => s.setActiveView);
  const isCommandPaletteOpen = useBoardStore((s) => s.isCommandPaletteOpen);
  const openCommandPalette = useBoardStore((s) => s.openCommandPalette);
  const closeCommandPalette = useBoardStore((s) => s.closeCommandPalette);

  useEffect(() => {
    void init();
  }, [init]);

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
    return <ShowcaseView onOpenWorkspace={() => setActiveView('workspace')} />;
  }

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      <Sidebar />

      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <TopBar />

        <main className="relative flex min-h-0 flex-1 overflow-hidden">
          <KanbanBoard />
          <IssueInspector />
        </main>
      </div>

      <CreateIssueModal />
      <SettingsModal />
      <CommandPalette />
      <ToastStack />
    </div>
  );
}

export default App;
