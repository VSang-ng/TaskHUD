import { flushAllPendingSavesWithTimeout } from '../../lib/flushRegistry';
import { ipc, normalizeIpcError } from '../../lib/ipc';
import type {
  HotkeysDto,
  HudMode,
  SettingsUpdateHotkeysInput,
} from '../../types/hud';
import {
  applyHudAlpha,
  clampOpacity,
  DEFAULT_SETTINGS,
  type HudStoreRuntime,
} from './runtime';
import type { HudGetState, HudSetState, WindowSettingsSlice } from './types';

export function createWindowSettingsSlice(
  set: HudSetState,
  get: HudGetState,
  runtime: HudStoreRuntime,
): WindowSettingsSlice {
  return {
    settings: DEFAULT_SETTINGS,
    switcherOpen: false,
    opacityOpen: false,
    settingsOpen: false,

    setOpacity: async (opacity: number) => {
      const clamped = clampOpacity(opacity);
      const seq = runtime.nextSeq('opacity');

      applyHudAlpha(clamped);
      set((state) => ({
        settings: {
          ...state.settings,
          opacity: clamped,
        },
      }));

      await runtime.runLocalMutation(async () => {
        try {
          const persisted = await ipc.settingsUpdateOpacity({
            opacity: clamped,
          });
          if (!runtime.isLatestSeq('opacity', seq)) {
            return;
          }
          const finalOpacity = clampOpacity(persisted);
          applyHudAlpha(finalOpacity);
          set((state) => ({
            settings: {
              ...state.settings,
              opacity: finalOpacity,
            },
          }));
        } catch (err: unknown) {
          if (runtime.isLatestSeq('opacity', seq)) {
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
      const seq = runtime.nextSeq('hudMode');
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

      await runtime.runLocalMutation(async () => {
        try {
          const confirmedMode = await ipc.windowSetMode({ mode });
          if (!runtime.isLatestSeq('hudMode', seq)) {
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
          if (!runtime.isLatestSeq('hudMode', seq)) {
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
      runtime.bumpSeq('hudMode');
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
      const seq = runtime.nextSeq('alwaysOnTop');
      const prev = get().settings.alwaysOnTop;
      set((state) => ({
        settings: {
          ...state.settings,
          alwaysOnTop: enabled,
        },
      }));

      await runtime.runLocalMutation(async () => {
        try {
          const confirmed = await ipc.windowSetAlwaysOnTop({ enabled });
          if (!runtime.isLatestSeq('alwaysOnTop', seq)) {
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
          if (!runtime.isLatestSeq('alwaysOnTop', seq)) {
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
      runtime.bumpSeq('alwaysOnTop');
      set((state) => ({
        settings: {
          ...state.settings,
          alwaysOnTop: enabled,
        },
      }));
    },

    setShowInTaskbar: async (enabled: boolean) => {
      const seq = runtime.nextSeq('showInTaskbar');
      const prev = get().settings.showInTaskbar;
      set((state) => ({
        settings: {
          ...state.settings,
          showInTaskbar: enabled,
        },
      }));

      await runtime.runLocalMutation(async () => {
        try {
          const confirmed = await ipc.windowSetShowInTaskbar({ enabled });
          if (!runtime.isLatestSeq('showInTaskbar', seq)) {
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
          if (!runtime.isLatestSeq('showInTaskbar', seq)) {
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
      const seq = runtime.nextSeq('ghostMode');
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

      await runtime.runLocalMutation(async () => {
        try {
          const confirmed = await ipc.windowSetGhostMode({ enabled });
          if (!runtime.isLatestSeq('ghostMode', seq)) {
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
            activityOpen: confirmed ? false : state.activityOpen,
          }));
        } catch (err: unknown) {
          if (!runtime.isLatestSeq('ghostMode', seq)) {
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
      runtime.bumpSeq('ghostMode');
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
      const seq = runtime.nextSeq('autostart');
      const prev = get().settings.autostartEnabled;
      set((state) => ({
        settings: {
          ...state.settings,
          autostartEnabled: enabled,
        },
      }));

      await runtime.runLocalMutation(async () => {
        try {
          const confirmed = await ipc.settingsSetAutostart({ enabled });
          if (!runtime.isLatestSeq('autostart', seq)) {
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
          if (!runtime.isLatestSeq('autostart', seq)) {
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
      const seq = runtime.nextSeq('hotkeys');
      return runtime.runLocalMutation(async () => {
        try {
          const warnings = await ipc.settingsUpdateHotkeys(input);
          if (runtime.isLatestSeq('hotkeys', seq)) {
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
          }
          return { ok: true, warnings };
        } catch (err: unknown) {
          const normalized = normalizeIpcError(err);
          if (runtime.isLatestSeq('hotkeys', seq)) {
            set({ error: normalized });
          }
          return { ok: false, warnings: [], error: normalized.message };
        }
      });
    },

    syncHotkeysFromEvent: (dto: HotkeysDto) => {
      runtime.bumpSeq('hotkeys');
      set((state) => ({
        settings: {
          ...state.settings,
          hotkeyToggle: dto.hotkeyToggle,
          hotkeySwitcher: dto.hotkeySwitcher,
          hotkeyGhost: dto.hotkeyGhost,
        },
      }));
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
  };
}
