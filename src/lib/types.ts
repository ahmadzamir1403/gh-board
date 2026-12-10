export type SyncMode = 'projects_v2' | 'labels' | 'hybrid';

export type CardDisplayMode = 'grouped' | 'flat';

export type QuickView = 'board' | 'my_issues' | 'assigned' | 'mentions';

export type IssueState = 'OPEN' | 'CLOSED';

export type AuthMethod = 'gh_cli' | 'pat' | 'device_flow' | 'none';

export interface AuthState {
  authenticated: boolean;
  method: AuthMethod;
  username: string | null;
  avatarUrl: string | null;
  scopes: string[];
}

export interface DeviceCodePrompt {
  userCode: string;
  verificationUri: string;
  expiresIn: number;
  interval: number;
}

export interface Repository {
  id: string;
  owner: string;
  name: string;
  fullName: string;
  isHidden: boolean;
  openIssueCount: number;
  lastSyncedAt: string | null;
}

export interface ProjectV2Summary {
  id: string;
  owner: string;
  number: number;
  title: string;
  statusFieldId: string;
  isActive: boolean;
}

export interface BoardColumn {
  id: string;
  boardId: string;
  name: string;
  position: number;
  projectOptionId: string | null;
  mappedLabel: string | null;
}

export interface IssueLabel {
  name: string;
  color: string;
  description?: string | null;
}

export interface UserRef {
  login: string;
  avatarUrl?: string | null;
}

export interface LinkedPr {
  number: number;
  title: string;
  state: 'OPEN' | 'MERGED' | 'CLOSED' | 'DRAFT';
  htmlUrl: string;
}

export interface SubIssueRef {
  id: string;
  number: number;
  title: string;
  state: IssueState;
  htmlUrl?: string | null;
}

export interface Issue {
  id: string;
  repoId: string;
  repoFullName: string;
  number: number;
  title: string;
  body: string;
  state: IssueState;
  columnId: string | null;
  projectItemId: string | null;
  parentIssueId: string | null;
  authorLogin: string | null;
  assignees: UserRef[];
  labels: IssueLabel[];
  linkedPrs: LinkedPr[];
  subIssues: SubIssueRef[];
  htmlUrl: string;
  createdAt: string;
  updatedAt: string;
  isPinned: boolean;
  isHidden?: boolean;
  commentsCount?: number;
  newCommentsCount?: number;
  hasNewComments?: boolean;
}

export interface IssueComment {
  id: string;
  authorLogin: string;
  authorAvatarUrl?: string | null;
  body: string;
  createdAt: string;
  updatedAt: string;
}

export interface IssueDetail {
  issue: Issue;
  comments: IssueComment[];
}

export interface BoardFilter {
  search: string;
  quickView: QuickView;
  repoIds: string[];
  labels: string[];
  assignee: string | null;
  unassigned?: boolean;
  showHiddenRepos: boolean;
  includeClosed?: boolean;
}

export interface ViewCounts {
  board: number;
  myIssues: number;
  assigned: number;
  mentions: number;
}

export interface FilterPreset {
  id: string;
  name: string;
  filter: Pick<BoardFilter, 'labels' | 'assignee' | 'unassigned' | 'repoIds' | 'search'>;
}

export interface SyncStatusEvent {
  state: 'idle' | 'syncing' | 'error';
  message: string | null;
  lastSyncedAt: string | null;
  rateLimitRemaining: number | null;
  rateLimitTotal: number | null;
}

export interface SyncConfig {
  mode: SyncMode;
  activeProjectId: string | null;
  pollIntervalSecs: number;
  trackedRepoIds: string[];
}

export interface SyncReport {
  reposSynced: number;
  issuesUpdated: number;
  outboxProcessed: number;
  rateLimitRemaining: number | null;
  syncedAt: string;
}

export interface BoardSnapshot {
  columns: BoardColumn[];
  issues: Issue[];
  repositories: Repository[];
  projects: ProjectV2Summary[];
  pinnedIssueIds: string[];
  hiddenIssueCount?: number;
  syncConfig: SyncConfig;
  syncStatus: SyncStatusEvent;
  currentUser: string | null;
  viewCounts: ViewCounts;
}

export interface CreateIssueInput {
  repoId: string;
  title: string;
  body: string;
  columnId: string | null;
  labels: string[];
  assignees: string[];
}

export interface IssuePatch {
  title?: string;
  body?: string;
  state?: IssueState;
  columnId?: string | null;
  labels?: string[];
  assignees?: string[];
}

export interface OutboxFailedEvent {
  outboxId: number;
  actionType: string;
  error: string;
  rolledBack: boolean;
}

export interface OutboxCompletedEvent {
  outboxId: number;
  actionType: string;
  issueId: string | null;
  issueNumber: number | null;
  repoFullName: string | null;
  summary: string;
}

export interface DropPasteResult {
  pasted: boolean;
  reason: string | null;
}

export interface ExternalDragStateEvent {
  issueId: string;
  issueNumber: number;
  outside: boolean;
  overValidTarget: boolean;
}

export interface ExternalDragCompletedEvent {
  issueId: string;
  issueNumber: number;
  repoFullName: string;
  url: string;
  pasted: boolean;
  reason: string | null;
}

export interface ToastItem {
  id: string;
  kind: 'info' | 'success' | 'warning' | 'error';
  title: string;
  message?: string;
  retryLabel?: string;
  onRetry?: () => void;
  durationMs?: number;
}
