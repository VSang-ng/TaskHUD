import {
  ArrowLeft,
  Check,
  Copy,
  FileText,
  ListChecks,
  Plus,
  RotateCcw,
  Trash2,
  X,
  Zap,
} from 'lucide-react';
import {
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useDebouncedTaskDetailsSave } from '../../hooks/useDebouncedTaskDetailsSave';
import { useEscapeLayer } from '../../hooks/useEscapeLayer';
import { HUD_LIMITS, HUD_TIMINGS } from '../../lib/constants';
import type {
  ProjectSummaryDto,
  TaskDto,
  TaskUpdateDetailsInput,
} from '../../types/hud';
import { IconButton } from '../ui/IconButton';
import { Kbd } from '../ui/Kbd';
import { ProjectDot } from '../ui/ProjectDot';

export interface TaskDetailViewProps {
  task: TaskDto;
  project?: ProjectSummaryDto | null;
  isNextAction: boolean;
  ghostMode?: boolean;
  subtasks?: TaskDto[];
  onBack: () => void;
  onUpdateDetails: (
    input: TaskUpdateDetailsInput,
  ) => Promise<TaskDto | null> | void;
  onToggleDone: (taskId: string, isDone: boolean) => void;
  onPinAsNext: (taskId: string) => void;
  onDelete: (taskId: string) => void;
  onCreateSubtask?: (
    parentTaskId: string,
    title: string,
  ) => Promise<TaskDto | null> | void;
  onToggleSubtaskDone?: (subtaskId: string, isDone: boolean) => void;
  onDeleteSubtask?: (subtaskId: string) => void;
  undoToastSlot?: ReactNode;
}

const DESCRIPTION_COUNTER_THRESHOLD = 3200;
const TITLE_COUNTER_THRESHOLD = 200;
const DELETE_CONFIRM_RESET_MS = 3500;

async function copyTextToClipboard(text: string): Promise<boolean> {
  if (
    navigator.clipboard &&
    typeof navigator.clipboard.writeText === 'function'
  ) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fallback below for restricted WebView focus states
    }
  }

  try {
    const textarea = document.createElement('textarea');
    textarea.value = text;
    textarea.setAttribute('readonly', '');
    textarea.style.position = 'fixed';
    textarea.style.opacity = '0';
    textarea.style.pointerEvents = 'none';
    document.body.appendChild(textarea);
    textarea.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

function formatDateTime(timestampMs: number): string {
  if (!Number.isFinite(timestampMs) || timestampMs <= 0) {
    return '--';
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) {
    return '--';
  }
  return date.toLocaleString('en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

function formatUpdatedTime(createdAtMs: number, updatedAtMs: number): string {
  if (!Number.isFinite(updatedAtMs) || updatedAtMs <= 0) {
    return '--';
  }
  const updated = new Date(updatedAtMs);
  if (Number.isNaN(updated.getTime())) {
    return '--';
  }

  const created = new Date(createdAtMs);
  const sameDay =
    !Number.isNaN(created.getTime()) &&
    created.getFullYear() === updated.getFullYear() &&
    created.getMonth() === updated.getMonth() &&
    created.getDate() === updated.getDate();

  if (sameDay) {
    return updated.toLocaleTimeString('en-US', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });
  }

  return formatDateTime(updatedAtMs);
}

export function TaskDetailView({
  task,
  project = null,
  isNextAction,
  ghostMode = false,
  subtasks = [],
  onBack,
  onUpdateDetails,
  onToggleDone,
  onPinAsNext,
  onDelete,
  onCreateSubtask,
  onToggleSubtaskDone,
  onDeleteSubtask,
  undoToastSlot,
}: TaskDetailViewProps) {
  const {
    title,
    description,
    titleEmptyError,
    saveStatus,
    onTitleChange,
    onDescriptionChange,
    onTitleBlur,
    flush,
  } = useDebouncedTaskDetailsSave({
    taskId: task.id,
    initialTitle: task.title,
    initialDescription: task.description,
    onSave: onUpdateDetails,
    delayMs: HUD_TIMINGS.CONTEXT_DEBOUNCE_MS,
  });

  const [copied, setCopied] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [subtaskDraft, setSubtaskDraft] = useState('');
  const [addingSubtask, setAddingSubtask] = useState(false);

  const titleTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const descTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const subtaskInputRef = useRef<HTMLInputElement | null>(null);
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const deleteTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const isRootTask = !task.parentTaskId;
  const showSubtasksSection =
    isRootTask && (subtasks.length > 0 || Boolean(onCreateSubtask));

  const sortedSubtasks = useMemo(() => {
    return [...subtasks].sort((a, b) => {
      if (a.isDone !== b.isDone) {
        return a.isDone ? 1 : -1;
      }
      if (a.sortOrder !== b.sortOrder) {
        return a.sortOrder - b.sortOrder;
      }
      return a.createdAt - b.createdAt;
    });
  }, [subtasks]);

  const completedSubtaskCount = useMemo(
    () => subtasks.filter((item) => item.isDone).length,
    [subtasks],
  );

  const hasUndoToast = Boolean(undoToastSlot);

  // Clean up timers on unmount.
  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        clearTimeout(copyTimerRef.current);
      }
      if (deleteTimerRef.current !== null) {
        clearTimeout(deleteTimerRef.current);
      }
    };
  }, []);

  // Reset transient feedback when switching to a different task.
  useEffect(() => {
    setCopied(false);
    setConfirmDelete(false);
    setSubtaskDraft('');
    setAddingSubtask(false);
    if (copyTimerRef.current !== null) {
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    if (deleteTimerRef.current !== null) {
      clearTimeout(deleteTimerRef.current);
      deleteTimerRef.current = null;
    }
  }, [task.id]);

  // Auto-size title textarea comfortably across 2–4 lines without horizontal truncation.
  useLayoutEffect(() => {
    const el = titleTextareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    const nextHeight = Math.min(112, Math.max(44, el.scrollHeight));
    el.style.height = `${nextHeight}px`;
  }, [title]);

  // Auto-size description textarea within 140px..260px bounds.
  useLayoutEffect(() => {
    const el = descTextareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    const nextHeight = Math.min(260, Math.max(140, el.scrollHeight));
    el.style.height = `${nextHeight}px`;
  }, [description]);

  const handleBack = useCallback(() => {
    flush();
    onBack();
  }, [flush, onBack]);

  // Close detail view on Esc (flushing any pending edits first).
  useEscapeLayer(true, () => {
    if (confirmDelete) {
      setConfirmDelete(false);
      return;
    }
    handleBack();
  });

  const handleTitleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      onTitleBlur();
      descTextareaRef.current?.focus();
    }
  };

  const handleToggleDoneClick = () => {
    flush();
    onToggleDone(task.id, !task.isDone);
  };

  const handlePinClick = () => {
    flush();
    onPinAsNext(task.id);
  };

  const handleSubtaskSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!onCreateSubtask || addingSubtask || !isRootTask) {
      return;
    }
    const trimmed = subtaskDraft.trim().slice(0, HUD_LIMITS.TASK_TITLE_MAX);
    if (!trimmed) {
      return;
    }
    setAddingSubtask(true);
    try {
      const result = await onCreateSubtask(task.id, trimmed);
      if (result !== null) {
        setSubtaskDraft('');
        subtaskInputRef.current?.focus();
      }
    } finally {
      setAddingSubtask(false);
    }
  };

  const handleDeleteArm = () => {
    setConfirmDelete(true);
    if (deleteTimerRef.current !== null) {
      clearTimeout(deleteTimerRef.current);
    }
    deleteTimerRef.current = setTimeout(() => {
      setConfirmDelete(false);
      deleteTimerRef.current = null;
    }, DELETE_CONFIRM_RESET_MS);
  };

  const handleDeleteCancel = () => {
    setConfirmDelete(false);
    if (deleteTimerRef.current !== null) {
      clearTimeout(deleteTimerRef.current);
      deleteTimerRef.current = null;
    }
  };

  const handleDeleteConfirm = () => {
    if (deleteTimerRef.current !== null) {
      clearTimeout(deleteTimerRef.current);
      deleteTimerRef.current = null;
    }
    onDelete(task.id);
  };

  const canCopyDescription = description.trim().length > 0;

  const handleCopyDescription = useCallback(async () => {
    if (!canCopyDescription) return;
    const ok = await copyTextToClipboard(description);
    if (!ok) return;

    setCopied(true);
    if (copyTimerRef.current !== null) {
      clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = setTimeout(() => {
      setCopied(false);
      copyTimerRef.current = null;
    }, HUD_TIMINGS.COPY_FEEDBACK_MS);
  }, [canCopyDescription, description]);

  const badge = task.isDone
    ? {
        label: 'Completed',
        className:
          'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]',
      }
    : task.isPinnedNext
      ? {
          label: 'Pinned Next',
          className:
            'border-[rgba(245,158,11,0.32)] bg-[var(--amber-dim)] text-[#fbbf24]',
        }
      : isNextAction
        ? {
            label: 'Auto · Top #1',
            className:
              'border-[rgba(245,158,11,0.28)] bg-[var(--amber-dim)] text-[#fbbf24]',
          }
        : {
            label: 'Up Next',
            className:
              'border-[rgba(255,255,255,0.10)] bg-[rgba(255,255,255,0.05)] text-[var(--text-secondary)]',
          };

  const statusLabel =
    saveStatus === 'saving'
      ? 'Saving...'
      : saveStatus === 'error'
        ? 'Save error'
        : 'Auto-saved';

  const statusColorClass =
    saveStatus === 'error'
      ? 'text-[var(--danger)]'
      : saveStatus === 'saved'
        ? 'text-[#6ee7b7]'
        : 'text-[var(--text-muted)]';

  const showTitleCounter = title.length >= TITLE_COUNTER_THRESHOLD;
  const showDescCounter = description.length > DESCRIPTION_COUNTER_THRESHOLD;
  const createdLabel = formatDateTime(task.createdAt);
  const updatedLabel = formatUpdatedTime(task.createdAt, task.updatedAt);

  return (
    <div className="flex w-[400px] flex-col">
      <div
        role="region"
        aria-label="Task details"
        className={`hud-shell flex w-[400px] flex-col ${
          ghostMode ? 'hud-shell-ghost border-dashed border-amber-400/55' : ''
        } ${hasUndoToast ? 'max-h-[534px]' : 'max-h-[580px]'}`}
      >
        {/* Top Bar */}
        <header className="flex h-9 shrink-0 items-center justify-between gap-2 border-b border-[var(--hud-border-subtle)] bg-[rgba(255,255,255,0.015)] px-2.5">
          <button
            type="button"
            onClick={handleBack}
            title="Back to task list (Esc)"
            aria-label="Back to task list"
            className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border border-transparent px-1.5 py-1 text-[11.5px] font-medium text-[var(--text-secondary)] transition-colors hover:border-[rgba(255,255,255,0.08)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
          >
            <ArrowLeft className="h-3.5 w-3.5" strokeWidth={2} aria-hidden="true" />
            <span>Back</span>
          </button>

          <div
            data-tauri-drag-region
            className="flex h-full min-w-0 flex-1 cursor-grab items-center justify-center active:cursor-grabbing"
          >
            <span
              className={`pointer-events-none inline-flex items-center gap-1 rounded-[4px] border px-1.5 py-[1px] font-mono text-[9.5px] font-medium ${badge.className}`}
            >
              {!task.isDone && (task.isPinnedNext || isNextAction) ? (
                <Zap
                  className="h-[9px] w-[9px] fill-current"
                  aria-hidden="true"
                />
              ) : null}
              <span>{badge.label}</span>
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            {confirmDelete ? (
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={handleDeleteConfirm}
                  aria-label="Confirm delete task"
                  className="inline-flex h-6 cursor-pointer items-center rounded-[5px] border border-[rgba(252,165,165,0.38)] bg-[rgba(239,68,68,0.18)] px-2 text-[10.5px] font-semibold text-[#fecaca] transition-colors hover:bg-[rgba(239,68,68,0.28)]"
                >
                  Delete
                </button>
                <IconButton
                  size="sm"
                  label="Cancel delete"
                  onClick={handleDeleteCancel}
                >
                  <X className="h-3 w-3" strokeWidth={2} />
                </IconButton>
              </div>
            ) : (
              <>
                <IconButton
                  size="sm"
                  variant={task.isDone ? 'subtle' : 'amber'}
                  label={task.isDone ? 'Restore task' : 'Mark complete'}
                  onClick={handleToggleDoneClick}
                >
                  {task.isDone ? (
                    <RotateCcw className="h-3 w-3" strokeWidth={2} />
                  ) : (
                    <Check className="h-3.5 w-3.5" strokeWidth={2.4} />
                  )}
                </IconButton>

                {!task.isDone && !task.isPinnedNext && isRootTask ? (
                  <IconButton
                    size="sm"
                    variant="subtle"
                    label="Pin as Next Action"
                    onClick={handlePinClick}
                  >
                    <Zap className="h-3 w-3" strokeWidth={2} />
                  </IconButton>
                ) : null}

                <IconButton
                  size="sm"
                  variant="danger"
                  label="Delete task"
                  onClick={handleDeleteArm}
                >
                  <Trash2 className="h-3 w-3" strokeWidth={1.9} />
                </IconButton>
              </>
            )}
          </div>
        </header>

        {/* Scrollable Content */}
        <div className="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto px-3 py-2.5">
          {project ? (
            <div className="flex items-center gap-1.5 px-[1px] text-[10.5px] text-[var(--text-muted)]">
              <ProjectDot color={project.color} size="sm" />
              <span className="min-w-0 truncate font-medium text-[var(--text-secondary)]">
                {project.name}
              </span>
            </div>
          ) : null}

          {/* Full Editable Task Title */}
          <div className="flex flex-col gap-1">
            <textarea
              ref={titleTextareaRef}
              rows={2}
              value={title}
              maxLength={HUD_LIMITS.TASK_TITLE_MAX}
              onChange={(e) =>
                onTitleChange(e.target.value.replace(/\r?\n/g, ' '))
              }
              onBlur={onTitleBlur}
              onKeyDown={handleTitleKeyDown}
              placeholder="Task title..."
              aria-label="Task title"
              className={`w-full resize-none overflow-y-auto rounded-[7px] border bg-[var(--surface-elevated)] px-2.5 py-2 text-[13.5px] font-semibold leading-[1.38] outline-none transition-colors placeholder:text-[var(--text-muted)] ${
                titleEmptyError
                  ? 'border-[rgba(252,165,165,0.45)] text-[var(--text-primary)]'
                  : task.isDone
                    ? 'border-[var(--hud-border-subtle)] text-[var(--text-secondary)] line-through focus:border-[var(--hud-border-strong)] focus:no-underline focus:text-[var(--text-primary)]'
                    : isNextAction
                      ? 'border-[var(--amber-border)] text-[var(--text-primary)] focus:border-[var(--amber)]'
                      : 'border-[var(--hud-border-subtle)] text-[var(--text-primary)] focus:border-[var(--hud-border-strong)]'
              }`}
            />

            {titleEmptyError || showTitleCounter ? (
              <div className="flex items-center justify-between px-[2px] font-mono text-[9.5px]">
                <span className="text-[var(--danger)]">
                  {titleEmptyError ? 'Title cannot be empty' : ''}
                </span>
                {showTitleCounter ? (
                  <span
                    className={`hud-tabular ${
                      title.length >= HUD_LIMITS.TASK_TITLE_MAX
                        ? 'text-[var(--amber)]'
                        : 'text-[var(--text-muted)]'
                    }`}
                  >
                    {title.length}/{HUD_LIMITS.TASK_TITLE_MAX}
                  </span>
                ) : null}
              </div>
            ) : null}
          </div>

          {/* Task Details / Description */}
          <div className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between px-[2px]">
              <span className="inline-flex items-center gap-1 text-[10px] font-bold uppercase tracking-[0.07em] text-[var(--text-muted)]">
                <FileText className="h-[11px] w-[11px]" aria-hidden="true" />
                <span>Details</span>
              </span>

              <div className="flex items-center gap-2">
                <span className={`font-mono text-[9.5px] ${statusColorClass}`}>
                  {statusLabel}
                </span>

                <button
                  type="button"
                  onClick={() => {
                    void handleCopyDescription();
                  }}
                  disabled={!canCopyDescription}
                  title={
                    canCopyDescription
                      ? 'Copy description to clipboard'
                      : 'No description to copy'
                  }
                  aria-label={
                    copied ? 'Copied description' : 'Copy description'
                  }
                  className={`inline-flex items-center gap-1 rounded-[4px] border px-1.5 py-[2px] font-mono text-[9.5px] transition-colors ${
                    copied
                      ? 'cursor-pointer border-[rgba(16,185,129,0.35)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]'
                      : canCopyDescription
                        ? 'cursor-pointer border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] text-[var(--text-secondary)] hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)]'
                        : 'cursor-not-allowed border-[rgba(255,255,255,0.05)] bg-transparent text-[var(--text-muted)] opacity-50'
                  }`}
                >
                  {copied ? (
                    <>
                      <Check
                        className="h-[10.5px] w-[10.5px]"
                        strokeWidth={2.3}
                        aria-hidden="true"
                      />
                      <span>Copied!</span>
                    </>
                  ) : (
                    <>
                      <Copy
                        className="h-[10.5px] w-[10.5px]"
                        strokeWidth={1.9}
                        aria-hidden="true"
                      />
                      <span>Copy</span>
                    </>
                  )}
                </button>
              </div>
            </div>

            <textarea
              ref={descTextareaRef}
              value={description}
              maxLength={HUD_LIMITS.TASK_DESCRIPTION_MAX}
              onChange={(e) => onDescriptionChange(e.target.value)}
              onBlur={flush}
              placeholder="Add task details, specs, API endpoints, acceptance criteria, or notes..."
              aria-label="Task description"
              className="min-h-[140px] max-h-[260px] w-full resize-none overflow-y-auto rounded-[7px] border border-[var(--hud-border-subtle)] bg-[var(--surface-context)] px-2.5 py-2 font-mono text-[11.5px] leading-[1.52] text-[#cbd5e1] outline-none transition-colors placeholder:text-[var(--text-muted)] focus:border-[var(--hud-border-strong)]"
            />

            {showDescCounter ? (
              <div className="flex justify-end px-[2px] font-mono text-[9.5px]">
                <span
                  className={`hud-tabular ${
                    description.length >= HUD_LIMITS.TASK_DESCRIPTION_MAX
                      ? 'text-[var(--amber)]'
                      : 'text-[var(--text-muted)]'
                  }`}
                >
                  {description.length}/{HUD_LIMITS.TASK_DESCRIPTION_MAX}
                </span>
              </div>
            ) : null}
          </div>

          {/* 1-Level Subtasks Section (root tasks only) */}
          {showSubtasksSection ? (
            <section
              aria-label="Subtasks"
              className="flex flex-col gap-1.5 border-t border-[rgba(255,255,255,0.06)] pt-2"
            >
              <div className="flex items-center justify-between px-[2px]">
                <span className="inline-flex items-center gap-1 text-[10px] font-bold uppercase tracking-[0.07em] text-[var(--text-muted)]">
                  <ListChecks className="h-[11px] w-[11px]" aria-hidden="true" />
                  <span>Subtasks</span>
                </span>
                {subtasks.length > 0 ? (
                  <span
                    className={`hud-tabular rounded-[4px] border px-1.5 py-[0.5px] font-mono text-[9.5px] ${
                      completedSubtaskCount === subtasks.length
                        ? 'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]'
                        : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.04)] text-[var(--text-muted)]'
                    }`}
                  >
                    {completedSubtaskCount}/{subtasks.length}
                  </span>
                ) : null}
              </div>

              {sortedSubtasks.length > 0 ? (
                <div className="flex flex-col gap-[3px]">
                  {sortedSubtasks.map((sub) => (
                    <div
                      key={sub.id}
                      className="group flex items-center gap-2 rounded-[5px] border border-transparent bg-[rgba(255,255,255,0.02)] px-2 py-[5px] transition-colors hover:border-[rgba(255,255,255,0.07)] hover:bg-[var(--surface-hover)]"
                    >
                      <button
                        type="button"
                        onClick={() => {
                          (onToggleSubtaskDone ?? onToggleDone)(
                            sub.id,
                            !sub.isDone,
                          );
                        }}
                        title={
                          sub.isDone
                            ? 'Restore subtask'
                            : 'Complete subtask'
                        }
                        aria-label={
                          sub.isDone
                            ? `Restore subtask: ${sub.title}`
                            : `Complete subtask: ${sub.title}`
                        }
                        className={`inline-flex h-[14px] w-[14px] shrink-0 cursor-pointer items-center justify-center rounded-[3.5px] border-[1.5px] transition-colors ${
                          sub.isDone
                            ? 'border-[var(--emerald)] bg-[rgba(16,185,129,0.18)] text-[#6ee7b7]'
                            : 'border-[#4d5766] bg-transparent hover:border-[var(--emerald)] hover:bg-[rgba(16,185,129,0.12)]'
                        }`}
                      >
                        {sub.isDone ? (
                          <Check
                            className="h-[10px] w-[10px]"
                            strokeWidth={2.6}
                            aria-hidden="true"
                          />
                        ) : null}
                      </button>

                      <span
                        className={`min-w-0 flex-1 break-words text-[11.5px] leading-[1.35] ${
                          sub.isDone
                            ? 'text-[var(--text-muted)] line-through'
                            : 'text-[#d6dde6]'
                        }`}
                      >
                        {sub.title}
                      </span>

                      <button
                        type="button"
                        onClick={() => {
                          (onDeleteSubtask ?? onDelete)(sub.id);
                        }}
                        title="Delete subtask"
                        aria-label={`Delete subtask: ${sub.title}`}
                        className="inline-flex h-[18px] w-[18px] shrink-0 cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-muted)] opacity-0 transition-opacity hover:bg-[rgba(252,165,165,0.12)] hover:text-[var(--danger)] group-hover:opacity-100 focus-visible:opacity-100"
                      >
                        <Trash2 className="h-[10.5px] w-[10.5px]" aria-hidden="true" />
                      </button>
                    </div>
                  ))}
                </div>
              ) : null}

              {onCreateSubtask ? (
                <form
                  onSubmit={(e) => {
                    void handleSubtaskSubmit(e);
                  }}
                  className="flex items-center gap-1.5"
                >
                  <input
                    ref={subtaskInputRef}
                    type="text"
                    value={subtaskDraft}
                    maxLength={HUD_LIMITS.TASK_TITLE_MAX}
                    onChange={(e) => setSubtaskDraft(e.target.value)}
                    placeholder="Add a subtask..."
                    aria-label="Add subtask"
                    disabled={addingSubtask}
                    className="min-w-0 flex-1 rounded-[5px] border border-[rgba(255,255,255,0.08)] bg-[var(--surface-context)] px-2 py-1 text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] focus:outline-none disabled:opacity-60"
                  />
                  <button
                    type="submit"
                    disabled={addingSubtask || !subtaskDraft.trim()}
                    aria-label="Create subtask"
                    title="Add subtask"
                    className="inline-flex h-[26px] shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2 font-mono text-[10px] font-semibold text-[var(--amber-light)] transition-colors hover:bg-[rgba(245,158,11,0.24)] disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    <Plus className="h-3 w-3" strokeWidth={2.3} aria-hidden="true" />
                    <span>Add</span>
                  </button>
                </form>
              ) : null}
            </section>
          ) : null}
        </div>

        {/* Footer */}
        <footer className="flex h-[30px] shrink-0 items-center justify-between gap-2 border-t border-[rgba(255,255,255,0.06)] bg-[var(--surface-footer)] px-[11px] font-mono text-[10px] text-[var(--text-muted)]">
          <span className="hud-tabular min-w-0 truncate">
            Created {createdLabel} · Updated {updatedLabel}
          </span>

          <button
            type="button"
            onClick={handleBack}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1 text-[var(--text-muted)] transition-colors hover:text-[var(--text-secondary)]"
          >
            <Kbd>Esc</Kbd>
            <span>Back</span>
          </button>
        </footer>
      </div>

      {undoToastSlot && <div className="mt-1.5 w-[400px]">{undoToastSlot}</div>}
    </div>
  );
}
