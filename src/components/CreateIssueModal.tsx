import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type ClipboardEvent,
  type DragEvent,
  type FormEvent,
} from 'react';
import { ImagePlus, Loader2, Plus, X } from 'lucide-react';
import { fileToImageUpload } from '../lib/markdown';
import { uploadIssueImage } from '../lib/tauri';
import { extractErrorMessage, useBoardStore } from '../store/boardStore';
import { MarkdownContent } from './MarkdownContent';

function extractFirstImageFile(files: FileList | null | undefined): File | null {
  if (!files || files.length === 0) return null;
  for (let i = 0; i < files.length; i += 1) {
    const file = files[i];
    if (
      file.type.startsWith('image/') ||
      /\.(png|jpe?g|webp|gif)$/i.test(file.name)
    ) {
      return file;
    }
  }
  return null;
}

function insertAtCursor(
  textarea: HTMLTextAreaElement | null,
  currentValue: string,
  snippet: string,
): string {
  if (!textarea) {
    return currentValue ? `${currentValue}${snippet}` : snippet.trimStart();
  }
  const start = textarea.selectionStart ?? currentValue.length;
  const end = textarea.selectionEnd ?? currentValue.length;
  return `${currentValue.slice(0, start)}${snippet}${currentValue.slice(end)}`;
}

export function CreateIssueModal() {
  const isOpen = useBoardStore((s) => s.isCreateModalOpen);
  const defaultColumnId = useBoardStore((s) => s.createModalDefaultColumnId);
  const snapshot = useBoardStore((s) => s.snapshot);
  const filter = useBoardStore((s) => s.filter);
  const closeCreateModal = useBoardStore((s) => s.closeCreateModal);
  const createIssue = useBoardStore((s) => s.createIssue);
  const pushToast = useBoardStore((s) => s.pushToast);

  const sortedColumns = useMemo(
    () => [...snapshot.columns].sort((a, b) => a.position - b.position),
    [snapshot.columns],
  );

  const availableRepos = useMemo(() => {
    const visible = snapshot.repositories.filter((r) => !r.isHidden);
    return visible.length > 0 ? visible : snapshot.repositories;
  }, [snapshot.repositories]);

  const knownLabels = useMemo(() => {
    const names = new Set<string>();
    for (const issue of snapshot.issues) {
      for (const lbl of issue.labels) {
        if (!lbl.name.startsWith('status:')) names.add(lbl.name);
      }
    }
    return Array.from(names).sort();
  }, [snapshot.issues]);

  const knownUsers = useMemo(() => {
    const logins = new Set<string>();
    if (snapshot.currentUser) logins.add(snapshot.currentUser);
    for (const issue of snapshot.issues) {
      if (issue.authorLogin) logins.add(issue.authorLogin);
      for (const user of issue.assignees) {
        logins.add(user.login);
      }
    }
    return Array.from(logins).sort();
  }, [snapshot.issues, snapshot.currentUser]);

  const [repoId, setRepoId] = useState('');
  const [columnId, setColumnId] = useState('');
  const [title, setTitle] = useState('');
  const [body, setBody] = useState('');
  const [bodyTab, setBodyTab] = useState<'write' | 'preview'>('write');
  const [labels, setLabels] = useState<string[]>([]);
  const [labelInput, setLabelInput] = useState('');
  const [assignees, setAssignees] = useState<string[]>([]);
  const [assigneeInput, setAssigneeInput] = useState('');
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [isUploadingImage, setIsUploadingImage] = useState(false);
  const [isDraggingImage, setIsDraggingImage] = useState(false);
  const bodyTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const bodyFileInputRef = useRef<HTMLInputElement | null>(null);
  const wasOpenRef = useRef(false);

  // Reset form fields only on closed -> open transition so background GitHub syncs
  // (which refresh `snapshot` and recreate `availableRepos` / `sortedColumns`) do not
  // wipe an in-progress issue draft.
  useEffect(() => {
    if (!isOpen) {
      wasOpenRef.current = false;
      return;
    }
    if (wasOpenRef.current) return;
    wasOpenRef.current = true;

    const preferredRepo =
      (filter.repoIds.length === 1 &&
        availableRepos.find((r) => r.id === filter.repoIds[0])?.id) ||
      availableRepos[0]?.id ||
      '';
    const preferredCol = defaultColumnId ?? sortedColumns[0]?.id ?? '';

    setRepoId(preferredRepo);
    setColumnId(preferredCol);
    setTitle('');
    setBody('');
    setBodyTab('write');
    setLabels([]);
    setLabelInput('');
    setAssignees(snapshot.currentUser ? [snapshot.currentUser] : []);
    setAssigneeInput('');
    setIsSubmitting(false);
  }, [isOpen, defaultColumnId, availableRepos, sortedColumns, filter.repoIds, snapshot.currentUser]);

  // If repositories or columns finish loading after the modal opened while still unset,
  // populate defaults without clearing any fields the user has already entered.
  useEffect(() => {
    if (!isOpen) return;
    if (!repoId && availableRepos.length > 0) {
      const preferredRepo =
        (filter.repoIds.length === 1 &&
          availableRepos.find((r) => r.id === filter.repoIds[0])?.id) ||
        availableRepos[0]?.id ||
        '';
      if (preferredRepo) setRepoId(preferredRepo);
    }
    if (!columnId && sortedColumns.length > 0) {
      const preferredCol = defaultColumnId ?? sortedColumns[0]?.id ?? '';
      if (preferredCol) setColumnId(preferredCol);
    }
  }, [isOpen, repoId, columnId, defaultColumnId, availableRepos, sortedColumns, filter.repoIds]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeCreateModal();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, closeCreateModal]);

  if (!isOpen) return null;

  const addLabel = (raw: string) => {
    const value = raw.trim();
    if (!value) return;
    if (!labels.some((l) => l.toLowerCase() === value.toLowerCase())) {
      setLabels((prev) => [...prev, value]);
    }
    setLabelInput('');
  };

  const addAssignee = (raw: string) => {
    const login = raw.replace(/^@/, '').trim();
    if (!login) return;
    if (!assignees.some((a) => a.toLowerCase() === login.toLowerCase())) {
      setAssignees((prev) => [...prev, login]);
    }
    setAssigneeInput('');
  };

  const handleUploadImage = async (file: File | null) => {
    if (!file || isUploadingImage) return;
    const targetRepo = availableRepos.find((r) => r.id === repoId);
    if (!targetRepo) {
      pushToast({
        kind: 'error',
        title: 'Select a repository first',
        message: 'Choose a repository before attaching an image.',
      });
      return;
    }

    setIsUploadingImage(true);
    try {
      const prepared = await fileToImageUpload(file);
      const url = await uploadIssueImage(
        targetRepo.fullName,
        prepared.filename,
        prepared.dataBase64,
      );
      const snippet = `\n![${prepared.filename}](${url})\n`;
      setBody((prev) => insertAtCursor(bodyTextareaRef.current, prev, snippet));
    } catch (err) {
      pushToast({
        kind: 'error',
        title: 'Image upload failed',
        message: extractErrorMessage(err, 'Unable to upload image to GitHub'),
      });
    } finally {
      setIsUploadingImage(false);
    }
  };

  const handleBodyPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const file = extractFirstImageFile(event.clipboardData?.files);
    if (!file) return;
    event.preventDefault();
    void handleUploadImage(file);
  };

  const handleBodyDrop = (event: DragEvent<HTMLTextAreaElement>) => {
    setIsDraggingImage(false);
    const file = extractFirstImageFile(event.dataTransfer?.files);
    if (!file) return;
    event.preventDefault();
    void handleUploadImage(file);
  };

  const handleFilePick = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0] ?? null;
    event.target.value = '';
    void handleUploadImage(file);
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const trimmedTitle = title.trim();
    if (!trimmedTitle || !repoId || isSubmitting) return;

    const finalLabels = labelInput.trim()
      ? Array.from(new Set([...labels, labelInput.trim()]))
      : labels;
    const cleanedAssignee = assigneeInput.replace(/^@/, '').trim();
    const finalAssignees = cleanedAssignee
      ? Array.from(new Set([...assignees, cleanedAssignee]))
      : assignees;

    setIsSubmitting(true);
    await createIssue({
      repoId,
      columnId: columnId || null,
      title: trimmedTitle,
      body,
      labels: finalLabels,
      assignees: finalAssignees,
    });
    setIsSubmitting(false);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="create-issue-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-3 sm:p-4"
      onClick={closeCreateModal}
    >
      <div
        className="workspace-glass flex max-h-[88vh] w-full max-w-[min(600px,calc(100vw-24px))] flex-col overflow-hidden rounded-lg border border-[var(--border-default)] bg-[var(--bg-sidebar)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <header className="flex shrink-0 items-center justify-between border-b border-[var(--border-subtle)] px-5 py-3.5">
          <h2
            id="create-issue-title"
            className="text-[15px] font-semibold tracking-[-0.015em] text-[var(--text-primary)]"
          >
            Create issue
          </h2>
          <button
            type="button"
            onClick={closeCreateModal}
            aria-label="Close create issue dialog"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        <form onSubmit={(e) => void handleSubmit(e)} className="flex min-h-0 flex-1 flex-col">
          <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4 text-[13px]">
            {/* Repository and Status Column */}
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label htmlFor="create-issue-repo" className="block font-medium text-[var(--text-secondary)]">
                  Repository
                </label>
                <select
                  id="create-issue-repo"
                  value={repoId}
                  onChange={(e) => setRepoId(e.target.value)}
                  required
                  className="h-9 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                >
                  {availableRepos.map((repo) => (
                    <option
                      key={repo.id}
                      value={repo.id}
                      className="bg-[#13171e] text-[#eef2f7]"
                    >
                      {repo.fullName}
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1.5">
                <label htmlFor="create-issue-column" className="block font-medium text-[var(--text-secondary)]">
                  Status column
                </label>
                <select
                  id="create-issue-column"
                  value={columnId}
                  onChange={(e) => setColumnId(e.target.value)}
                  className="h-9 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] hover:border-[var(--border-strong)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                >
                  {sortedColumns.map((col) => (
                    <option
                      key={col.id}
                      value={col.id}
                      className="bg-[#13171e] text-[#eef2f7]"
                    >
                      {col.name}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            {/* Title */}
            <div className="space-y-1.5">
              <label htmlFor="create-issue-title-input" className="block font-medium text-[var(--text-secondary)]">
                Title
              </label>
              <input
                id="create-issue-title-input"
                type="text"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                required
                autoFocus
                placeholder="Summarize the issue or task..."
                className="h-9 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
              />
            </div>

            {/* Markdown Body */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <label htmlFor="create-issue-body" className="font-medium text-[var(--text-secondary)]">
                  Description
                </label>
                <div
                  role="radiogroup"
                  aria-label="Description editor mode"
                  className="inline-flex h-7 items-center rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] p-0.5"
                >
                  <button
                    type="button"
                    role="radio"
                    aria-checked={bodyTab === 'write'}
                    onClick={() => setBodyTab('write')}
                    className={[
                      'h-full rounded px-2 text-[13px] ui-transition-colors',
                      bodyTab === 'write'
                        ? 'bg-[var(--bg-surface-active)] font-medium text-[var(--text-primary)]'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]',
                    ].join(' ')}
                  >
                    Write
                  </button>
                  <button
                    type="button"
                    role="radio"
                    aria-checked={bodyTab === 'preview'}
                    onClick={() => setBodyTab('preview')}
                    className={[
                      'h-full rounded px-2 text-[13px] ui-transition-colors',
                      bodyTab === 'preview'
                        ? 'bg-[var(--bg-surface-active)] font-medium text-[var(--text-primary)]'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]',
                    ].join(' ')}
                  >
                    Preview
                  </button>
                </div>
              </div>

              {bodyTab === 'write' ? (
                <div className="space-y-2">
                  <input
                    ref={bodyFileInputRef}
                    type="file"
                    accept="image/png,image/jpeg,image/webp,image/gif"
                    onChange={handleFilePick}
                    className="hidden"
                    aria-label="Attach image to new issue"
                  />
                  <textarea
                    ref={bodyTextareaRef}
                    id="create-issue-body"
                    value={body}
                    onChange={(e) => setBody(e.target.value)}
                    onPaste={handleBodyPaste}
                    onDragOver={(e) => {
                      e.preventDefault();
                      setIsDraggingImage(true);
                    }}
                    onDragLeave={() => setIsDraggingImage(false)}
                    onDrop={handleBodyDrop}
                    rows={6}
                    placeholder="Add context, checklist, or paste / drop an image..."
                    className={[
                      'w-full resize-y rounded-md border bg-[var(--bg-surface)] p-2.5 font-mono text-[13px] leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors',
                      isDraggingImage
                        ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                        : 'border-[var(--border-default)]',
                    ].join(' ')}
                  />
                  <div className="flex items-center justify-between gap-2">
                    <button
                      type="button"
                      onClick={() => bodyFileInputRef.current?.click()}
                      disabled={isUploadingImage || !repoId}
                      className="inline-flex h-7 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50 ui-transition-colors"
                    >
                      {isUploadingImage ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-hover)]" />
                      ) : (
                        <ImagePlus className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                      )}
                      <span>{isUploadingImage ? 'Uploading...' : 'Attach image'}</span>
                    </button>
                    <span className="text-[13px] text-[var(--text-muted)]">
                      Paste or drop PNG, JPG, WebP, GIF
                    </span>
                  </div>
                </div>
              ) : (
                <div className="min-h-[144px] rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] p-3">
                  {body.trim() ? (
                    <MarkdownContent content={body} />
                  ) : (
                    <p className="text-[13px] text-[var(--text-muted)]">Nothing to preview yet.</p>
                  )}
                </div>
              )}
            </div>

            {/* Labels and Assignees */}
            <div className="grid grid-cols-1 gap-4 border-t border-[var(--border-subtle)] pt-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label htmlFor="create-issue-label" className="block font-medium text-[var(--text-secondary)]">
                  Labels
                </label>
                <div className="flex items-center gap-1.5">
                  <input
                    id="create-issue-label"
                    list="create-modal-labels"
                    type="text"
                    value={labelInput}
                    onChange={(e) => setLabelInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        addLabel(labelInput);
                      }
                    }}
                    placeholder="Add label..."
                    className="h-8 min-w-0 flex-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                  />
                  <datalist id="create-modal-labels">
                    {knownLabels.map((lbl) => (
                      <option key={lbl} value={lbl} />
                    ))}
                  </datalist>
                  <button
                    type="button"
                    onClick={() => addLabel(labelInput)}
                    aria-label="Add label"
                    className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
                  >
                    <Plus className="h-3.5 w-3.5" />
                  </button>
                </div>
                {labels.length > 0 && (
                  <div className="flex flex-wrap gap-1.5 pt-1">
                    {labels.map((lbl) => (
                      <span
                        key={lbl}
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2 py-0.5 text-[13px] text-[var(--text-primary)]"
                      >
                        <span>{lbl}</span>
                        <button
                          type="button"
                          onClick={() => setLabels((prev) => prev.filter((item) => item !== lbl))}
                          aria-label={`Remove label ${lbl}`}
                          className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                        >
                          <X className="h-3 w-3" />
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </div>

              <div className="space-y-1.5">
                <label htmlFor="create-issue-assignee" className="block font-medium text-[var(--text-secondary)]">
                  Assignees
                </label>
                <div className="flex items-center gap-1.5">
                  <input
                    id="create-issue-assignee"
                    list="create-modal-assignees"
                    type="text"
                    value={assigneeInput}
                    onChange={(e) => setAssigneeInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        addAssignee(assigneeInput);
                      }
                    }}
                    placeholder="Add @username..."
                    className="h-8 min-w-0 flex-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:outline-none ui-transition-colors"
                  />
                  <datalist id="create-modal-assignees">
                    {knownUsers.map((login) => (
                      <option key={login} value={login} />
                    ))}
                  </datalist>
                  <button
                    type="button"
                    onClick={() => addAssignee(assigneeInput)}
                    aria-label="Add assignee"
                    className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
                  >
                    <Plus className="h-3.5 w-3.5" />
                  </button>
                </div>
                {assignees.length > 0 && (
                  <div className="flex flex-wrap gap-1.5 pt-1">
                    {assignees.map((login) => (
                      <span
                        key={login}
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-2 py-0.5 text-[13px] text-[var(--text-primary)]"
                      >
                        <span>@{login}</span>
                        <button
                          type="button"
                          onClick={() =>
                            setAssignees((prev) => prev.filter((item) => item !== login))
                          }
                          aria-label={`Remove assignee ${login}`}
                          className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                        >
                          <X className="h-3 w-3" />
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </div>

          <footer className="flex shrink-0 items-center justify-end gap-2 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-5 py-3">
            <button
              type="button"
              onClick={closeCreateModal}
              className="inline-flex h-8 items-center rounded-md px-3 text-[13px] text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--text-primary)] ui-transition-colors"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={!title.trim() || !repoId || isSubmitting}
              className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 text-[13px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50 ui-transition-colors"
            >
              {isSubmitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>Create issue</span>
            </button>
          </footer>
        </form>
      </div>
    </div>
  );
}
