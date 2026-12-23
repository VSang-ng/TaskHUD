import {
  Check,
  ChevronDown,
  ChevronRight,
  FileText,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import { useMemo, useState } from 'react';
import type { TaskDto } from '../../types/hud';

export interface DoneSectionProps {
  tasks: TaskDto[];
  onToggleDone: (taskId: string, isDone: boolean) => void;
  onDelete: (taskId: string) => void;
  onOpenDetail?: (taskId: string) => void;
}

export function DoneSection({
  tasks,
  onToggleDone,
  onDelete,
  onOpenDetail,
}: DoneSectionProps) {
  const [isOpen, setIsOpen] = useState(false);

  const doneTasks = useMemo(() => tasks.filter((task) => task.isDone), [tasks]);

  return (
    <section
      aria-label="Completed tasks"
      className="border-t border-[rgba(255,255,255,0.06)] pt-[5px]"
    >
      <button
        type="button"
        onClick={() => setIsOpen((prev) => !prev)}
        aria-expanded={isOpen}
        className="hud-tabular flex w-full cursor-pointer items-center justify-between rounded-[5px] px-[4px] py-[3px] text-[11px] text-[var(--text-muted)] transition-colors hover:bg-[var(--surface-hover)] hover:text-[var(--text-secondary)]"
      >
        <span className="inline-flex items-center gap-1">
          {isOpen ? (
            <ChevronDown className="h-[12px] w-[12px]" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-[12px] w-[12px]" aria-hidden="true" />
          )}
          <span>Done ({doneTasks.length})</span>
        </span>
        <span className="font-mono text-[10px] text-[var(--text-muted)]">
          SQLite local
        </span>
      </button>

      <div
        className={`grid transition-[grid-template-rows,opacity] duration-150 ease-out ${
          isOpen ? 'grid-rows-[1fr] opacity-100' : 'grid-rows-[0fr] opacity-0'
        }`}
      >
        <div className="overflow-hidden">
          {doneTasks.length > 0 ? (
            <div className="flex flex-col gap-[2px] px-[2px] pt-1">
              {doneTasks.map((task) => {
                const hasDescription = task.description.trim().length > 0;
                return (
                  <div
                    key={task.id}
                    className="group flex items-center gap-[7px] rounded-[5px] px-[5px] py-[4px] text-[11px] text-[var(--text-muted)] transition-colors hover:bg-[var(--surface-hover)]"
                  >
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleDone(task.id, false);
                      }}
                      title="Restore task"
                      aria-label={`Restore task: ${task.title}`}
                      className="inline-flex h-[16px] w-[16px] shrink-0 cursor-pointer items-center justify-center rounded-[4px] text-[var(--emerald)] transition-colors hover:bg-[rgba(16,185,129,0.14)] hover:text-[#6ee7b7]"
                    >
                      <Check
                        className="h-[11px] w-[11px] group-hover:hidden"
                        strokeWidth={2.4}
                        aria-hidden="true"
                      />
                      <RotateCcw
                        className="hidden h-[11px] w-[11px] group-hover:block"
                        strokeWidth={2}
                        aria-hidden="true"
                      />
                    </button>

                    {onOpenDetail ? (
                      <button
                        type="button"
                        onClick={() => onOpenDetail(task.id)}
                        className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left"
                      >
                        <span className="min-w-0 truncate line-through transition-colors group-hover:text-[var(--text-secondary)]">
                          {task.title}
                        </span>
                        {hasDescription ? (
                          <span
                            title="Has description — click to view details"
                            className="inline-flex shrink-0 items-center text-[var(--text-muted)]"
                          >
                            <FileText
                              className="h-[10.5px] w-[10.5px]"
                              aria-hidden="true"
                            />
                          </span>
                        ) : null}
                      </button>
                    ) : (
                      <span className="flex min-w-0 flex-1 items-center gap-1.5">
                        <span className="min-w-0 truncate line-through">
                          {task.title}
                        </span>
                        {hasDescription ? (
                          <span
                            title="Has description — click to view details"
                            className="inline-flex shrink-0 items-center text-[var(--text-muted)]"
                          >
                            <FileText
                              className="h-[10.5px] w-[10.5px]"
                              aria-hidden="true"
                            />
                          </span>
                        ) : null}
                      </span>
                    )}

                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onDelete(task.id);
                      }}
                      title="Delete task"
                      aria-label={`Delete completed task: ${task.title}`}
                      className="inline-flex h-[18px] w-[18px] shrink-0 cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-muted)] opacity-0 transition-opacity hover:bg-[rgba(252,165,165,0.12)] hover:text-[var(--danger)] group-hover:opacity-100 focus-visible:opacity-100"
                    >
                      <Trash2 className="h-[11px] w-[11px]" aria-hidden="true" />
                    </button>
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="px-[6px] pt-1 text-[11px] text-[var(--text-muted)]">
              No completed tasks yet.
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
