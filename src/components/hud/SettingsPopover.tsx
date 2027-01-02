import { useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import { FolderSync, Keyboard, Power } from 'lucide-react';
import { useEscapeLayer } from '../../hooks/useEscapeLayer';
import type {
  AppErrorDto,
  HotkeysDto,
  ObsidianSyncStatusDto,
  SettingsUpdateHotkeysInput,
  SyncReportDto,
} from '../../types/hud';
import { BackupSyncTab } from './settings/BackupSyncTab';
import { GeneralSection } from './settings/GeneralSection';
import { HotkeysSection } from './settings/HotkeysSection';
import type { HotkeyUpdateResult, SettingsTab } from './settings/types';
import { useBackupSyncSettings } from './settings/useBackupSyncSettings';
import { useHotkeysSettings } from './settings/useHotkeysSettings';

export type { HotkeyUpdateResult } from './settings/types';

export interface SettingsPopoverProps {
  open: boolean;
  ghostMode: boolean;
  autostartEnabled: boolean;
  showInTaskbar: boolean;
  focusTimerEnabled?: boolean;
  hotkeys: HotkeysDto;
  obsidianVaultDir: string | null;
  obsidianSyncStatus: ObsidianSyncStatusDto | null;
  error?: AppErrorDto | null;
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
  onClose: () => void;
  anchorRef?: RefObject<HTMLElement | null>;
}

export function SettingsPopover({
  open,
  ghostMode,
  autostartEnabled,
  showInTaskbar,
  focusTimerEnabled = false,
  hotkeys,
  obsidianVaultDir,
  obsidianSyncStatus,
  error = null,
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
  onClose,
  anchorRef,
}: SettingsPopoverProps) {
  const popoverRef = useRef<HTMLDivElement>(null);
  const [activeTab, setActiveTab] = useState<SettingsTab>('general');

  const hotkeysState = useHotkeysSettings({
    open,
    hotkeys,
    onUpdateHotkeys,
  });

  const backupSyncState = useBackupSyncSettings({
    open,
    obsidianVaultDir,
    obsidianSyncStatus,
    error,
    onLoadObsidianStatus,
    onSetObsidianVault,
    onTriggerObsidianSync,
    onExportJson,
    onImportJson,
    onExportMarkdown,
    onImportMarkdown,
  });

  const { cancelRecording } = hotkeysState;

  useEffect(() => {
    if (!open) {
      return;
    }

    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (!target) {
        return;
      }
      if (popoverRef.current?.contains(target)) {
        return;
      }
      if (anchorRef?.current?.contains(target)) {
        return;
      }
      cancelRecording();
      onClose();
    };

    document.addEventListener('mousedown', handleMouseDown);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
    };
  }, [open, onClose, anchorRef, cancelRecording]);

  useEscapeLayer(open, onClose);

  if (!open) {
    return null;
  }

  const handleSelectTab = (tab: SettingsTab) => {
    cancelRecording();
    setActiveTab(tab);
    if (tab === 'sync') {
      void onLoadObsidianStatus();
    }
  };

  return (
    <div
      ref={popoverRef}
      role="dialog"
      aria-label="TaskHUD Settings"
      className="absolute left-2 right-2 top-[34px] z-50 max-h-[min(450px,calc(100vh-44px))] overflow-y-auto rounded-[8px] border border-[var(--hud-border-strong)] bg-[#14171c]/98 p-2.5 shadow-[0_16px_36px_rgba(0,0,0,0.68)]"
    >
      {/* Compact 2-tab switcher */}
      <div
        role="tablist"
        aria-label="Settings tabs"
        className="mb-2.5 grid grid-cols-2 gap-1 rounded-[6px] border border-[rgba(255,255,255,0.07)] bg-[rgba(255,255,255,0.03)] p-[2px]"
      >
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'general'}
          onClick={() => handleSelectTab('general')}
          className={`flex cursor-pointer items-center justify-center gap-1.5 rounded-[4px] px-2 py-1 text-[11px] font-medium transition-colors ${
            activeTab === 'general'
              ? 'border border-[var(--amber-border)] bg-[var(--amber-dim)] font-semibold text-[var(--amber-light)]'
              : 'border border-transparent text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
          }`}
        >
          <Keyboard className="h-3 w-3 shrink-0" strokeWidth={1.9} />
          <span className="truncate">General & Hotkeys</span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'sync'}
          onClick={() => handleSelectTab('sync')}
          className={`flex cursor-pointer items-center justify-center gap-1.5 rounded-[4px] px-2 py-1 text-[11px] font-medium transition-colors ${
            activeTab === 'sync'
              ? 'border border-[var(--amber-border)] bg-[var(--amber-dim)] font-semibold text-[var(--amber-light)]'
              : 'border border-transparent text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
          }`}
        >
          <FolderSync className="h-3 w-3 shrink-0" strokeWidth={1.9} />
          <span className="truncate">Backup & Obsidian</span>
          {backupSyncState.isMirrorEnabled && (
            <span
              aria-hidden="true"
              className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--emerald)]"
            />
          )}
        </button>
      </div>

      {activeTab === 'general' ? (
        <div role="tabpanel" aria-label="General and Hotkeys">
          <GeneralSection
            ghostMode={ghostMode}
            ghostHotkey={hotkeys.hotkeyGhost}
            autostartEnabled={autostartEnabled}
            showInTaskbar={showInTaskbar}
            focusTimerEnabled={focusTimerEnabled}
            onToggleGhostMode={onToggleGhostMode}
            onToggleAutostart={onToggleAutostart}
            onToggleShowInTaskbar={onToggleShowInTaskbar}
            onToggleFocusTimerEnabled={onToggleFocusTimerEnabled}
          />

          <div className="h-px bg-[var(--hud-border-subtle)]" />

          <HotkeysSection
            draft={hotkeysState.draft}
            recordingField={hotkeysState.recordingField}
            recordHint={hotkeysState.recordHint}
            validationError={hotkeysState.validationError}
            saveWarnings={hotkeysState.saveWarnings}
            saveMessage={hotkeysState.saveMessage}
            isSaving={hotkeysState.isSaving}
            onCancelRecording={hotkeysState.cancelRecording}
            onFieldChange={hotkeysState.handleFieldChange}
            onToggleRecord={hotkeysState.handleToggleRecord}
            onSave={hotkeysState.handleSave}
            onResetDefaults={hotkeysState.handleResetDefaults}
          />
        </div>
      ) : (
        <BackupSyncTab
          isMirrorEnabled={backupSyncState.isMirrorEnabled}
          syncedFilesCount={backupSyncState.syncedFilesCount}
          lastSyncedLabel={backupSyncState.lastSyncedLabel}
          lastMirrorError={backupSyncState.lastMirrorError}
          vaultInput={backupSyncState.vaultInput}
          mirrorAction={backupSyncState.mirrorAction}
          isMirrorBusy={backupSyncState.isMirrorBusy}
          mirrorFeedback={backupSyncState.mirrorFeedback}
          backupPath={backupSyncState.backupPath}
          backupAction={backupSyncState.backupAction}
          isBackupBusy={backupSyncState.isBackupBusy}
          backupFeedback={backupSyncState.backupFeedback}
          onVaultInputChange={backupSyncState.handleVaultInputChange}
          onBackupPathChange={backupSyncState.handleBackupPathChange}
          onSaveObsidianVault={backupSyncState.handleSaveObsidianVault}
          onTriggerObsidianSync={backupSyncState.handleTriggerObsidianSync}
          onDisableObsidianMirror={backupSyncState.handleDisableObsidianMirror}
          onManualBackup={backupSyncState.handleManualBackup}
          resolveFeedbackError={backupSyncState.resolveFeedbackError}
        />
      )}

      <div className="mt-2.5 border-t border-[var(--hud-border-subtle)] pt-2">
        <button
          type="button"
          onClick={onQuitApp}
          className="flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-[5px] border border-[rgba(252,165,165,0.22)] bg-[rgba(239,68,68,0.08)] px-2.5 py-1.5 text-[11px] font-medium text-[#fecaca] transition-colors hover:border-[rgba(252,165,165,0.40)] hover:bg-[rgba(239,68,68,0.16)] hover:text-white"
        >
          <Power
            className="h-3.5 w-3.5 shrink-0 text-[var(--danger)]"
            strokeWidth={2}
            aria-hidden="true"
          />
          <span>Quit TaskHUD</span>
        </button>
      </div>
    </div>
  );
}
