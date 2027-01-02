import { DEFAULT_HOTKEYS, HUD_OPACITY } from '../../lib/constants';
import type {
  HudSettingsDto,
  ProjectSummaryDto,
  TaskDto,
} from '../../types/hud';
import type { HudGetState } from './types';

export const DEFAULT_SETTINGS: HudSettingsDto = {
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

export function upsertProjectSummary(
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

export function syncProjectSummaryFromTasks(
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

export type HudSeqKey =
  | 'opacity'
  | 'externalRefresh'
  | 'activeProject'
  | 'reorder'
  | 'hudMode'
  | 'alwaysOnTop'
  | 'showInTaskbar'
  | 'ghostMode'
  | 'autostart'
  | 'hotkeys'
  | 'activityLoad';

export interface HudStoreRuntime {
  nextSeq: (key: HudSeqKey) => number;
  bumpSeq: (key: HudSeqKey) => void;
  isLatestSeq: (key: HudSeqKey, seq: number) => boolean;
  getMutationEpoch: () => number;
  hasInFlightMutations: () => boolean;
  markPendingExternalRefresh: () => void;
  clearPendingExternalRefresh: () => void;
  runLocalMutation: <T>(
    fn: () => Promise<T>,
    options?: { deferCoalescedRefresh?: boolean },
  ) => Promise<T>;
  flushDeferredExternalRefresh: () => void;
  clearUndoTimer: () => void;
  scheduleUndoTimer: (delayMs: number, onExpire: () => void) => void;
}

export function createHudStoreRuntime(get: HudGetState): HudStoreRuntime {
  const seqCounters: Record<HudSeqKey, number> = {
    opacity: 0,
    externalRefresh: 0,
    activeProject: 0,
    reorder: 0,
    hudMode: 0,
    alwaysOnTop: 0,
    showInTaskbar: 0,
    ghostMode: 0,
    autostart: 0,
    hotkeys: 0,
    activityLoad: 0,
  };

  let undoTimerId: ReturnType<typeof setTimeout> | null = null;
  let mutationEpoch = 0;
  let inFlightMutations = 0;
  let pendingExternalRefresh = false;

  const clearUndoTimer = (): void => {
    if (undoTimerId !== null) {
      clearTimeout(undoTimerId);
      undoTimerId = null;
    }
  };

  const scheduleUndoTimer = (delayMs: number, onExpire: () => void): void => {
    clearUndoTimer();
    undoTimerId = setTimeout(() => {
      undoTimerId = null;
      onExpire();
    }, delayMs);
  };

  const flushDeferredExternalRefresh = (): void => {
    if (inFlightMutations === 0 && pendingExternalRefresh) {
      pendingExternalRefresh = false;
      void get().refreshFromExternalChange();
    }
  };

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

  return {
    nextSeq: (key: HudSeqKey) => {
      seqCounters[key] += 1;
      return seqCounters[key];
    },
    bumpSeq: (key: HudSeqKey) => {
      seqCounters[key] += 1;
    },
    isLatestSeq: (key: HudSeqKey, seq: number) => seq === seqCounters[key],
    getMutationEpoch: () => mutationEpoch,
    hasInFlightMutations: () => inFlightMutations > 0,
    markPendingExternalRefresh: () => {
      pendingExternalRefresh = true;
    },
    clearPendingExternalRefresh: () => {
      pendingExternalRefresh = false;
    },
    runLocalMutation,
    flushDeferredExternalRefresh,
    clearUndoTimer,
    scheduleUndoTimer,
  };
}
