import { Check, FileText, ListChecks, Zap } from 'lucide-react';
import { type KeyboardEvent, useEffect, useRef, useState } from 'react';
import { HUD_LIMITS } from '../../lib/constants';
import type { TaskDto } from '../../types/hud';

export interface NextActionHeroProps {
  task: TaskDto | null;
  hasAnyTasks?: boolean;
  subtaskCount?: { done: number; total: number } | null;
  onComplete: (taskId: string) => void;
  onUpdateTitle?: (taskId: string, title: string) => void;
  onOpenDetail?: (taskId: string) => void;
}

export function NextActionHero({
  task,
  hasAnyTasks,
  subtaskCount = null,
  onComplete,
  onUpdateTitle,
  onOpenDetail,
}: NextActionHeroProps) {
  const [isEditing, setIsEditing] = useState(false);
  const [draftTitle, setDraftTitle] = useState('');
  const inputRef = useRef<HTMLInputElement | null>(null);

  // Reset inline edit whenever the displayed task changes.
  useEffect(() => {
    setIsEditing(false);
    setDraftTitle(task?.title ?? '');
  }, [task?.id, task?.title]);

  useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus();
      inputRef.current.select();
    }
  }, [isEditing]);

  const startEditing = () => {
    if (!task || !onUpdateTitle) return;
    setDraftTitle(task.title);
    setIsEditing(true);
  };

  const commitEdit = () => {
    if (!task || !onUpdateTitle) {
      setIsEditing(false);
      return;
    }
    const trimmed = draftTitle.trim().slice(0, HUD_LIMITS.TASK_TITLE_MAX);
    setIsEditing(false);
    if (trimmed.length > 0 && trimmed !== task.title) {
      onUpdateTitle(task.id, trimmed);
    } else {
      setDraftTitle(task.title);
    }
  };

  const cancelEdit = () => {
    setIsEditing(false);
    setDraftTitle(task?.title ?? '');
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      commitEdit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      cancelEdit();
    }
  };

  const descriptionPreview = task?.description.trim() ?? '';

  return (
    <section
      aria-label="Next Action"
      className="flex flex-col gap-1.5 rounded-[8px] border border-[var(--amber-border)] border-l-[3px] border-l-[var(--amber)] bg-[var(--surface-elevated)] px-[11px] py-[10px]"
    >
      <div className="flex items-center justify-between gap-2 text-[10px] font-bold uppercase tracking-[0.08em] text-[var(--amber)]">
        <span className="inline-flex items-center gap-1">
          <Zap className="h-[11px] w-[11px] fill-current" aria-hidden="true" />
          <span>NEXT ACTION</span>
        </span>
        {task ? (
          <div className="flex items-center gap-1.5">
            {subtaskCount && subtaskCount.total > 0 ? (
              <span
                title={`${subtaskCount.done} of ${subtaskCount.total} subtasks completed`}
                className={`hud-tabular inline-flex items-center gap-0.5 rounded-[4px] border px-1.5 py-[1px] font-mono text-[9.5px] font-medium normal-case tracking-[0.02em] ${
                  subtaskCount.done === subtaskCount.total
                    ? 'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]'
                    : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.04)] text-[var(--text-secondary)]'
                }`}
              >
                <ListChecks className="h-[9.5px] w-[9.5px]" aria-hidden="true" />
                <span>
                  {subtaskCount.done}/{subtaskCount.total}
                </span>
              </span>
            ) : null}
            {onOpenDetail ? (
              <button
                type="button"
                onClick={() => onOpenDetail(task.id)}
                aria-label="Open task details"
                className="inline-flex cursor-pointer items-center gap-1 rounded-[4px] border border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] px-1.5 py-[1px] font-mono text-[9.5px] font-medium normal-case tracking-[0.02em] text-[var(--text-secondary)] transition-colors hover:border-[rgba(255,255,255,0.16)] hover:bg-[rgba(255,255,255,0.07)] hover:text-[var(--text-primary)]"
              >
                <FileText className="h-[9.5px] w-[9.5px]" aria-hidden="true" />
                <span>Details</span>
              </button>
            ) : null}
            <span
              className="rounded-[4px] border border-[rgba(245,158,11,0.28)] bg-[var(--amber-dim)] px-1.5 py-[1px] font-mono text-[9.5px] font-medium normal-case tracking-[0.02em] text-[#fbbf24]"
              title={
                task.isPinnedNext
                  ? 'Pinned as priority Next Action'
                  : 'Auto-selected first task in queue'
              }
            >
              {task.isPinnedNext ? 'Pinned' : 'Auto · Top #1'}
            </span>
          </div>
        ) : null}
      </div>

      {task ? (
        <div className="flex items-start gap-[9px]">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onComplete(task.id);
            }}
            title="Mark complete"
            aria-label={`Mark Next Action complete: ${task.title}`}
            className="group mt-[2px] inline-flex h-[17px] w-[17px] shrink-0 cursor-pointer items-center justify-center rounded-[4px] border-[1.5px] border-[var(--amber)] bg-[rgba(245,158,11,0.08)] text-transparent transition-colors hover:bg-[rgba(245,158,11,0.24)] hover:text-[#fbbf24] focus-visible:text-[#fbbf24]"
          >
            <Check className="h-[11px] w-[11px]" strokeWidth={2.6} aria-hidden="true" />
          </button>

          {isEditing ? (
            <input
              ref={inputRef}
              type="text"
              value={draftTitle}
              maxLength={HUD_LIMITS.TASK_TITLE_MAX}
              onChange={(e) => setDraftTitle(e.target.value)}
              onKeyDown={handleKeyDown}
              onBlur={commitEdit}
              aria-label="Edit Next Action title"
              className="min-w-0 flex-1 rounded-[4px] border border-[var(--amber-border)] bg-[rgba(12,14,18,0.65)] px-1.5 py-0.5 text-[13.5px] font-semibold leading-[1.35] text-[var(--text-primary)] outline-none"
            />
          ) : onOpenDetail ? (
            <button
              type="button"
              onClick={() => onOpenDetail(task.id)}
              className="group/body flex min-w-0 flex-1 cursor-pointer flex-col gap-1 rounded-[4px] text-left transition-colors hover:text-white"
            >
              <span className="break-words text-[13.5px] font-semibold leading-[1.38] text-[var(--text-primary)] group-hover/body:text-white">
                {task.title}
              </span>
              {descriptionPreview.length > 0 ? (
                <span className="line-clamp-2 break-words text-[11px] font-normal leading-[1.42] text-[var(--text-secondary)]">
                  {descriptionPreview}
                </span>
              ) : null}
            </button>
          ) : (
            <div
              onDoubleClick={startEditing}
              className={`flex min-w-0 flex-1 flex-col gap-1 ${
                onUpdateTitle ? 'cursor-text' : ''
              }`}
            >
              <span className="break-words text-[13.5px] font-semibold leading-[1.38] text-[var(--text-primary)]">
                {task.title}
              </span>
              {descriptionPreview.length > 0 ? (
                <span className="line-clamp-2 break-words text-[11px] font-normal leading-[1.42] text-[var(--text-secondary)]">
                  {descriptionPreview}
                </span>
              ) : null}
            </div>
          )}
        </div>
      ) : (
        <div className="flex flex-col gap-0.5">
          <div className="text-[12.5px] font-semibold leading-[1.38] text-[var(--emerald)]">
            ✓ All tasks completed!
          </div>
          <div className="text-[11px] text-[var(--text-secondary)]">
            {hasAnyTasks === false
              ? 'No tasks yet — add a task below to set your next action.'
              : 'Add a task below to set your next action.'}
          </div>
        </div>
      )}
    </section>
  );
}
