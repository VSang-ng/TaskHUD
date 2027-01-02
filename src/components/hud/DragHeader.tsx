import { useRef } from 'react';
import {
  ArrowDownToLine,
  Ghost,
  Pin,
  SlidersHorizontal,
  X,
} from 'lucide-react';
import { DEFAULT_HOTKEYS } from '../../lib/constants';
import type {
  AppErrorDto,
  HotkeysDto,
  ObsidianSyncStatusDto,
  SettingsUpdateHotkeysInput,
  SyncReportDto,
} from '../../types/hud';
import { IconButton } from '../ui/IconButton';
import { OpacityPopover } from './OpacityPopover';
import {
  SettingsPopover,
  type HotkeyUpdateResult,
} from './SettingsPopover';

export interface DragHeaderProps {
  opacity: number;
  opacityOpen: boolean;
  settingsOpen: boolean;
  alwaysOnTop: boolean;
  ghostMode: boolean;
  autostartEnabled: boolean;
  showInTaskbar: boolean;
  focusTimerEnabled?: boolean;
  hotkeys: HotkeysDto;
  obsidianVaultDir: string | null;
  obsidianSyncStatus: ObsidianSyncStatusDto | null;
  error?: AppErrorDto | null;
  onToggleOpacityPopover: () => void;
  onCloseOpacityPopover: () => void;
  onChangeOpacity: (opacity: number) => void;
  onToggleSettings: () => void;
  onCloseSettings: () => void;
  onToggleGhostMode: () => void;
  onToggleAutostart: () => void;
  onToggleShowInTaskbar: () => void;
  onToggleFocusTimerEnabled?: () => void;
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
}

export function DragHeader({
  opacity,
  opacityOpen,
  settingsOpen,
  alwaysOnTop,
  ghostMode,
  autostartEnabled,
  showInTaskbar,
  focusTimerEnabled = false,
  hotkeys,
  obsidianVaultDir,
  obsidianSyncStatus,
  error = null,
  onToggleOpacityPopover,
  onCloseOpacityPopover,
  onChangeOpacity,
  onToggleSettings,
  onCloseSettings,
  onToggleGhostMode,
  onToggleAutostart,
  onToggleShowInTaskbar,
  onToggleFocusTimerEnabled,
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
}: DragHeaderProps) {
  const opacityButtonRef = useRef<HTMLButtonElement>(null);
  const settingsButtonRef = useRef<HTMLButtonElement>(null);
  const opacityPercent = Math.round(opacity * 100);

  return (
    <header className="relative flex h-9 shrink-0 items-center justify-between border-b border-[var(--hud-border-subtle)] bg-[rgba(255,255,255,0.015)] pl-3 pr-2">
      <div
        data-tauri-drag-region
        className="flex h-full min-w-0 flex-1 cursor-grab items-center gap-2 active:cursor-grabbing"
      >
        <span
          className="pointer-events-none inline-flex shrink-0 items-center text-[var(--text-muted)]"
          aria-hidden="true"
        >
          <svg width="10" height="14" viewBox="0 0 10 14" fill="currentColor">
            <circle cx="2.5" cy="3" r="1.1" />
            <circle cx="7.5" cy="3" r="1.1" />
            <circle cx="2.5" cy="7" r="1.1" />
            <circle cx="7.5" cy="7" r="1.1" />
            <circle cx="2.5" cy="11" r="1.1" />
            <circle cx="7.5" cy="11" r="1.1" />
          </svg>
        </span>

        <span
          className="pointer-events-none inline-flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-[5px] border border-[rgba(245,158,11,0.42)] bg-[rgba(245,158,11,0.14)]"
          aria-hidden="true"
        >
          <svg width="11" height="11" viewBox="0 0 16 16" fill="none">
            <rect x="2" y="2.8" width="12" height="2.4" rx="1" fill="#F59E0B" />
            <rect x="2" y="7.2" width="8.2" height="2.2" rx="1" fill="#CBD5E1" />
            <rect x="2" y="11.4" width="5" height="2.2" rx="1" fill="#64748B" />
          </svg>
        </span>

        <span className="pointer-events-none truncate text-[12px] font-semibold tracking-[0.01em] text-[var(--text-primary)]">
          TaskHUD
        </span>
      </div>

      <div className="flex shrink-0 items-center gap-0.5">
        <button
          ref={opacityButtonRef}
          type="button"
          onClick={onToggleOpacityPopover}
          aria-expanded={opacityOpen}
          aria-haspopup="dialog"
          title="Adjust background opacity (40%–100%)"
          className={`hud-tabular mr-0.5 cursor-pointer rounded-[4px] border px-1.5 py-[2px] font-mono text-[10.5px] transition-colors ${
            opacityOpen
              ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)]'
              : 'border-[rgba(255,255,255,0.07)] bg-[rgba(255,255,255,0.045)] text-[var(--text-secondary)] hover:bg-[rgba(255,255,255,0.09)] hover:text-[var(--text-primary)]'
          }`}
        >
          {opacityPercent}%
        </button>

        <IconButton
          label={
            ghostMode
              ? `Ghost Click-Through: On (${hotkeys.hotkeyGhost})`
              : `Enable Ghost Click-Through (${hotkeys.hotkeyGhost})`
          }
          active={ghostMode}
          onClick={onToggleGhostMode}
        >
          <Ghost className="h-3 w-3" strokeWidth={1.85} />
        </IconButton>

        <IconButton
          ref={settingsButtonRef}
          label="Settings (Hotkeys, Backup & Obsidian)"
          active={settingsOpen}
          aria-expanded={settingsOpen}
          aria-haspopup="dialog"
          onClick={onToggleSettings}
        >
          <SlidersHorizontal className="h-3 w-3" strokeWidth={1.85} />
        </IconButton>

        <IconButton
          label={
            alwaysOnTop
              ? 'Always on Top: On (click to disable)'
              : 'Always on Top: Off (click to enable)'
          }
          active={alwaysOnTop}
          onClick={onToggleAlwaysOnTop}
        >
          <Pin className="h-3 w-3" strokeWidth={1.8} />
        </IconButton>

        <IconButton
          label="Collapse to Mini Pill"
          onClick={onCollapseToPill}
        >
          <ArrowDownToLine className="h-3 w-3" strokeWidth={1.9} />
        </IconButton>

        <IconButton
          label={`Hide to System Tray (${hotkeys.hotkeyToggle || DEFAULT_HOTKEYS.TOGGLE} to reopen)`}
          onClick={onHideToTray}
        >
          <X className="h-3.5 w-3.5" strokeWidth={1.9} />
        </IconButton>
      </div>

      <OpacityPopover
        open={opacityOpen}
        opacity={opacity}
        onChangeOpacity={onChangeOpacity}
        onClose={onCloseOpacityPopover}
        anchorRef={opacityButtonRef}
      />

      <SettingsPopover
        open={settingsOpen}
        ghostMode={ghostMode}
        autostartEnabled={autostartEnabled}
        showInTaskbar={showInTaskbar}
        focusTimerEnabled={focusTimerEnabled}
        hotkeys={hotkeys}
        obsidianVaultDir={obsidianVaultDir}
        obsidianSyncStatus={obsidianSyncStatus}
        error={error}
        onToggleGhostMode={onToggleGhostMode}
        onToggleAutostart={onToggleAutostart}
        onToggleShowInTaskbar={onToggleShowInTaskbar}
        onToggleFocusTimerEnabled={onToggleFocusTimerEnabled}
        onQuitApp={onQuitApp}
        onUpdateHotkeys={onUpdateHotkeys}
        onLoadObsidianStatus={onLoadObsidianStatus}
        onSetObsidianVault={onSetObsidianVault}
        onTriggerObsidianSync={onTriggerObsidianSync}
        onExportJson={onExportJson}
        onImportJson={onImportJson}
        onExportMarkdown={onExportMarkdown}
        onImportMarkdown={onImportMarkdown}
        onClose={onCloseSettings}
        anchorRef={settingsButtonRef}
      />
    </header>
  );
}
