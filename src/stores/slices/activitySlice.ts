import { ipc, normalizeIpcError } from '../../lib/ipc';
import type { HudStoreRuntime } from './runtime';
import type { ActivitySlice, HudGetState, HudSetState } from './types';

export function createActivitySlice(
  set: HudSetState,
  get: HudGetState,
  runtime: HudStoreRuntime,
): ActivitySlice {
  return {
    activityOpen: false,
    activityLogs: [],
    activityLoading: false,
    activityLoadedProjectId: null,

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

      const seq = runtime.nextSeq('activityLoad');
      set({ activityLoading: true });
      try {
        const logs = await ipc.activityList({
          projectId: targetProjectId,
          limit: options?.limit,
          eventType: options?.eventType,
        });
        if (!runtime.isLatestSeq('activityLoad', seq)) {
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
        if (runtime.isLatestSeq('activityLoad', seq)) {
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

      return runtime.runLocalMutation(async () => {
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
  };
}
