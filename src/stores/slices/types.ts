import type { StoreApi } from 'zustand';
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
} from '../../types/hud';

export interface ProjectsSlice {
  initialized: boolean;
  loading: boolean;
  error: AppErrorDto | null;
  projects: ProjectSummaryDto[];
  warnings: string[];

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
  addWarning: (msg: string) => void;
  dismissWarning: (index: number) => void;
  clearError: () => void;
}

export interface TasksSlice {
  activeTasks: TaskDto[];
  undoToast: UndoToastState | null;
  selectedTaskId: string | null;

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
}

export interface ActivitySlice {
  activityOpen: boolean;
  activityLogs: ActivityLogDto[];
  activityLoading: boolean;
  activityLoadedProjectId: string | null;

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
}

export interface WindowSettingsSlice {
  settings: HudSettingsDto;
  switcherOpen: boolean;
  opacityOpen: boolean;
  settingsOpen: boolean;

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
  hideToTray: () => Promise<void>;
  quitApp: () => Promise<void>;
  openSwitcher: () => void;
  closeSwitcher: (restoreFocus?: boolean) => Promise<void>;
}

export interface SyncSlice {
  obsidianSyncStatus: ObsidianSyncStatusDto | null;

  loadObsidianStatus: () => Promise<ObsidianSyncStatusDto | null>;
  setObsidianVault: (
    vaultDir: string | null,
  ) => Promise<ObsidianSyncStatusDto | null>;
  triggerObsidianSync: () => Promise<ObsidianSyncStatusDto | null>;
  exportJson: (path: string) => Promise<SyncReportDto | null>;
  importJson: (path: string) => Promise<SyncReportDto | null>;
  exportMarkdown: (dir: string) => Promise<SyncReportDto | null>;
  importMarkdown: (dir: string) => Promise<SyncReportDto | null>;
}

export interface HudStoreState
  extends ProjectsSlice,
    TasksSlice,
    ActivitySlice,
    WindowSettingsSlice,
    SyncSlice {}

export type HudSetState = StoreApi<HudStoreState>['setState'];
export type HudGetState = StoreApi<HudStoreState>['getState'];
