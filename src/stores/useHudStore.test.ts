import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_HOTKEYS, HUD_OPACITY, HUD_TIMINGS } from '../lib/constants';
import { registerFlushHandler } from '../lib/flushRegistry';
import { IpcError, ipc } from '../lib/ipc';
import type {
  ActivityLogDto,
  HudBootstrapDto,
  HudSettingsDto,
  ProjectSummaryDto,
  TaskDto,
} from '../types/hud';
import { computeNextAction, useHudStore } from './useHudStore';

vi.mock('../lib/ipc', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/ipc')>();
  return {
    ...actual,
    ipc: {
      hudBootstrap: vi.fn(),
      projectCreate: vi.fn(),
      projectUpdate: vi.fn(),
      projectUpdateContext: vi.fn(),
      projectSetWorkspacePath: vi.fn(),
      projectDelete: vi.fn(),
      projectSetActive: vi.fn(),
      taskCreate: vi.fn(),
      taskCreateSubtask: vi.fn(),
      taskBreakDown: vi.fn(),
      taskUpdateTitle: vi.fn(),
      taskUpdateDetails: vi.fn(),
      taskToggleDone: vi.fn(),
      taskUndoAutoComplete: vi.fn(),
      taskPinAsNext: vi.fn(),
      taskDelete: vi.fn(),
      taskReorder: vi.fn(),
      activityList: vi.fn(),
      activityLog: vi.fn(),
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
    activityOpen: false,
    activityLogs: [],
    activityLoading: false,
    activityLoadedProjectId: null,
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

  it('setActiveProject() ignores out-of-order slower A response after switching A -> B', async () => {
    const taskA = makeTask({ id: 'task-a', projectId: 'proj-a', title: 'Task A' });
    const taskB = makeTask({ id: 'task-b', projectId: 'proj-b', title: 'Task B' });
    const projA = makeProject({ id: 'proj-a', name: 'Project A', openTaskCount: 1, nextAction: taskA });
    const projB = makeProject({ id: 'proj-b', name: 'Project B', openTaskCount: 1, nextAction: taskB });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-0' }),
      projects: [projA, projB],
      activeTasks: [],
    });

    let resolveA!: (value: { project: ProjectSummaryDto; tasks: TaskDto[] }) => void;
    let resolveB!: (value: { project: ProjectSummaryDto; tasks: TaskDto[] }) => void;
    const deferredA = new Promise<{ project: ProjectSummaryDto; tasks: TaskDto[] }>((resolve) => {
      resolveA = resolve;
    });
    const deferredB = new Promise<{ project: ProjectSummaryDto; tasks: TaskDto[] }>((resolve) => {
      resolveB = resolve;
    });

    vi.mocked(ipc.projectSetActive)
      .mockReturnValueOnce(deferredA)
      .mockReturnValueOnce(deferredB);

    const switchA = useHudStore.getState().setActiveProject('proj-a');
    const switchB = useHudStore.getState().setActiveProject('proj-b');

    resolveB({ project: projB, tasks: [taskB] });
    await switchB;
    expect(useHudStore.getState().settings.activeProjectId).toBe('proj-b');
    expect(useHudStore.getState().activeTasks).toEqual([taskB]);

    // Stale A settles late -> must NOT overwrite B
    resolveA({ project: projA, tasks: [taskA] });
    await switchA;

    expect(useHudStore.getState().settings.activeProjectId).toBe('proj-b');
    expect(useHudStore.getState().activeTasks).toEqual([taskB]);
  });

  it('reorderTasks() failure after switching to project B does not clobber B tasks or unrelated projects', async () => {
    const a1 = makeTask({ id: 'a1', projectId: 'proj-a', title: 'A1', sortOrder: 0 });
    const a2 = makeTask({ id: 'a2', projectId: 'proj-a', title: 'A2', sortOrder: 100 });
    const b1 = makeTask({ id: 'b1', projectId: 'proj-b', title: 'B1', sortOrder: 0 });

    const projA = makeProject({
      id: 'proj-a',
      name: 'Project A',
      openTaskCount: 2,
      nextAction: a1,
    });
    const projB = makeProject({
      id: 'proj-b',
      name: 'Project B',
      openTaskCount: 1,
      nextAction: b1,
    });
    const projBUpdated = makeProject({
      id: 'proj-b',
      name: 'Project B Updated',
      contextNote: 'Fresh note on B',
      openTaskCount: 1,
      nextAction: b1,
    });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-a' }),
      projects: [projA, projB],
      activeTasks: [a1, a2],
    });

    let rejectReorder!: (reason?: unknown) => void;
    const deferredReorder = new Promise<TaskDto[]>((_resolve, reject) => {
      rejectReorder = reject;
    });
    vi.mocked(ipc.taskReorder).mockReturnValueOnce(deferredReorder);
    vi.mocked(ipc.projectSetActive).mockResolvedValueOnce({
      project: projBUpdated,
      tasks: [b1],
    });

    const reorderPromise = useHudStore.getState().reorderTasks(['a2', 'a1']);
    expect(useHudStore.getState().projects[0]?.nextAction?.id).toBe('a2');

    // User switches to project B while project A reorder is still in flight
    await useHudStore.getState().setActiveProject('proj-b');
    expect(useHudStore.getState().settings.activeProjectId).toBe('proj-b');
    expect(useHudStore.getState().activeTasks).toEqual([b1]);

    // Project A reorder fails
    rejectReorder(new IpcError({ code: 'DB_ERROR', message: 'Reorder failed' }));
    await reorderPromise;

    const state = useHudStore.getState();
    // Active tasks for project B must remain intact
    expect(state.settings.activeProjectId).toBe('proj-b');
    expect(state.activeTasks).toEqual([b1]);
    // Unrelated project B summary must NOT be clobbered with pre-switch snapshot
    expect(state.projects.find((p) => p.id === 'proj-b')).toEqual(projBUpdated);
    // Affected project A summary rolls back to original nextAction
    expect(state.projects.find((p) => p.id === 'proj-a')?.nextAction?.id).toBe('a1');
    expect(state.error).toEqual({ code: 'DB_ERROR', message: 'Reorder failed' });
  });

  it('refreshFromExternalChange() drops stale snapshot when a local mutation overlaps and runs one coalesced follow-up refresh', async () => {
    const initialTask = makeTask({ id: 't-init', title: 'Initial' });
    const createdTask = makeTask({ id: 't-local', title: 'Local task' });
    const syncedTask = makeTask({ id: 't-synced', title: 'Local + external' });

    const projInitial = makeProject({ openTaskCount: 1, nextAction: initialTask });
    const projSynced = makeProject({
      openTaskCount: 2,
      nextAction: createdTask,
    });

    useHudStore.setState({
      initialized: true,
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [projInitial],
      activeTasks: [initialTask],
    });

    let resolveStaleRefresh!: (value: HudBootstrapDto) => void;
    const staleRefreshPromise = new Promise<HudBootstrapDto>((resolve) => {
      resolveStaleRefresh = resolve;
    });

    let resolveCreateTask!: (value: TaskDto) => void;
    const createTaskPromise = new Promise<TaskDto>((resolve) => {
      resolveCreateTask = resolve;
    });

    let resolveFollowUpRefresh!: (value: HudBootstrapDto) => void;
    const followUpRefreshPromise = new Promise<HudBootstrapDto>((resolve) => {
      resolveFollowUpRefresh = resolve;
    });

    vi.mocked(ipc.hudBootstrap)
      .mockReturnValueOnce(staleRefreshPromise)
      .mockReturnValueOnce(followUpRefreshPromise);
    vi.mocked(ipc.taskCreate).mockReturnValueOnce(createTaskPromise);

    // 1. Start external refresh before local mutation
    const refresh1 = useHudStore.getState().refreshFromExternalChange();

    // 2. Start local mutation while refresh1 is in flight
    const createPromise = useHudStore.getState().createTask('Local task');

    // 3. Stale refresh resolves while local mutation is still in flight -> dropped, coalesced
    resolveStaleRefresh({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [projInitial],
      activeTasks: [initialTask],
      warnings: [],
    });
    await refresh1;

    // Coalesced follow-up refresh must NOT have started while local mutation is still in flight
    expect(ipc.hudBootstrap).toHaveBeenCalledTimes(1);

    // 4. Local mutation finishes -> local state updated and single coalesced follow-up refresh starts
    resolveCreateTask(createdTask);
    await createPromise;

    expect(useHudStore.getState().activeTasks.map((t) => t.id)).toEqual([
      't-init',
      't-local',
    ]);
    expect(ipc.hudBootstrap).toHaveBeenCalledTimes(2);

    // 5. Coalesced follow-up refresh resolves and applies fresh combined snapshot
    resolveFollowUpRefresh({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [projSynced],
      activeTasks: [createdTask, syncedTask],
      warnings: [],
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(useHudStore.getState().activeTasks).toEqual([
      createdTask,
      syncedTask,
    ]);
  });

  it('undoLastComplete() restores undoToast when IPC fails', async () => {
    vi.useFakeTimers();

    const task = makeTask({ id: 'task-undo-fail', title: 'Fragile task', isDone: true });
    const toast = {
      projectId: 'proj-1',
      taskId: 'task-undo-fail',
      title: 'Fragile task',
      previousWasPinned: true,
      expiresAt: Date.now() + HUD_TIMINGS.UNDO_DURATION_MS,
    };

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [makeProject({ openTaskCount: 0, doneTaskCount: 1 })],
      activeTasks: [task],
      undoToast: toast,
    });

    vi.mocked(ipc.taskToggleDone).mockRejectedValueOnce(
      new IpcError({ code: 'DB_ERROR', message: 'Undo failed' }),
    );

    await useHudStore.getState().undoLastComplete();

    const state = useHudStore.getState();
    expect(state.undoToast).not.toBeNull();
    expect(state.undoToast?.taskId).toBe('task-undo-fail');
    expect(state.undoToast?.previousWasPinned).toBe(true);
    expect(state.undoToast?.title).toBe('Fragile task');
    expect(state.error).toEqual({ code: 'DB_ERROR', message: 'Undo failed' });

    // Restored toast still auto-dismisses after UNDO_DURATION_MS
    vi.advanceTimersByTime(HUD_TIMINGS.UNDO_DURATION_MS);
    expect(useHudStore.getState().undoToast).toBeNull();
  });

  it('setHudMode() ignores stale out-of-order response and error after newer toggle', async () => {
    let rejectFirst!: (reason?: unknown) => void;
    const firstPromise = new Promise<'pill' | 'expanded'>((_resolve, reject) => {
      rejectFirst = reject;
    });
    vi.mocked(ipc.windowSetMode)
      .mockReturnValueOnce(firstPromise)
      .mockResolvedValueOnce('expanded');

    const p1 = useHudStore.getState().setHudMode('pill');
    const p2 = useHudStore.getState().setHudMode('expanded');

    await p2;
    expect(useHudStore.getState().settings.hudMode).toBe('expanded');

    rejectFirst(new IpcError({ code: 'WINDOW_ERROR', message: 'Stale error' }));
    await p1;

    expect(useHudStore.getState().settings.hudMode).toBe('expanded');
    expect(useHudStore.getState().error).toBeNull();
  });

  it('quitApp() awaits registered flush handlers before clearing selectedTaskId and invoking ipc.appQuit', async () => {
    const events: string[] = [];
    let resolveFlush!: () => void;
    const flushDeferred = new Promise<void>((resolve) => {
      resolveFlush = resolve;
    });

    const unregister = registerFlushHandler(async () => {
      events.push(`flush-start:${useHudStore.getState().selectedTaskId}`);
      await flushDeferred;
      events.push('flush-end');
    });

    useHudStore.setState({ selectedTaskId: 'task-42' });
    vi.mocked(ipc.appQuit).mockImplementation(async () => {
      events.push(`appQuit:${useHudStore.getState().selectedTaskId}`);
    });

    try {
      const quitPromise = useHudStore.getState().quitApp();

      // Flush handler runs while TaskDetailView (selectedTaskId) is still mounted
      expect(events).toEqual(['flush-start:task-42']);
      expect(useHudStore.getState().selectedTaskId).toBe('task-42');
      expect(ipc.appQuit).not.toHaveBeenCalled();

      resolveFlush();
      await quitPromise;

      expect(events).toEqual([
        'flush-start:task-42',
        'flush-end',
        'appQuit:null',
      ]);
      expect(useHudStore.getState().selectedTaskId).toBeNull();
      expect(ipc.appQuit).toHaveBeenCalledTimes(1);
    } finally {
      unregister();
    }
  });

  it('quitApp() proceeds to ipc.appQuit when a flush handler exceeds the 1500ms timeout', async () => {
    vi.useFakeTimers();

    const neverSettling = new Promise<void>(() => {
      // intentionally never resolves
    });
    const unregister = registerFlushHandler(() => neverSettling);
    vi.mocked(ipc.appQuit).mockResolvedValueOnce(undefined);

    try {
      const quitPromise = useHudStore.getState().quitApp();
      expect(ipc.appQuit).not.toHaveBeenCalled();

      await vi.advanceTimersByTimeAsync(1500);
      await quitPromise;

      expect(ipc.appQuit).toHaveBeenCalledTimes(1);
    } finally {
      unregister();
    }
  });

  it('computeNextAction() strictly ignores open subtasks and only considers open root tasks', () => {
    const doneRoot = makeTask({
      id: 'root-done',
      title: 'Done root',
      isDone: true,
      sortOrder: 0,
    });
    const openSubtask = makeTask({
      id: 'sub-open',
      parentTaskId: 'root-done',
      title: 'Open subtask with lowest sort order',
      isDone: false,
      sortOrder: 1,
    });
    const openRoot = makeTask({
      id: 'root-open',
      title: 'Open root',
      isDone: false,
      sortOrder: 200,
    });

    expect(computeNextAction([doneRoot, openSubtask, openRoot])?.id).toBe(
      'root-open',
    );
    expect(computeNextAction([doneRoot, openSubtask])).toBeNull();
  });

  it('toggleTaskDone() + undoLastComplete() uses atomic taskUndoAutoComplete when parent auto-completes', async () => {
    const parent = makeTask({
      id: 'root-1',
      title: 'Ship v1.6',
      isPinnedNext: true,
    });
    const sub = makeTask({
      id: 'sub-1',
      parentTaskId: 'root-1',
      title: 'Last subtask',
      sortOrder: 100,
    });
    const proj = makeProject({
      openTaskCount: 2,
      doneTaskCount: 0,
      nextAction: parent,
    });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [proj],
      activeTasks: [parent, sub],
    });

    const completedParent: TaskDto = {
      ...parent,
      isDone: true,
      isPinnedNext: false,
      completedAt: 2_000,
    };
    const completedSub: TaskDto = {
      ...sub,
      isDone: true,
      completedAt: 2_000,
    };

    vi.mocked(ipc.taskToggleDone).mockResolvedValueOnce({
      project: { ...proj, openTaskCount: 0, doneTaskCount: 2, nextAction: null },
      tasks: [completedParent, completedSub],
      previousWasPinned: false,
      autoCompletedParentId: 'root-1',
      parentPreviousWasPinned: true,
    });
    vi.mocked(ipc.taskUndoAutoComplete).mockResolvedValueOnce({
      project: proj,
      tasks: [parent, sub],
      previousWasPinned: false,
      autoCompletedParentId: null,
      parentPreviousWasPinned: false,
    });

    await useHudStore.getState().toggleTaskDone('sub-1', true);

    const toast = useHudStore.getState().undoToast;
    expect(toast?.taskId).toBe('sub-1');
    expect(toast?.autoCompletedParentId).toBe('root-1');
    expect(toast?.autoCompletedParentTitle).toBe('Ship v1.6');
    expect(toast?.parentPreviousWasPinned).toBe(true);

    await useHudStore.getState().undoLastComplete();

    expect(ipc.taskUndoAutoComplete).toHaveBeenCalledTimes(1);
    expect(ipc.taskUndoAutoComplete).toHaveBeenCalledWith({
      subtaskId: 'sub-1',
      autoCompletedParentId: 'root-1',
      parentPreviousWasPinned: true,
    });
    expect(ipc.taskToggleDone).toHaveBeenCalledTimes(1);
    expect(useHudStore.getState().undoToast).toBeNull();
    expect(
      useHudStore.getState().activeTasks.find((t) => t.id === 'root-1')
        ?.isPinnedNext,
    ).toBe(true);
  });

  it('setProjectWorkspacePath(), createSubtask(), breakDownTask(), and lazy Activity Log actions work cleanly', async () => {
    const root = makeTask({ id: 'root-1', title: 'Parent task' });
    const proj = makeProject({
      id: 'proj-1',
      workspacePath: null,
      openTaskCount: 1,
      nextAction: root,
    });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [proj],
      activeTasks: [root],
    });

    vi.mocked(ipc.projectSetWorkspacePath).mockResolvedValueOnce({
      ...proj,
      workspacePath: 'D:\\Projects\\TaskHUD',
    });

    const bound = await useHudStore
      .getState()
      .setProjectWorkspacePath('proj-1', '  D:\\Projects\\TaskHUD  ');
    expect(ipc.projectSetWorkspacePath).toHaveBeenCalledWith({
      id: 'proj-1',
      workspacePath: 'D:\\Projects\\TaskHUD',
    });
    expect(bound?.workspacePath).toBe('D:\\Projects\\TaskHUD');
    expect(useHudStore.getState().projects[0]?.workspacePath).toBe(
      'D:\\Projects\\TaskHUD',
    );

    const createdSub = makeTask({
      id: 'sub-1',
      parentTaskId: 'root-1',
      title: 'Subtask A',
      sortOrder: 100,
    });
    vi.mocked(ipc.taskCreateSubtask).mockResolvedValueOnce(createdSub);
    const subResult = await useHudStore
      .getState()
      .createSubtask('root-1', 'Subtask A');
    expect(subResult?.id).toBe('sub-1');
    expect(useHudStore.getState().activeTasks).toHaveLength(2);
    expect(useHudStore.getState().projects[0]?.nextAction?.id).toBe('root-1');

    const brokenDown = [
      makeTask({
        id: 'sub-2',
        parentTaskId: 'root-1',
        title: 'Subtask B',
        sortOrder: 200,
      }),
    ];
    vi.mocked(ipc.taskBreakDown).mockResolvedValueOnce(brokenDown);
    const bdResult = await useHudStore
      .getState()
      .breakDownTask('root-1', [{ title: 'Subtask B' }]);
    expect(bdResult).toHaveLength(1);
    expect(useHudStore.getState().activeTasks).toHaveLength(3);

    const initialLog: ActivityLogDto = {
      id: 'log-1',
      projectId: 'proj-1',
      taskId: null,
      eventType: 'task_broken_down',
      source: 'hud',
      summary: "Broke down 'Parent task' into 1 subtask(s)",
      createdAt: 1_700_000_001_000,
    };
    const loggedNote: ActivityLogDto = {
      id: 'log-2',
      projectId: 'proj-1',
      taskId: null,
      eventType: 'note',
      source: 'hud',
      summary: 'Manual checkpoint',
      createdAt: 1_700_000_002_000,
    };

    vi.mocked(ipc.activityList).mockResolvedValueOnce([initialLog]);
    vi.mocked(ipc.activityLog).mockResolvedValueOnce(loggedNote);

    // Lazy load on open
    expect(ipc.activityList).not.toHaveBeenCalled();
    useHudStore.getState().toggleActivityOpen();
    await vi.waitFor(() => {
      expect(useHudStore.getState().activityLogs).toEqual([initialLog]);
    });
    expect(ipc.activityList).toHaveBeenCalledWith({
      projectId: 'proj-1',
      limit: undefined,
      eventType: undefined,
    });

    await useHudStore
      .getState()
      .logActivity('Manual checkpoint', { eventType: 'note', source: 'hud' });
    expect(useHudStore.getState().activityLogs.map((l) => l.id)).toEqual([
      'log-2',
      'log-1',
    ]);
  });

  it('window/settings toggles (setGhostMode, setOpacity, setShowInTaskbar, setAutostart, setAlwaysOnTop) ignore stale out-of-order IPC responses and errors', async () => {
    // 1. setGhostMode: stale response & stale error ignored
    let resolveGhost1!: (value: boolean) => void;
    const ghost1 = new Promise<boolean>((resolve) => {
      resolveGhost1 = resolve;
    });
    vi.mocked(ipc.windowSetGhostMode)
      .mockReturnValueOnce(ghost1)
      .mockResolvedValueOnce(false);

    const g1 = useHudStore.getState().setGhostMode(true);
    const g2 = useHudStore.getState().setGhostMode(false);
    await g2;
    expect(useHudStore.getState().settings.ghostMode).toBe(false);

    resolveGhost1(true);
    await g1;
    expect(useHudStore.getState().settings.ghostMode).toBe(false);
    expect(useHudStore.getState().error).toBeNull();

    // 2. setOpacity: stale response & stale error ignored, preserving latest --hud-alpha
    let resolveOpacity1!: (value: number) => void;
    const opacity1 = new Promise<number>((resolve) => {
      resolveOpacity1 = resolve;
    });
    vi.mocked(ipc.settingsUpdateOpacity)
      .mockReturnValueOnce(opacity1)
      .mockResolvedValueOnce(0.62);

    const o1 = useHudStore.getState().setOpacity(0.95);
    const o2 = useHudStore.getState().setOpacity(0.62);
    await o2;
    expect(useHudStore.getState().settings.opacity).toBe(0.62);
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '0.62',
    );

    resolveOpacity1(0.95);
    await o1;
    expect(useHudStore.getState().settings.opacity).toBe(0.62);
    expect(document.documentElement.style.getPropertyValue('--hud-alpha')).toBe(
      '0.62',
    );

    // 3. setShowInTaskbar: stale rejection ignored after newer toggle succeeds
    let rejectTaskbar1!: (reason?: unknown) => void;
    const taskbar1 = new Promise<boolean>((_resolve, reject) => {
      rejectTaskbar1 = reject;
    });
    vi.mocked(ipc.windowSetShowInTaskbar)
      .mockReturnValueOnce(taskbar1)
      .mockResolvedValueOnce(true);

    const tb1 = useHudStore.getState().setShowInTaskbar(false);
    const tb2 = useHudStore.getState().setShowInTaskbar(true);
    await tb2;
    expect(useHudStore.getState().settings.showInTaskbar).toBe(true);

    rejectTaskbar1(
      new IpcError({ code: 'WINDOW_ERROR', message: 'Stale taskbar error' }),
    );
    await tb1;
    expect(useHudStore.getState().settings.showInTaskbar).toBe(true);
    expect(useHudStore.getState().error).toBeNull();

    // 4. setAutostart: stale response ignored after newer toggle succeeds
    let resolveAuto1!: (value: boolean) => void;
    const auto1 = new Promise<boolean>((resolve) => {
      resolveAuto1 = resolve;
    });
    vi.mocked(ipc.settingsSetAutostart)
      .mockReturnValueOnce(auto1)
      .mockResolvedValueOnce(false);

    const a1 = useHudStore.getState().setAutostart(true);
    const a2 = useHudStore.getState().setAutostart(false);
    await a2;
    expect(useHudStore.getState().settings.autostartEnabled).toBe(false);

    resolveAuto1(true);
    await a1;
    expect(useHudStore.getState().settings.autostartEnabled).toBe(false);
    expect(useHudStore.getState().error).toBeNull();

    // 5. setAlwaysOnTop: stale response invalidated by syncAlwaysOnTopFromEvent
    let resolveAot1!: (value: boolean) => void;
    const aot1 = new Promise<boolean>((resolve) => {
      resolveAot1 = resolve;
    });
    vi.mocked(ipc.windowSetAlwaysOnTop).mockReturnValueOnce(aot1);

    const aotPromise = useHudStore.getState().setAlwaysOnTop(false);
    useHudStore.getState().syncAlwaysOnTopFromEvent(true);
    resolveAot1(false);
    await aotPromise;
    expect(useHudStore.getState().settings.alwaysOnTop).toBe(true);
  });

  it('undoLastComplete() restores full auto-complete undoToast on IPC rejection or null result', async () => {
    vi.useFakeTimers();

    const parent = makeTask({
      id: 'parent-1',
      title: 'Parent Epic',
      isDone: true,
    });
    const sub = makeTask({
      id: 'sub-1',
      parentTaskId: 'parent-1',
      title: 'Final subtask',
      isDone: true,
    });

    useHudStore.setState({
      settings: makeSettings({ activeProjectId: 'proj-1' }),
      projects: [makeProject({ openTaskCount: 0, doneTaskCount: 2 })],
      activeTasks: [parent, sub],
      undoToast: {
        projectId: 'proj-1',
        taskId: 'sub-1',
        title: 'Final subtask',
        previousWasPinned: false,
        autoCompletedParentId: 'parent-1',
        autoCompletedParentTitle: 'Parent Epic',
        parentPreviousWasPinned: true,
        expiresAt: Date.now() + HUD_TIMINGS.UNDO_DURATION_MS,
      },
    });

    // Null IPC return restores toast and surfaces error for retry
    vi.mocked(ipc.taskUndoAutoComplete).mockResolvedValueOnce(
      null as unknown as Awaited<ReturnType<typeof ipc.taskUndoAutoComplete>>,
    );

    await useHudStore.getState().undoLastComplete();

    const restoredAfterNull = useHudStore.getState();
    expect(restoredAfterNull.undoToast).not.toBeNull();
    expect(restoredAfterNull.undoToast?.taskId).toBe('sub-1');
    expect(restoredAfterNull.undoToast?.autoCompletedParentId).toBe('parent-1');
    expect(restoredAfterNull.undoToast?.autoCompletedParentTitle).toBe(
      'Parent Epic',
    );
    expect(restoredAfterNull.undoToast?.parentPreviousWasPinned).toBe(true);
    expect(restoredAfterNull.error?.message).toContain(
      'Failed to undo task completion',
    );

    // Retry rejects with IpcError -> restores toast again
    vi.mocked(ipc.taskUndoAutoComplete).mockRejectedValueOnce(
      new IpcError({ code: 'DB_ERROR', message: 'Database locked' }),
    );
    await useHudStore.getState().undoLastComplete();

    const restoredAfterReject = useHudStore.getState();
    expect(restoredAfterReject.undoToast?.autoCompletedParentId).toBe(
      'parent-1',
    );
    expect(restoredAfterReject.error).toEqual({
      code: 'DB_ERROR',
      message: 'Database locked',
    });
  });
});
