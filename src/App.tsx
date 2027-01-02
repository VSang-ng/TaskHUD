import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useCallback, useEffect, useMemo, useRef } from 'react';
import { ContextNoteInput } from './components/hud/ContextNoteInput';
import { DoneSection } from './components/hud/DoneSection';
import { ExpandedCard } from './components/hud/ExpandedCard';
import { MiniPill } from './components/hud/MiniPill';
import { NextActionHero } from './components/hud/NextActionHero';
import { QuickAddInput } from './components/hud/QuickAddInput';
import {
  QuickSwitcherModal,
  type QuickCapturePayload,
} from './components/hud/QuickSwitcherModal';
import { TaskDetailView } from './components/hud/TaskDetailView';
import { TaskQueue } from './components/hud/TaskQueue';
import { UndoToast } from './components/hud/UndoToast';
import { useFocusTimer } from './hooks/useFocusTimer';
import { useWindowHeightSync } from './hooks/useWindowHeightSync';
import { HUD_DIMENSIONS, HUD_EVENTS } from './lib/constants';
import { flushAllPendingSavesWithTimeout } from './lib/flushRegistry';
import { ipc } from './lib/ipc';
import {
  applyHudAlpha,
  computeNextAction,
  selectActiveProject,
  useHudStore,
} from './stores/useHudStore';
import type {
  HotkeysDto,
  HudMode,
  ProjectUpdateInput,
  SettingsUpdateHotkeysInput,
  TaskUpdateDetailsInput,
} from './types/hud';

function isHotkeysDto(value: unknown): value is HotkeysDto {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.hotkeyToggle === 'string' &&
    typeof candidate.hotkeySwitcher === 'string' &&
    typeof candidate.hotkeyGhost === 'string'
  );
}

function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in window &&
    Boolean(
      (window as unknown as { __TAURI_INTERNALS__?: unknown })
        .__TAURI_INTERNALS__,
    )
  );
}

export default function App() {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const restoreSwitcherTriggerRef = useRef(false);
  const focusTimer = useFocusTimer();

  const initialized = useHudStore((state) => state.initialized);
  const error = useHudStore((state) => state.error);
  const settings = useHudStore((state) => state.settings);
  const projects = useHudStore((state) => state.projects);
  const activeTasks = useHudStore((state) => state.activeTasks);
  const warnings = useHudStore((state) => state.warnings);
  const undoToast = useHudStore((state) => state.undoToast);
  const selectedTaskId = useHudStore((state) => state.selectedTaskId);
  const switcherOpen = useHudStore((state) => state.switcherOpen);
  const opacityOpen = useHudStore((state) => state.opacityOpen);
  const settingsOpen = useHudStore((state) => state.settingsOpen);
  const activityOpen = useHudStore((state) => state.activityOpen);
  const activityLogs = useHudStore((state) => state.activityLogs);
  const activityLoading = useHudStore((state) => state.activityLoading);
  const obsidianSyncStatus = useHudStore((state) => state.obsidianSyncStatus);
  const activeProject = useHudStore(selectActiveProject);

  const bootstrap = useHudStore((state) => state.bootstrap);
  const refreshFromExternalChange = useHudStore(
    (state) => state.refreshFromExternalChange,
  );
  const setActiveProject = useHudStore((state) => state.setActiveProject);
  const createProject = useHudStore((state) => state.createProject);
  const updateProject = useHudStore((state) => state.updateProject);
  const deleteProject = useHudStore((state) => state.deleteProject);
  const updateContextNote = useHudStore((state) => state.updateContextNote);
  const setProjectWorkspacePath = useHudStore(
    (state) => state.setProjectWorkspacePath,
  );

  const createTask = useHudStore((state) => state.createTask);
  const createSubtask = useHudStore((state) => state.createSubtask);
  const updateTaskTitle = useHudStore((state) => state.updateTaskTitle);
  const updateTaskDetails = useHudStore((state) => state.updateTaskDetails);
  const openTaskDetail = useHudStore((state) => state.openTaskDetail);
  const closeTaskDetail = useHudStore((state) => state.closeTaskDetail);
  const toggleTaskDone = useHudStore((state) => state.toggleTaskDone);
  const undoLastComplete = useHudStore((state) => state.undoLastComplete);
  const dismissUndoToast = useHudStore((state) => state.dismissUndoToast);
  const pinTaskAsNext = useHudStore((state) => state.pinTaskAsNext);
  const deleteTask = useHudStore((state) => state.deleteTask);
  const reorderTasks = useHudStore((state) => state.reorderTasks);
  const setActivityOpen = useHudStore((state) => state.setActivityOpen);
  const toggleActivityOpen = useHudStore((state) => state.toggleActivityOpen);
  const loadActivityLogs = useHudStore((state) => state.loadActivityLogs);
  const logActivity = useHudStore((state) => state.logActivity);

  const setOpacity = useHudStore((state) => state.setOpacity);
  const setOpacityOpen = useHudStore((state) => state.setOpacityOpen);
  const toggleOpacityOpen = useHudStore((state) => state.toggleOpacityOpen);
  const setSettingsOpen = useHudStore((state) => state.setSettingsOpen);
  const toggleSettingsOpen = useHudStore((state) => state.toggleSettingsOpen);
  const setHudMode = useHudStore((state) => state.setHudMode);
  const syncHudModeFromEvent = useHudStore(
    (state) => state.syncHudModeFromEvent,
  );
  const setAlwaysOnTop = useHudStore((state) => state.setAlwaysOnTop);
  const syncAlwaysOnTopFromEvent = useHudStore(
    (state) => state.syncAlwaysOnTopFromEvent,
  );
  const setShowInTaskbar = useHudStore((state) => state.setShowInTaskbar);
  const setGhostMode = useHudStore((state) => state.setGhostMode);
  const syncGhostModeFromEvent = useHudStore(
    (state) => state.syncGhostModeFromEvent,
  );
  const setAutostart = useHudStore((state) => state.setAutostart);
  const updateHotkeys = useHudStore((state) => state.updateHotkeys);
  const syncHotkeysFromEvent = useHudStore(
    (state) => state.syncHotkeysFromEvent,
  );
  const loadObsidianStatus = useHudStore((state) => state.loadObsidianStatus);
  const setObsidianVault = useHudStore((state) => state.setObsidianVault);
  const triggerObsidianSync = useHudStore((state) => state.triggerObsidianSync);
  const exportJson = useHudStore((state) => state.exportJson);
  const importJson = useHudStore((state) => state.importJson);
  const exportMarkdown = useHudStore((state) => state.exportMarkdown);
  const importMarkdown = useHudStore((state) => state.importMarkdown);
  const hideToTray = useHudStore((state) => state.hideToTray);
  const quitApp = useHudStore((state) => state.quitApp);
  const openSwitcher = useHudStore((state) => state.openSwitcher);
  const closeSwitcher = useHudStore((state) => state.closeSwitcher);
  const addWarning = useHudStore((state) => state.addWarning);
  const dismissWarning = useHudStore((state) => state.dismissWarning);
  const clearError = useHudStore((state) => state.clearError);

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  useEffect(() => {
    applyHudAlpha(settings.opacity);
  }, [settings.opacity]);

  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }

    let disposed = false;
    let quitFlushInProgress = false;
    const unlisteners: UnlistenFn[] = [];

    const subscribe = async <T,>(
      eventName: string,
      handler: (payload: T) => void,
    ) => {
      try {
        const unlisten = await listen<T>(eventName, (event) => {
          handler(event.payload);
        });
        if (disposed) {
          unlisten();
        } else {
          unlisteners.push(unlisten);
        }
      } catch {
        // Gracefully ignore when Tauri event bridge is unavailable
      }
    };

    void subscribe<HudMode>(HUD_EVENTS.MODE_CHANGED, (payload) => {
      if (payload === 'pill' || payload === 'expanded') {
        syncHudModeFromEvent(payload);
      }
    });
    void subscribe<unknown>(HUD_EVENTS.OPEN_SWITCHER, () => {
      openSwitcher();
    });
    void subscribe<string>(HUD_EVENTS.SHORTCUT_WARNING, (payload) => {
      if (typeof payload === 'string') {
        addWarning(payload);
      }
    });
    void subscribe<boolean>(HUD_EVENTS.ALWAYS_ON_TOP_CHANGED, (payload) => {
      if (typeof payload === 'boolean') {
        syncAlwaysOnTopFromEvent(payload);
      }
    });
    void subscribe<boolean>(HUD_EVENTS.GHOST_MODE_CHANGED, (payload) => {
      if (typeof payload === 'boolean') {
        syncGhostModeFromEvent(payload);
      }
    });
    void subscribe<unknown>(HUD_EVENTS.HOTKEYS_UPDATED, (payload) => {
      if (isHotkeysDto(payload)) {
        syncHotkeysFromEvent(payload);
      }
    });
    void subscribe<unknown>(HUD_EVENTS.DATA_CHANGED, () => {
      void refreshFromExternalChange();
    });
    void subscribe<unknown>(HUD_EVENTS.FLUSH_BEFORE_QUIT, () => {
      if (quitFlushInProgress) {
        return;
      }
      quitFlushInProgress = true;
      void flushAllPendingSavesWithTimeout(1200).finally(() => {
        void ipc.appQuit().catch(() => {
          quitFlushInProgress = false;
        });
      });
    });

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) {
        unlisten();
      }
      unlisteners.length = 0;
    };
  }, [
    syncHudModeFromEvent,
    openSwitcher,
    addWarning,
    syncAlwaysOnTopFromEvent,
    syncGhostModeFromEvent,
    syncHotkeysFromEvent,
    refreshFromExternalChange,
  ]);

  const selectedTask = useMemo(
    () =>
      selectedTaskId
        ? activeTasks.find((task) => task.id === selectedTaskId) ?? null
        : null,
    [activeTasks, selectedTaskId],
  );

  const selectedTaskSubtasks = useMemo(
    () =>
      selectedTask && !selectedTask.parentTaskId
        ? activeTasks.filter((task) => task.parentTaskId === selectedTask.id)
        : [],
    [activeTasks, selectedTask],
  );

  useWindowHeightSync({
    containerRef,
    mode: settings.hudMode,
    hasUndoToast: Boolean(undoToast),
    switcherOpen,
    detailOpen: Boolean(selectedTask),
    enabled: initialized,
  });

  const nextAction = useMemo(
    () => computeNextAction(activeTasks),
    [activeTasks],
  );

  const nextActionSubtaskCount = useMemo(() => {
    if (!nextAction) {
      return null;
    }
    let done = 0;
    let total = 0;
    for (const task of activeTasks) {
      if (task.parentTaskId === nextAction.id) {
        total += 1;
        if (task.isDone) {
          done += 1;
        }
      }
    }
    return total > 0 ? { done, total } : null;
  }, [activeTasks, nextAction]);

  const hasRootTasks = useMemo(
    () => activeTasks.some((task) => !task.parentTaskId),
    [activeTasks],
  );

  const hotkeys = useMemo<HotkeysDto>(
    () => ({
      hotkeyToggle: settings.hotkeyToggle,
      hotkeySwitcher: settings.hotkeySwitcher,
      hotkeyGhost: settings.hotkeyGhost,
    }),
    [settings.hotkeyToggle, settings.hotkeySwitcher, settings.hotkeyGhost],
  );

  const handleSelectProject = useCallback(
    (projectId: string) => {
      void setActiveProject(projectId);
    },
    [setActiveProject],
  );

  const handleCreateProject = useCallback(
    (name: string, color: string) => createProject(name, color),
    [createProject],
  );

  const handleUpdateProject = useCallback(
    (input: ProjectUpdateInput) => updateProject(input),
    [updateProject],
  );

  const handleDeleteProject = useCallback(
    (id: string) => deleteProject(id),
    [deleteProject],
  );

  const handleSaveContextNote = useCallback(
    (projectId: string, note: string) => updateContextNote(projectId, note),
    [updateContextNote],
  );

  const handleSetWorkspacePath = useCallback(
    (projectId: string, workspacePath: string | null) =>
      setProjectWorkspacePath(projectId, workspacePath),
    [setProjectWorkspacePath],
  );

  const handleCreateSubtask = useCallback(
    (parentTaskId: string, title: string) =>
      createSubtask(parentTaskId, title),
    [createSubtask],
  );

  const handleCloseActivity = useCallback(() => {
    setActivityOpen(false);
  }, [setActivityOpen]);

  const handleRefreshActivity = useCallback(() => {
    void loadActivityLogs();
  }, [loadActivityLogs]);

  const handleLogActivityNote = useCallback(
    (summary: string) =>
      logActivity(summary, { eventType: 'note', source: 'hud' }),
    [logActivity],
  );

  const handleCompleteNextAction = useCallback(
    (taskId: string) => {
      void toggleTaskDone(taskId, true);
    },
    [toggleTaskDone],
  );

  const handleToggleTaskDone = useCallback(
    (taskId: string, isDone: boolean) => {
      void toggleTaskDone(taskId, isDone);
    },
    [toggleTaskDone],
  );

  const handleUpdateTaskTitle = useCallback(
    (taskId: string, title: string) => {
      void updateTaskTitle(taskId, title);
    },
    [updateTaskTitle],
  );

  const handleUpdateTaskDetails = useCallback(
    (input: TaskUpdateDetailsInput) => updateTaskDetails(input),
    [updateTaskDetails],
  );

  const handleOpenTaskDetail = useCallback(
    (taskId: string) => {
      openTaskDetail(taskId);
    },
    [openTaskDetail],
  );

  const handlePinTaskAsNext = useCallback(
    (taskId: string) => {
      void pinTaskAsNext(taskId);
    },
    [pinTaskAsNext],
  );

  const handleDeleteTask = useCallback(
    (taskId: string) => {
      void deleteTask(taskId);
    },
    [deleteTask],
  );

  const handleReorderTasks = useCallback(
    (orderedOpenIds: string[]) => {
      void reorderTasks(orderedOpenIds);
    },
    [reorderTasks],
  );

  const handleCreateTaskOrThrow = useCallback(
    async (title: string, description?: string) => {
      const created = await createTask(title, undefined, description);
      if (!created) {
        throw new Error('Failed to create task.');
      }
    },
    [createTask],
  );

  const handleQuickCapture = useCallback(
    async ({ title, projectId, pinAsNext }: QuickCapturePayload) => {
      const created = await createTask(title, projectId, undefined, {
        pinAsNext,
      });
      if (!created) {
        throw new Error('Failed to create task.');
      }
    },
    [createTask],
  );

  const handleUndo = useCallback(() => {
    void undoLastComplete();
  }, [undoLastComplete]);

  const handleCloseOpacityPopover = useCallback(() => {
    setOpacityOpen(false);
  }, [setOpacityOpen]);

  const handleCloseSettings = useCallback(() => {
    setSettingsOpen(false);
  }, [setSettingsOpen]);

  const handleChangeOpacity = useCallback(
    (nextOpacity: number) => {
      void setOpacity(nextOpacity);
    },
    [setOpacity],
  );

  const handleToggleAlwaysOnTop = useCallback(() => {
    void setAlwaysOnTop(!settings.alwaysOnTop);
  }, [setAlwaysOnTop, settings.alwaysOnTop]);

  const handleToggleShowInTaskbar = useCallback(() => {
    void setShowInTaskbar(!settings.showInTaskbar);
  }, [setShowInTaskbar, settings.showInTaskbar]);

  const handleToggleGhostMode = useCallback(() => {
    void setGhostMode(!settings.ghostMode);
  }, [setGhostMode, settings.ghostMode]);

  const handleToggleAutostart = useCallback(() => {
    void setAutostart(!settings.autostartEnabled);
  }, [setAutostart, settings.autostartEnabled]);

  const handleUpdateHotkeys = useCallback(
    (input: SettingsUpdateHotkeysInput) => updateHotkeys(input),
    [updateHotkeys],
  );

  const handleCollapseToPill = useCallback(() => {
    void setHudMode('pill');
  }, [setHudMode]);

  const handleExpand = useCallback(() => {
    void setHudMode('expanded');
  }, [setHudMode]);

  const handleHideToTray = useCallback(() => {
    void hideToTray();
  }, [hideToTray]);

  const handleQuitApp = useCallback(() => {
    void quitApp();
  }, [quitApp]);

  const handleOpenSwitcher = useCallback(() => {
    restoreSwitcherTriggerRef.current = true;
    openSwitcher();
  }, [openSwitcher]);

  // The trigger is unmounted while the switcher is open, so refocus its remounted
  // instance. Skipped for the global hotkey, where focus returns to the previous app.
  useEffect(() => {
    if (switcherOpen || !restoreSwitcherTriggerRef.current) {
      return;
    }
    restoreSwitcherTriggerRef.current = false;
    containerRef.current
      ?.querySelector<HTMLElement>('[data-switcher-trigger]')
      ?.focus();
  }, [switcherOpen]);

  const handleCloseSwitcher = useCallback(
    (restoreFocus: boolean) => {
      void closeSwitcher(restoreFocus);
    },
    [closeSwitcher],
  );

  const undoToastElement = undoToast ? (
    <UndoToast
      toast={undoToast}
      onUndo={handleUndo}
      onDismiss={dismissUndoToast}
    />
  ) : undefined;

  return (
    <main
      ref={containerRef}
      style={{ width: `${HUD_DIMENSIONS.WIDTH}px` }}
      className="flex flex-col"
    >
      {switcherOpen ? (
        <QuickSwitcherModal
          open={switcherOpen}
          projects={projects}
          activeProjectId={settings.activeProjectId}
          onSelectProject={handleSelectProject}
          onQuickCapture={handleQuickCapture}
          onClose={handleCloseSwitcher}
        />
      ) : selectedTask ? (
        <TaskDetailView
          task={selectedTask}
          project={activeProject}
          isNextAction={nextAction?.id === selectedTask.id}
          ghostMode={settings.ghostMode}
          subtasks={selectedTaskSubtasks}
          onBack={closeTaskDetail}
          onUpdateDetails={handleUpdateTaskDetails}
          onToggleDone={handleToggleTaskDone}
          onPinAsNext={handlePinTaskAsNext}
          onDelete={handleDeleteTask}
          onCreateSubtask={handleCreateSubtask}
          onToggleSubtaskDone={handleToggleTaskDone}
          onDeleteSubtask={handleDeleteTask}
          undoToastSlot={undoToastElement}
        />
      ) : settings.hudMode === 'pill' ? (
        <MiniPill
          project={activeProject}
          nextAction={nextAction}
          ghostMode={settings.ghostMode}
          hotkeyGhost={settings.hotkeyGhost}
          onOpenSwitcher={handleOpenSwitcher}
          onCompleteNextAction={handleCompleteNextAction}
          onExpand={handleExpand}
          focusTimer={focusTimer.state}
          undoToastSlot={undoToastElement}
        />
      ) : (
        <ExpandedCard
          projects={projects}
          activeProjectId={settings.activeProjectId}
          opacity={settings.opacity}
          opacityOpen={opacityOpen}
          settingsOpen={settingsOpen}
          alwaysOnTop={settings.alwaysOnTop}
          ghostMode={settings.ghostMode}
          autostartEnabled={settings.autostartEnabled}
          showInTaskbar={settings.showInTaskbar}
          hotkeys={hotkeys}
          obsidianVaultDir={settings.obsidianVaultDir}
          obsidianSyncStatus={obsidianSyncStatus}
          warnings={warnings}
          error={error}
          onToggleOpacityPopover={toggleOpacityOpen}
          onCloseOpacityPopover={handleCloseOpacityPopover}
          onChangeOpacity={handleChangeOpacity}
          onToggleSettings={toggleSettingsOpen}
          onCloseSettings={handleCloseSettings}
          onToggleGhostMode={handleToggleGhostMode}
          onToggleAutostart={handleToggleAutostart}
          onToggleShowInTaskbar={handleToggleShowInTaskbar}
          onQuitApp={handleQuitApp}
          onUpdateHotkeys={handleUpdateHotkeys}
          onLoadObsidianStatus={loadObsidianStatus}
          onSetObsidianVault={setObsidianVault}
          onTriggerObsidianSync={triggerObsidianSync}
          onExportJson={exportJson}
          onImportJson={importJson}
          onExportMarkdown={exportMarkdown}
          onImportMarkdown={importMarkdown}
          onToggleAlwaysOnTop={handleToggleAlwaysOnTop}
          onCollapseToPill={handleCollapseToPill}
          onHideToTray={handleHideToTray}
          onSelectProject={handleSelectProject}
          onCreateProject={handleCreateProject}
          onUpdateProject={handleUpdateProject}
          onSetWorkspacePath={handleSetWorkspacePath}
          onDeleteProject={handleDeleteProject}
          activityOpen={activityOpen}
          activityLogs={activityLogs}
          activityLoading={activityLoading}
          onToggleActivity={toggleActivityOpen}
          onCloseActivity={handleCloseActivity}
          onRefreshActivity={handleRefreshActivity}
          onLogActivity={handleLogActivityNote}
          onDismissWarning={dismissWarning}
          onClearError={clearError}
          onOpenSwitcher={handleOpenSwitcher}
          focusTimer={focusTimer}
          undoToastSlot={undoToastElement}
        >
          {activeProject ? (
            <>
              <NextActionHero
                task={nextAction}
                hasAnyTasks={hasRootTasks}
                subtaskCount={nextActionSubtaskCount}
                onComplete={handleCompleteNextAction}
                onUpdateTitle={handleUpdateTaskTitle}
                onOpenDetail={handleOpenTaskDetail}
              />
              <ContextNoteInput
                projectId={activeProject.id}
                value={activeProject.contextNote}
                onSave={handleSaveContextNote}
              />
              <TaskQueue
                tasks={activeTasks}
                nextActionId={nextAction?.id ?? null}
                onToggleDone={handleToggleTaskDone}
                onPinAsNext={handlePinTaskAsNext}
                onUpdateTitle={handleUpdateTaskTitle}
                onDelete={handleDeleteTask}
                onOpenDetail={handleOpenTaskDetail}
                onReorder={handleReorderTasks}
              />
              <QuickAddInput onAdd={handleCreateTaskOrThrow} />
              <DoneSection
                tasks={activeTasks}
                onToggleDone={handleToggleTaskDone}
                onDelete={handleDeleteTask}
                onOpenDetail={handleOpenTaskDetail}
              />
            </>
          ) : (
            <div className="flex flex-col items-center justify-center gap-2 rounded-[8px] border border-dashed border-[var(--hud-border-strong)] bg-[var(--surface-context)] px-4 py-8 text-center">
              <span
                aria-hidden="true"
                className="inline-flex h-7 w-7 items-center justify-center rounded-full border border-[var(--amber-border)] bg-[var(--amber-dim)] text-[13px] font-bold text-[var(--amber)]"
              >
                +
              </span>
              <div className="text-[12.5px] font-semibold text-[var(--text-primary)]">
                No projects yet
              </div>
              <p className="max-w-[280px] text-[11px] leading-[1.45] text-[var(--text-secondary)]">
                Click{' '}
                <span className="font-mono font-semibold text-[var(--amber-light)]">
                  +
                </span>{' '}
                above to create one and start tracking your Next Action.
              </p>
            </div>
          )}
        </ExpandedCard>
      )}
    </main>
  );
}
