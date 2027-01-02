import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../App';
import { DEFAULT_HOTKEYS, HUD_TIMINGS } from '../../lib/constants';
import { ipc } from '../../lib/ipc';
import { useHudStore } from '../../stores/useHudStore';
import type {
  ActivityLogDto,
  ProjectSummaryDto,
  TaskDto,
  UndoToastState,
} from '../../types/hud';
import { ActivityLogDrawer } from './ActivityLogDrawer';
import { DoneSection } from './DoneSection';
import { ExpandedCard } from './ExpandedCard';
import { NextActionHero } from './NextActionHero';
import { ProjectStrip } from './ProjectStrip';
import { TaskDetailView } from './TaskDetailView';
import { TaskQueue } from './TaskQueue';
import { UndoToast } from './UndoToast';

function makeTask(overrides: Partial<TaskDto> = {}): TaskDto {
  return {
    id: 'task-1',
    projectId: 'proj-1',
    parentTaskId: null,
    title: 'Ship v1.6',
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

function makeProject(
  overrides: Partial<ProjectSummaryDto> = {},
): ProjectSummaryDto {
  return {
    id: 'proj-1',
    name: 'TaskHUD',
    color: '#F59E0B',
    status: 'active',
    contextNote: '',
    workspacePath: null,
    sortOrder: 0,
    openTaskCount: 2,
    doneTaskCount: 0,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
    ...overrides,
  };
}

describe('v1.6 Subtasks UI, Workspace Path, and Activity Log', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    useHudStore.getState().dismissUndoToast();
    cleanup();
  });

  it('filters subtasks out of TaskQueue and DoneSection while showing compact subtask counter pills on parents', () => {
    const hero = makeTask({ id: 'root-hero', title: 'Hero Root', sortOrder: 0 });
    const queued = makeTask({
      id: 'root-queue',
      title: 'Queued Root',
      sortOrder: 100,
    });
    const doneRoot = makeTask({
      id: 'root-done',
      title: 'Done Root',
      isDone: true,
      completedAt: 10,
    });
    const sub1 = makeTask({
      id: 'sub-1',
      parentTaskId: 'root-queue',
      title: 'Hidden Open Subtask',
      isDone: false,
      sortOrder: 100,
    });
    const sub2 = makeTask({
      id: 'sub-2',
      parentTaskId: 'root-queue',
      title: 'Hidden Done Subtask',
      isDone: true,
      sortOrder: 200,
      completedAt: 20,
    });
    const heroSub = makeTask({
      id: 'sub-hero',
      parentTaskId: 'root-hero',
      title: 'Hero Subtask',
      isDone: false,
      sortOrder: 100,
    });

    const allTasks = [hero, queued, doneRoot, sub1, sub2, heroSub];

    render(
      <div>
        <NextActionHero
          task={hero}
          subtaskCount={{ done: 0, total: 1 }}
          onComplete={vi.fn()}
        />
        <TaskQueue
          tasks={allTasks}
          nextActionId="root-hero"
          onToggleDone={vi.fn()}
          onPinAsNext={vi.fn()}
          onUpdateTitle={vi.fn()}
          onDelete={vi.fn()}
          onOpenDetail={vi.fn()}
          onReorder={vi.fn()}
        />
        <DoneSection
          tasks={allTasks}
          onToggleDone={vi.fn()}
          onDelete={vi.fn()}
          onOpenDetail={vi.fn()}
        />
      </div>,
    );

    // Root tasks appear; subtasks must NEVER appear as standalone items
    expect(screen.getByText('Hero Root')).toBeInTheDocument();
    expect(screen.getByText('Queued Root')).toBeInTheDocument();
    expect(screen.queryByText('Hidden Open Subtask')).not.toBeInTheDocument();
    expect(screen.queryByText('Hidden Done Subtask')).not.toBeInTheDocument();
    expect(screen.queryByText('Hero Subtask')).not.toBeInTheDocument();

    // Compact subtask counter pills shown on Hero (0/1) and Queued Root (1/2)
    expect(screen.getByText('0/1')).toBeInTheDocument();
    expect(screen.getByText('1/2')).toBeInTheDocument();
    expect(screen.getByText('Up Next (1)')).toBeInTheDocument();
    expect(screen.getByText('Done (1)')).toBeInTheDocument();
  });

  it('TaskDetailView renders 1-level Subtasks section for root tasks and hides it for subtasks', async () => {
    const user = userEvent.setup();
    const root = makeTask({ id: 'root-1', title: 'Build v1.6 UI' });
    const subOpen = makeTask({
      id: 'sub-1',
      parentTaskId: 'root-1',
      title: 'Add subtask checklist',
      isDone: false,
      sortOrder: 100,
    });
    const subDone = makeTask({
      id: 'sub-2',
      parentTaskId: 'root-1',
      title: 'Wire Tauri commands',
      isDone: true,
      sortOrder: 200,
    });

    const onCreateSubtask = vi.fn().mockResolvedValue(
      makeTask({
        id: 'sub-3',
        parentTaskId: 'root-1',
        title: 'Write tests',
      }),
    );
    const onToggleSubtaskDone = vi.fn();
    const onDeleteSubtask = vi.fn();

    const { rerender } = render(
      <TaskDetailView
        task={root}
        isNextAction={true}
        subtasks={[subDone, subOpen]}
        onBack={vi.fn()}
        onUpdateDetails={vi.fn()}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
        onCreateSubtask={onCreateSubtask}
        onToggleSubtaskDone={onToggleSubtaskDone}
        onDeleteSubtask={onDeleteSubtask}
      />,
    );

    expect(screen.getByRole('region', { name: 'Subtasks' })).toBeInTheDocument();
    expect(screen.getByText('1/2')).toBeInTheDocument();

    // Toggle open subtask -> done
    await user.click(
      screen.getByRole('button', {
        name: 'Complete subtask: Add subtask checklist',
      }),
    );
    expect(onToggleSubtaskDone).toHaveBeenCalledWith('sub-1', true);

    // Delete subtask
    await user.click(
      screen.getByRole('button', {
        name: 'Delete subtask: Wire Tauri commands',
      }),
    );
    expect(onDeleteSubtask).toHaveBeenCalledWith('sub-2');

    // Inline add subtask
    const input = screen.getByRole('textbox', { name: 'Add subtask' });
    await user.type(input, 'Write tests{Enter}');
    expect(onCreateSubtask).toHaveBeenCalledWith('root-1', 'Write tests');
    await waitFor(() => {
      expect(input).toHaveValue('');
    });

    // Subtask viewed in detail MUST NOT show nested Subtasks section or Pin button
    rerender(
      <TaskDetailView
        task={subOpen}
        isNextAction={false}
        subtasks={[]}
        onBack={vi.fn()}
        onUpdateDetails={vi.fn()}
        onToggleDone={vi.fn()}
        onPinAsNext={vi.fn()}
        onDelete={vi.fn()}
        onCreateSubtask={onCreateSubtask}
      />,
    );
    expect(
      screen.queryByRole('region', { name: 'Subtasks' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: 'Pin as Next Action' }),
    ).not.toBeInTheDocument();
  });

  it('UndoToast displays Auto-completed parent summary and triggers onUndo', async () => {
    const user = userEvent.setup();
    const onUndo = vi.fn();
    const toast: UndoToastState = {
      projectId: 'proj-1',
      taskId: 'sub-last',
      title: 'Final checklist item',
      previousWasPinned: false,
      autoCompletedParentId: 'root-1',
      autoCompletedParentTitle: 'Release v1.6',
      parentPreviousWasPinned: true,
      expiresAt: Date.now() + HUD_TIMINGS.UNDO_DURATION_MS,
    };

    render(<UndoToast toast={toast} onUndo={onUndo} onDismiss={vi.fn()} />);

    expect(screen.getByText('Auto-completed: Release v1.6')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Undo/i }));
    expect(onUndo).toHaveBeenCalledTimes(1);
  });

  it('ProjectStrip binds and clears project workspacePath inside Manage Projects edit form', async () => {
    const user = userEvent.setup();
    const project = makeProject({
      id: 'proj-1',
      name: 'TaskHUD',
      workspacePath: 'D:\\Projects\\TaskHUD',
    });
    const onUpdateProject = vi.fn().mockResolvedValue(project);
    const onSetWorkspacePath = vi
      .fn()
      .mockResolvedValue({ ...project, workspacePath: 'D:\\Work\\NewRepo' });

    render(
      <ProjectStrip
        projects={[project]}
        activeProjectId="proj-1"
        onSelectProject={vi.fn()}
        onCreateProject={vi.fn()}
        onUpdateProject={onUpdateProject}
        onSetWorkspacePath={onSetWorkspacePath}
        onDeleteProject={vi.fn()}
      />,
    );

    // Open project manager
    await user.click(
      screen.getByTitle('Manage projects (Active / Paused / Done)'),
    );
    expect(
      screen.getByTitle('Workspace: D:\\Projects\\TaskHUD'),
    ).toBeInTheDocument();

    // Edit project and change workspace path
    await user.click(screen.getByRole('button', { name: 'Edit TaskHUD' }));
    const wsInput = screen.getByRole('textbox', { name: 'Workspace path' });
    expect(wsInput).toHaveValue('D:\\Projects\\TaskHUD');

    await user.click(
      screen.getByRole('button', { name: 'Clear workspace path' }),
    );
    expect(wsInput).toHaveValue('');

    await user.type(wsInput, 'D:\\Work\\NewRepo');
    await user.click(screen.getByRole('button', { name: 'Save' }));

    expect(onUpdateProject).toHaveBeenCalledWith({
      id: 'proj-1',
      name: 'TaskHUD',
      color: '#F59E0B',
      status: 'active',
    });
    expect(onSetWorkspacePath).toHaveBeenCalledWith(
      'proj-1',
      'D:\\Work\\NewRepo',
    );
  });

  it('ActivityLogDrawer renders entries, logs quick notes, and closes on Escape', async () => {
    const user = userEvent.setup();
    const project = makeProject();
    const logs: ActivityLogDto[] = [
      {
        id: 'log-1',
        projectId: 'proj-1',
        taskId: 'task-1',
        eventType: 'parent_auto_completed',
        source: 'hud',
        summary: "Auto-completed parent 'Ship v1.6' after finishing last subtask",
        createdAt: Date.now() - 120_000,
      },
      {
        id: 'log-2',
        projectId: 'proj-1',
        taskId: null,
        eventType: 'checkpoint',
        source: 'claude-code',
        summary: 'Finished schema v4 migration',
        createdAt: Date.now() - 3_600_000,
      },
    ];
    const onClose = vi.fn();
    const onLogNote = vi.fn().mockResolvedValue({
      id: 'log-3',
      projectId: 'proj-1',
      taskId: null,
      eventType: 'note',
      source: 'hud',
      summary: 'Ready for code review',
      createdAt: Date.now(),
    });

    render(
      <ActivityLogDrawer
        open={true}
        project={project}
        logs={logs}
        loading={false}
        onClose={onClose}
        onRefresh={vi.fn()}
        onLogNote={onLogNote}
      />,
    );

    expect(
      screen.getByText(
        "Auto-completed parent 'Ship v1.6' after finishing last subtask",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText('claude-code')).toBeInTheDocument();
    expect(screen.getByText('auto-done')).toBeInTheDocument();

    const input = screen.getByRole('textbox', { name: 'Log activity note' });
    await user.type(input, 'Ready for code review{Enter}');
    expect(onLogNote).toHaveBeenCalledWith('Ready for code review');
    await waitFor(() => {
      expect(input).toHaveValue('');
    });

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('ExpandedCard toggles ActivityLogDrawer via ProjectStrip history button', async () => {
    const user = userEvent.setup();
    const onToggleActivity = vi.fn();
    const project = makeProject();

    const { rerender } = render(
      <ExpandedCard
        projects={[project]}
        activeProjectId="proj-1"
        opacity={0.92}
        opacityOpen={false}
        settingsOpen={false}
        alwaysOnTop={true}
        ghostMode={false}
        autostartEnabled={false}
        showInTaskbar={true}
        hotkeys={{
          hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
          hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
          hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
        }}
        obsidianVaultDir={null}
        obsidianSyncStatus={null}
        warnings={[]}
        activityOpen={false}
        activityLogs={[]}
        activityLoading={false}
        onToggleActivity={onToggleActivity}
        onCloseActivity={vi.fn()}
        onToggleOpacityPopover={vi.fn()}
        onCloseOpacityPopover={vi.fn()}
        onChangeOpacity={vi.fn()}
        onToggleSettings={vi.fn()}
        onCloseSettings={vi.fn()}
        onToggleGhostMode={vi.fn()}
        onToggleAutostart={vi.fn()}
        onToggleShowInTaskbar={vi.fn()}
        onQuitApp={vi.fn()}
        onUpdateHotkeys={vi.fn().mockResolvedValue({ ok: true, warnings: [] })}
        onLoadObsidianStatus={vi.fn().mockResolvedValue(null)}
        onSetObsidianVault={vi.fn().mockResolvedValue(null)}
        onTriggerObsidianSync={vi.fn().mockResolvedValue(null)}
        onExportJson={vi.fn().mockResolvedValue(null)}
        onImportJson={vi.fn().mockResolvedValue(null)}
        onExportMarkdown={vi.fn().mockResolvedValue(null)}
        onImportMarkdown={vi.fn().mockResolvedValue(null)}
        onToggleAlwaysOnTop={vi.fn()}
        onCollapseToPill={vi.fn()}
        onHideToTray={vi.fn()}
        onSelectProject={vi.fn()}
        onCreateProject={vi.fn()}
        onUpdateProject={vi.fn()}
        onDeleteProject={vi.fn()}
        onDismissWarning={vi.fn()}
      >
        <div>Body</div>
      </ExpandedCard>,
    );

    expect(
      screen.queryByRole('region', { name: 'Project Activity Log' }),
    ).not.toBeInTheDocument();

    await user.click(
      screen.getByRole('button', { name: 'Toggle activity log' }),
    );
    expect(onToggleActivity).toHaveBeenCalledTimes(1);

    rerender(
      <ExpandedCard
        projects={[project]}
        activeProjectId="proj-1"
        opacity={0.92}
        opacityOpen={false}
        settingsOpen={false}
        alwaysOnTop={true}
        ghostMode={false}
        autostartEnabled={false}
        showInTaskbar={true}
        hotkeys={{
          hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
          hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
          hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
        }}
        obsidianVaultDir={null}
        obsidianSyncStatus={null}
        warnings={[]}
        activityOpen={true}
        activityLogs={[]}
        activityLoading={false}
        onToggleActivity={onToggleActivity}
        onCloseActivity={vi.fn()}
        onToggleOpacityPopover={vi.fn()}
        onCloseOpacityPopover={vi.fn()}
        onChangeOpacity={vi.fn()}
        onToggleSettings={vi.fn()}
        onCloseSettings={vi.fn()}
        onToggleGhostMode={vi.fn()}
        onToggleAutostart={vi.fn()}
        onToggleShowInTaskbar={vi.fn()}
        onQuitApp={vi.fn()}
        onUpdateHotkeys={vi.fn().mockResolvedValue({ ok: true, warnings: [] })}
        onLoadObsidianStatus={vi.fn().mockResolvedValue(null)}
        onSetObsidianVault={vi.fn().mockResolvedValue(null)}
        onTriggerObsidianSync={vi.fn().mockResolvedValue(null)}
        onExportJson={vi.fn().mockResolvedValue(null)}
        onImportJson={vi.fn().mockResolvedValue(null)}
        onExportMarkdown={vi.fn().mockResolvedValue(null)}
        onImportMarkdown={vi.fn().mockResolvedValue(null)}
        onToggleAlwaysOnTop={vi.fn()}
        onCollapseToPill={vi.fn()}
        onHideToTray={vi.fn()}
        onSelectProject={vi.fn()}
        onCreateProject={vi.fn()}
        onUpdateProject={vi.fn()}
        onDeleteProject={vi.fn()}
        onDismissWarning={vi.fn()}
      >
        <div>Body</div>
      </ExpandedCard>,
    );

    expect(
      screen.getByRole('region', { name: 'Project Activity Log' }),
    ).toBeInTheDocument();
  });

  it('App end-to-end: completing last subtask triggers parent auto-complete UndoToast and atomic taskUndoAutoComplete', async () => {
    const parent = makeTask({
      id: 'root-1',
      title: 'Release v1.6',
      isPinnedNext: true,
    });
    const lastSub = makeTask({
      id: 'sub-1',
      parentTaskId: 'root-1',
      title: 'Run verification suite',
    });
    const proj = makeProject({
      id: 'proj-1',
      openTaskCount: 2,
      doneTaskCount: 0,
      nextAction: parent,
    });

    useHudStore.setState((state) => ({
      initialized: true,
      bootstrap: async () => {},
      projects: [proj],
      activeTasks: [parent, lastSub],
      selectedTaskId: 'root-1',
      undoToast: null,
      activityOpen: false,
      activityLogs: [],
      settings: {
        ...state.settings,
        hudMode: 'expanded',
        activeProjectId: 'proj-1',
      },
    }));

    const completedParent: TaskDto = {
      ...parent,
      isDone: true,
      isPinnedNext: false,
      completedAt: Date.now(),
    };
    const completedSub: TaskDto = {
      ...lastSub,
      isDone: true,
      completedAt: Date.now(),
    };

    const toggleSpy = vi.spyOn(ipc, 'taskToggleDone').mockResolvedValueOnce({
      project: { ...proj, openTaskCount: 0, doneTaskCount: 2, nextAction: null },
      tasks: [completedParent, completedSub],
      previousWasPinned: false,
      autoCompletedParentId: 'root-1',
      parentPreviousWasPinned: true,
    });
    const undoAutoSpy = vi
      .spyOn(ipc, 'taskUndoAutoComplete')
      .mockResolvedValueOnce({
        project: proj,
        tasks: [parent, lastSub],
        previousWasPinned: false,
        autoCompletedParentId: null,
        parentPreviousWasPinned: false,
      });

    const user = userEvent.setup();
    render(<App />);

    await user.click(
      screen.getByRole('button', {
        name: 'Complete subtask: Run verification suite',
      }),
    );

    await waitFor(() => {
      expect(toggleSpy).toHaveBeenCalledWith({
        id: 'sub-1',
        isDone: true,
      });
      expect(
        screen.getByText('Auto-completed: Release v1.6'),
      ).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /Undo/i }));

    await waitFor(() => {
      expect(undoAutoSpy).toHaveBeenCalledWith({
        subtaskId: 'sub-1',
        autoCompletedParentId: 'root-1',
        parentPreviousWasPinned: true,
      });
    });

    act(() => {
      useHudStore.getState().closeTaskDetail();
    });
  });
});
