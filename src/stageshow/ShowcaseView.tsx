import { useEffect, useRef, useState } from 'react'
import { ArrowRight } from 'lucide-react'
import { GhBoardDemo } from './GhBoardDemo'
import './ShowcaseView.css'

export interface ShowcaseViewProps {
  onOpenWorkspace: () => void
}

const PILLARS = [
  {
    title: 'Local-first SQLite cache and outbox',
    body: 'Every board view loads straight from embedded SQLite. Dragging an issue updates the board right away, queues a durable outbox mutation, and rolls back cleanly if GitHub rejects the write.',
  },
  {
    title: 'Projects v2, Labels, and Hybrid sync',
    body: 'Map columns to a GitHub Project v2 status field, repository status labels, or mirror both together. Conditional ETag polling keeps background sync well within your API rate limit.',
  },
  {
    title: 'Native desktop footprint with Tauri v2',
    body: 'Built on Rust and WebView2 instead of bundled Chromium for fast startup and low memory use. Tokens stay inside Windows Credential Manager and never touch the renderer.',
  },
] as const

const SYNC_MODES = [
  {
    mode: 'Projects v2',
    mapping: 'Updates the Project v2 Status single-select field over GraphQL.',
    fit: 'Org-wide boards spanning multiple repositories with custom fields.',
  },
  {
    mode: 'Labels',
    mapping: 'Swaps repository status:* labels directly via the GitHub Issues API.',
    fit: 'Lightweight setups managed directly inside each repository Issues tab.',
  },
  {
    mode: 'Hybrid',
    mapping: 'Updates Project v2 Status and mirrors the matching status:* label.',
    fit: 'Teams splitting daily triage between GitHub Projects and repository lists.',
  },
] as const

export function ShowcaseView({ onOpenWorkspace }: ShowcaseViewProps) {
  const scrollRef = useRef<HTMLDivElement>(null)
  const [scrolled, setScrolled] = useState(false)

  useEffect(() => {
    const el = scrollRef.current
    if (!el) return
    const onScroll = () => setScrolled(el.scrollTop > 12)
    onScroll()
    el.addEventListener('scroll', onScroll, { passive: true })
    return () => el.removeEventListener('scroll', onScroll)
  }, [])

  return (
    <div ref={scrollRef} className="sc-page">
      <header className="sc-nav" data-scrolled={scrolled || undefined}>
        <div className="sc-nav__inner">
          <span className="sc-wordmark">gh-board</span>
          <button
            type="button"
            className="sc-nav__action"
            onClick={onOpenWorkspace}
          >
            Open live workspace
            <ArrowRight size={14} strokeWidth={2} aria-hidden />
          </button>
        </div>
      </header>

      <main className="sc-main">
        <section className="sc-hero" aria-labelledby="sc-hero-heading">
          <div className="sc-hero__copy">
            <h1 id="sc-hero-heading" className="sc-hero__title">
              Every GitHub issue, local and instant.
            </h1>
            <p className="sc-hero__lead">
              Manage issues across repositories in one native desktop board with optimistic drag-and-drop and two-way GitHub sync.
            </p>
            <div className="sc-hero__actions">
              <button
                type="button"
                className="sc-cta"
                onClick={onOpenWorkspace}
              >
                Open live workspace
                <ArrowRight size={15} strokeWidth={2} aria-hidden />
              </button>
            </div>
          </div>

          <div className="sc-hero__stage">
            <GhBoardDemo />
          </div>
        </section>

        <section className="sc-section" aria-labelledby="sc-arch-heading">
          <div className="sc-section__intro">
            <h2 id="sc-arch-heading" className="sc-heading">
              Built for speed without leaving GitHub behind
            </h2>
            <p className="sc-body">
              A thin React interface paired with a Rust core that caches repositories locally, reconciles mutations through an outbox, and syncs cleanly with your existing GitHub workflows.
            </p>
          </div>

          <div className="sc-pillars">
            {PILLARS.map((pillar) => (
              <article key={pillar.title} className="sc-pillar">
                <h3 className="sc-pillar__title">{pillar.title}</h3>
                <p className="sc-body">{pillar.body}</p>
              </article>
            ))}
          </div>
        </section>

        <section className="sc-section" aria-labelledby="sc-sync-heading">
          <div className="sc-section__intro">
            <h2 id="sc-sync-heading" className="sc-heading">
              Three sync modes behind one board
            </h2>
            <p className="sc-body">
              Switch between Projects v2, repository labels, or hybrid mirroring from settings without changing how your columns work.
            </p>
          </div>

          <div className="sc-table" role="table" aria-label="Sync mode comparison">
            <div className="sc-table__head" role="row">
              <span role="columnheader">Mode</span>
              <span role="columnheader">GitHub reflection</span>
              <span role="columnheader">Best fit</span>
            </div>
            {SYNC_MODES.map((row) => (
              <div key={row.mode} className="sc-table__row" role="row">
                <span className="sc-table__mode" role="cell">{row.mode}</span>
                <span className="sc-table__cell" role="cell">{row.mapping}</span>
                <span className="sc-table__cell" role="cell">{row.fit}</span>
              </div>
            ))}
          </div>
        </section>

        <section className="sc-closing" aria-labelledby="sc-closing-heading">
          <h2 id="sc-closing-heading" className="sc-heading">
            Ready in your workspace
          </h2>
          <p className="sc-body">
            Inspect grouped repositories, drag issues across columns, pin priority work, and sync with GitHub directly.
          </p>
          <button
            type="button"
            className="sc-cta"
            onClick={onOpenWorkspace}
          >
            Open live workspace
            <ArrowRight size={15} strokeWidth={2} aria-hidden />
          </button>
        </section>
      </main>

      <footer className="sc-footer">
        <div className="sc-footer__inner">
          <span className="sc-footer__brand">gh-board</span>
          <span className="sc-footer__meta">Tauri v2, Rust, SQLite, React</span>
        </div>
      </footer>
    </div>
  )
}

export default ShowcaseView
