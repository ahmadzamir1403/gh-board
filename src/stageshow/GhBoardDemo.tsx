import {
  CheckCircle2,
  CircleDot,
  FolderGit2,
  GitPullRequest,
  Inbox,
  Layers,
  RefreshCw,
  Search,
  X,
} from 'lucide-react'
import {
  Badge,
  Bar,
  Button,
  Collapse,
  Kbd,
  Roll,
  Row,
  Slot,
  Spinner,
  Stage,
  Text,
  Toast,
  Window,
  type Act,
  type Layout,
} from './kit'
import './GhBoardDemo.css'

type SyncPhase = 'idle' | 'syncing' | 'synced'

type CarryState = {
  x: number
  y: number
  w: number
  settle?: boolean
}

type DemoState = {
  moved: boolean
  leaving: boolean
  carry: CarryState | null
  syncPhase: SyncPhase
  selected: boolean
  inspectorOpen: boolean
  toast: boolean
}

const INITIAL: DemoState = {
  moved: false,
  leaving: false,
  carry: null,
  syncPhase: 'idle',
  selected: false,
  inspectorOpen: false,
  toast: false,
}

const POSTER: DemoState = {
  moved: true,
  leaving: false,
  carry: null,
  syncPhase: 'synced',
  selected: true,
  inspectorOpen: true,
  toast: false,
}

const GRAB = { x: 0.78, y: 0.5 }
const CARD_HEIGHT = 46
const CARD_GAP = 6

async function script(a: Act<DemoState>) {
  await a.wait(750)

  // Beat 1: Target #412 in Utopiaspace / sales-module under Todo, lift and drag to In progress
  a.mark('drag-start')
  await a.move({ at: 'issue-412', x: GRAB.x, y: GRAB.y })
  await a.wait(220)

  const sourceCard = a.rect('issue-412')
  const dropAnchor = a.rect('in-progress-drop')
  const grabOffset = {
    x: sourceCard.width * GRAB.x,
    y: sourceCard.height * GRAB.y,
  }
  const dropEnd = {
    x: dropAnchor.x,
    y: dropAnchor.y,
  }

  await a.drag(
    { x: dropEnd.x + grabOffset.x, y: dropEnd.y + grabOffset.y },
    (at) => {
      a.put({
        carry: {
          x: at.x - grabOffset.x,
          y: at.y - grabOffset.y,
          w: sourceCard.width,
        },
      })
    },
    { duration: 920 },
  )

  await a.set({
    carry: {
      x: dropEnd.x,
      y: dropEnd.y,
      w: sourceCard.width,
      settle: true,
    },
  })
  await a.wait(190)

  // Beat 2: Drop settles, column counts roll (4 -> 3, 2 -> 3), outbox confirms two-way sync
  await a.set({
    carry: null,
    moved: true,
    syncPhase: 'syncing',
  })
  await a.wait(680)

  a.mark('synced')
  await a.set({
    syncPhase: 'synced',
    toast: true,
  })
  await a.wait(900)

  // Beat 3: Click #412 in In progress to slide open the right inspector
  a.mark('inspect')
  await a.move({ at: 'issue-412-moved', x: 0.84, y: 0.52 })
  await a.wait(200)
  await a.click()
  await a.set({
    selected: true,
    inspectorOpen: true,
    toast: false,
  })
  await a.move('rest-inspect')

  // Beat 4: Hold payoff frame cleanly, then reset with visible causes (close inspector + Cmd+Z undo)
  a.mark('payoff')
  await a.wait(2400)

  a.mark('reset')
  await a.move({ at: 'inspector-close', x: 0.5, y: 0.5 })
  await a.wait(140)
  await a.click()
  await a.set({
    inspectorOpen: false,
    selected: false,
  })
  await a.wait(360)

  await a.key('cmd+z')
  await a.set({ leaving: true })
  await a.wait(180)
  await a.set({
    moved: false,
    leaving: false,
    syncPhase: 'idle',
  })
  await a.move('rest')
  await a.wait(650)
}

function SyncMark({ phase }: { phase: SyncPhase }) {
  return (
    <span className="ghb-sync-mark" data-phase={phase}>
      <Spinner size={8} />
      <i className="ghb-sync-dot" />
    </span>
  )
}

function FocalIssueCard({
  selected,
  target,
  draggable,
  inFlight,
  compact,
}: {
  selected?: boolean
  target?: string
  draggable?: boolean
  inFlight?: boolean
  compact?: boolean
}) {
  return (
    <div
      className="ghb-issue"
      data-target={target}
      data-cursor={draggable ? 'open' : 'pointer'}
      data-selected={selected || undefined}
      data-flight={inFlight || undefined}
    >
      <CircleDot size={13} strokeWidth={1.9} className="ghb-issue__icon" aria-hidden />
      <span className="ghb-issue__body">
        <span className="ghb-issue__title">
          <Text className="ghb-issue__num">#412</Text>
          <Text className="ghb-issue__text">
            {compact ? 'Fix webhook backoff' : 'Fix webhook retry backoff'}
          </Text>
        </span>
        <span className="ghb-issue__sub">
          <Bar w={compact ? 42 : 56} h={5} tone={2} />
          <Bar w={compact ? 24 : 34} h={5} tone={1} />
        </span>
      </span>
    </div>
  )
}

function FillerIssueRow({ widths }: { widths: [number, number] }) {
  return (
    <Row
      pad={8}
      className="ghb-filler-row"
      lead={<Bar w={12} h={12} r={6} tone={2} />}
      title={<Bar w={widths[0]} h={6} tone={3} />}
      subtitle={<Bar w={widths[1]} h={5} tone={1} />}
    />
  )
}

function BoardSidebar() {
  return (
    <nav className="ghb-side" aria-label="Workspace navigation">
      <div className="ghb-side__group">
        <Row
          pad={8}
          selected
          className="ghb-side__nav"
          lead={<Layers size={13} strokeWidth={1.8} className="ghb-side__icon ghb-side__icon--on" aria-hidden />}
          title={<Text className="ghb-side__label">Board</Text>}
        />
        <Row
          pad={8}
          className="ghb-side__nav"
          lead={<Inbox size={13} strokeWidth={1.8} className="ghb-side__icon" aria-hidden />}
          title={<Bar w={52} h={6} tone={2} />}
        />
      </div>

      <div className="ghb-side__section">
        <Bar w={62} h={5} tone={2} />
      </div>

      <div className="ghb-side__group">
        <Row
          pad={8}
          className="ghb-side__repo ghb-side__repo--active"
          lead={<FolderGit2 size={13} strokeWidth={1.8} className="ghb-side__icon ghb-side__icon--on" aria-hidden />}
          title={<Text className="ghb-side__repo-name">sales-module</Text>}
          meta={<Bar w={12} h={5} tone={3} />}
        />
        <Row
          pad={8}
          className="ghb-side__repo"
          lead={<FolderGit2 size={13} strokeWidth={1.8} className="ghb-side__icon" aria-hidden />}
          title={<Text filler w={68}>ops-development</Text>}
          meta={<Bar w={10} h={5} tone={1} />}
        />
        <Row
          pad={8}
          className="ghb-side__repo"
          lead={<FolderGit2 size={13} strokeWidth={1.8} className="ghb-side__icon" aria-hidden />}
          title={<Text filler w={56}>scaffolding</Text>}
          meta={<Bar w={10} h={5} tone={1} />}
        />
      </div>

      <div className="ghb-side__section">
        <Bar w={48} h={5} tone={2} />
      </div>

      <div className="ghb-side__group">
        <Row
          pad={8}
          className="ghb-side__repo"
          lead={<FolderGit2 size={13} strokeWidth={1.8} className="ghb-side__icon" aria-hidden />}
          title={<Text filler w={60}>sync-engine</Text>}
        />
        <Row
          pad={8}
          className="ghb-side__repo"
          lead={<FolderGit2 size={13} strokeWidth={1.8} className="ghb-side__icon" aria-hidden />}
          title={<Text filler w={52}>design-tokens</Text>}
        />
      </div>
    </nav>
  )
}

function Scene({ s, layout }: { s: DemoState; layout: Layout }) {
  const compact = layout === 'compact'
  const todoCount = s.moved ? 3 : 4
  const inProgressCount = s.moved ? 3 : 2
  const syncTone = s.syncPhase === 'synced' ? 'success' : 'neutral'
  const syncWord = s.syncPhase === 'syncing' ? 'Syncing' : s.syncPhase === 'synced' ? 'Synced' : 'Ready'

  const lead = (
    <div className="ghb-bar-lead">
      <Text className="ghb-bar-title">gh-board</Text>
      {!compact && (
        <span className="ghb-bar-search">
          <Search size={12} strokeWidth={1.8} className="ghb-bar-search__icon" aria-hidden />
          <Bar w={72} h={5} tone={2} />
          <Kbd keys={['⌘', 'K']} plain className="ghb-bar-kbd" />
        </span>
      )}
    </div>
  )

  const toolbar = (
    <div className="ghb-bar-tools">
      <Badge
        tone={syncTone}
        className="ghb-sync-pill"
        icon={<SyncMark phase={s.syncPhase} />}
      >
        <Roll variant="fade">{syncWord}</Roll>
      </Badge>
      {!compact && (
        <Button
          size="small"
          variant="secondary"
          className="ghb-sync-btn"
          icon={<RefreshCw size={11} strokeWidth={2} aria-hidden />}
        >
          Sync
        </Button>
      )}
    </div>
  )

  return (
    <>
      <Window
        className="ghb-win"
        lead={lead}
        toolbar={toolbar}
        sidebar={compact ? undefined : <BoardSidebar />}
        sidebarWidth={156}
        body={{ className: 'ghb-win-body' }}
      >
        <div className="ghb-workspace">
          {!compact && (
            <div className="ghb-pin-strip">
              <Bar w={138} h={5} tone={1} />
            </div>
          )}

          <div className="ghb-columns" data-compact={compact || undefined}>
            {/* Column 1: Todo */}
            <section className="ghb-col" aria-label="Todo">
              <div className="ghb-col__head">
                <span className="ghb-col__dot ghb-col__dot--todo" />
                <Text className="ghb-col__name">Todo</Text>
                <span className="ghb-col__count">
                  <Roll>{String(todoCount)}</Roll>
                </span>
              </div>

              <div className="ghb-group">
                <div className="ghb-group__head">
                  <FolderGit2 size={12} strokeWidth={1.9} className="ghb-group__icon" aria-hidden />
                  <Text className="ghb-group__name">
                    {compact ? 'sales-module' : 'Utopiaspace / sales-module'}
                  </Text>
                </div>

                <div className="ghb-group__list">
                  <Slot open={!s.moved && !s.carry} height={CARD_HEIGHT} gap={CARD_GAP}>
                    {!s.moved && !s.carry && (
                      <div className="ghb-fade-in">
                        <FocalIssueCard target="issue-412" draggable compact={compact} />
                      </div>
                    )}
                  </Slot>
                  <FillerIssueRow widths={[compact ? 78 : 132, compact ? 48 : 76]} />
                  <FillerIssueRow widths={[compact ? 64 : 114, compact ? 38 : 62]} />
                </div>
              </div>

              <div className="ghb-group ghb-group--quiet">
                <div className="ghb-group__head">
                  <Bar w={12} h={12} r={3} tone={2} />
                  <Bar w={compact ? 70 : 118} h={6} tone={2} />
                </div>
                <div className="ghb-group__list">
                  <FillerIssueRow widths={[compact ? 74 : 124, compact ? 44 : 68]} />
                  <FillerIssueRow widths={[compact ? 58 : 98, compact ? 36 : 54]} />
                </div>
              </div>
            </section>

            {/* Column 2: In progress */}
            <section className="ghb-col" aria-label="In progress">
              <div className="ghb-col__head">
                <span className="ghb-col__dot ghb-col__dot--progress" />
                <Text className="ghb-col__name">In progress</Text>
                <span className="ghb-col__count">
                  <Roll>{String(inProgressCount)}</Roll>
                </span>
              </div>

              <div className="ghb-group">
                <div className="ghb-group__head">
                  <FolderGit2 size={12} strokeWidth={1.9} className="ghb-group__icon" aria-hidden />
                  <Text className="ghb-group__name">
                    {compact ? 'sales-module' : 'Utopiaspace / sales-module'}
                  </Text>
                </div>

                <div className="ghb-group__list">
                  <div className="ghb-drop-anchor" data-target="in-progress-drop" aria-hidden />
                  <Slot
                    open={!!s.carry || s.moved}
                    height={CARD_HEIGHT}
                    gap={CARD_GAP}
                    dashed={!!s.carry}
                  >
                    {s.moved && (
                      <div className="ghb-fade" data-out={s.leaving || undefined}>
                        <FocalIssueCard
                          target="issue-412-moved"
                          selected={s.selected}
                          compact={compact}
                        />
                      </div>
                    )}
                  </Slot>
                  <FillerIssueRow widths={[compact ? 76 : 138, compact ? 44 : 70]} />
                  <FillerIssueRow widths={[compact ? 64 : 108, compact ? 38 : 58]} />
                </div>
              </div>

              <div className="ghb-group ghb-group--quiet">
                <div className="ghb-group__head">
                  <Bar w={12} h={12} r={3} tone={2} />
                  <Bar w={compact ? 66 : 104} h={6} tone={2} />
                </div>
                <div className="ghb-group__list">
                  <FillerIssueRow widths={[compact ? 70 : 118, compact ? 40 : 64]} />
                </div>
              </div>
            </section>

            {/* Column 3: In review (wide only, peripheral context behind inspector & right crop) */}
            {!compact && (
              <section className="ghb-col ghb-col--peripheral" aria-label="In review">
                <div className="ghb-col__head">
                  <span className="ghb-col__dot ghb-col__dot--review" />
                  <Text className="ghb-col__name">In review</Text>
                  <span className="ghb-col__count">1</span>
                </div>

                <div className="ghb-group ghb-group--quiet">
                  <div className="ghb-group__head">
                    <Bar w={12} h={12} r={3} tone={2} />
                    <Bar w={118} h={6} tone={2} />
                  </div>
                  <div className="ghb-group__list">
                    <FillerIssueRow widths={[156, 82]} />
                    <FillerIssueRow widths={[134, 68]} />
                  </div>
                </div>

                <div className="ghb-group ghb-group--quiet">
                  <div className="ghb-group__head">
                    <Bar w={12} h={12} r={3} tone={2} />
                    <Bar w={102} h={6} tone={2} />
                  </div>
                  <div className="ghb-group__list">
                    <FillerIssueRow widths={[142, 74]} />
                  </div>
                </div>
              </section>
            )}
          </div>

          {/* Compact scrim behind slide-over inspector */}
          {compact && (
            <div className="ghb-scrim" data-open={s.inspectorOpen || undefined} aria-hidden />
          )}

          {/* Right Slide-Over Inspector Panel (Beat 3 & Poster Payoff) */}
          <aside
            className="ghb-inspector"
            data-open={s.inspectorOpen || undefined}
            aria-label="Issue inspector"
          >
            <div className="ghb-inspector__head">
              <span className="ghb-inspector__id">
                <Text className="ghb-inspector__repo">Utopiaspace / sales-module</Text>
                <Text className="ghb-inspector__num">#412</Text>
              </span>
              <span
                className="ghb-inspector__close"
                data-target="inspector-close"
                data-cursor="pointer"
                role="button"
                aria-label="Close inspector"
              >
                <X size={13} strokeWidth={1.9} aria-hidden />
              </span>
            </div>

            <div className="ghb-inspector__title">
              <Text wrap>Fix webhook retry backoff</Text>
            </div>

            <div className="ghb-inspector__sync">
              <Badge tone="accent" dot className="ghb-inspector__status">
                In progress
              </Badge>
              <Badge tone="success" className="ghb-inspector__mirror">
                Projects v2 + Label
              </Badge>
            </div>

            <Collapse open={s.inspectorOpen}>
              <div className="ghb-inspector__section">
                <div className="ghb-inspector__section-head">
                  <Text className="ghb-inspector__label">Sub-issues</Text>
                  <Text className="ghb-inspector__fraction">2 / 3</Text>
                </div>
                <div className="ghb-progress-track">
                  <div className="ghb-progress-fill" data-open={s.inspectorOpen || undefined} />
                </div>
                <div className="ghb-sub-list">
                  <Row
                    pad={6}
                    className="ghb-sub-row"
                    lead={<CheckCircle2 size={12} strokeWidth={2} className="ghb-sub-done" aria-hidden />}
                    title={<Text className="ghb-sub-text">Jitter cap for 429s</Text>}
                  />
                  <Row
                    pad={6}
                    className="ghb-sub-row"
                    lead={<CheckCircle2 size={12} strokeWidth={2} className="ghb-sub-done" aria-hidden />}
                    title={<Bar w={118} h={5} tone={2} />}
                  />
                  <Row
                    pad={6}
                    className="ghb-sub-row"
                    lead={<CircleDot size={12} strokeWidth={1.9} className="ghb-sub-open" aria-hidden />}
                    title={<Bar w={96} h={5} tone={2} />}
                  />
                </div>
              </div>

              <div className="ghb-inspector__section">
                <div className="ghb-inspector__section-head">
                  <Text className="ghb-inspector__label">Linked PR</Text>
                </div>
                <Row
                  pad={8}
                  className="ghb-pr-row"
                  lead={<GitPullRequest size={13} strokeWidth={1.9} className="ghb-pr-icon" aria-hidden />}
                  title={<Text className="ghb-pr-title">PR #418</Text>}
                  subtitle={<Bar w={106} h={5} tone={2} />}
                  meta={
                    <Badge tone="success" className="ghb-pr-badge">
                      Open
                    </Badge>
                  }
                />
              </div>
            </Collapse>
          </aside>

          {/* Quiet sync confirmation Toast */}
          <div className="ghb-toast-slot">
            <Toast
              show={s.toast}
              icon={<CheckCircle2 size={13} strokeWidth={2} className="ghb-toast-icon" aria-hidden />}
              className="ghb-toast"
            >
              {compact ? 'Synced: Projects v2 + Label' : 'Synced #412 to Projects v2 + status:in-progress'}
            </Toast>
          </div>
        </div>
      </Window>

      {/* Carried card layer riding 1:1 with the cursor during drag */}
      {s.carry && (
        <div
          className="ghb-carry"
          data-settle={s.carry.settle || undefined}
          style={{ left: s.carry.x, top: s.carry.y, width: s.carry.w }}
        >
          <FocalIssueCard inFlight compact={compact} />
        </div>
      )}

      {/* Measured rest anchors for the cursor (never hardcoded coordinates) */}
      <span className="ghb-rest" data-target="rest" aria-hidden />
      <span className="ghb-rest-inspect" data-target="rest-inspect" aria-hidden />
    </>
  )
}

export function GhBoardDemo() {
  return (
    <Stage<DemoState>
      width={960}
      height={492}
      compact={{ below: 680, width: 358, height: 420 }}
      theme="dark"
      accent="#3b82f6"
      initial={INITIAL}
      poster={POSTER}
      script={script}
      cursor={{ at: 'rest', style: 'real', ripple: false }}
      keys={{ wide: 'bottom-left', compact: 'bottom' }}
      className="ghb-demo"
    >
      {(s, _rect, layout) => <Scene s={s} layout={layout} />}
    </Stage>
  )
}

export default GhBoardDemo
