import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HUD_TIMINGS } from '../../lib/constants';
import { flushAllPendingSaves } from '../../lib/flushRegistry';
import { mockClipboard } from '../../test/setup';
import type { ProjectSummaryDto, TaskDto } from '../../types/hud';
import { TaskDetailView } from './TaskDetailView';

function makeTask(overrides: Partial<TaskDto> = {}): TaskDto {
  return {
    id: 'task-42',
    projectId: 'proj-1',
    title: 'Implement OAuth PKCE callback validation',
    description:
      'Line 1: Verify state parameter\nLine 2: Reject expired nonces\nLine 3: Add unit tests',
    isDone: false,
    isPinnedNext: false,
    sortOrder: 0,
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_360_000,
    completedAt: null,
    ...overrides,
  };
}

function makeProject(
  overrides: Partial<ProjectSummaryDto> = {},
): ProjectSummaryDto {
  return {
    id: 'proj-1',
    name: 'Auth Service',
    color: '#10B981',
    status: 'active',
    contextNote: '',
    sortOrder: 0,
    openTaskCount: 3,
    doneTaskCount: 1,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
    ...overrides,
  };
}

describe('TaskDetailView', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('displays full title, multi-line description, project name, and status badge', () => {
    const task = makeTask({ isPinnedNext: true });
    const project = makeProject();

    render(
      <TaskDetailView
        task={task}
        project={project}
        isNextAction={true}
        onBack={vi.fn()}
        onUpdateDetails={vi.fn()}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    expect(screen.getByText('Auth Service')).toBeInTheDocument();
    expect(screen.getByText('Pinned Next')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Task title' })).toHaveValue(
      task.title,
    );
    expect(
      screen.getByRole('textbox', { name: 'Task description' }),
    ).toHaveValue(task.description);
  });

  it('auto-saves title and description edits after 400ms', async () => {
    vi.useFakeTimers();
    const task = makeTask();
    const onUpdateDetails = vi.fn().mockResolvedValue(task);

    render(
      <TaskDetailView
        task={task}
        isNextAction={true}
        onBack={vi.fn()}
        onUpdateDetails={onUpdateDetails}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    fireEvent.change(screen.getByRole('textbox', { name: 'Task title' }), {
      target: { value: 'Refined OAuth PKCE flow' },
    });
    fireEvent.change(
      screen.getByRole('textbox', { name: 'Task description' }),
      {
        target: { value: 'Updated acceptance criteria\nWith second line' },
      },
    );

    expect(onUpdateDetails).not.toHaveBeenCalled();

    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS - 1);
    });
    expect(onUpdateDetails).not.toHaveBeenCalled();

    await act(async () => {
      vi.advanceTimersByTime(1);
      await Promise.resolve();
    });

    expect(onUpdateDetails).toHaveBeenCalledTimes(1);
    expect(onUpdateDetails).toHaveBeenCalledWith({
      id: 'task-42',
      title: 'Refined OAuth PKCE flow',
      description: 'Updated acceptance criteria\nWith second line',
    });
  });

  it('flushes pending edits immediately on Esc and invokes onBack', async () => {
    vi.useFakeTimers();
    const task = makeTask();
    const onBack = vi.fn();
    const onUpdateDetails = vi.fn().mockResolvedValue(task);

    render(
      <TaskDetailView
        task={task}
        isNextAction={false}
        onBack={onBack}
        onUpdateDetails={onUpdateDetails}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    fireEvent.change(
      screen.getByRole('textbox', { name: 'Task description' }),
      {
        target: { value: 'Unsaved details flushed via Esc' },
      },
    );
    expect(onUpdateDetails).not.toHaveBeenCalled();

    await act(async () => {
      fireEvent.keyDown(window, { key: 'Escape' });
      await Promise.resolve();
    });

    expect(onUpdateDetails).toHaveBeenCalledTimes(1);
    expect(onUpdateDetails).toHaveBeenCalledWith({
      id: 'task-42',
      description: 'Unsaved details flushed via Esc',
    });
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('flushes pending title edits immediately when clicking Back', async () => {
    vi.useFakeTimers();
    const task = makeTask();
    const onBack = vi.fn();
    const onUpdateDetails = vi.fn().mockResolvedValue(task);

    render(
      <TaskDetailView
        task={task}
        isNextAction={false}
        onBack={onBack}
        onUpdateDetails={onUpdateDetails}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    fireEvent.change(screen.getByRole('textbox', { name: 'Task title' }), {
      target: { value: 'Flushed via Back button' },
    });

    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: 'Back to task list' }),
      );
      await Promise.resolve();
    });

    expect(onUpdateDetails).toHaveBeenCalledTimes(1);
    expect(onUpdateDetails).toHaveBeenCalledWith({
      id: 'task-42',
      title: 'Flushed via Back button',
    });
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('refuses to save a blank title and reverts to last persisted title on blur', async () => {
    vi.useFakeTimers();
    const task = makeTask({ title: 'Keep this title' });
    const onUpdateDetails = vi.fn().mockResolvedValue(task);

    render(
      <TaskDetailView
        task={task}
        isNextAction={false}
        onBack={vi.fn()}
        onUpdateDetails={onUpdateDetails}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    const titleInput = screen.getByRole('textbox', { name: 'Task title' });
    fireEvent.change(titleInput, { target: { value: '    ' } });

    expect(screen.getByText('Title cannot be empty')).toBeInTheDocument();

    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
    });
    expect(onUpdateDetails).not.toHaveBeenCalled();

    fireEvent.blur(titleInput);
    expect(titleInput).toHaveValue('Keep this title');
    expect(screen.queryByText('Title cannot be empty')).not.toBeInTheDocument();
  });

  it('copies description to clipboard and displays Copied! feedback', async () => {
    vi.useFakeTimers();
    const clipboard = mockClipboard();
    const task = makeTask();

    render(
      <TaskDetailView
        task={task}
        isNextAction={false}
        onBack={vi.fn()}
        onUpdateDetails={vi.fn()}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: 'Copy description' }),
      );
      await Promise.resolve();
    });

    expect(clipboard.writeText).toHaveBeenCalledTimes(1);
    expect(clipboard.writeText).toHaveBeenCalledWith(task.description);
    expect(screen.getByText('Copied!')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(HUD_TIMINGS.COPY_FEEDBACK_MS);
    });
    expect(screen.queryByText('Copied!')).not.toBeInTheDocument();
  });

  it('handles Pin, Complete, and two-step Delete confirmation cleanly', () => {
    const task = makeTask({ isDone: false, isPinnedNext: false });
    const onBack = vi.fn();
    const onToggleDone = vi.fn();
    const onPinAsNext = vi.fn();
    const onDelete = vi.fn();

    render(
      <TaskDetailView
        task={task}
        isNextAction={false}
        onBack={onBack}
        onUpdateDetails={vi.fn()}
        onToggleDone={onToggleDone}
        onPinAsNext={onPinAsNext}
        onDelete={onDelete}
      />,
    );

    fireEvent.click(
      screen.getByRole('button', { name: 'Pin as Next Action' }),
    );
    expect(onPinAsNext).toHaveBeenCalledWith('task-42');

    fireEvent.click(screen.getByRole('button', { name: 'Mark complete' }));
    expect(onToggleDone).toHaveBeenCalledWith('task-42', true);

    // First click arms delete confirmation without deleting
    fireEvent.click(screen.getByRole('button', { name: 'Delete task' }));
    expect(onDelete).not.toHaveBeenCalled();
    expect(
      screen.getByRole('button', { name: 'Confirm delete task' }),
    ).toBeInTheDocument();

    // Esc while armed cancels confirmation without closing view
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(onBack).not.toHaveBeenCalled();
    expect(
      screen.queryByRole('button', { name: 'Confirm delete task' }),
    ).not.toBeInTheDocument();

    // Arm again and confirm deletion
    fireEvent.click(screen.getByRole('button', { name: 'Delete task' }));
    fireEvent.click(
      screen.getByRole('button', { name: 'Confirm delete task' }),
    );
    expect(onDelete).toHaveBeenCalledWith('task-42');
  });

  it('flushAllPendingSaves() awaits an in-flight task detail save and flushes trailing edits before resolving', async () => {
    vi.useFakeTimers();
    const task = makeTask();

    let resolveFirstSave!: (value: TaskDto) => void;
    const firstSavePromise = new Promise<TaskDto>((resolve) => {
      resolveFirstSave = resolve;
    });
    let resolveTrailingSave!: (value: TaskDto) => void;
    const trailingSavePromise = new Promise<TaskDto>((resolve) => {
      resolveTrailingSave = resolve;
    });

    const onUpdateDetails = vi
      .fn()
      .mockReturnValueOnce(firstSavePromise)
      .mockReturnValueOnce(trailingSavePromise);

    render(
      <TaskDetailView
        task={task}
        isNextAction={false}
        onBack={vi.fn()}
        onUpdateDetails={onUpdateDetails}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
      />,
    );

    const descInput = screen.getByRole('textbox', {
      name: 'Task description',
    });

    // Start first save so it is in-flight
    fireEvent.change(descInput, { target: { value: 'Draft v1' } });
    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
    });
    expect(onUpdateDetails).toHaveBeenCalledTimes(1);

    // Queue a trailing edit while v1 is still in flight
    fireEvent.change(descInput, { target: { value: 'Draft v2 before quit' } });

    let flushResolved = false;
    const flushPromise = flushAllPendingSaves().then(() => {
      flushResolved = true;
    });

    await act(async () => {
      await Promise.resolve();
    });
    expect(flushResolved).toBe(false);

    // First save settles -> trailing save runs
    await act(async () => {
      resolveFirstSave({ ...task, description: 'Draft v1' });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(onUpdateDetails).toHaveBeenCalledTimes(2);
    expect(onUpdateDetails).toHaveBeenNthCalledWith(2, {
      id: 'task-42',
      description: 'Draft v2 before quit',
    });
    expect(flushResolved).toBe(false);

    // Trailing save settles -> flush resolves
    await act(async () => {
      resolveTrailingSave({ ...task, description: 'Draft v2 before quit' });
      await flushPromise;
    });

    expect(flushResolved).toBe(true);
    expect(screen.getByText('Auto-saved')).toBeInTheDocument();
  });
});
