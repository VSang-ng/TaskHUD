import { create } from 'zustand';
import type { ProjectSummaryDto } from '../types/hud';
import { createActivitySlice } from './slices/activitySlice';
import { createProjectsSlice } from './slices/projectsSlice';
import {
  applyHudAlpha,
  clampOpacity,
  computeNextAction,
  createHudStoreRuntime,
  isRootTask,
} from './slices/runtime';
import { createSyncSlice } from './slices/syncSlice';
import { createTasksSlice } from './slices/tasksSlice';
import type { HudStoreState } from './slices/types';
import { createWindowSettingsSlice } from './slices/windowSettingsSlice';

export { applyHudAlpha, clampOpacity, computeNextAction, isRootTask };
export type { HudStoreState };

export const useHudStore = create<HudStoreState>((set, get) => {
  const runtime = createHudStoreRuntime(get);

  return {
    ...createProjectsSlice(set, get, runtime),
    ...createTasksSlice(set, get, runtime),
    ...createActivitySlice(set, get, runtime),
    ...createWindowSettingsSlice(set, get, runtime),
    ...createSyncSlice(set, get, runtime),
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
