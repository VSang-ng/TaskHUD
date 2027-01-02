import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_HOTKEYS, HUD_TIMINGS } from '../../lib/constants';
import type { TaskDto, UndoToastState } from '../../types/hud';
import { DoneSection } from './DoneSection';
import { NextActionHero } from './NextActionHero';
import { SettingsPopover } from './SettingsPopover';
import { TaskQueue } from './TaskQueue';
import { UndoToast } from './UndoToast';

function makeTask(overrides: Partial<TaskDto> = {}): TaskDto {
  return {
    id: 'task-1',
    projectId: 'proj-1',
    title: 'Ship release notes',
    description: '',
    isDone: false,
    isPinnedNext: false,
    sortOrder: 0,
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    completedAt: null,
    ...overrides,
  };
}

describe('NextActionHero', () => {
  it('shows Pinned vs Auto · Top #1 badge and renders description preview when present', () => {
    const pinnedTask = makeTask({
      id: 'task-pinned',
      title: 'Fix hot-reload crash',
      description: 'Check watcher debounce in main.rs',
      isPinnedNext: true,
    });

    const { rerender } = render(
      <NextActionHero
        task={pinnedTask}
        onComplete={vi.fn()}
        onOpenDetail={vi.fn()}
      />,
    );

    expect(screen.getByText('Pinned')).toBeInTheDocument();
    expect(
      screen.getByText('Check watcher debounce in main.rs'),
    ).toBeInTheDocument();

    const autoTask = makeTask({
      id: 'task-auto',
      title: 'Write unit tests',
      description: '',
      isPinnedNext: false,
    });

    rerender(
      <NextActionHero
        task={autoTask}
        onComplete={vi.fn()}
        onOpenDetail={vi.fn()}
      />,
    );

    expect(screen.getByText('Auto · Top #1')).toBeInTheDocument();
    expect(
      screen.queryByText('Check watcher debounce in main.rs'),
    ).not.toBeInTheDocument();
  });

  it('opens detail view when clicking title and completes without opening detail when clicking checkbox', async () => {
    const user = userEvent.setup();
    const task = makeTask({
      id: 'task-hero',
      title: 'Audit IPC error codes',
    });
    const onComplete = vi.fn();
    const onOpenDetail = vi.fn();

    render(
      <NextActionHero
        task={task}
        onComplete={onComplete}
        onOpenDetail={onOpenDetail}
      />,
    );

    await user.click(screen.getByText('Audit IPC error codes'));
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledWith('task-hero');
    expect(onComplete).not.toHaveBeenCalled();

    onOpenDetail.mockClear();

    await user.click(
      screen.getByRole('button', {
        name: 'Mark Next Action complete: Audit IPC error codes',
      }),
    );
    expect(onComplete).toHaveBeenCalledTimes(1);
    expect(onComplete).toHaveBeenCalledWith('task-hero');
    expect(onOpenDetail).not.toHaveBeenCalled();
  });

  it('renders All tasks completed! empty state when task is null', () => {
    render(
      <NextActionHero
        task={null}
        hasAnyTasks={true}
        onComplete={vi.fn()}
      />,
    );

    expect(screen.getByText(/All tasks completed!/)).toBeInTheDocument();
  });
});

describe('TaskQueue & DoneSection', () => {
  it('opens detail view on click, renders description indicator only when description is non-empty, and pins as next', async () => {
    const user = userEvent.setup();
    const nextTask = makeTask({ id: 't-next', title: 'Current hero' });
    const withDesc = makeTask({
      id: 't-desc',
      title: 'Task with details',
      description: 'API endpoint notes',
      sortOrder: 100,
    });
    const withoutDesc = makeTask({
      id: 't-plain',
      title: 'Task without details',
      description: '   ',
      sortOrder: 200,
    });

    const onOpenDetail = vi.fn();
    const onPinAsNext = vi.fn();

    render(
      <TaskQueue
        tasks={[nextTask, withDesc, withoutDesc]}
        nextActionId="t-next"
        onToggleDone={vi.fn()}
        onPinAsNext={onPinAsNext}
        onUpdateTitle={vi.fn()}
        onDelete={vi.fn()}
        onOpenDetail={onOpenDetail}
        onReorder={vi.fn()}
      />,
    );

    // Description indicator rendered strictly once (for withDesc only)
    const indicators = screen.getAllByTitle(
      'Has description — click to view details',
    );
    expect(indicators).toHaveLength(1);

    await user.click(screen.getByText('Task with details'));
    expect(onOpenDetail).toHaveBeenCalledWith('t-desc');

    onOpenDetail.mockClear();
    await user.click(
      screen.getByRole('button', {
        name: 'Pin as Next Action: Task without details',
      }),
    );
    expect(onPinAsNext).toHaveBeenCalledWith('t-plain');
    expect(onOpenDetail).not.toHaveBeenCalled();
  });

  it('DoneSection is collapsed by default, expands on click, and shows description indicator only when non-empty', async () => {
    const user = userEvent.setup();
    const doneWithDesc = makeTask({
      id: 'd-1',
      title: 'Completed with spec',
      description: 'Archived decision log',
      isDone: true,
    });
    const doneWithoutDesc = makeTask({
      id: 'd-2',
      title: 'Completed quick fix',
      description: '',
      isDone: true,
    });
    const onOpenDetail = vi.fn();

    render(
      <DoneSection
        tasks={[doneWithDesc, doneWithoutDesc]}
        onToggleDone={vi.fn()}
        onDelete={vi.fn()}
        onOpenDetail={onOpenDetail}
      />,
    );

    const toggleButton = screen.getByRole('button', { name: /Done \(2\)/ });
    expect(toggleButton).toHaveAttribute('aria-expanded', 'false');

    await user.click(toggleButton);
    expect(toggleButton).toHaveAttribute('aria-expanded', 'true');

    expect(
      screen.getAllByTitle('Has description — click to view details'),
    ).toHaveLength(1);

    await user.click(screen.getByText('Completed with spec'));
    expect(onOpenDetail).toHaveBeenCalledWith('d-1');
  });
});

describe('UndoToast', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('invokes onUndo on Ctrl+Z outside inputs and ignores Ctrl+Z inside input/textarea', () => {
    const toast: UndoToastState = {
      projectId: 'proj-1',
      taskId: 'task-1',
      title: 'Finished task',
      previousWasPinned: true,
      expiresAt: Date.now() + HUD_TIMINGS.UNDO_DURATION_MS,
    };
    const onUndo = vi.fn();
    const onDismiss = vi.fn();

    render(
      <div>
        <input aria-label="Sample input" />
        <textarea aria-label="Sample textarea" />
        <UndoToast toast={toast} onUndo={onUndo} onDismiss={onDismiss} />
      </div>,
    );

    const input = screen.getByLabelText('Sample input');
    const textarea = screen.getByLabelText('Sample textarea');

    fireEvent.keyDown(input, { key: 'z', ctrlKey: true });
    fireEvent.keyDown(textarea, { key: 'z', ctrlKey: true });
    expect(onUndo).not.toHaveBeenCalled();

    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true });
    expect(onUndo).toHaveBeenCalledTimes(1);
  });

  it('resets auto-dismiss timer cleanly when toast expiresAt changes without resetting on title/callback updates', () => {
    vi.useFakeTimers();
    vi.setSystemTime(10_000);

    const onUndo = vi.fn();
    const onDismiss = vi.fn();
    const firstToast: UndoToastState = {
      projectId: 'proj-1',
      taskId: 'task-1',
      title: 'Original title',
      previousWasPinned: false,
      expiresAt: Date.now() + HUD_TIMINGS.UNDO_DURATION_MS,
    };

    const { rerender } = render(
      <UndoToast toast={firstToast} onUndo={onUndo} onDismiss={onDismiss} />,
    );

    // Advance 2500ms; editing the title with a fresh onDismiss closure must NOT reset countdown
    act(() => {
      vi.advanceTimersByTime(2500);
    });
    const onDismissUpdated = vi.fn();
    rerender(
      <UndoToast
        toast={{ ...firstToast, title: 'Renamed title' }}
        onUndo={onUndo}
        onDismiss={onDismissUpdated}
      />,
    );

    // Replacing the toast with a new expiresAt (even for the same taskId) MUST reset the timer
    const refreshedToast: UndoToastState = {
      ...firstToast,
      title: 'Retried task',
      expiresAt: Date.now() + HUD_TIMINGS.UNDO_DURATION_MS,
    };
    rerender(
      <UndoToast
        toast={refreshedToast}
        onUndo={onUndo}
        onDismiss={onDismissUpdated}
      />,
    );

    // Passing the original 4000ms mark (1500ms later) must NOT fire early
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(onDismiss).not.toHaveBeenCalled();
    expect(onDismissUpdated).not.toHaveBeenCalled();

    // Advancing the remaining 2000ms fires the refreshed timer exactly once
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(onDismiss).not.toHaveBeenCalled();
    expect(onDismissUpdated).toHaveBeenCalledTimes(1);
  });
});

describe('SettingsPopover', () => {
  function renderSettings(overrides: Partial<Parameters<typeof SettingsPopover>[0]> = {}) {
    const props: Parameters<typeof SettingsPopover>[0] = {
      open: true,
      ghostMode: false,
      autostartEnabled: false,
      showInTaskbar: true,
      hotkeys: {
        hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
        hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
        hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
      },
      obsidianVaultDir: null,
      obsidianSyncStatus: {
        enabled: false,
        vaultDir: null,
        lastSyncedAt: null,
        syncedFiles: 0,
      },
      onToggleGhostMode: vi.fn(),
      onToggleAutostart: vi.fn(),
      onToggleShowInTaskbar: vi.fn(),
      onQuitApp: vi.fn(),
      onUpdateHotkeys: vi
        .fn()
        .mockResolvedValue({ ok: true, warnings: [] }),
      onLoadObsidianStatus: vi.fn().mockResolvedValue(null),
      onSetObsidianVault: vi.fn().mockResolvedValue(null),
      onTriggerObsidianSync: vi.fn().mockResolvedValue(null),
      onExportJson: vi.fn().mockResolvedValue(null),
      onImportJson: vi.fn().mockResolvedValue(null),
      onExportMarkdown: vi.fn().mockResolvedValue(null),
      onImportMarkdown: vi.fn().mockResolvedValue(null),
      onClose: vi.fn(),
      ...overrides,
    };

    render(<SettingsPopover {...props} />);
    return props;
  }

  it('switches between General & Hotkeys and Backup & Obsidian tabs', async () => {
    const user = userEvent.setup();
    const props = renderSettings();

    const generalTab = screen.getByRole('tab', { name: 'General & Hotkeys' });
    const syncTab = screen.getByRole('tab', { name: 'Backup & Obsidian' });

    expect(generalTab).toHaveAttribute('aria-selected', 'true');
    expect(syncTab).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByText('Ghost Click-Through Mode')).toBeInTheDocument();

    await user.click(syncTab);

    expect(syncTab).toHaveAttribute('aria-selected', 'true');
    expect(generalTab).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByText('Obsidian 2-Way Mirror')).toBeInTheDocument();
    expect(screen.getByText('Manual Backup & Restore')).toBeInTheDocument();
    expect(props.onLoadObsidianStatus).toHaveBeenCalled();

    await user.click(generalTab);
    expect(generalTab).toHaveAttribute('aria-selected', 'true');
  });

  it('toggles Ghost Mode, Taskbar, and Autostart switches and invokes onQuitApp', async () => {
    const user = userEvent.setup();
    const props = renderSettings();

    await user.click(
      screen.getByRole('switch', { name: 'Toggle Ghost Click-Through Mode' }),
    );
    expect(props.onToggleGhostMode).toHaveBeenCalledTimes(1);

    await user.click(
      screen.getByRole('switch', { name: 'Show Icon in Taskbar' }),
    );
    expect(props.onToggleShowInTaskbar).toHaveBeenCalledTimes(1);

    await user.click(
      screen.getByRole('switch', { name: 'Start with Windows' }),
    );
    expect(props.onToggleAutostart).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'Quit TaskHUD' }));
    expect(props.onQuitApp).toHaveBeenCalledTimes(1);
  });

  it('rejects duplicate hotkeys inline without calling onUpdateHotkeys', async () => {
    const user = userEvent.setup();
    const props = renderSettings();

    const switcherInput = screen.getByLabelText('Quick Switcher');
    await user.clear(switcherInput);
    await user.type(switcherInput, DEFAULT_HOTKEYS.TOGGLE);

    await user.click(screen.getByRole('button', { name: 'Save Hotkeys' }));

    expect(
      screen.getByRole('alert'),
    ).toHaveTextContent('All 3 hotkeys must be unique.');
    expect(props.onUpdateHotkeys).not.toHaveBeenCalled();
  });
});
