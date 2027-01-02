import { invoke } from '@tauri-apps/api/core';
import type {
  ActivityListInput,
  ActivityLogDto,
  ActivityLogInput,
  AppErrorCode,
  AppErrorDto,
  HudBootstrapDto,
  HudMode,
  ObsidianSyncStatusDto,
  ProjectCreateInput,
  ProjectDeleteInput,
  ProjectDeleteResultDto,
  ProjectDetailDto,
  ProjectDetailUpdateDto,
  ProjectSetActiveInput,
  ProjectSetWorkspacePathInput,
  ProjectSummaryDto,
  ProjectUpdateContextInput,
  ProjectUpdateInput,
  SettingsSetAutostartInput,
  SettingsUpdateHotkeysInput,
  SettingsUpdateOpacityInput,
  SyncDirInput,
  SyncPathInput,
  SyncReportDto,
  SyncSetObsidianVaultInput,
  TaskBreakDownInput,
  TaskCreateInput,
  TaskCreateSubtaskInput,
  TaskDeleteInput,
  TaskDto,
  TaskPinAsNextInput,
  TaskReorderInput,
  TaskToggleDoneInput,
  TaskUndoAutoCompleteInput,
  TaskUpdateDetailsInput,
  TaskUpdateTitleInput,
  WindowPositionDto,
  WindowResizeExpandedInput,
  WindowSetAlwaysOnTopInput,
  WindowSetGhostModeInput,
  WindowSetModeInput,
  WindowSetShowInTaskbarInput,
} from '../types/hud';

const VALID_ERROR_CODES: ReadonlySet<AppErrorCode> = new Set<AppErrorCode>([
  'VALIDATION_ERROR',
  'NOT_FOUND',
  'DB_ERROR',
  'WINDOW_ERROR',
  'SHORTCUT_CONFLICT',
]);

function isAppErrorCode(value: unknown): value is AppErrorCode {
  return (
    typeof value === 'string' &&
    VALID_ERROR_CODES.has(value as AppErrorCode)
  );
}

export class IpcError extends Error {
  public readonly code: AppErrorCode;
  public readonly dto: AppErrorDto;

  constructor(dto: AppErrorDto) {
    super(dto.message);
    this.name = 'IpcError';
    this.code = dto.code;
    this.dto = dto;
  }
}

export function normalizeIpcError(err: unknown): AppErrorDto {
  if (err instanceof IpcError) {
    return err.dto;
  }

  if (typeof err === 'object' && err !== null) {
    const candidate = err as { code?: unknown; message?: unknown };
    if (
      isAppErrorCode(candidate.code) &&
      typeof candidate.message === 'string'
    ) {
      return { code: candidate.code, message: candidate.message };
    }
  }

  if (typeof err === 'string') {
    try {
      const parsed: unknown = JSON.parse(err);
      if (typeof parsed === 'object' && parsed !== null) {
        const candidate = parsed as { code?: unknown; message?: unknown };
        if (
          isAppErrorCode(candidate.code) &&
          typeof candidate.message === 'string'
        ) {
          return { code: candidate.code, message: candidate.message };
        }
      }
    } catch {
      // Plain error string from Tauri runtime
    }
    return { code: 'DB_ERROR', message: err };
  }

  if (err instanceof Error) {
    return { code: 'DB_ERROR', message: err.message };
  }

  return { code: 'DB_ERROR', message: 'Unknown IPC error' };
}

async function invokeCommand<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err: unknown) {
    throw new IpcError(normalizeIpcError(err));
  }
}

/* ---------------- Bootstrap ---------------- */

export function hudBootstrap(): Promise<HudBootstrapDto> {
  return invokeCommand<HudBootstrapDto>('hud_bootstrap');
}

/* ---------------- Projects ---------------- */

export function projectCreate(
  input: ProjectCreateInput,
): Promise<ProjectSummaryDto> {
  return invokeCommand<ProjectSummaryDto>('project_create', {
    name: input.name,
    color: input.color,
  });
}

export function projectUpdate(
  input: ProjectUpdateInput,
): Promise<ProjectSummaryDto> {
  return invokeCommand<ProjectSummaryDto>('project_update', {
    id: input.id,
    name: input.name,
    color: input.color,
    status: input.status,
  });
}

export function projectUpdateContext(
  input: ProjectUpdateContextInput,
): Promise<ProjectSummaryDto> {
  return invokeCommand<ProjectSummaryDto>('project_update_context', {
    id: input.id,
    contextNote: input.contextNote,
  });
}

export function projectSetWorkspacePath(
  input: ProjectSetWorkspacePathInput,
): Promise<ProjectSummaryDto> {
  return invokeCommand<ProjectSummaryDto>('project_set_workspace_path', {
    id: input.id,
    workspacePath: input.workspacePath,
  });
}

export function projectDelete(
  input: ProjectDeleteInput,
): Promise<ProjectDeleteResultDto> {
  return invokeCommand<ProjectDeleteResultDto>('project_delete', {
    id: input.id,
  });
}

export function projectSetActive(
  input: ProjectSetActiveInput,
): Promise<ProjectDetailDto> {
  return invokeCommand<ProjectDetailDto>('project_set_active', {
    id: input.id,
  });
}

/* ---------------- Tasks ---------------- */

export function taskCreate(input: TaskCreateInput): Promise<TaskDto> {
  return invokeCommand<TaskDto>('task_create', {
    projectId: input.projectId,
    title: input.title,
    description: input.description,
  });
}

export function taskCreateSubtask(
  input: TaskCreateSubtaskInput,
): Promise<TaskDto> {
  return invokeCommand<TaskDto>('task_create_subtask', {
    projectId: input.projectId,
    parentTaskId: input.parentTaskId,
    title: input.title,
    description: input.description,
  });
}

export function taskBreakDown(input: TaskBreakDownInput): Promise<TaskDto[]> {
  return invokeCommand<TaskDto[]>('task_break_down', {
    parentTaskId: input.parentTaskId,
    subtasks: input.subtasks,
  });
}

export function taskUpdateTitle(input: TaskUpdateTitleInput): Promise<TaskDto> {
  return invokeCommand<TaskDto>('task_update_title', {
    id: input.id,
    title: input.title,
  });
}

export function taskUpdateDetails(
  input: TaskUpdateDetailsInput,
): Promise<TaskDto> {
  return invokeCommand<TaskDto>('task_update_details', {
    id: input.id,
    title: input.title,
    description: input.description,
  });
}

export function taskToggleDone(
  input: TaskToggleDoneInput,
): Promise<ProjectDetailUpdateDto> {
  return invokeCommand<ProjectDetailUpdateDto>('task_toggle_done', {
    id: input.id,
    isDone: input.isDone,
    restorePinned: input.restorePinned,
  });
}

export function taskUndoAutoComplete(
  input: TaskUndoAutoCompleteInput,
): Promise<ProjectDetailUpdateDto> {
  return invokeCommand<ProjectDetailUpdateDto>('task_undo_auto_complete', {
    subtaskId: input.subtaskId,
    autoCompletedParentId: input.autoCompletedParentId,
    parentPreviousWasPinned: input.parentPreviousWasPinned,
  });
}

export function taskPinAsNext(input: TaskPinAsNextInput): Promise<TaskDto[]> {
  return invokeCommand<TaskDto[]>('task_pin_as_next', {
    id: input.id,
  });
}

export function taskDelete(input: TaskDeleteInput): Promise<TaskDto[]> {
  return invokeCommand<TaskDto[]>('task_delete', {
    id: input.id,
  });
}

export function taskReorder(input: TaskReorderInput): Promise<TaskDto[]> {
  return invokeCommand<TaskDto[]>('task_reorder', {
    projectId: input.projectId,
    orderedIds: input.orderedIds,
  });
}

/* ---------------- Activity Logs ---------------- */

export function activityList(
  input: ActivityListInput,
): Promise<ActivityLogDto[]> {
  return invokeCommand<ActivityLogDto[]>('activity_list', {
    projectId: input.projectId,
    limit: input.limit,
    eventType: input.eventType,
  });
}

export function activityLog(input: ActivityLogInput): Promise<ActivityLogDto> {
  return invokeCommand<ActivityLogDto>('activity_log', {
    projectId: input.projectId,
    summary: input.summary,
    eventType: input.eventType,
    source: input.source,
    taskId: input.taskId,
  });
}

/* ---------------- Settings & Window ---------------- */

export function settingsUpdateOpacity(
  input: SettingsUpdateOpacityInput,
): Promise<number> {
  return invokeCommand<number>('settings_update_opacity', {
    opacity: input.opacity,
  });
}

export function windowSetMode(input: WindowSetModeInput): Promise<HudMode> {
  return invokeCommand<HudMode>('window_set_mode', {
    mode: input.mode,
  });
}

export function windowSetAlwaysOnTop(
  input: WindowSetAlwaysOnTopInput,
): Promise<boolean> {
  return invokeCommand<boolean>('window_set_always_on_top', {
    enabled: input.enabled,
  });
}

export function windowSetShowInTaskbar(
  input: WindowSetShowInTaskbarInput,
): Promise<boolean> {
  return invokeCommand<boolean>('window_set_show_in_taskbar', {
    enabled: input.enabled,
  });
}

export function windowSetGhostMode(
  input: WindowSetGhostModeInput,
): Promise<boolean> {
  return invokeCommand<boolean>('window_set_ghost_mode', {
    enabled: input.enabled,
  });
}

export function settingsSetAutostart(
  input: SettingsSetAutostartInput,
): Promise<boolean> {
  return invokeCommand<boolean>('settings_set_autostart', {
    enabled: input.enabled,
  });
}

export function settingsUpdateHotkeys(
  input: SettingsUpdateHotkeysInput,
): Promise<string[]> {
  return invokeCommand<string[]>('settings_update_hotkeys', {
    hotkeyToggle: input.hotkeyToggle,
    hotkeySwitcher: input.hotkeySwitcher,
    hotkeyGhost: input.hotkeyGhost,
  });
}

export function windowHideToTray(): Promise<void> {
  return invokeCommand<void>('window_hide_to_tray');
}

export function windowRestorePrevFocus(): Promise<void> {
  return invokeCommand<void>('window_restore_prev_focus');
}

export function windowResetPosition(): Promise<WindowPositionDto> {
  return invokeCommand<WindowPositionDto>('window_reset_position');
}

export function windowResizeExpanded(
  input: WindowResizeExpandedInput,
): Promise<void> {
  return invokeCommand<void>('window_resize_expanded', {
    height: input.height,
  });
}

export function appOpenDataDir(): Promise<void> {
  return invokeCommand<void>('app_open_data_dir');
}

export function appQuit(): Promise<void> {
  return invokeCommand<void>('app_quit');
}

/* ---------------- Backup & Obsidian Sync ---------------- */

export function syncExportJson(input: SyncPathInput): Promise<SyncReportDto> {
  return invokeCommand<SyncReportDto>('sync_export_json', {
    path: input.path,
  });
}

export function syncImportJson(input: SyncPathInput): Promise<SyncReportDto> {
  return invokeCommand<SyncReportDto>('sync_import_json', {
    path: input.path,
  });
}

export function syncExportMarkdown(
  input: SyncDirInput,
): Promise<SyncReportDto> {
  return invokeCommand<SyncReportDto>('sync_export_markdown', {
    dir: input.dir,
  });
}

export function syncImportMarkdown(
  input: SyncDirInput,
): Promise<SyncReportDto> {
  return invokeCommand<SyncReportDto>('sync_import_markdown', {
    dir: input.dir,
  });
}

export function syncGetObsidianStatus(): Promise<ObsidianSyncStatusDto> {
  return invokeCommand<ObsidianSyncStatusDto>('sync_get_obsidian_status');
}

export function syncSetObsidianVault(
  input: SyncSetObsidianVaultInput,
): Promise<ObsidianSyncStatusDto> {
  return invokeCommand<ObsidianSyncStatusDto>('sync_set_obsidian_vault', {
    vaultDir: input.vaultDir,
  });
}

export function syncTriggerNow(): Promise<ObsidianSyncStatusDto> {
  return invokeCommand<ObsidianSyncStatusDto>('sync_trigger_now');
}

export const ipc = {
  hudBootstrap,
  projectCreate,
  projectUpdate,
  projectUpdateContext,
  projectSetWorkspacePath,
  projectDelete,
  projectSetActive,
  taskCreate,
  taskCreateSubtask,
  taskBreakDown,
  taskUpdateTitle,
  taskUpdateDetails,
  taskToggleDone,
  taskUndoAutoComplete,
  taskPinAsNext,
  taskDelete,
  taskReorder,
  activityList,
  activityLog,
  settingsUpdateOpacity,
  settingsSetAutostart,
  settingsUpdateHotkeys,
  windowSetMode,
  windowSetAlwaysOnTop,
  windowSetShowInTaskbar,
  windowSetGhostMode,
  windowHideToTray,
  windowRestorePrevFocus,
  windowResetPosition,
  windowResizeExpanded,
  appOpenDataDir,
  appQuit,
  syncExportJson,
  syncImportJson,
  syncExportMarkdown,
  syncImportMarkdown,
  syncGetObsidianStatus,
  syncSetObsidianVault,
  syncTriggerNow,
} as const;
