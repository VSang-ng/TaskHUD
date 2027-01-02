import { create } from 'zustand';
import { DEFAULT_HOTKEYS, HUD_OPACITY, HUD_TIMINGS } from '../lib/constants';
import { flushAllPendingSavesWithTimeout } from '../lib/flushRegistry';
import { ipc, normalizeIpcError } from '../lib/ipc';
import type {
  ActivityLogDto,
  AppErrorDto,
  HotkeysDto,
  HudMode,
  HudSettingsDto,
  ObsidianSyncStatusDto,
  ProjectSummaryDto,
  ProjectUpdateInput,
  SettingsUpdateHotkeysInput,
  SubtaskInput,
  SyncReportDto,
  TaskDto,
  TaskUpdateDetailsInput,
  UndoToastState,
} from '../types/hud';

const DEFAULT_SETTINGS: HudSettingsDto = {
  activeProjectId: null,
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
};

let undoTimerId: ReturnType<typeof setTimeout> | null = null;
let opacityRequestSeq = 0;
let externalRefreshSeq = 0;
let activeProjectSeq = 0;
let reorderSeq = 0;
let hudModeSeq = 0;
let alwaysOnTopSeq = 0;
let showInTaskbarSeq = 0;
let ghostModeSeq = 0;
let autostartSeq = 0;
let activityLoadSeq = 0;

let mutationEpoch = 0;
let inFlightMutations = 0;
let pendingExternalRefresh = false;

function clearUndoTimer(): void {
  if (undoTimerId !== null) {
    clearTimeout(undoTimerId);
    undoTimerId = null;
  }
}

export function clampOpacity(value: number): number {
  if (!Number.isFinite(value)) {
    return HUD_OPACITY.DEFAULT;
  }
  const clamped = Math.min(HUD_OPACITY.MAX, Math.max(HUD_OPACITY.MIN, value));
  return Math.round(clamped * 100) / 100;
}

export function applyHudAlpha(opacity: number): void {
  if (typeof document === 'undefined') {
    return;
  }
  const clamped = clampOpacity(opacity);
  document.documentElement.style.setProperty('--hud-alpha', clamped.toFixed(2));
}

export function isRootTask(task: TaskDto): boolean {
  return !task.parentTaskId;
}

export function computeNextAction(tasks: readonly TaskDto[]): TaskDto | null {
  const openTasks = tasks.filter((task) => !task.isDone && isRootTask(task));
  if (openTasks.length === 0) {
    return null;
  }
  const pinned = openTasks.find((task) => task.isPinnedNext);
  if (pinned) {
    return pinned;
  }
  const sorted = [...openTasks].sort((a, b) => {
    if (a.sortOrder !== b.sortOrder) {
      return a.sortOrder - b.sortOrder;
    }
    return a.createdAt - b.createdAt;
  });
  return sorted[0] ?? null;
}

function upsertProjectSummary(
  projects: readonly ProjectSummaryDto[],
  updated: ProjectSummaryDto,
): ProjectSummaryDto[] {
  const idx = projects.findIndex((project) => project.id === updated.id);
  if (idx === -1) {
    return [...projects, updated];
  }
  return projects.map((project) =>
    project.id === updated.id ? updated : project,
  );
}

function syncProjectSummaryFromTasks(
  projects: readonly ProjectSummaryDto[],
  projectId: string,
  tasks: readonly TaskDto[],
): ProjectSummaryDto[] {
  const openTaskCount = tasks.filter((task) => !task.isDone).length;
  const doneTaskCount = tasks.length - openTaskCount;
  const nextAction = computeNextAction(tasks);
  const now = Date.now();

  return projects.map((project) =>
    project.id === projectId
      ? {
          ...project,
          openTaskCount,
          doneTaskCount,
          nextAction,
          updatedAt: now,
        }
      : project,
  );
}

export interface HudStoreState {
  initialized: boolean;
  loading: boolean;
  error: AppErrorDto | null;
  settings: HudSettingsDto;
  projects: ProjectSummaryDto[];
  activeTasks: TaskDto[];
  warnings: string[];
  undoToast: UndoToastState | null;
  selectedTaskId: string | null;
  switcherOpen: boolean;
  opacityOpen: boolean;
  settingsOpen: boolean;
  activityOpen: boolean;
  activityLogs: ActivityLogDto[];
  activityLoading: boolean;
  activityLoadedProjectId: string | null;
  obsidianSyncStatus: ObsidianSyncStatusDto | null;

  bootstrap: () => Promise<void>;
  refreshFromExternalChange: () => Promise<void>;
  setActiveProject: (id: string) => Promise<void>;
  createProject: (
    name: string,
    color: string,
  ) => Promise<ProjectSummaryDto | null>;
  updateProject: (
    input: ProjectUpdateInput,
  ) => Promise<ProjectSummaryDto | null>;
  deleteProject: (id: string) => Promise<void>;
  updateContextNote: (
    id: string,
    contextNote: string,
  ) => Promise<ProjectSummaryDto | null>;
  setProjectWorkspacePath: (
    id: string,
    workspacePath: string | null,
  ) => Promise<ProjectSummaryDto | null>;

  createTask: (
    title: string,
    projectId?: string,
    description?: string,
    options?: { pinAsNext?: boolean },
  ) => Promise<TaskDto | null>;
  createSubtask: (
    parentTaskId: string,
    title: string,
    description?: string,
  ) => Promise<TaskDto | null>;
  breakDownTask: (
    parentTaskId: string,
    subtasks: SubtaskInput[],
  ) => Promise<TaskDto[] | null>;
  updateTaskTitle: (id: string, title: string) => Promise<TaskDto | null>;
  updateTaskDetails: (input: TaskUpdateDetailsInput) => Promise<TaskDto | null>;
  openTaskDetail: (taskId: string) => void;
  closeTaskDetail: () => void;
  toggleTaskDone: (id: string, isDone: boolean) => Promise<void>;
  undoLastComplete: () => Promise<void>;
  dismissUndoToast: () => void;
  pinTaskAsNext: (id: string) => Promise<void>;
  deleteTask: (id: string) => Promise<void>;
  reorderTasks: (orderedIds: string[]) => Promise<void>;

  setActivityOpen: (open: boolean) => void;
  toggleActivityOpen: () => void;
  loadActivityLogs: (
    projectId?: string,
    options?: { limit?: number; eventType?: string },
  ) => Promise<ActivityLogDto[] | null>;
  logActivity: (
    summary: string,
    options?: {
      projectId?: string;
      eventType?: string;
      source?: string;
      taskId?: string;
    },
  ) => Promise<ActivityLogDto | null>;

  setOpacity: (opacity: number) => Promise<void>;
  setOpacityOpen: (open: boolean) => void;
  toggleOpacityOpen: () => void;
  setSettingsOpen: (open: boolean) => void;
  toggleSettingsOpen: () => void;
  setHudMode: (mode: HudMode) => Promise<void>;
  syncHudModeFromEvent: (mode: HudMode) => void;
  setAlwaysOnTop: (enabled: boolean) => Promise<void>;
  syncAlwaysOnTopFromEvent: (enabled: boolean) => void;
  setShowInTaskbar: (enabled: boolean) => Promise<void>;
  setGhostMode: (enabled: boolean) => Promise<void>;
  syncGhostModeFromEvent: (enabled: boolean) => void;
  setAutostart: (enabled: boolean) => Promise<void>;
  updateHotkeys: (
    input: SettingsUpdateHotkeysInput,
  ) => Promise<{ ok: boolean; warnings: string[]; error?: string }>;
  syncHotkeysFromEvent: (dto: HotkeysDto) => void;
  loadObsidianStatus: () => Promise<ObsidianSyncStatusDto | null>;
  setObsidianVault: (
    vaultDir: string | null,
  ) => Promise<ObsidianSyncStatusDto | null>;
  triggerObsidianSync: () => Promise<ObsidianSyncStatusDto | null>;
  exportJson: (path: string) => Promise<SyncReportDto | null>;
  importJson: (path: string) => Promise<SyncReportDto | null>;
  exportMarkdown: (dir: string) => Promise<SyncReportDto | null>;
  importMarkdown: (dir: string) => Promise<SyncReportDto | null>;
  hideToTray: () => Promise<void>;
  quitApp: () => Promise<void>;
  openSwitcher: () => void;
  closeSwitcher: (restoreFocus?: boolean) => Promise<void>;
  addWarning: (msg: string) => void;
  dismissWarning: (index: number) => void;
  clearError: () => void;
}

export const useHudStore = create<HudStoreState>((set, get) => {
  const runLocalMutation = async <T>(
    fn: () => Promise<T>,
    options?: { deferCoalescedRefresh?: boolean },
  ): Promise<T> => {
    mutationEpoch += 1;
    inFlightMutations += 1;
    try {
      return await fn();
    } finally {
      inFlightMutations = Math.max(0, inFlightMutations - 1);
      if (
        !options?.deferCoalescedRefresh &&
        inFlightMutations === 0 &&
        pendingExternalRefresh
      ) {
        pendingExternalRefresh = false;
        void get().refreshFromExternalChange();
      }
    }
  };

  const flushDeferredExternalRefresh = (): void => {
    if (inFlightMutations === 0 && pendingExternalRefresh) {
      pendingExternalRefresh = false;
      void get().refreshFromExternalChange();
    }
  };

  return {
  initialized: false,
  loading: false,
  error: null,
  settings: DEFAULT_SETTINGS,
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

  bootstrap: async () => {
    externalRefreshSeq += 1;
    set({ loading: true, error: null });
    try {
      const data = await ipc.hudBootstrap();
      const clampedOpacity = clampOpacity(data.settings.opacity);
      applyHudAlpha(clampedOpacity);

      set({
        initialized: true,
        loading: false,
        settings: {
          ...DEFAULT_SETTINGS,
          ...data.settings,
          opacity: clampedOpacity,
        },
        projects: data.projects,
        activeTasks: data.activeTasks,
        warnings: data.warnings,
      });
    } catch (err: unknown) {
      set({
        loading: false,
        error: normalizeIpcError(err),
      });
    }
  },

  refreshFromExternalChange: async () => {
    const seq = ++externalRefreshSeq;
    if (inFlightMutations > 0) {
      pendingExternalRefresh = true;
      return;
    }

    pendingExternalRefresh = false;
    const startEpoch = mutationEpoch;

    try {
      const data = await ipc.hudBootstrap();
      if (seq !== externalRefreshSeq) {
        return;
      }
      if (mutationEpoch !== startEpoch || inFlightMutations > 0) {
        if (inFlightMutations > 0) {
          pendingExternalRefresh = true;
        } else {
          void get().refreshFromExternalChange();
        }
        return;
      }

      const clampedOpacity = clampOpacity(data.settings.opacity);
      applyHudAlpha(clampedOpacity);

      set((state) => ({
        initialized: true,
        settings: {
          ...DEFAULT_SETTINGS,
          ...data.settings,
          opacity: clampedOpacity,
        },
        projects: data.projects,
        activeTasks: data.activeTasks,
        warnings: data.warnings,
        selectedTaskId:
          state.selectedTaskId &&
          data.activeTasks.some((task) => task.id === state.selectedTaskId)
            ? state.selectedTaskId
            : null,
      }));

      if (get().settingsOpen || get().obsidianSyncStatus?.enabled) {
        void get().loadObsidianStatus();
      }
      if (get().activityOpen && data.settings.activeProjectId) {
        void get().loadActivityLogs(data.settings.activeProjectId);
      }
    } catch {
      // Quiet background refresh: ignore transient errors so active UI is not disrupted.
    }
  },

  setActiveProject: async (id: string) => {
    const seq = ++activeProjectSeq;
    await runLocalMutation(async () => {
      try {
        const detail = await ipc.projectSetActive({ id });
        if (seq !== activeProjectSeq) {
          return;
        }
        set((state) => ({
          error: null,
          selectedTaskId: null,
          activityLogs:
            state.activityLoadedProjectId === detail.project.id
              ? state.activityLogs
              : [],
          activityLoadedProjectId:
            state.activityLoadedProjectId === detail.project.id
              ? state.activityLoadedProjectId
              : null,
          settings: {
            ...state.settings,
            activeProjectId: detail.project.id,
          },
          projects: upsertProjectSummary(state.projects, detail.project),
          activeTasks: detail.tasks,
        }));
        if (get().activityOpen) {
          void get().loadActivityLogs(detail.project.id);
        }
      } catch (err: unknown) {
        if (seq === activeProjectSeq) {
          set({ error: normalizeIpcError(err) });
        }
      }
    });
  },

  createProject: async (name: string, color: string) => {
    return runLocalMutation(async () => {
      try {
        const created = await ipc.projectCreate({ name, color });
        set((state) => {
          const shouldBecomeActive = state.settings.activeProjectId === null;
          return {
            error: null,
            projects: upsertProjectSummary(state.projects, created),
            settings: shouldBecomeActive
              ? { ...state.settings, activeProjectId: created.id }
              : state.settings,
            activeTasks: shouldBecomeActive ? [] : state.activeTasks,
          };
        });
        return created;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  updateProject: async (input: ProjectUpdateInput) => {
    return runLocalMutation(async () => {
      try {
        const updated = await ipc.projectUpdate(input);
        set((state) => ({
          error: null,
          projects: upsertProjectSummary(state.projects, updated),
        }));
        return updated;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  deleteProject: async (id: string) => {
    const seq = ++activeProjectSeq;
    await runLocalMutation(async () => {
      try {
        const result = await ipc.projectDelete({ id });
        const prevToast = get().undoToast;
        if (prevToast?.projectId === id) {
          clearUndoTimer();
        }

        const nextActiveId = result.nextActiveId;
        const prevActiveId = get().settings.activeProjectId;
        const wasActive = prevActiveId === id;
        const isLatestProjectSwitch = seq === activeProjectSeq;

        set((state) => ({
          error: null,
          selectedTaskId:
            wasActive || nextActiveId === null ? null : state.selectedTaskId,
          activityLogs:
            wasActive || state.activityLoadedProjectId === id
              ? []
              : state.activityLogs,
          activityLoadedProjectId:
            wasActive || state.activityLoadedProjectId === id
              ? null
              : state.activityLoadedProjectId,
          activityOpen: nextActiveId === null ? false : state.activityOpen,
          projects: state.projects.filter((project) => project.id !== id),
          settings:
            isLatestProjectSwitch || wasActive || nextActiveId === null
              ? {
                  ...state.settings,
                  activeProjectId: nextActiveId,
                }
              : state.settings,
          activeTasks:
            nextActiveId === null ? [] : wasActive ? [] : state.activeTasks,
          undoToast: prevToast?.projectId === id ? null : state.undoToast,
        }));

        if (
          isLatestProjectSwitch &&
          nextActiveId !== null &&
          (wasActive || nextActiveId !== prevActiveId)
        ) {
          const detail = await ipc.projectSetActive({ id: nextActiveId });
          if (seq !== activeProjectSeq) {
            return;
          }
          set((state) => ({
            settings: {
              ...state.settings,
              activeProjectId: detail.project.id,
            },
            projects: upsertProjectSummary(state.projects, detail.project),
            activeTasks: detail.tasks,
          }));
          if (get().activityOpen) {
            void get().loadActivityLogs(detail.project.id);
          }
        }
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
      }
    });
  },

  updateContextNote: async (id: string, contextNote: string) => {
    return runLocalMutation(async () => {
      try {
        const updated = await ipc.projectUpdateContext({ id, contextNote });
        set((state) => ({
          error: null,
          projects: upsertProjectSummary(state.projects, updated),
        }));
        return updated;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  setProjectWorkspacePath: async (id: string, workspacePath: string | null) => {
    return runLocalMutation(async () => {
      try {
        const trimmed = workspacePath?.trim() ?? '';
        const normalizedPath = trimmed.length > 0 ? trimmed : null;
        const updated = await ipc.projectSetWorkspacePath({
          id,
          workspacePath: normalizedPath,
        });
        set((state) => ({
          error: null,
          projects: upsertProjectSummary(state.projects, updated),
        }));
        return updated;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  createTask: async (
    title: string,
    projectId?: string,
    description?: string,
    options?: { pinAsNext?: boolean },
  ) => {
    const targetProjectId = projectId ?? get().settings.activeProjectId;
    if (!targetProjectId) {
      set({
        error: {
          code: 'VALIDATION_ERROR',
          message: 'No active project selected',
        },
      });
      return null;
    }

    const pinAsNext = options?.pinAsNext === true;

    return runLocalMutation(async () => {
      try {
        const created = await ipc.taskCreate({
          projectId: targetProjectId,
          title,
          description,
        });

        set((state) => {
          if (targetProjectId === state.settings.activeProjectId) {
            const nextTasks = [...state.activeTasks, created];
            return {
              error: null,
              activeTasks: nextTasks,
              projects: syncProjectSummaryFromTasks(
                state.projects,
                targetProjectId,
                nextTasks,
              ),
            };
          }

          return {
            error: null,
            projects: state.projects.map((project) =>
              project.id === targetProjectId
                ? {
                    ...project,
                    openTaskCount: project.openTaskCount + 1,
                    nextAction: project.nextAction ?? created,
                    updatedAt: created.updatedAt,
                  }
                : project,
            ),
          };
        });

        if (!pinAsNext) {
          return created;
        }

        try {
          const pinnedTasks = await ipc.taskPinAsNext({ id: created.id });
          const pinnedTask =
            pinnedTasks.find((task) => task.id === created.id) ?? {
              ...created,
              isPinnedNext: true,
            };

          set((state) => {
            if (targetProjectId === state.settings.activeProjectId) {
              return {
                error: null,
                activeTasks: pinnedTasks,
                projects: syncProjectSummaryFromTasks(
                  state.projects,
                  targetProjectId,
                  pinnedTasks,
                ),
              };
            }

            return {
              error: null,
              projects: syncProjectSummaryFromTasks(
                state.projects,
                targetProjectId,
                pinnedTasks,
              ),
            };
          });

          return pinnedTask;
        } catch (pinErr: unknown) {
          const normalized = normalizeIpcError(pinErr);
          set({
            error: {
              code: normalized.code,
              message: `Task created, but pinning as Next Action failed: ${normalized.message}`,
            },
          });
          return created;
        }
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  createSubtask: async (
    parentTaskId: string,
    title: string,
    description?: string,
  ) => {
    const parentTask = get().activeTasks.find((task) => task.id === parentTaskId);
    const targetProjectId =
      parentTask?.projectId ?? get().settings.activeProjectId;
    if (!targetProjectId) {
      set({
        error: {
          code: 'VALIDATION_ERROR',
          message: 'No active project selected',
        },
      });
      return null;
    }

    return runLocalMutation(async () => {
      try {
        const created = await ipc.taskCreateSubtask({
          projectId: targetProjectId,
          parentTaskId,
          title,
          description,
        });

        set((state) => {
          if (targetProjectId === state.settings.activeProjectId) {
            const nextTasks = [...state.activeTasks, created];
            return {
              error: null,
              activeTasks: nextTasks,
              projects: syncProjectSummaryFromTasks(
                state.projects,
                targetProjectId,
                nextTasks,
              ),
            };
          }

          return {
            error: null,
            projects: state.projects.map((project) =>
              project.id === targetProjectId
                ? {
                    ...project,
                    openTaskCount: project.openTaskCount + 1,
                    updatedAt: created.updatedAt,
                  }
                : project,
            ),
          };
        });

        return created;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  breakDownTask: async (parentTaskId: string, subtasks: SubtaskInput[]) => {
    return runLocalMutation(async () => {
      try {
        const created = await ipc.taskBreakDown({
          parentTaskId,
          subtasks,
        });
        const targetProjectId =
          created[0]?.projectId ??
          get().activeTasks.find((task) => task.id === parentTaskId)?.projectId ??
          get().settings.activeProjectId;

        if (targetProjectId && created.length > 0) {
          set((state) => {
            if (targetProjectId === state.settings.activeProjectId) {
              const nextTasks = [...state.activeTasks, ...created];
              return {
                error: null,
                activeTasks: nextTasks,
                projects: syncProjectSummaryFromTasks(
                  state.projects,
                  targetProjectId,
                  nextTasks,
                ),
              };
            }

            return {
              error: null,
              projects: state.projects.map((project) =>
                project.id === targetProjectId
                  ? {
                      ...project,
                      openTaskCount: project.openTaskCount + created.length,
                      updatedAt: created[created.length - 1]?.updatedAt ?? project.updatedAt,
                    }
                  : project,
              ),
            };
          });

          if (
            get().activityOpen &&
            targetProjectId === get().settings.activeProjectId
          ) {
            void get().loadActivityLogs(targetProjectId);
          }
        }

        return created;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  updateTaskTitle: async (id: string, title: string) => {
    return runLocalMutation(async () => {
      try {
        const updated = await ipc.taskUpdateTitle({ id, title });
        set((state) => {
          const isInActive =
            updated.projectId === state.settings.activeProjectId;
          const nextTasks = isInActive
            ? state.activeTasks.map((task) =>
                task.id === updated.id ? updated : task,
              )
            : state.activeTasks;

          const nextProjects = isInActive
            ? syncProjectSummaryFromTasks(
                state.projects,
                updated.projectId,
                nextTasks,
              )
            : state.projects.map((project) =>
                project.id === updated.projectId &&
                project.nextAction?.id === updated.id
                  ? {
                      ...project,
                      nextAction: updated,
                      updatedAt: updated.updatedAt,
                    }
                  : project,
              );

          const nextToast =
            state.undoToast?.taskId === updated.id
              ? { ...state.undoToast, title: updated.title }
              : state.undoToast?.autoCompletedParentId === updated.id
                ? { ...state.undoToast, autoCompletedParentTitle: updated.title }
                : state.undoToast;

          return {
            error: null,
            activeTasks: nextTasks,
            projects: nextProjects,
            undoToast: nextToast,
          };
        });
        return updated;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  updateTaskDetails: async (input: TaskUpdateDetailsInput) => {
    return runLocalMutation(async () => {
      try {
        const updated = await ipc.taskUpdateDetails(input);
        set((state) => {
          const isInActive =
            updated.projectId === state.settings.activeProjectId;
          const nextTasks = isInActive
            ? state.activeTasks.map((task) =>
                task.id === updated.id ? updated : task,
              )
            : state.activeTasks;

          const nextProjects = isInActive
            ? syncProjectSummaryFromTasks(
                state.projects,
                updated.projectId,
                nextTasks,
              )
            : state.projects.map((project) =>
                project.id === updated.projectId &&
                project.nextAction?.id === updated.id
                  ? {
                      ...project,
                      nextAction: updated,
                      updatedAt: updated.updatedAt,
                    }
                  : project,
              );

          const nextToast =
            state.undoToast?.taskId === updated.id
              ? { ...state.undoToast, title: updated.title }
              : state.undoToast?.autoCompletedParentId === updated.id
                ? { ...state.undoToast, autoCompletedParentTitle: updated.title }
                : state.undoToast;

          return {
            error: null,
            activeTasks: nextTasks,
            projects: nextProjects,
            undoToast: nextToast,
          };
        });
        return updated;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  openTaskDetail: (taskId: string) => {
    set({
      selectedTaskId: taskId,
      opacityOpen: false,
      settingsOpen: false,
      activityOpen: false,
    });
  },

  closeTaskDetail: () => {
    set({ selectedTaskId: null });
  },

  toggleTaskDone: async (id: string, isDone: boolean) => {
    const previousTask = get().activeTasks.find((task) => task.id === id);

    await runLocalMutation(async () => {
      try {
        const result = await ipc.taskToggleDone({ id, isDone });
        const updatedTask = result.tasks.find((task) => task.id === id);
        const autoCompletedParentId = result.autoCompletedParentId ?? null;
        const parentPreviousWasPinned = result.parentPreviousWasPinned === true;
        const autoCompletedParentTitle = autoCompletedParentId
          ? (result.tasks.find((task) => task.id === autoCompletedParentId)
              ?.title ??
            get().activeTasks.find((task) => task.id === autoCompletedParentId)
              ?.title ??
            null)
          : null;

        let nextToast = get().undoToast;

        if (isDone) {
          clearUndoTimer();
          const expiresAt = Date.now() + HUD_TIMINGS.UNDO_DURATION_MS;
          const title = updatedTask?.title ?? previousTask?.title ?? '';

          nextToast = {
            projectId: result.project.id,
            taskId: id,
            title,
            previousWasPinned: result.previousWasPinned,
            autoCompletedParentId,
            autoCompletedParentTitle,
            parentPreviousWasPinned,
            expiresAt,
          };

          undoTimerId = setTimeout(() => {
            const current = get().undoToast;
            if (
              current !== null &&
              current.taskId === id &&
              current.expiresAt === expiresAt
            ) {
              undoTimerId = null;
              set({ undoToast: null });
            }
          }, HUD_TIMINGS.UNDO_DURATION_MS);
        } else if (
          nextToast?.taskId === id ||
          nextToast?.autoCompletedParentId === id
        ) {
          clearUndoTimer();
          nextToast = null;
        }

        set((state) => ({
          error: null,
          projects: upsertProjectSummary(state.projects, result.project),
          activeTasks:
            result.project.id === state.settings.activeProjectId
              ? result.tasks
              : state.activeTasks,
          undoToast: nextToast,
        }));

        if (
          autoCompletedParentId &&
          get().activityOpen &&
          result.project.id === get().settings.activeProjectId
        ) {
          void get().loadActivityLogs(result.project.id);
        }
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
      }
    });
  },

  undoLastComplete: async () => {
    const toast = get().undoToast;
    if (!toast) {
      return;
    }

    clearUndoTimer();
    set({ undoToast: null });

    await runLocalMutation(async () => {
      try {
        const result = toast.autoCompletedParentId
          ? await ipc.taskUndoAutoComplete({
              subtaskId: toast.taskId,
              autoCompletedParentId: toast.autoCompletedParentId,
              parentPreviousWasPinned: Boolean(toast.parentPreviousWasPinned),
            })
          : await ipc.taskToggleDone({
              id: toast.taskId,
              isDone: false,
              restorePinned: toast.previousWasPinned,
            });

        set((state) => ({
          error: null,
          projects: upsertProjectSummary(state.projects, result.project),
          activeTasks:
            result.project.id === state.settings.activeProjectId
              ? result.tasks
              : state.activeTasks,
        }));
      } catch (err: unknown) {
        const normalized = normalizeIpcError(err);
        if (get().undoToast === null) {
          clearUndoTimer();
          const restoredExpiresAt = Date.now() + HUD_TIMINGS.UNDO_DURATION_MS;
          const restoredToast: UndoToastState = {
            ...toast,
            expiresAt: restoredExpiresAt,
          };
          undoTimerId = setTimeout(() => {
            const current = get().undoToast;
            if (
              current !== null &&
              current.taskId === restoredToast.taskId &&
              current.expiresAt === restoredExpiresAt
            ) {
              undoTimerId = null;
              set({ undoToast: null });
            }
          }, HUD_TIMINGS.UNDO_DURATION_MS);
          set({
            undoToast: restoredToast,
            error: normalized,
          });
        } else {
          set({ error: normalized });
        }
      }
    });
  },

  dismissUndoToast: () => {
    clearUndoTimer();
    set({ undoToast: null });
  },

  pinTaskAsNext: async (id: string) => {
    const fallbackProjectId =
      get().activeTasks.find((task) => task.id === id)?.projectId ??
      get().settings.activeProjectId;

    await runLocalMutation(async () => {
      try {
        const updatedTasks = await ipc.taskPinAsNext({ id });
        const projectId = updatedTasks[0]?.projectId ?? fallbackProjectId;

        set((state) => ({
          error: null,
          activeTasks:
            projectId === state.settings.activeProjectId
              ? updatedTasks
              : state.activeTasks,
          projects: projectId
            ? syncProjectSummaryFromTasks(
                state.projects,
                projectId,
                updatedTasks,
              )
            : state.projects,
        }));
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
      }
    });
  },

  deleteTask: async (id: string) => {
    const targetProjectId =
      get().activeTasks.find((task) => task.id === id)?.projectId ??
      get().settings.activeProjectId;

    await runLocalMutation(async () => {
      try {
        const updatedTasks = await ipc.taskDelete({ id });
        const prevToast = get().undoToast;
        const shouldClearToast =
          prevToast?.taskId === id || prevToast?.autoCompletedParentId === id;
        if (shouldClearToast) {
          clearUndoTimer();
        }

        set((state) => ({
          error: null,
          selectedTaskId:
            state.selectedTaskId === id ? null : state.selectedTaskId,
          activeTasks:
            targetProjectId === state.settings.activeProjectId
              ? updatedTasks
              : state.activeTasks,
          projects: targetProjectId
            ? syncProjectSummaryFromTasks(
                state.projects,
                targetProjectId,
                updatedTasks,
              )
            : state.projects,
          undoToast: shouldClearToast ? null : state.undoToast,
        }));
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
      }
    });
  },

  reorderTasks: async (orderedIds: string[]) => {
    const activeProjectId = get().settings.activeProjectId;
    if (!activeProjectId) {
      return;
    }

    const seq = ++reorderSeq;
    const prevTasks = get().activeTasks;
    const prevProjectSummary =
      get().projects.find((project) => project.id === activeProjectId) ?? null;

    const taskById = new Map<string, TaskDto>();
    for (const task of prevTasks) {
      taskById.set(task.id, task);
    }

    const reorderedOpen: TaskDto[] = [];
    const seenIds = new Set<string>();
    orderedIds.forEach((taskId, index) => {
      const existing = taskById.get(taskId);
      if (existing && !existing.isDone) {
        seenIds.add(taskId);
        reorderedOpen.push({
          ...existing,
          sortOrder: index * 100,
        });
      }
    });

    const remainingOpen = prevTasks.filter(
      (task) => !task.isDone && !seenIds.has(task.id),
    );
    const doneTasks = prevTasks.filter((task) => task.isDone);
    const optimisticTasks = [...reorderedOpen, ...remainingOpen, ...doneTasks];

    set((state) => ({
      error: null,
      activeTasks: optimisticTasks,
      projects: syncProjectSummaryFromTasks(
        state.projects,
        activeProjectId,
        optimisticTasks,
      ),
    }));

    await runLocalMutation(async () => {
      try {
        const confirmedTasks = await ipc.taskReorder({
          projectId: activeProjectId,
          orderedIds,
        });

        set((state) => {
          if (seq !== reorderSeq) {
            return state;
          }
          const nextProjects = syncProjectSummaryFromTasks(
            state.projects,
            activeProjectId,
            confirmedTasks,
          );
          if (state.settings.activeProjectId !== activeProjectId) {
            return { projects: nextProjects };
          }
          return {
            activeTasks: confirmedTasks,
            projects: nextProjects,
          };
        });
      } catch (err: unknown) {
        set((state) => {
          if (seq !== reorderSeq) {
            return state;
          }
          const shouldRollbackActive =
            state.settings.activeProjectId === activeProjectId;
          const nextProjects = prevProjectSummary
            ? state.projects.map((project) =>
                project.id === activeProjectId
                  ? {
                      ...project,
                      openTaskCount: prevProjectSummary.openTaskCount,
                      doneTaskCount: prevProjectSummary.doneTaskCount,
                      nextAction: prevProjectSummary.nextAction,
                      updatedAt: prevProjectSummary.updatedAt,
                    }
                  : project,
              )
            : state.projects;

          return {
            ...(shouldRollbackActive ? { activeTasks: prevTasks } : {}),
            projects: nextProjects,
            error: normalizeIpcError(err),
          };
        });
      }
    });
  },

  setActivityOpen: (open: boolean) => {
    set((state) => ({
      activityOpen: open,
      opacityOpen: open ? false : state.opacityOpen,
      settingsOpen: open ? false : state.settingsOpen,
    }));
    if (open) {
      const activeId = get().settings.activeProjectId;
      if (activeId) {
        void get().loadActivityLogs(activeId);
      }
    }
  },

  toggleActivityOpen: () => {
    const next = !get().activityOpen;
    get().setActivityOpen(next);
  },

  loadActivityLogs: async (
    projectId?: string,
    options?: { limit?: number; eventType?: string },
  ) => {
    const targetProjectId = projectId ?? get().settings.activeProjectId;
    if (!targetProjectId) {
      set({
        activityLogs: [],
        activityLoading: false,
        activityLoadedProjectId: null,
      });
      return [];
    }

    const seq = ++activityLoadSeq;
    set({ activityLoading: true });
    try {
      const logs = await ipc.activityList({
        projectId: targetProjectId,
        limit: options?.limit,
        eventType: options?.eventType,
      });
      if (seq !== activityLoadSeq) {
        return logs;
      }
      if (get().settings.activeProjectId !== targetProjectId) {
        set({ activityLoading: false });
        return logs;
      }
      set({
        error: null,
        activityLogs: logs,
        activityLoading: false,
        activityLoadedProjectId: targetProjectId,
      });
      return logs;
    } catch (err: unknown) {
      if (seq === activityLoadSeq) {
        set({
          activityLoading: false,
          error: normalizeIpcError(err),
        });
      }
      return null;
    }
  },

  logActivity: async (
    summary: string,
    options?: {
      projectId?: string;
      eventType?: string;
      source?: string;
      taskId?: string;
    },
  ) => {
    const targetProjectId =
      options?.projectId ?? get().settings.activeProjectId;
    if (!targetProjectId) {
      set({
        error: {
          code: 'VALIDATION_ERROR',
          message: 'No active project selected',
        },
      });
      return null;
    }

    return runLocalMutation(async () => {
      try {
        const entry = await ipc.activityLog({
          projectId: targetProjectId,
          summary,
          eventType: options?.eventType,
          source: options?.source,
          taskId: options?.taskId,
        });
        set((state) => {
          if (targetProjectId !== state.settings.activeProjectId) {
            return { error: null };
          }
          const deduped = state.activityLogs.filter(
            (existing) => existing.id !== entry.id,
          );
          return {
            error: null,
            activityLogs: [entry, ...deduped],
            activityLoadedProjectId: targetProjectId,
          };
        });
        return entry;
      } catch (err: unknown) {
        set({ error: normalizeIpcError(err) });
        return null;
      }
    });
  },

  setOpacity: async (opacity: number) => {
    const clamped = clampOpacity(opacity);
    const seq = ++opacityRequestSeq;

    applyHudAlpha(clamped);
    set((state) => ({
      settings: {
        ...state.settings,
        opacity: clamped,
      },
    }));

    await runLocalMutation(async () => {
      try {
        const persisted = await ipc.settingsUpdateOpacity({ opacity: clamped });
        if (seq === opacityRequestSeq) {
          const finalOpacity = clampOpacity(persisted);
          applyHudAlpha(finalOpacity);
          set((state) => ({
            settings: {
              ...state.settings,
              opacity: finalOpacity,
            },
          }));
        }
      } catch (err: unknown) {
        if (seq === opacityRequestSeq) {
          set({ error: normalizeIpcError(err) });
        }
      }
    });
  },

  setOpacityOpen: (open: boolean) => {
    set((state) => ({
      opacityOpen: open,
      settingsOpen: open ? false : state.settingsOpen,
      activityOpen: open ? false : state.activityOpen,
    }));
  },

  toggleOpacityOpen: () => {
    set((state) => {
      const next = !state.opacityOpen;
      return {
        opacityOpen: next,
        settingsOpen: next ? false : state.settingsOpen,
        activityOpen: next ? false : state.activityOpen,
      };
    });
  },

  setSettingsOpen: (open: boolean) => {
    set((state) => ({
      settingsOpen: open,
      opacityOpen: open ? false : state.opacityOpen,
      activityOpen: open ? false : state.activityOpen,
    }));
  },

  toggleSettingsOpen: () => {
    set((state) => {
      const next = !state.settingsOpen;
      return {
        settingsOpen: next,
        opacityOpen: next ? false : state.opacityOpen,
        activityOpen: next ? false : state.activityOpen,
      };
    });
  },

  setHudMode: async (mode: HudMode) => {
    const seq = ++hudModeSeq;
    const prevMode = get().settings.hudMode;
    set((state) => ({
      settings: {
        ...state.settings,
        hudMode: mode,
      },
      selectedTaskId: mode === 'pill' ? null : state.selectedTaskId,
      opacityOpen: mode === 'pill' ? false : state.opacityOpen,
      settingsOpen: mode === 'pill' ? false : state.settingsOpen,
      activityOpen: mode === 'pill' ? false : state.activityOpen,
    }));

    await runLocalMutation(async () => {
      try {
        const confirmedMode = await ipc.windowSetMode({ mode });
        if (seq !== hudModeSeq) {
          return;
        }
        set((state) => ({
          error: null,
          settings: {
            ...state.settings,
            hudMode: confirmedMode,
          },
        }));
      } catch (err: unknown) {
        if (seq !== hudModeSeq) {
          return;
        }
        set((state) => ({
          settings: {
            ...state.settings,
            hudMode: prevMode,
          },
          error: normalizeIpcError(err),
        }));
      }
    });
  },

  syncHudModeFromEvent: (mode: HudMode) => {
    hudModeSeq += 1;
    set((state) => ({
      settings: {
        ...state.settings,
        hudMode: mode,
      },
      selectedTaskId: mode === 'pill' ? null : state.selectedTaskId,
      opacityOpen: mode === 'pill' ? false : state.opacityOpen,
      settingsOpen: mode === 'pill' ? false : state.settingsOpen,
      activityOpen: mode === 'pill' ? false : state.activityOpen,
    }));
  },

  setAlwaysOnTop: async (enabled: boolean) => {
    const seq = ++alwaysOnTopSeq;
    const prev = get().settings.alwaysOnTop;
    set((state) => ({
      settings: {
        ...state.settings,
        alwaysOnTop: enabled,
      },
    }));

    await runLocalMutation(async () => {
      try {
        const confirmed = await ipc.windowSetAlwaysOnTop({ enabled });
        if (seq !== alwaysOnTopSeq) {
          return;
        }
        set((state) => ({
          error: null,
          settings: {
            ...state.settings,
            alwaysOnTop: confirmed,
          },
        }));
      } catch (err: unknown) {
        if (seq !== alwaysOnTopSeq) {
          return;
        }
        set((state) => ({
          settings: {
            ...state.settings,
            alwaysOnTop: prev,
          },
          error: normalizeIpcError(err),
        }));
      }
    });
  },

  syncAlwaysOnTopFromEvent: (enabled: boolean) => {
    alwaysOnTopSeq += 1;
    set((state) => ({
      settings: {
        ...state.settings,
        alwaysOnTop: enabled,
      },
    }));
  },

  setShowInTaskbar: async (enabled: boolean) => {
    const seq = ++showInTaskbarSeq;
    const prev = get().settings.showInTaskbar;
    set((state) => ({
      settings: {
        ...state.settings,
        showInTaskbar: enabled,
      },
    }));

    await runLocalMutation(async () => {
      try {
        const confirmed = await ipc.windowSetShowInTaskbar({ enabled });
        if (seq !== showInTaskbarSeq) {
          return;
        }
        set((state) => ({
          error: null,
          settings: {
            ...state.settings,
            showInTaskbar: confirmed,
          },
        }));
      } catch (err: unknown) {
        if (seq !== showInTaskbarSeq) {
          return;
        }
        set((state) => ({
          settings: {
            ...state.settings,
            showInTaskbar: prev,
          },
          error: normalizeIpcError(err),
        }));
      }
    });
  },

  setGhostMode: async (enabled: boolean) => {
    const seq = ++ghostModeSeq;
    const prev = get().settings.ghostMode;
    set((state) => ({
      settings: {
        ...state.settings,
        ghostMode: enabled,
      },
      opacityOpen: enabled ? false : state.opacityOpen,
      settingsOpen: enabled ? false : state.settingsOpen,
      activityOpen: enabled ? false : state.activityOpen,
    }));

    await runLocalMutation(async () => {
      try {
        const confirmed = await ipc.windowSetGhostMode({ enabled });
        if (seq !== ghostModeSeq) {
          return;
        }
        set((state) => ({
          error: null,
          settings: {
            ...state.settings,
            ghostMode: confirmed,
          },
          opacityOpen: confirmed ? false : state.opacityOpen,
          settingsOpen: confirmed ? false : state.settingsOpen,
        }));
      } catch (err: unknown) {
        if (seq !== ghostModeSeq) {
          return;
        }
        set((state) => ({
          settings: {
            ...state.settings,
            ghostMode: prev,
          },
          error: normalizeIpcError(err),
        }));
      }
    });
  },

  syncGhostModeFromEvent: (enabled: boolean) => {
    ghostModeSeq += 1;
    set((state) => ({
      settings: {
        ...state.settings,
        ghostMode: enabled,
      },
      opacityOpen: enabled ? false : state.opacityOpen,
      settingsOpen: enabled ? false : state.settingsOpen,
      activityOpen: enabled ? false : state.activityOpen,
    }));
  },

  setAutostart: async (enabled: boolean) => {
    const seq = ++autostartSeq;
    const prev = get().settings.autostartEnabled;
    set((state) => ({
      settings: {
        ...state.settings,
        autostartEnabled: enabled,
      },
    }));

    await runLocalMutation(async () => {
      try {
        const confirmed = await ipc.settingsSetAutostart({ enabled });
        if (seq !== autostartSeq) {
          return;
        }
        set((state) => ({
          error: null,
          settings: {
            ...state.settings,
            autostartEnabled: confirmed,
          },
        }));
      } catch (err: unknown) {
        if (seq !== autostartSeq) {
          return;
        }
        set((state) => ({
          settings: {
            ...state.settings,
            autostartEnabled: prev,
          },
          error: normalizeIpcError(err),
        }));
      }
    });
  },

  updateHotkeys: async (input: SettingsUpdateHotkeysInput) => {
    return runLocalMutation(async () => {
      try {
        const warnings = await ipc.settingsUpdateHotkeys(input);
        set((state) => ({
          error: null,
          settings: {
            ...state.settings,
            hotkeyToggle: input.hotkeyToggle,
            hotkeySwitcher: input.hotkeySwitcher,
            hotkeyGhost: input.hotkeyGhost,
          },
          warnings,
        }));
        return { ok: true, warnings };
      } catch (err: unknown) {
        const normalized = normalizeIpcError(err);
        set({ error: normalized });
        return { ok: false, warnings: [], error: normalized.message };
      }
    });
  },

  syncHotkeysFromEvent: (dto: HotkeysDto) => {
    set((state) => ({
      settings: {
        ...state.settings,
        hotkeyToggle: dto.hotkeyToggle,
        hotkeySwitcher: dto.hotkeySwitcher,
        hotkeyGhost: dto.hotkeyGhost,
      },
    }));
  },

  loadObsidianStatus: async () => {
    try {
      const status = await ipc.syncGetObsidianStatus();
      set((state) => ({
        obsidianSyncStatus: status,
        settings: {
          ...state.settings,
          obsidianVaultDir: status.vaultDir,
        },
      }));
      return status;
    } catch {
      // Quiet status fetch when backend bridge is unavailable
      return null;
    }
  },

  setObsidianVault: async (vaultDir: string | null) => {
    set({ error: null });
    const normalizedVault = vaultDir?.trim() ? vaultDir.trim() : null;
    const status = await runLocalMutation(
      async () => {
        try {
          const result = await ipc.syncSetObsidianVault({
            vaultDir: normalizedVault,
          });
          set((state) => ({
            error: null,
            obsidianSyncStatus: result,
            settings: {
              ...state.settings,
              obsidianVaultDir: result.vaultDir,
            },
          }));
          return result;
        } catch (err: unknown) {
          set({ error: normalizeIpcError(err) });
          return null;
        }
      },
      { deferCoalescedRefresh: true },
    );

    if (status?.enabled) {
      pendingExternalRefresh = false;
      await get().refreshFromExternalChange();
    } else {
      flushDeferredExternalRefresh();
    }
    return status;
  },

  triggerObsidianSync: async () => {
    set({ error: null });
    const status = await runLocalMutation(
      async () => {
        try {
          const result = await ipc.syncTriggerNow();
          set((state) => ({
            error: null,
            obsidianSyncStatus: result,
            settings: {
              ...state.settings,
              obsidianVaultDir: result.vaultDir,
            },
          }));
          return result;
        } catch (err: unknown) {
          set({ error: normalizeIpcError(err) });
          return null;
        }
      },
      { deferCoalescedRefresh: true },
    );

    if (status !== null) {
      pendingExternalRefresh = false;
      await get().refreshFromExternalChange();
    } else {
      flushDeferredExternalRefresh();
    }
    return status;
  },

  exportJson: async (path: string) => {
    set({ error: null });
    try {
      const report = await ipc.syncExportJson({ path });
      set({ error: null });
      return report;
    } catch (err: unknown) {
      set({ error: normalizeIpcError(err) });
      return null;
    }
  },

  importJson: async (path: string) => {
    set({ error: null });
    const report = await runLocalMutation(
      async () => {
        try {
          const result = await ipc.syncImportJson({ path });
          set({ error: null });
          return result;
        } catch (err: unknown) {
          set({ error: normalizeIpcError(err) });
          return null;
        }
      },
      { deferCoalescedRefresh: true },
    );

    if (report !== null) {
      pendingExternalRefresh = false;
      await get().refreshFromExternalChange();
    } else {
      flushDeferredExternalRefresh();
    }
    return report;
  },

  exportMarkdown: async (dir: string) => {
    set({ error: null });
    try {
      const report = await ipc.syncExportMarkdown({ dir });
      set({ error: null });
      return report;
    } catch (err: unknown) {
      set({ error: normalizeIpcError(err) });
      return null;
    }
  },

  importMarkdown: async (dir: string) => {
    set({ error: null });
    const report = await runLocalMutation(
      async () => {
        try {
          const result = await ipc.syncImportMarkdown({ dir });
          set({ error: null });
          return result;
        } catch (err: unknown) {
          set({ error: normalizeIpcError(err) });
          return null;
        }
      },
      { deferCoalescedRefresh: true },
    );

    if (report !== null) {
      pendingExternalRefresh = false;
      await get().refreshFromExternalChange();
    } else {
      flushDeferredExternalRefresh();
    }
    return report;
  },

  hideToTray: async () => {
    set({
      selectedTaskId: null,
      opacityOpen: false,
      settingsOpen: false,
      activityOpen: false,
      switcherOpen: false,
    });
    try {
      await ipc.windowHideToTray();
    } catch (err: unknown) {
      set({ error: normalizeIpcError(err) });
    }
  },

  quitApp: async () => {
    await flushAllPendingSavesWithTimeout(1500);
    set({
      selectedTaskId: null,
      opacityOpen: false,
      settingsOpen: false,
      activityOpen: false,
      switcherOpen: false,
    });
    try {
      await ipc.appQuit();
    } catch (err: unknown) {
      set({ error: normalizeIpcError(err) });
    }
  },

  openSwitcher: () => {
    set({
      switcherOpen: true,
      selectedTaskId: null,
      opacityOpen: false,
      settingsOpen: false,
      activityOpen: false,
    });
  },

  closeSwitcher: async (restoreFocus = false) => {
    set({ switcherOpen: false });
    if (restoreFocus) {
      try {
        await ipc.windowRestorePrevFocus();
      } catch {
        // Previous foreground window may have closed; ignore safely.
      }
    }
  },

  addWarning: (msg: string) => {
    const trimmed = msg.trim();
    if (!trimmed) {
      return;
    }
    set((state) => {
      if (state.warnings.includes(trimmed)) {
        return state;
      }
      return { warnings: [...state.warnings, trimmed] };
    });
  },

  dismissWarning: (index: number) => {
    set((state) => ({
      warnings: state.warnings.filter((_, idx) => idx !== index),
    }));
  },

  clearError: () => {
    set({ error: null });
  },
  };
});

export function selectActiveProject(
  state: HudStoreState,
): ProjectSummaryDto | null {
  const { activeProjectId } = state.settings;
  if (!activeProjectId) {
    return null;
  }
  return (
    state.projects.find((project) => project.id === activeProjectId) ?? null
  );
}
