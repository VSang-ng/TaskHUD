import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_HOTKEYS, HUD_OPACITY, HUD_TIMINGS } from '../lib/constants';
import { IpcError, ipc } from '../lib/ipc';
import type {
  HudBootstrapDto,
  HudSettingsDto,
  ProjectSummaryDto,
  TaskDto,
} from '../types/hud';
import { useHudStore } from './useHudStore';

vi.mock('../lib/ipc', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/ipc')>();
  return {
    ...actual,
    ipc: {
      hudBootstrap: vi.fn(),
      projectCreate: vi.fn(),
      projectUpdate: vi.fn(),
      projectUpdateContext: vi.fn(),
      projectDelete: vi.fn(),
      projectSetActive: vi.fn(),
      taskCreate: vi.fn(),
      taskUpdateTitle: vi.fn(),
      taskUpdateDetails: vi.fn(),
      taskToggleDone: vi.fn(),
      taskPinAsNext: vi.fn(),
      taskDelete: vi.fn(),
      taskReorder: vi.fn(),
      settingsUpdateOpacity: vi.fn(),
      settingsSetAutostart: vi.fn(),
      settingsUpdateHotkeys: vi.fn(),
      windowSetMode: vi.fn(),
      windowSetAlwaysOnTop: vi.fn(),
      windowSetShowInTaskbar: vi.fn(),
      windowSetGhostMode: vi.fn(),
      windowHideToTray: vi.fn(),
      windowRestorePrevFocus: vi.fn(),
      windowResetPosition: vi.fn(),
      windowResizeExpanded: vi.fn(),
      appOpenDataDir: vi.fn(),
      appQuit: vi.fn(),
      syncExportJson: vi.fn(),
      syncImportJson: vi.fn(),
      syncExportMarkdown: vi.fn(),
      syncImportMarkdown: vi.fn(),
      syncGetObsidianStatus: vi.fn(),
      syncSetObsidianVault: vi.fn(),
      syncTriggerNow: vi.fn(),
    },
  };
});

function makeSettings(overrides: Partial<HudSettingsDto> = {}): HudSettingsDto {
  return {
    activeProjectId: 'proj-1',
    hudMode: 'expanded',
    opacity: HUD_OPACITY.DEFAULT,
    alwaysOnTop: true,
    windowX: null,
    windowY: null,
    hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
    hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
    hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
    ghostMode: false,
    autostartEnabled: false,
    obsidianVaultDir: null,
    showInTaskbar: true,
    ...overrides,
  };
}

function makeTask(overrides: Partial<TaskDto> = {}): TaskDto {
  return {
    id: 'task-1',
    projectId: 'proj-1',
    title: 'Ship automated tests',
    description: 'Cover store and components',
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
    contextNote: 'src/stores/useHudStore.ts:42',
    sortOrder: 0,
    openTaskCount: 2,
    doneTaskCount: 0,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
    ...overrides,
  };
}

function resetStore(): void {
  useHudStore.getState().dismissUndoToast();
  useHudStore.setState({
    initialized: false,
    loading: false,
    error: null,
    settings: makeSettings({ activeProjectId: null }),
    projects: [],
    activeTasks: [],
    warnings: [],
    undoToast: null,
    selectedTaskId: null,
    switcherOpen: false,
    opacityOpen: false,
    settingsOpen: false,
    obsidianSyncStatus: null,
  });
}

describe('useHudStore', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetStore();
    document.documentElement.style.removeProperty('--hud-alpha');
  });

  afterEach(() => {
    useHudStore.getState().dismissUndoToast();
    vi.useRealTimers();
  });

  it('bootstrap() loads settings, projects, and activeTasks and sets --hud-alpha', async () => {
    const task = makeTask();
    const project = makeProject({ openTaskCount: 1, nextAction: task });
    const payload: HudBootstrapDto = {
      settings: makeSettings({ opacity: 0.84 }),
      projects: [project],
      activeTasks: [task],
      warnings: ['Shortcut warning'],
    };

    vi.mocked(ipc.hudBootstrap).mockResolvedValueOnce(payload);

    await useHudStore.getState().bootstrap();

    const state = useHudStore.getState();
    expect(state.initialized).toBe(true);
    expect(state.loading).toBe(false);
    expect(state.error).toBeNull();
    expect(state.settings.opacity).toBe(0.84);
    expect(state.projects).toEqual([project]);
    expect(state.activeTasks).toEqual([task]);
    expect(state.warnings).toEqual(['Shortcut warning']);
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '0.84',
    );
  });

  it('toggleTaskDone() opens 4s undoToast capturing previousWasPinned and undoLastComplete() restores pinned state', async () => {
    vi.useFakeTimers();

    const pinnedTask = makeTask({
      id: 'task-pinned',
      title: 'Fix auth race condition',
      isPinnedNext: true,
    });
    const completedTask: TaskDto = {
      ...pinnedTask,
      isDone: true,
      isPinnedNext: false,
      completedAt: Date.now(),
    };
    const projectAfterComplete = makeProject({
      openTaskCount: 0,
      doneTaskCount: 1,
      nextAction: null,
    });
    const projectAfterUndo = makeProject({
      openTaskCount: 1,
      doneTaskCount: 0,
      nextAction: pinnedTask,
    });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [makeProject({ openTaskCount: 1, nextAction: pinnedTask })],
      activeTasks: [pinnedTask],
    });

    vi.mocked(ipc.taskToggleDone)
      .mockResolvedValueOnce({
        project: projectAfterComplete,
        tasks: [completedTask],
        previousWasPinned: true,
      })
      .mockResolvedValueOnce({
        project: projectAfterUndo,
        tasks: [pinnedTask],
        previousWasPinned: false,
      });

    await useHudStore.getState().toggleTaskDone('task-pinned', true);

    const afterComplete = useHudStore.getState();
    expect(afterComplete.undoToast).not.toBeNull();
    expect(afterComplete.undoToast?.taskId).toBe('task-pinned');
    expect(afterComplete.undoToast?.title).toBe('Fix auth race condition');
    expect(afterComplete.undoToast?.previousWasPinned).toBe(true);
    expect(afterComplete.activeTasks[0]?.isDone).toBe(true);

    await useHudStore.getState().undoLastComplete();

    expect(ipc.taskToggleDone).toHaveBeenNthCalledWith(2, {
      id: 'task-pinned',
      isDone: false,
      restorePinned: true,
    });
    const afterUndo = useHudStore.getState();
    expect(afterUndo.undoToast).toBeNull();
    expect(afterUndo.activeTasks[0]?.isDone).toBe(false);
    expect(afterUndo.activeTasks[0]?.isPinnedNext).toBe(true);
  });

  it('toggleTaskDone() auto-clears undoToast after 4000ms', async () => {
    vi.useFakeTimers();

    const task = makeTask({ id: 'task-1', title: 'Write docs' });
    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [makeProject({ openTaskCount: 1, nextAction: task })],
      activeTasks: [task],
    });

    vi.mocked(ipc.taskToggleDone).mockResolvedValueOnce({
      project: makeProject({ openTaskCount: 0, doneTaskCount: 1 }),
      tasks: [{ ...task, isDone: true, completedAt: Date.now() }],
      previousWasPinned: false,
    });

    await useHudStore.getState().toggleTaskDone('task-1', true);
    expect(useHudStore.getState().undoToast).not.toBeNull();

    vi.advanceTimersByTime(HUD_TIMINGS.UNDO_DURATION_MS - 1);
    expect(useHudStore.getState().undoToast).not.toBeNull();

    vi.advanceTimersByTime(1);
    expect(useHudStore.getState().undoToast).toBeNull();
  });

  it('reorderTasks() applies optimistic ordering and rolls back cleanly on IPC error', async () => {
    const t1 = makeTask({ id: 't1', title: 'First', sortOrder: 0 });
    const t2 = makeTask({ id: 't2', title: 'Second', sortOrder: 100 });
    const t3 = makeTask({ id: 't3', title: 'Third', sortOrder: 200 });
    const initialProject = makeProject({
      openTaskCount: 3,
      nextAction: t1,
    });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [initialProject],
      activeTasks: [t1, t2, t3],
    });

    let rejectReorder!: (reason?: unknown) => void;
    const deferred = new Promise<TaskDto[]>((_resolve, reject) => {
      rejectReorder = reject;
    });
    vi.mocked(ipc.taskReorder).mockReturnValueOnce(deferred);

    const reorderPromise = useHudStore
      .getState()
      .reorderTasks(['t3', 't1', 't2']);

    // Verify optimistic order is applied immediately before IPC settles
    expect(useHudStore.getState().activeTasks.map((t) => t.id)).toEqual([
      't3',
      't1',
      't2',
    ]);
    expect(useHudStore.getState().projects[0]?.nextAction?.id).toBe('t3');

    rejectReorder(
      new IpcError({ code: 'DB_ERROR', message: 'SQLite busy' }),
    );
    await reorderPromise;

    // Rolled back to original order and error recorded
    expect(useHudStore.getState().activeTasks.map((t) => t.id)).toEqual([
      't1',
      't2',
      't3',
    ]);
    expect(useHudStore.getState().projects[0]?.nextAction?.id).toBe('t1');
    expect(useHudStore.getState().error).toEqual({
      code: 'DB_ERROR',
      message: 'SQLite busy',
    });
  });

  it('setOpacity() clamps values to [0.40, 1.00] and updates --hud-alpha', async () => {
    vi.mocked(ipc.settingsUpdateOpacity)
      .mockResolvedValueOnce(0.4)
      .mockResolvedValueOnce(1.0)
      .mockResolvedValueOnce(0.75);

    await useHudStore.getState().setOpacity(0.15);
    expect(ipc.settingsUpdateOpacity).toHaveBeenNthCalledWith(1, {
      opacity: 0.4,
    });
    expect(useHudStore.getState().settings.opacity).toBe(0.4);
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '0.40',
    );

    await useHudStore.getState().setOpacity(1.45);
    expect(ipc.settingsUpdateOpacity).toHaveBeenNthCalledWith(2, {
      opacity: 1.0,
    });
    expect(useHudStore.getState().settings.opacity).toBe(1.0);
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '1.00',
    );

    await useHudStore.getState().setOpacity(0.75);
    expect(useHudStore.getState().settings.opacity).toBe(0.75);
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '0.75',
    );
  });

  it('setShowInTaskbar() persists toggle and rolls back on IPC failure', async () => {
    vi.mocked(ipc.windowSetShowInTaskbar).mockResolvedValueOnce(false);

    await useHudStore.getState().setShowInTaskbar(false);
    expect(ipc.windowSetShowInTaskbar).toHaveBeenCalledWith({ enabled: false });
    expect(useHudStore.getState().settings.showInTaskbar).toBe(false);

    vi.mocked(ipc.windowSetShowInTaskbar).mockRejectedValueOnce(
      new IpcError({ code: 'WINDOW_ERROR', message: 'Taskbar error' }),
    );

    await useHudStore.getState().setShowInTaskbar(true);
    expect(useHudStore.getState().settings.showInTaskbar).toBe(false);
    expect(useHudStore.getState().error?.code).toBe('WINDOW_ERROR');
  });

  it('setGhostMode() updates ghostMode, closes popovers, and rolls back on error', async () => {
    useHudStore.setState({ opacityOpen: true, settingsOpen: true });
    vi.mocked(ipc.windowSetGhostMode).mockResolvedValueOnce(true);

    await useHudStore.getState().setGhostMode(true);
    expect(ipc.windowSetGhostMode).toHaveBeenCalledWith({ enabled: true });
    expect(useHudStore.getState().settings.ghostMode).toBe(true);
    expect(useHudStore.getState().opacityOpen).toBe(false);
    expect(useHudStore.getState().settingsOpen).toBe(false);

    vi.mocked(ipc.windowSetGhostMode).mockRejectedValueOnce(
      new IpcError({ code: 'WINDOW_ERROR', message: 'Ghost failed' }),
    );
    await useHudStore.getState().setGhostMode(false);
    expect(useHudStore.getState().settings.ghostMode).toBe(true);
    expect(useHudStore.getState().error?.message).toBe('Ghost failed');
  });

  it('updateHotkeys() persists hotkeys and surfaces warnings or errors', async () => {
    const nextHotkeys = {
      hotkeyToggle: 'Ctrl+Shift+H',
      hotkeySwitcher: 'Ctrl+Shift+Space',
      hotkeyGhost: 'Ctrl+Shift+G',
    };
    vi.mocked(ipc.settingsUpdateHotkeys).mockResolvedValueOnce([
      'Ghost hotkey already registered',
    ]);

    const res = await useHudStore.getState().updateHotkeys(nextHotkeys);
    expect(res).toEqual({
      ok: true,
      warnings: ['Ghost hotkey already registered'],
    });
    expect(useHudStore.getState().settings.hotkeyToggle).toBe('Ctrl+Shift+H');
    expect(useHudStore.getState().warnings).toEqual([
      'Ghost hotkey already registered',
    ]);

    vi.mocked(ipc.settingsUpdateHotkeys).mockRejectedValueOnce(
      new IpcError({
        code: 'SHORTCUT_CONFLICT',
        message: 'Duplicate hotkey combo',
      }),
    );

    const errRes = await useHudStore.getState().updateHotkeys(nextHotkeys);
    expect(errRes).toEqual({
      ok: false,
      warnings: [],
      error: 'Duplicate hotkey combo',
    });
  });

  it('updateTaskDetails() updates activeTasks, project summary, and matching undoToast title', async () => {
    const original = makeTask({
      id: 'task-1',
      title: 'Old title',
      description: 'Old details',
    });
    const updated: TaskDto = {
      ...original,
      title: 'New title',
      description: 'Updated details',
      updatedAt: original.updatedAt + 1000,
    };

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [makeProject({ openTaskCount: 1, nextAction: original })],
      activeTasks: [original],
      undoToast: {
        projectId: 'proj-1',
        taskId: 'task-1',
        title: 'Old title',
        previousWasPinned: false,
        expiresAt: Date.now() + 4000,
      },
    });

    vi.mocked(ipc.taskUpdateDetails).mockResolvedValueOnce(updated);

    const result = await useHudStore.getState().updateTaskDetails({
      id: 'task-1',
      title: 'New title',
      description: 'Updated details',
    });

    expect(result).toEqual(updated);
    expect(useHudStore.getState().activeTasks[0]).toEqual(updated);
    expect(useHudStore.getState().projects[0]?.nextAction?.title).toBe(
      'New title',
    );
    expect(useHudStore.getState().undoToast?.title).toBe('New title');
  });

  it('openTaskDetail() / closeTaskDetail() manages selectedTaskId and clears it on project switch, task delete, and switcher open', async () => {
    const task = makeTask({ id: 'task-1' });
    const proj1 = makeProject({ id: 'proj-1', openTaskCount: 1, nextAction: task });
    const proj2 = makeProject({ id: 'proj-2', name: 'Other', openTaskCount: 0 });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [proj1, proj2],
      activeTasks: [task],
      opacityOpen: true,
      settingsOpen: true,
    });

    useHudStore.getState().openTaskDetail('task-1');
    expect(useHudStore.getState().selectedTaskId).toBe('task-1');
    expect(useHudStore.getState().opacityOpen).toBe(false);
    expect(useHudStore.getState().settingsOpen).toBe(false);

    useHudStore.getState().closeTaskDetail();
    expect(useHudStore.getState().selectedTaskId).toBeNull();

    // Cleared on switcher open
    useHudStore.getState().openTaskDetail('task-1');
    useHudStore.getState().openSwitcher();
    expect(useHudStore.getState().switcherOpen).toBe(true);
    expect(useHudStore.getState().selectedTaskId).toBeNull();

    // Cleared on project switch
    useHudStore.getState().openTaskDetail('task-1');
    vi.mocked(ipc.projectSetActive).mockResolvedValueOnce({
      project: proj2,
      tasks: [],
    });
    await useHudStore.getState().setActiveProject('proj-2');
    expect(useHudStore.getState().selectedTaskId).toBeNull();

    // Cleared on task delete
    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      activeTasks: [task],
      selectedTaskId: 'task-1',
    });
    vi.mocked(ipc.taskDelete).mockResolvedValueOnce([]);
    await useHudStore.getState().deleteTask('task-1');
    expect(useHudStore.getState().selectedTaskId).toBeNull();
  });

  it('updateContextNote() returns updated project summary on success and null on IPC error', async () => {
    const original = makeProject({ contextNote: 'Old note' });
    const updated = makeProject({ contextNote: 'src/main.ts:12 — fixed' });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [original],
    });

    vi.mocked(ipc.projectUpdateContext).mockResolvedValueOnce(updated);

    const okResult = await useHudStore
      .getState()
      .updateContextNote('proj-1', 'src/main.ts:12 — fixed');
    expect(okResult).toEqual(updated);
    expect(useHudStore.getState().projects[0]?.contextNote).toBe(
      'src/main.ts:12 — fixed',
    );
    expect(useHudStore.getState().error).toBeNull();

    vi.mocked(ipc.projectUpdateContext).mockRejectedValueOnce(
      new IpcError({ code: 'DB_ERROR', message: 'Disk full' }),
    );

    const errResult = await useHudStore
      .getState()
      .updateContextNote('proj-1', 'Unsaved note');
    expect(errResult).toBeNull();
    expect(useHudStore.getState().error).toEqual({
      code: 'DB_ERROR',
      message: 'Disk full',
    });
  });

  it('refreshFromExternalChange() updates state silently without toggling loading to true', async () => {
    const task = makeTask({ id: 'task-ext', title: 'Synced from Obsidian' });
    const project = makeProject({ openTaskCount: 1, nextAction: task });

    useHudStore.setState({
      initialized: true,
      loading: false,
      selectedTaskId: 'task-removed',
    });

    const loadingTransitions: boolean[] = [];
    const unsubscribe = useHudStore.subscribe((state) => {
      loadingTransitions.push(state.loading);
    });

    vi.mocked(ipc.hudBootstrap).mockResolvedValueOnce({
      settings: makeSettings({ opacity: 0.78 }),
      projects: [project],
      activeTasks: [task],
      warnings: [],
    });

    await useHudStore.getState().refreshFromExternalChange();
    unsubscribe();

    expect(loadingTransitions.every((flag) => flag === false)).toBe(true);
    expect(useHudStore.getState().loading).toBe(false);
    expect(useHudStore.getState().activeTasks).toEqual([task]);
    expect(useHudStore.getState().selectedTaskId).toBeNull();
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '0.78',
    );
  });
});
