import { HUD_TIMINGS } from '../../lib/constants';
import { ipc, normalizeIpcError } from '../../lib/ipc';
import type {
  SubtaskInput,
  TaskDto,
  TaskUpdateDetailsInput,
  UndoToastState,
} from '../../types/hud';
import {
  type HudStoreRuntime,
  syncProjectSummaryFromTasks,
  upsertProjectSummary,
} from './runtime';
import type {
  HudGetState,
  HudSetState,
  HudStoreState,
  TasksSlice,
} from './types';

function applyUpdatedTask(
  state: HudStoreState,
  updated: TaskDto,
): Pick<HudStoreState, 'error' | 'activeTasks' | 'projects' | 'undoToast'> {
  const isInActive = updated.projectId === state.settings.activeProjectId;
  const nextTasks = isInActive
    ? state.activeTasks.map((task) => (task.id === updated.id ? updated : task))
    : state.activeTasks;

  const nextProjects = isInActive
    ? syncProjectSummaryFromTasks(state.projects, updated.projectId, nextTasks)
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
}

export function createTasksSlice(
  set: HudSetState,
  get: HudGetState,
  runtime: HudStoreRuntime,
): TasksSlice {
  const scheduleToastAutoDismiss = (taskId: string, expiresAt: number) => {
    runtime.scheduleUndoTimer(HUD_TIMINGS.UNDO_DURATION_MS, () => {
      const current = get().undoToast;
      if (
        current !== null &&
        current.taskId === taskId &&
        current.expiresAt === expiresAt
      ) {
        set({ undoToast: null });
      }
    });
  };

  return {
    activeTasks: [],
    undoToast: null,
    selectedTaskId: null,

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

      return runtime.runLocalMutation(async () => {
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
      const parentTask = get().activeTasks.find(
        (task) => task.id === parentTaskId,
      );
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

      return runtime.runLocalMutation(async () => {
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
      return runtime.runLocalMutation(async () => {
        try {
          const created = await ipc.taskBreakDown({
            parentTaskId,
            subtasks,
          });
          const targetProjectId =
            created[0]?.projectId ??
            get().activeTasks.find((task) => task.id === parentTaskId)
              ?.projectId ??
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
                        updatedAt:
                          created[created.length - 1]?.updatedAt ??
                          project.updatedAt,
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
      return runtime.runLocalMutation(async () => {
        try {
          const updated = await ipc.taskUpdateTitle({ id, title });
          set((state) => applyUpdatedTask(state, updated));
          return updated;
        } catch (err: unknown) {
          set({ error: normalizeIpcError(err) });
          return null;
        }
      });
    },

    updateTaskDetails: async (input: TaskUpdateDetailsInput) => {
      return runtime.runLocalMutation(async () => {
        try {
          const updated = await ipc.taskUpdateDetails(input);
          set((state) => applyUpdatedTask(state, updated));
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

      await runtime.runLocalMutation(async () => {
        try {
          const result = await ipc.taskToggleDone({ id, isDone });
          const updatedTask = result.tasks.find((task) => task.id === id);
          const autoCompletedParentId = result.autoCompletedParentId ?? null;
          const parentPreviousWasPinned =
            result.parentPreviousWasPinned === true;
          const autoCompletedParentTitle = autoCompletedParentId
            ? (result.tasks.find((task) => task.id === autoCompletedParentId)
                ?.title ??
              get().activeTasks.find(
                (task) => task.id === autoCompletedParentId,
              )?.title ??
              null)
            : null;

          let nextToast = get().undoToast;

          if (isDone) {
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

            scheduleToastAutoDismiss(id, expiresAt);
          } else if (
            nextToast?.taskId === id ||
            nextToast?.autoCompletedParentId === id
          ) {
            runtime.clearUndoTimer();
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

      runtime.clearUndoTimer();
      set({ undoToast: null });

      await runtime.runLocalMutation(async () => {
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

          if (!result) {
            throw new Error('Failed to undo task completion');
          }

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
            const restoredExpiresAt =
              Date.now() + HUD_TIMINGS.UNDO_DURATION_MS;
            const restoredToast: UndoToastState = {
              ...toast,
              expiresAt: restoredExpiresAt,
            };
            scheduleToastAutoDismiss(restoredToast.taskId, restoredExpiresAt);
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
      runtime.clearUndoTimer();
      set({ undoToast: null });
    },

    pinTaskAsNext: async (id: string) => {
      const fallbackProjectId =
        get().activeTasks.find((task) => task.id === id)?.projectId ??
        get().settings.activeProjectId;

      await runtime.runLocalMutation(async () => {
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

      await runtime.runLocalMutation(async () => {
        try {
          const updatedTasks = await ipc.taskDelete({ id });
          const prevToast = get().undoToast;
          const shouldClearToast =
            prevToast?.taskId === id ||
            prevToast?.autoCompletedParentId === id;
          if (shouldClearToast) {
            runtime.clearUndoTimer();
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

      const seq = runtime.nextSeq('reorder');
      const prevTasks = get().activeTasks;
      const prevProjectSummary =
        get().projects.find((project) => project.id === activeProjectId) ??
        null;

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

      await runtime.runLocalMutation(async () => {
        try {
          const confirmedTasks = await ipc.taskReorder({
            projectId: activeProjectId,
            orderedIds,
          });

          set((state) => {
            if (!runtime.isLatestSeq('reorder', seq)) {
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
            if (!runtime.isLatestSeq('reorder', seq)) {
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
  };
}
