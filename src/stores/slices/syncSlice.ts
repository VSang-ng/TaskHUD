import { ipc, normalizeIpcError } from '../../lib/ipc';
import type { HudStoreRuntime } from './runtime';
import type { HudGetState, HudSetState, SyncSlice } from './types';

export function createSyncSlice(
  set: HudSetState,
  get: HudGetState,
  runtime: HudStoreRuntime,
): SyncSlice {
  return {
    obsidianSyncStatus: null,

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
      const status = await runtime.runLocalMutation(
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
        runtime.clearPendingExternalRefresh();
        await get().refreshFromExternalChange();
      } else {
        runtime.flushDeferredExternalRefresh();
      }
      return status;
    },

    triggerObsidianSync: async () => {
      set({ error: null });
      const status = await runtime.runLocalMutation(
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
        runtime.clearPendingExternalRefresh();
        await get().refreshFromExternalChange();
      } else {
        runtime.flushDeferredExternalRefresh();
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
      const report = await runtime.runLocalMutation(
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
        runtime.clearPendingExternalRefresh();
        await get().refreshFromExternalChange();
      } else {
        runtime.flushDeferredExternalRefresh();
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
      const report = await runtime.runLocalMutation(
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
        runtime.clearPendingExternalRefresh();
        await get().refreshFromExternalChange();
      } else {
        runtime.flushDeferredExternalRefresh();
      }
      return report;
    },
  };
}
