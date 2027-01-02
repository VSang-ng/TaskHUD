import {
  DndContext,
  type DragEndEvent,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
} from '@dnd-kit/core';
import {
  SortableContext,
  arrayMove,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import {
  ArrowDown,
  ArrowUp,
  FileText,
  GripVertical,
  ListChecks,
  Pencil,
  Trash2,
  Zap,
} from 'lucide-react';
import {
  type KeyboardEvent,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { HUD_LIMITS } from '../../lib/constants';
import type { TaskDto } from '../../types/hud';

export interface TaskQueueProps {
  /** Open tasks (or all project tasks — done items & nextActionId are filtered safely). */
  tasks: TaskDto[];
  nextActionId: string | null;
  onToggleDone: (taskId: string, isDone: boolean) => void;
  onPinAsNext: (taskId: string) => void;
  onUpdateTitle: (taskId: string, title: string) => void;
  onDelete: (taskId: string) => void;
  onOpenDetail?: (taskId: string) => void;
  /**
   * Ordering contract:
   * Receives the complete ordered list of ALL open task IDs for the active project:
   * - If `nextActionId` exists among open tasks, it is placed first (`[nextActionId, ...reorderedUpNextIds]`)
   *   so `sort_order` stays strictly monotonic (`0, 100, 200, ...`) and the current Next Action
   *   is never displaced when reordering Up Next tasks.
   * - Otherwise, receives `[...reorderedUpNextIds]`.
   */
  onReorder: (orderedOpenIds: string[]) => void;
}

const POINTER_SENSOR_OPTIONS = {
  activationConstraint: { distance: 5 },
};

const KEYBOARD_SENSOR_OPTIONS = {
  coordinateGetter: sortableKeyboardCoordinates,
};

function buildOrderedOpenIds(
  openTasks: TaskDto[],
  nextActionId: string | null,
  reorderedQueueIds: string[],
): string[] {
  const nextTask = nextActionId
    ? openTasks.find((task) => task.id === nextActionId)
    : undefined;
  return nextTask ? [nextTask.id, ...reorderedQueueIds] : reorderedQueueIds;
}

interface SortableTaskRowProps {
  task: TaskDto;
  subtaskDoneCount: number;
  subtaskTotalCount: number;
  canMoveUp: boolean;
  canMoveDown: boolean;
  showMoveControls: boolean;
  onToggleDone: (taskId: string, isDone: boolean) => void;
  onPinAsNext: (taskId: string) => void;
  onUpdateTitle: (taskId: string, title: string) => void;
  onDelete: (taskId: string) => void;
  onOpenDetail?: (taskId: string) => void;
  onMoveByOffset: (taskId: string, offset: -1 | 1) => void;
}

function areSortableTaskRowPropsEqual(
  prev: SortableTaskRowProps,
  next: SortableTaskRowProps,
): boolean {
  const isSameTask =
    prev.task === next.task ||
    (prev.task.id === next.task.id &&
      prev.task.title === next.task.title &&
      prev.task.description === next.task.description);

  return (
    isSameTask &&
    prev.subtaskDoneCount === next.subtaskDoneCount &&
    prev.subtaskTotalCount === next.subtaskTotalCount &&
    prev.canMoveUp === next.canMoveUp &&
    prev.canMoveDown === next.canMoveDown &&
    prev.showMoveControls === next.showMoveControls &&
    prev.onToggleDone === next.onToggleDone &&
    prev.onPinAsNext === next.onPinAsNext &&
    prev.onUpdateTitle === next.onUpdateTitle &&
    prev.onDelete === next.onDelete &&
    prev.onOpenDetail === next.onOpenDetail &&
    prev.onMoveByOffset === next.onMoveByOffset
  );
}

const SortableTaskRow = memo(function SortableTaskRow({
  task,
  subtaskDoneCount,
  subtaskTotalCount,
  canMoveUp,
  canMoveDown,
  showMoveControls,
  onToggleDone,
  onPinAsNext,
  onUpdateTitle,
  onDelete,
  onOpenDetail,
  onMoveByOffset,
}: SortableTaskRowProps) {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: task.id });

  const [isEditing, setIsEditing] = useState(false);
  const [draftTitle, setDraftTitle] = useState(task.title);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (isEditing) {
      setDraftTitle(task.title);
    }
  }, [isEditing, task.title]);

  useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus();
      inputRef.current.select();
    }
  }, [isEditing]);

  const startEditing = () => {
    setDraftTitle(task.title);
    setIsEditing(true);
  };

  const commitEdit = () => {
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
    setDraftTitle(task.title);
  };

  const handleEditKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      commitEdit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      cancelEdit();
    }
  };

  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  };

  const hasDescription = task.description.trim().length > 0;

  return (
    <div
      ref={setNodeRef}
      style={style}
      className={`group flex items-center gap-[7px] rounded-[6px] border px-[7px] py-[6px] text-[12px] text-[#d6dde6] transition-colors ${
        isDragging
          ? 'z-20 border-[var(--amber-border)] bg-[var(--surface-elevated-solid)] shadow-[0_8px_20px_rgba(0,0,0,0.45)]'
          : 'border-transparent bg-[rgba(255,255,255,0.018)] hover:border-[rgba(255,255,255,0.08)] hover:bg-[var(--surface-hover)] focus-within:border-[rgba(255,255,255,0.08)] focus-within:bg-[var(--surface-hover)]'
      }`}
    >
      <button
        type="button"
        {...attributes}
        {...listeners}
        onClick={(e) => e.stopPropagation()}
        aria-label={`Drag to reorder: ${task.title}`}
        title="Drag to reorder"
        className="inline-flex h-[18px] w-[14px] shrink-0 cursor-grab items-center justify-center text-[#3f4856] transition-colors hover:text-[var(--text-secondary)] active:cursor-grabbing"
      >
        <GripVertical className="h-[12px] w-[12px]" aria-hidden="true" />
      </button>

      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onToggleDone(task.id, true);
        }}
        title="Mark complete"
        aria-label={`Mark complete: ${task.title}`}
        className="h-[14px] w-[14px] shrink-0 cursor-pointer rounded-[3.5px] border-[1.5px] border-[#4d5766] bg-transparent transition-colors hover:border-[var(--emerald)] hover:bg-[rgba(16,185,129,0.12)]"
      />

      {isEditing ? (
        <input
          ref={inputRef}
          type="text"
          value={draftTitle}
          maxLength={HUD_LIMITS.TASK_TITLE_MAX}
          onChange={(e) => setDraftTitle(e.target.value)}
          onKeyDown={handleEditKeyDown}
          onBlur={commitEdit}
          aria-label="Edit task"
          className="min-w-0 flex-1 rounded-[4px] border border-[var(--amber-border)] bg-[rgba(12,14,18,0.75)] px-1.5 py-[1px] text-[12px] text-[var(--text-primary)] outline-none"
        />
      ) : onOpenDetail ? (
        <button
          type="button"
          onClick={() => onOpenDetail(task.id)}
          className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left"
        >
          <span className="min-w-0 truncate">{task.title}</span>
          {subtaskTotalCount > 0 ? (
            <span
              title={`${subtaskDoneCount} of ${subtaskTotalCount} subtasks completed`}
              className={`hud-tabular inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border px-1 py-[0.5px] font-mono text-[9.5px] leading-none ${
                subtaskDoneCount === subtaskTotalCount
                  ? 'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.10)] text-[#6ee7b7]'
                  : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.04)] text-[var(--text-muted)]'
              }`}
            >
              <ListChecks className="h-[9.5px] w-[9.5px]" aria-hidden="true" />
              <span>
                {subtaskDoneCount}/{subtaskTotalCount}
              </span>
            </span>
          ) : null}
          {hasDescription ? (
            <span
              title="Has description — click to view details"
              className="inline-flex shrink-0 items-center text-[var(--text-muted)] transition-colors group-hover:text-[var(--text-secondary)]"
            >
              <FileText className="h-[11px] w-[11px]" aria-hidden="true" />
            </span>
          ) : null}
        </button>
      ) : (
        <span
          onDoubleClick={startEditing}
          className="flex min-w-0 flex-1 cursor-text items-center gap-1.5"
        >
          <span className="min-w-0 truncate">{task.title}</span>
          {subtaskTotalCount > 0 ? (
            <span
              title={`${subtaskDoneCount} of ${subtaskTotalCount} subtasks completed`}
              className={`hud-tabular inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border px-1 py-[0.5px] font-mono text-[9.5px] leading-none ${
                subtaskDoneCount === subtaskTotalCount
                  ? 'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.10)] text-[#6ee7b7]'
                  : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.04)] text-[var(--text-muted)]'
              }`}
            >
              <ListChecks className="h-[9.5px] w-[9.5px]" aria-hidden="true" />
              <span>
                {subtaskDoneCount}/{subtaskTotalCount}
              </span>
            </span>
          ) : null}
          {hasDescription ? (
            <span
              title="Has description — click to view details"
              className="inline-flex shrink-0 items-center text-[var(--text-muted)]"
            >
              <FileText className="h-[11px] w-[11px]" aria-hidden="true" />
            </span>
          ) : null}
        </span>
      )}

      {!isEditing ? (
        <div className="flex w-0 shrink-0 items-center gap-[3px] overflow-hidden opacity-0 transition-opacity group-hover:w-auto group-hover:overflow-visible group-hover:opacity-100 group-focus-within:w-auto group-focus-within:overflow-visible group-focus-within:opacity-100">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onPinAsNext(task.id);
            }}
            title="Pin as Next Action"
            aria-label={`Pin as Next Action: ${task.title}`}
            className="inline-flex cursor-pointer items-center gap-0.5 whitespace-nowrap rounded-[4px] border border-[rgba(245,158,11,0.30)] bg-[var(--amber-dim)] px-[5px] py-[2px] text-[10px] font-semibold text-[#fbbf24] transition-colors hover:bg-[rgba(245,158,11,0.24)]"
          >
            <Zap className="h-[9.5px] w-[9.5px] fill-current" aria-hidden="true" />
            <span>Pin Next</span>
          </button>

          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              startEditing();
            }}
            title="Rename task"
            aria-label={`Rename task: ${task.title}`}
            className="inline-flex h-[20px] w-[18px] cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-secondary)] transition-colors hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)]"
          >
            <Pencil className="h-[10.5px] w-[10.5px]" aria-hidden="true" />
          </button>

          {showMoveControls ? (
            <>
              <button
                type="button"
                disabled={!canMoveUp}
                onClick={(e) => {
                  e.stopPropagation();
                  onMoveByOffset(task.id, -1);
                }}
                title="Move up"
                aria-label={`Move up: ${task.title}`}
                className="inline-flex h-[20px] w-[18px] cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-secondary)] transition-colors hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-30"
              >
                <ArrowUp className="h-[11px] w-[11px]" aria-hidden="true" />
              </button>

              <button
                type="button"
                disabled={!canMoveDown}
                onClick={(e) => {
                  e.stopPropagation();
                  onMoveByOffset(task.id, 1);
                }}
                title="Move down"
                aria-label={`Move down: ${task.title}`}
                className="inline-flex h-[20px] w-[18px] cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-secondary)] transition-colors hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-30"
              >
                <ArrowDown className="h-[11px] w-[11px]" aria-hidden="true" />
              </button>
            </>
          ) : null}

          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onDelete(task.id);
            }}
            title="Delete task"
            aria-label={`Delete task: ${task.title}`}
            className="inline-flex h-[20px] w-[20px] cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-muted)] transition-colors hover:bg-[rgba(252,165,165,0.12)] hover:text-[var(--danger)]"
          >
            <Trash2 className="h-[11px] w-[11px]" aria-hidden="true" />
          </button>
        </div>
      ) : null}
    </div>
  );
}, areSortableTaskRowPropsEqual);

export const TaskQueue = memo(function TaskQueue({
  tasks,
  nextActionId,
  onToggleDone,
  onPinAsNext,
  onUpdateTitle,
  onDelete,
  onOpenDetail,
  onReorder,
}: TaskQueueProps) {
  const subtaskCountsByParentId = useMemo(() => {
    const counts = new Map<string, { done: number; total: number }>();
    for (const task of tasks) {
      if (!task.parentTaskId) {
        continue;
      }
      const existing = counts.get(task.parentTaskId);
      if (existing) {
        existing.total += 1;
        if (task.isDone) {
          existing.done += 1;
        }
      } else {
        counts.set(task.parentTaskId, {
          done: task.isDone ? 1 : 0,
          total: 1,
        });
      }
    }
    return counts;
  }, [tasks]);

  const openTasks = useMemo(
    () => tasks.filter((task) => !task.isDone && !task.parentTaskId),
    [tasks],
  );
  const queueTasks = useMemo(
    () => openTasks.filter((task) => task.id !== nextActionId),
    [openTasks, nextActionId],
  );
  const queueIdsKey = JSON.stringify(queueTasks.map((task) => task.id));
  const queueIds = useMemo<string[]>(
    () => JSON.parse(queueIdsKey) as string[],
    [queueIdsKey],
  );

  const latestReorderStateRef = useRef({
    openTasks,
    nextActionId,
    queueIds,
    onReorder,
  });

  useLayoutEffect(() => {
    latestReorderStateRef.current = {
      openTasks,
      nextActionId,
      queueIds,
      onReorder,
    };
  }, [openTasks, nextActionId, queueIds, onReorder]);

  const sensors = useSensors(
    useSensor(PointerSensor, POINTER_SENSOR_OPTIONS),
    useSensor(KeyboardSensor, KEYBOARD_SENSOR_OPTIONS),
  );

  const handleDragEnd = useCallback((event: DragEndEvent) => {
    const { active, over } = event;
    if (!over || active.id === over.id) {
      return;
    }

    const {
      openTasks: currentOpenTasks,
      nextActionId: currentNextActionId,
      queueIds: currentQueueIds,
      onReorder: currentOnReorder,
    } = latestReorderStateRef.current;

    const oldIndex = currentQueueIds.indexOf(String(active.id));
    const newIndex = currentQueueIds.indexOf(String(over.id));
    if (oldIndex === -1 || newIndex === -1) {
      return;
    }

    const reorderedQueueIds = arrayMove(currentQueueIds, oldIndex, newIndex);
    currentOnReorder(
      buildOrderedOpenIds(
        currentOpenTasks,
        currentNextActionId,
        reorderedQueueIds,
      ),
    );
  }, []);

  const handleMoveByOffset = useCallback((taskId: string, offset: -1 | 1) => {
    const {
      openTasks: currentOpenTasks,
      nextActionId: currentNextActionId,
      queueIds: currentQueueIds,
      onReorder: currentOnReorder,
    } = latestReorderStateRef.current;

    const index = currentQueueIds.indexOf(taskId);
    if (index === -1) {
      return;
    }

    const targetIndex = index + offset;
    if (targetIndex < 0 || targetIndex >= currentQueueIds.length) {
      return;
    }

    const reorderedQueueIds = arrayMove(currentQueueIds, index, targetIndex);
    currentOnReorder(
      buildOrderedOpenIds(
        currentOpenTasks,
        currentNextActionId,
        reorderedQueueIds,
      ),
    );
  }, []);

  const showMoveControls = queueTasks.length > 1;

  return (
    <section aria-label="Up Next queue" className="flex flex-col gap-1.5">
      <div className="hud-tabular flex items-center justify-between px-[2px] pt-[2px] text-[10px] font-semibold uppercase tracking-[0.07em] text-[var(--text-muted)]">
        <span>Up Next ({queueTasks.length})</span>
        {showMoveControls ? (
          <span className="font-mono font-normal normal-case tracking-normal">
            Drag to reorder
          </span>
        ) : null}
      </div>

      {queueTasks.length > 0 ? (
        <DndContext
          sensors={sensors}
          collisionDetection={closestCenter}
          onDragEnd={handleDragEnd}
        >
          <SortableContext items={queueIds} strategy={verticalListSortingStrategy}>
            <div className="flex flex-col gap-[3px]">
              {queueTasks.map((task, idx) => {
                const subCount = subtaskCountsByParentId.get(task.id);
                return (
                  <SortableTaskRow
                    key={task.id}
                    task={task}
                    subtaskDoneCount={subCount?.done ?? 0}
                    subtaskTotalCount={subCount?.total ?? 0}
                    canMoveUp={idx > 0}
                    canMoveDown={idx < queueTasks.length - 1}
                    showMoveControls={showMoveControls}
                    onToggleDone={onToggleDone}
                    onPinAsNext={onPinAsNext}
                    onUpdateTitle={onUpdateTitle}
                    onDelete={onDelete}
                    onOpenDetail={onOpenDetail}
                    onMoveByOffset={handleMoveByOffset}
                  />
                );
              })}
            </div>
          </SortableContext>
        </DndContext>
      ) : nextActionId !== null ? (
        <div className="rounded-[6px] border border-dashed border-[rgba(255,255,255,0.06)] px-2.5 py-2 text-[11px] text-[var(--text-muted)]">
          No upcoming tasks in queue.
        </div>
      ) : null}
    </section>
  );
});
