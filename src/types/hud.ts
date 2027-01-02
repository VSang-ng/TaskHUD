/**
 * Frozen TypeScript IPC Contracts (1-to-1 with src-tauri/src/error.rs & src-tauri/src/models/dto.rs)
 * Spec reference: docs/02-technical-spec.md §4
 */

export type AppErrorCode =
  | 'VALIDATION_ERROR'
  | 'NOT_FOUND'
  | 'DB_ERROR'
  | 'WINDOW_ERROR'
  | 'SHORTCUT_CONFLICT';

export interface AppErrorDto {
  code: AppErrorCode;
  message: string;
}

export type ProjectStatus = 'active' | 'paused' | 'done';

export type HudMode = 'pill' | 'expanded';

export interface TaskDto {
  id: string;
  projectId: string;
  parentTaskId?: string | null;
  title: string;
  description: string;
  isDone: boolean;
  isPinnedNext: boolean;
  sortOrder: number;
  createdAt: number;
  updatedAt: number;
  completedAt: number | null;
}

export interface ProjectSummaryDto {
  id: string;
  name: string;
  color: string;
  status: ProjectStatus;
  contextNote: string;
  workspacePath?: string | null;
  sortOrder: number;
  openTaskCount: number;
  doneTaskCount: number;
  nextAction: TaskDto | null;
  updatedAt: number;
}

export interface ProjectDetailDto {
  project: ProjectSummaryDto;
  tasks: TaskDto[];
}

export interface ProjectDetailUpdateDto {
  project: ProjectSummaryDto;
  tasks: TaskDto[];
  previousWasPinned: boolean;
  autoCompletedParentId?: string | null;
  parentPreviousWasPinned?: boolean;
}

export interface ActivityLogDto {
  id: string;
  projectId: string;
  taskId?: string | null;
  eventType: string;
  source: string;
  summary: string;
  createdAt: number;
}

export interface ProjectDeleteResultDto {
  nextActiveId: string | null;
}

export interface WindowPositionDto {
  x: number;
  y: number;
}

export interface HudSettingsDto {
  activeProjectId: string | null;
  hudMode: HudMode;
  opacity: number; // 0.40 .. 1.00
  alwaysOnTop: boolean;
  windowX: number | null;
  windowY: number | null;
  hotkeyToggle: string;
  hotkeySwitcher: string;
  hotkeyGhost: string;
  ghostMode: boolean;
  autostartEnabled: boolean;
  obsidianVaultDir: string | null;
  showInTaskbar: boolean;
}

export interface SyncReportDto {
  projectsCount: number;
  tasksCount: number;
  filesWritten: number;
  path: string;
}

export interface ObsidianSyncStatusDto {
  enabled: boolean;
  vaultDir: string | null;
  lastSyncedAt: number | null;
  syncedFiles: number;
  lastError?: string | null;
}

export interface HotkeysDto {
  hotkeyToggle: string;
  hotkeySwitcher: string;
  hotkeyGhost: string;
}

export interface HudBootstrapDto {
  settings: HudSettingsDto;
  projects: ProjectSummaryDto[];
  activeTasks: TaskDto[];
  warnings: string[];
}

export interface UndoToastState {
  projectId: string;
  taskId: string;
  title: string;
  previousWasPinned: boolean;
  autoCompletedParentId?: string | null;
  autoCompletedParentTitle?: string | null;
  parentPreviousWasPinned?: boolean;
  expiresAt: number;
}

/* ---------------- Command Input Payloads (02-technical-spec.md §4.3) ---------------- */

export interface ProjectCreateInput {
  name: string;
  color: string;
}

export interface ProjectUpdateInput {
  id: string;
  name?: string;
  color?: string;
  status?: ProjectStatus;
}

export interface ProjectUpdateContextInput {
  id: string;
  contextNote: string;
}

export interface ProjectSetWorkspacePathInput {
  id: string;
  workspacePath: string | null;
}

export interface ProjectDeleteInput {
  id: string;
}

export interface ProjectSetActiveInput {
  id: string;
}

export interface TaskCreateInput {
  projectId: string;
  title: string;
  description?: string;
}

export interface SubtaskInput {
  title: string;
  description?: string;
}

export interface TaskCreateSubtaskInput {
  projectId: string;
  parentTaskId: string;
  title: string;
  description?: string;
}

export interface TaskBreakDownInput {
  parentTaskId: string;
  subtasks: SubtaskInput[];
}

export interface TaskUndoAutoCompleteInput {
  subtaskId: string;
  autoCompletedParentId: string;
  parentPreviousWasPinned: boolean;
}

export interface ActivityListInput {
  projectId: string;
  limit?: number;
  eventType?: string;
}

export interface ActivityLogInput {
  projectId: string;
  summary: string;
  eventType?: string;
  source?: string;
  taskId?: string;
}

export interface TaskUpdateTitleInput {
  id: string;
  title: string;
}

export interface TaskUpdateDetailsInput {
  id: string;
  title?: string;
  description?: string;
}

export interface TaskToggleDoneInput {
  id: string;
  isDone: boolean;
  restorePinned?: boolean;
}

export interface TaskPinAsNextInput {
  id: string;
}

export interface TaskDeleteInput {
  id: string;
}

export interface TaskReorderInput {
  projectId: string;
  orderedIds: string[];
}

export interface SettingsUpdateOpacityInput {
  opacity: number;
}

export interface WindowSetModeInput {
  mode: HudMode;
}

export interface WindowSetAlwaysOnTopInput {
  enabled: boolean;
}

export interface WindowSetShowInTaskbarInput {
  enabled: boolean;
}

export interface WindowResizeExpandedInput {
  height: number;
}

export interface WindowSetGhostModeInput {
  enabled: boolean;
}

export interface SettingsSetAutostartInput {
  enabled: boolean;
}

export interface SettingsUpdateHotkeysInput {
  hotkeyToggle: string;
  hotkeySwitcher: string;
  hotkeyGhost: string;
}

export interface SyncPathInput {
  path: string;
}

export interface SyncDirInput {
  dir: string;
}

export interface SyncSetObsidianVaultInput {
  vaultDir: string | null;
}
