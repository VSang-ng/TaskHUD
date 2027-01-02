import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import type { ComponentProps } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { TaskDto } from '../../types/hud';

const sortableCalls = new Map<string, number>();
const doneCheckCalls: number[] = [];

vi.mock('@dnd-kit/sortable', async () => {
  const actual = await vi.importActual<typeof import('@dnd-kit/sortable')>(
    '@dnd-kit/sortable',
  );
  return {
    ...actual,
    useSortable: ((args: Parameters<typeof actual.useSortable>[0]) => {
      const id = String(args.id);
      sortableCalls.set(id, (sortableCalls.get(id) ?? 0) + 1);
      return actual.useSortable(args);
    }) as typeof actual.useSortable,
  };
});

vi.mock('lucide-react', async () => {
  const actual = await vi.importActual<typeof import('lucide-react')>(
    'lucide-react',
  );
  const ActualCheck = actual.Check;
  return {
    ...actual,
    Check: (props: ComponentProps<typeof ActualCheck>) => {
      doneCheckCalls.push(1);
      return <ActualCheck {...props} />;
    },
  };
});

import { DoneSection } from './DoneSection';
import { TaskQueue } from './TaskQueue';

function makeTask(
  id: string,
  title: string,
  overrides: Partial<TaskDto> = {},
): TaskDto {
  return {
    id,
    projectId: 'proj-1',
    title,
    description: '',
    isDone: false,
    isPinnedNext: false,
    sortOrder: 0,
    createdAt: 1,
    updatedAt: 1,
    completedAt: null,
    ...overrides,
  };
}

describe('TaskQueue and DoneSection row memoization', () => {
  beforeEach(() => {
    sortableCalls.clear();
    doneCheckCalls.length = 0;
  });

  afterEach(() => {
    cleanup();
  });

  it('skips re-rendering unchanged TaskQueue rows on identical props, single-task edits, and freshly cloned IPC payloads', () => {
    const callbacks = {
      onToggleDone: vi.fn(),
      onPinAsNext: vi.fn(),
      onUpdateTitle: vi.fn(),
      onDelete: vi.fn(),
      onOpenDetail: vi.fn(),
      onReorder: vi.fn(),
    };

    const initialTasks: TaskDto[] = [
      makeTask('t-next', 'Current Next', { sortOrder: 0 }),
      makeTask('t-1', 'Queue One', { sortOrder: 100 }),
      makeTask('t-2', 'Queue Two', { sortOrder: 200 }),
      makeTask('t-3', 'Queue Three', { sortOrder: 300 }),
    ];

    const { rerender } = render(
      <TaskQueue tasks={initialTasks} nextActionId="t-next" {...callbacks} />,
    );

    expect(sortableCalls.get('t-1')).toBe(1);
    expect(sortableCalls.get('t-2')).toBe(1);
    expect(sortableCalls.get('t-3')).toBe(1);

    // 1. Re-render with identical props skips all rows (outer TaskQueue memo).
    rerender(
      <TaskQueue tasks={initialTasks} nextActionId="t-next" {...callbacks} />,
    );
    expect(sortableCalls.get('t-1')).toBe(1);
    expect(sortableCalls.get('t-2')).toBe(1);
    expect(sortableCalls.get('t-3')).toBe(1);

    // 2. Freshly cloned IPC payload with identical task fields skips all rows.
    const clonedTasks = initialTasks.map((task) => ({ ...task }));
    rerender(
      <TaskQueue tasks={clonedTasks} nextActionId="t-next" {...callbacks} />,
    );
    expect(sortableCalls.get('t-1')).toBe(1);
    expect(sortableCalls.get('t-2')).toBe(1);
    expect(sortableCalls.get('t-3')).toBe(1);

    // 3. Updating a single task only re-renders that row.
    const editedTasks = clonedTasks.map((task) =>
      task.id === 't-2' ? { ...task, title: 'Queue Two Updated' } : { ...task },
    );
    rerender(
      <TaskQueue tasks={editedTasks} nextActionId="t-next" {...callbacks} />,
    );
    expect(sortableCalls.get('t-1')).toBe(1);
    expect(sortableCalls.get('t-2')).toBe(2);
    expect(sortableCalls.get('t-3')).toBe(1);

    // 4. Adding/updating a completed task in `tasks` does not re-render open queue rows.
    const withDoneTask = [
      ...editedTasks.map((task) => ({ ...task })),
      makeTask('d-1', 'Completed Elsewhere', { isDone: true, completedAt: 5 }),
    ];
    rerender(
      <TaskQueue tasks={withDoneTask} nextActionId="t-next" {...callbacks} />,
    );
    expect(sortableCalls.get('t-1')).toBe(1);
    expect(sortableCalls.get('t-2')).toBe(2);
    expect(sortableCalls.get('t-3')).toBe(1);

    // 5. Appending a new open task enables Move down on the previous last row and disables it on the new last row.
    expect(
      (screen.getByRole('button', { name: 'Move down: Queue Three' }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    const appendedTasks = [
      ...withDoneTask.map((task) => ({ ...task })),
      makeTask('t-4', 'Queue Four', { sortOrder: 400 }),
    ];
    rerender(
      <TaskQueue tasks={appendedTasks} nextActionId="t-next" {...callbacks} />,
    );
    expect(
      (screen.getByRole('button', { name: 'Move down: Queue Three' }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);
    expect(
      (screen.getByRole('button', { name: 'Move down: Queue Four' }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it('preserves [nextActionId, ...reorderedUpNextIds] on Move Up and Move Down', () => {
    const onReorder = vi.fn();
    const tasks: TaskDto[] = [
      makeTask('t-next', 'Current Next', { sortOrder: 0 }),
      makeTask('t-1', 'Alpha', { sortOrder: 100 }),
      makeTask('t-2', 'Beta', { sortOrder: 200 }),
      makeTask('t-3', 'Gamma', { sortOrder: 300 }),
    ];

    render(
      <TaskQueue
        tasks={tasks}
        nextActionId="t-next"
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onUpdateTitle={vi.fn()}
        onDelete={vi.fn()}
        onOpenDetail={vi.fn()}
        onReorder={onReorder}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Move down: Alpha' }));
    expect(onReorder).toHaveBeenLastCalledWith(['t-next', 't-2', 't-1', 't-3']);

    fireEvent.click(screen.getByRole('button', { name: 'Move up: Gamma' }));
    expect(onReorder).toHaveBeenLastCalledWith(['t-next', 't-1', 't-3', 't-2']);
  });

  it('skips re-rendering unchanged DoneSection rows on expand/collapse and cloned IPC arrays', () => {
    const callbacks = {
      onToggleDone: vi.fn(),
      onDelete: vi.fn(),
      onOpenDetail: vi.fn(),
    };

    const doneTasks: TaskDto[] = [
      makeTask('d-1', 'Done One', { isDone: true, completedAt: 10 }),
      makeTask('d-2', 'Done Two', { isDone: true, completedAt: 20 }),
    ];

    const { rerender } = render(
      <DoneSection tasks={doneTasks} {...callbacks} />,
    );
    expect(doneCheckCalls).toHaveLength(2);

    // Toggling DoneSection open/closed does not re-render DoneTaskRow children.
    fireEvent.click(screen.getByRole('button', { name: /Done \(2\)/i }));
    expect(doneCheckCalls).toHaveLength(2);

    // Freshly cloned IPC payload with identical fields skips DoneTaskRow re-renders.
    rerender(
      <DoneSection
        tasks={doneTasks.map((task) => ({ ...task }))}
        {...callbacks}
      />,
    );
    expect(doneCheckCalls).toHaveLength(2);

    // Editing one completed task title only re-renders that 1 row (+1 Check icon render).
    rerender(
      <DoneSection
        tasks={doneTasks.map((task) =>
          task.id === 'd-1' ? { ...task, title: 'Done One Edited' } : { ...task },
        )}
        {...callbacks}
      />,
    );
    expect(doneCheckCalls).toHaveLength(3);
  });

  it('re-renders only the affected parent row when a subtask changes and never renders subtasks as rows', () => {
    const callbacks = {
      onToggleDone: vi.fn(),
      onPinAsNext: vi.fn(),
      onUpdateTitle: vi.fn(),
      onDelete: vi.fn(),
      onOpenDetail: vi.fn(),
      onReorder: vi.fn(),
    };

    const initialTasks: TaskDto[] = [
      makeTask('t-next', 'Current Next', { sortOrder: 0 }),
      makeTask('t-1', 'Parent One', { sortOrder: 100 }),
      makeTask('t-2', 'Parent Two', { sortOrder: 200 }),
      makeTask('sub-1', 'Child of One', {
        parentTaskId: 't-1',
        sortOrder: 100,
      }),
    ];

    const { rerender } = render(
      <TaskQueue tasks={initialTasks} nextActionId="t-next" {...callbacks} />,
    );

    expect(sortableCalls.get('t-1')).toBe(1);
    expect(sortableCalls.get('t-2')).toBe(1);
    expect(sortableCalls.get('sub-1')).toBeUndefined();
    expect(screen.getByText('0/1')).toBeInTheDocument();

    // Completing sub-1 updates ONLY parent t-1 (0/1 -> 1/1), skipping t-2.
    const updatedTasks = initialTasks.map((task) =>
      task.id === 'sub-1' ? { ...task, isDone: true } : { ...task },
    );
    rerender(
      <TaskQueue tasks={updatedTasks} nextActionId="t-next" {...callbacks} />,
    );

    expect(sortableCalls.get('t-1')).toBe(2);
    expect(sortableCalls.get('t-2')).toBe(1);
    expect(sortableCalls.get('sub-1')).toBeUndefined();
    expect(screen.getByText('1/1')).toBeInTheDocument();
  });
});
