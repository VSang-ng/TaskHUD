import { Fragment } from 'react';
import type { ReactNode } from 'react';
import { AlertCircle, AlertTriangle, Ghost, X } from 'lucide-react';
import type { UseFocusTimerReturn } from '../../hooks/useFocusTimer';
import { DEFAULT_HOTKEYS } from '../../lib/constants';
import type {
  ActivityLogDto,
  AppErrorDto,
  HotkeysDto,
  ObsidianSyncStatusDto,
  ProjectSummaryDto,
  ProjectUpdateInput,
  SettingsUpdateHotkeysInput,
  SyncReportDto,
} from '../../types/hud';
import { IconButton } from '../ui/IconButton';
import { Kbd } from '../ui/Kbd';
import { ActivityLogDrawer } from './ActivityLogDrawer';
import { DragHeader } from './DragHeader';
import { FocusTimerBar } from './FocusTimerBar';
import { ProjectStrip } from './ProjectStrip';
import type { HotkeyUpdateResult } from './SettingsPopover';

export interface ExpandedCardProps {
  projects: ProjectSummaryDto[];
  activeProjectId: string | null;
  opacity: number;
  opacityOpen: boolean;
  settingsOpen: boolean;
  alwaysOnTop: boolean;
  ghostMode: boolean;
  autostartEnabled: boolean;
  showInTaskbar: boolean;
  hotkeys: HotkeysDto;
  obsidianVaultDir: string | null;
  obsidianSyncStatus: ObsidianSyncStatusDto | null;
  warnings: string[];
  error?: AppErrorDto | null;
  onToggleOpacityPopover: () => void;
  onCloseOpacityPopover: () => void;
  onChangeOpacity: (opacity: number) => void;
  onToggleSettings: () => void;
  onCloseSettings: () => void;
  onToggleGhostMode: () => void;
  onToggleAutostart: () => void;
  onToggleShowInTaskbar: () => void;
  onQuitApp: () => void;
  onUpdateHotkeys: (
    input: SettingsUpdateHotkeysInput,
  ) => Promise<HotkeyUpdateResult>;
  onLoadObsidianStatus: () => Promise<ObsidianSyncStatusDto | null>;
  onSetObsidianVault: (
    vaultDir: string | null,
  ) => Promise<ObsidianSyncStatusDto | null>;
  onTriggerObsidianSync: () => Promise<ObsidianSyncStatusDto | null>;
  onExportJson: (path: string) => Promise<SyncReportDto | null>;
  onImportJson: (path: string) => Promise<SyncReportDto | null>;
  onExportMarkdown: (dir: string) => Promise<SyncReportDto | null>;
  onImportMarkdown: (dir: string) => Promise<SyncReportDto | null>;
  onToggleAlwaysOnTop: () => void;
  onCollapseToPill: () => void;
  onHideToTray: () => void;
  onSelectProject: (id: string) => void;
  onCreateProject: (name: string, color: string) => Promise<unknown> | void;
  onUpdateProject: (input: ProjectUpdateInput) => Promise<unknown> | void;
  onSetWorkspacePath?: (
    id: string,
    workspacePath: string | null,
  ) => Promise<ProjectSummaryDto | null> | void;
  onDeleteProject: (id: string) => Promise<unknown> | void;
  activityOpen?: boolean;
  activityLogs?: ActivityLogDto[];
  activityLoading?: boolean;
  onToggleActivity?: () => void;
  onCloseActivity?: () => void;
  onRefreshActivity?: () => void;
  onLogActivity?: (summary: string) => Promise<ActivityLogDto | null> | void;
  onDismissWarning: (index: number) => void;
  onClearError?: () => void;
  onOpenSwitcher?: () => void;
  focusTimer?: UseFocusTimerReturn | null;
  children: ReactNode;
  undoToastSlot?: ReactNode;
}

function HotkeyParts({ combo }: { combo: string }) {
  const parts = combo
    .split('+')
    .map((part) => part.trim())
    .filter(Boolean);

  return (
    <span className="inline-flex items-center gap-[2px]">
      {parts.map((part, idx) => (
        <Fragment key={`${part}-${idx}`}>
          {idx > 0 && <span className="text-[var(--text-muted)]">+</span>}
          <Kbd>{part}</Kbd>
        </Fragment>
      ))}
    </span>
  );
}

export function ExpandedCard({
  projects,
  activeProjectId,
  opacity,
  opacityOpen,
  settingsOpen,
  alwaysOnTop,
  ghostMode,
  autostartEnabled,
  showInTaskbar,
  hotkeys,
  obsidianVaultDir,
  obsidianSyncStatus,
  warnings,
  error = null,
  onToggleOpacityPopover,
  onCloseOpacityPopover,
  onChangeOpacity,
  onToggleSettings,
  onCloseSettings,
  onToggleGhostMode,
  onToggleAutostart,
  onToggleShowInTaskbar,
  onQuitApp,
  onUpdateHotkeys,
  onLoadObsidianStatus,
  onSetObsidianVault,
  onTriggerObsidianSync,
  onExportJson,
  onImportJson,
  onExportMarkdown,
  onImportMarkdown,
  onToggleAlwaysOnTop,
  onCollapseToPill,
  onHideToTray,
  onSelectProject,
  onCreateProject,
  onUpdateProject,
  onSetWorkspacePath,
  onDeleteProject,
  activityOpen = false,
  activityLogs = [],
  activityLoading = false,
  onToggleActivity,
  onCloseActivity,
  onRefreshActivity,
  onLogActivity,
  onDismissWarning,
  onClearError,
  onOpenSwitcher,
  focusTimer = null,
  children,
  undoToastSlot,
}: ExpandedCardProps) {
  const hasUndoToast = Boolean(undoToastSlot);
  const activeProject =
    activeProjectId !== null
      ? (projects.find((project) => project.id === activeProjectId) ?? null)
      : null;
  const hotkeyToggle = hotkeys.hotkeyToggle || DEFAULT_HOTKEYS.TOGGLE;
  const hotkeySwitcher = hotkeys.hotkeySwitcher || DEFAULT_HOTKEYS.SWITCHER;
  const hotkeyGhost = hotkeys.hotkeyGhost || DEFAULT_HOTKEYS.GHOST;

  return (
    <div className="flex w-[400px] flex-col">
      <div
        className={`hud-shell flex w-[400px] flex-col ${
          ghostMode
            ? 'hud-shell-ghost border-dashed border-amber-400/55'
            : ''
        } ${settingsOpen ? 'min-h-[430px]' : ''} ${
          hasUndoToast ? 'max-h-[534px]' : 'max-h-[580px]'
        }`}
      >
        <DragHeader
          opacity={opacity}
          opacityOpen={opacityOpen}
          settingsOpen={settingsOpen}
          alwaysOnTop={alwaysOnTop}
          ghostMode={ghostMode}
          autostartEnabled={autostartEnabled}
          showInTaskbar={showInTaskbar}
          focusTimerEnabled={focusTimer?.state.enabled ?? false}
          hotkeys={hotkeys}
          obsidianVaultDir={obsidianVaultDir}
          obsidianSyncStatus={obsidianSyncStatus}
          error={error}
          onToggleOpacityPopover={onToggleOpacityPopover}
          onCloseOpacityPopover={onCloseOpacityPopover}
          onChangeOpacity={onChangeOpacity}
          onToggleSettings={onToggleSettings}
          onCloseSettings={onCloseSettings}
          onToggleGhostMode={onToggleGhostMode}
          onToggleAutostart={onToggleAutostart}
          onToggleShowInTaskbar={onToggleShowInTaskbar}
          onToggleFocusTimerEnabled={focusTimer?.toggleEnabled}
          onQuitApp={onQuitApp}
          onUpdateHotkeys={onUpdateHotkeys}
          onLoadObsidianStatus={onLoadObsidianStatus}
          onSetObsidianVault={onSetObsidianVault}
          onTriggerObsidianSync={onTriggerObsidianSync}
          onExportJson={onExportJson}
          onImportJson={onImportJson}
          onExportMarkdown={onExportMarkdown}
          onImportMarkdown={onImportMarkdown}
          onToggleAlwaysOnTop={onToggleAlwaysOnTop}
          onCollapseToPill={onCollapseToPill}
          onHideToTray={onHideToTray}
        />

        {ghostMode && (
          <div
            role="status"
            className="flex shrink-0 items-center justify-between border-b border-amber-400/25 bg-[rgba(245,158,11,0.09)] px-3 py-1 font-mono text-[10px] text-amber-300"
          >
            <span className="inline-flex min-w-0 items-center gap-1.5 truncate font-semibold tracking-[0.03em]">
              <Ghost
                className="h-3 w-3 shrink-0 text-[var(--amber)]"
                strokeWidth={2}
                aria-hidden="true"
              />
              <span className="truncate">GHOST · {hotkeyGhost}</span>
            </span>
            <span className="shrink-0 text-[9.5px] text-amber-200/75">
              Click-through
            </span>
          </div>
        )}

        <ProjectStrip
          projects={projects}
          activeProjectId={activeProjectId}
          onSelectProject={onSelectProject}
          onCreateProject={onCreateProject}
          onUpdateProject={onUpdateProject}
          onSetWorkspacePath={onSetWorkspacePath}
          onDeleteProject={onDeleteProject}
          onOpenSwitcher={onOpenSwitcher}
          activityOpen={activityOpen}
          onToggleActivity={onToggleActivity}
        />

        {activityOpen && onCloseActivity ? (
          <ActivityLogDrawer
            open={activityOpen}
            project={activeProject}
            logs={activityLogs}
            loading={activityLoading}
            onClose={onCloseActivity}
            onRefresh={onRefreshActivity}
            onLogNote={onLogActivity}
          />
        ) : null}

        {warnings.length > 0 && (
          <div className="flex shrink-0 flex-col gap-1 px-3 pb-1.5">
            {warnings.map((warning, index) => (
              <div
                key={`${warning}-${index}`}
                role="status"
                className="flex items-start gap-2 rounded-[6px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2.5 py-1.5 text-[11px] leading-[1.35] text-[#fde68a]"
              >
                <AlertTriangle
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--amber)]"
                  strokeWidth={2}
                />
                <span className="min-w-0 flex-1 break-words">{warning}</span>
                <IconButton
                  size="xs"
                  label="Dismiss warning"
                  onClick={() => onDismissWarning(index)}
                  className="text-[#fde68a]/80 hover:text-[#fde68a]"
                >
                  <X className="h-3 w-3" />
                </IconButton>
              </div>
            ))}
          </div>
        )}

        {error && (
          <div className="shrink-0 px-3 pb-1.5">
            <div
              role="alert"
              className="flex items-start gap-2 rounded-[6px] border border-[rgba(252,165,165,0.34)] bg-[rgba(239,68,68,0.12)] px-2.5 py-1.5 text-[11px] leading-[1.35] text-[#fecaca]"
            >
              <AlertCircle
                className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--danger)]"
                strokeWidth={2}
              />
              <span className="min-w-0 flex-1 break-words">{error.message}</span>
              {onClearError && (
                <IconButton
                  size="xs"
                  label="Dismiss error"
                  onClick={onClearError}
                  className="text-[#fecaca]/80 hover:text-[#fecaca]"
                >
                  <X className="h-3 w-3" />
                </IconButton>
              )}
            </div>
          </div>
        )}

        <div className="flex min-h-0 flex-1 flex-col gap-[9px] overflow-y-auto px-3 pt-1.5 pb-2.5">
          {children}
        </div>

        {focusTimer?.state.enabled && <FocusTimerBar focusTimer={focusTimer} />}

        <footer className="flex h-[30px] shrink-0 items-center justify-between border-t border-[rgba(255,255,255,0.06)] bg-[var(--surface-footer)] px-[11px] font-mono text-[10px] text-[var(--text-muted)]">
          <span className="inline-flex items-center gap-1.5">
            <HotkeyParts combo={hotkeyToggle} />
            <span>Toggle</span>
          </span>

          {onOpenSwitcher ? (
            <button
              type="button"
              data-switcher-trigger
              onClick={onOpenSwitcher}
              className="inline-flex cursor-pointer items-center gap-1.5 text-[var(--text-muted)] transition-colors hover:text-[var(--text-secondary)]"
            >
              <HotkeyParts combo={hotkeySwitcher} />
              <span>Switcher</span>
            </button>
          ) : (
            <span className="inline-flex items-center gap-1.5">
              <HotkeyParts combo={hotkeySwitcher} />
              <span>Switcher</span>
            </span>
          )}
        </footer>
      </div>

      {undoToastSlot && <div className="mt-1.5 w-[400px]">{undoToastSlot}</div>}
    </div>
  );
}
