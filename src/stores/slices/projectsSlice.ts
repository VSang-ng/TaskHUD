import { ipc, normalizeIpcError } from '../../lib/ipc';
import type { ProjectUpdateInput } from '../../types/hud';
import {
  applyHudAlpha,
  clampOpacity,
  DEFAULT_SETTINGS,
  type HudStoreRuntime,
  upsertProjectSummary,
} from './runtime';
import type { HudGetState, HudSetState, ProjectsSlice } from './types';

export function createProjectsSlice(
  set: HudSetState,
  get: HudGetState,
  runtime: HudStoreRuntime,
): ProjectsSlice {
  return {
    initialized: false,
    loading: false,
    error: null,
    projects: [],
    warnings: [],

    bootstrap: async () => {
      runtime.bumpSeq('externalRefresh');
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
      const seq = runtime.nextSeq('externalRefresh');
      if (runtime.hasInFlightMutations()) {
        runtime.markPendingExternalRefresh();
        return;
      }

      runtime.clearPendingExternalRefresh();
      const startEpoch = runtime.getMutationEpoch();

      try {
        const data = await ipc.hudBootstrap();
        if (!runtime.isLatestSeq('externalRefresh', seq)) {
          return;
        }
        if (
          runtime.getMutationEpoch() !== startEpoch ||
          runtime.hasInFlightMutations()
        ) {
          if (runtime.hasInFlightMutations()) {
            runtime.markPendingExternalRefresh();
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
      const seq = runtime.nextSeq('activeProject');
      await runtime.runLocalMutation(async () => {
        try {
          const detail = await ipc.projectSetActive({ id });
          if (!runtime.isLatestSeq('activeProject', seq)) {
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
          if (runtime.isLatestSeq('activeProject', seq)) {
            set({ error: normalizeIpcError(err) });
          }
        }
      });
    },

    createProject: async (name: string, color: string) => {
      return runtime.runLocalMutation(async () => {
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
      return runtime.runLocalMutation(async () => {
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
      const seq = runtime.nextSeq('activeProject');
      await runtime.runLocalMutation(async () => {
        try {
          const result = await ipc.projectDelete({ id });
          const prevToast = get().undoToast;
          if (prevToast?.projectId === id) {
            runtime.clearUndoTimer();
          }

          const nextActiveId = result.nextActiveId;
          const prevActiveId = get().settings.activeProjectId;
          const wasActive = prevActiveId === id;
          const isLatestProjectSwitch = runtime.isLatestSeq(
            'activeProject',
            seq,
          );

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
            if (!runtime.isLatestSeq('activeProject', seq)) {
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
      return runtime.runLocalMutation(async () => {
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

    setProjectWorkspacePath: async (
      id: string,
      workspacePath: string | null,
    ) => {
      return runtime.runLocalMutation(async () => {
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
}
