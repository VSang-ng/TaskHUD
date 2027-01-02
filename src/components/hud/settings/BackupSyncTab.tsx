import {
  AlertCircle,
  Check,
  Download,
  FolderSync,
  HardDrive,
  PowerOff,
  RefreshCw,
  Upload,
} from 'lucide-react';
import type { InlineFeedback, ManualBackupAction } from './types';

export interface BackupSyncTabProps {
  isMirrorEnabled: boolean;
  syncedFilesCount: number;
  lastSyncedLabel: string | null;
  lastMirrorError?: string | null;
  vaultInput: string;
  mirrorAction: 'save' | 'sync' | 'disable' | null;
  isMirrorBusy: boolean;
  mirrorFeedback: InlineFeedback | null;
  backupPath: string;
  backupAction: ManualBackupAction | null;
  isBackupBusy: boolean;
  backupFeedback: InlineFeedback | null;
  onVaultInputChange: (value: string) => void;
  onBackupPathChange: (value: string) => void;
  onSaveObsidianVault: () => Promise<void>;
  onTriggerObsidianSync: () => Promise<void>;
  onDisableObsidianMirror: () => Promise<void>;
  onManualBackup: (action: ManualBackupAction) => Promise<void>;
  resolveFeedbackError: (feedback: InlineFeedback) => string;
}

export function BackupSyncTab({
  isMirrorEnabled,
  syncedFilesCount,
  lastSyncedLabel,
  lastMirrorError = null,
  vaultInput,
  mirrorAction,
  isMirrorBusy,
  mirrorFeedback,
  backupPath,
  backupAction,
  isBackupBusy,
  backupFeedback,
  onVaultInputChange,
  onBackupPathChange,
  onSaveObsidianVault,
  onTriggerObsidianSync,
  onDisableObsidianMirror,
  onManualBackup,
  resolveFeedbackError,
}: BackupSyncTabProps) {
  const trimmedLastMirrorError = lastMirrorError?.trim() || null;

  return (
    <div
      role="tabpanel"
      aria-label="Backup and Obsidian"
      className="flex flex-col gap-2.5"
    >
      {/* Section A: Obsidian 2-Way Mirror */}
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex min-w-0 items-center gap-1.5 text-[11.5px] font-semibold text-[var(--text-primary)]">
            <FolderSync
              className={`h-3.5 w-3.5 shrink-0 ${
                isMirrorEnabled
                  ? 'text-[var(--emerald)]'
                  : 'text-[var(--text-secondary)]'
              }`}
              strokeWidth={1.9}
              aria-hidden="true"
            />
            <span className="truncate">Obsidian 2-Way Mirror</span>
          </span>

          <span
            role="status"
            className={`hud-tabular inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-[1px] font-mono text-[10px] ${
              isMirrorEnabled
                ? 'border-[rgba(16,185,129,0.34)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]'
                : 'border-[rgba(255,255,255,0.10)] bg-[rgba(255,255,255,0.04)] text-[var(--text-muted)]'
            }`}
          >
            <span
              aria-hidden="true"
              className={`h-1.5 w-1.5 rounded-full ${
                isMirrorEnabled ? 'bg-[var(--emerald)]' : 'bg-[var(--slate)]'
              }`}
            />
            {isMirrorEnabled
              ? `Active · ${syncedFilesCount} ${syncedFilesCount === 1 ? 'file' : 'files'}`
              : 'Off'}
          </span>
        </div>

        <p className="text-[10px] leading-[1.35] text-[var(--text-muted)]">
          {isMirrorEnabled && lastSyncedLabel
            ? `Auto 2-way sync · Last synced at ${lastSyncedLabel}`
            : 'Automatically 2-way mirror Markdown files with your Vault'}
        </p>

        <input
          id="hud-obsidian-vault"
          type="text"
          aria-label="Obsidian Vault folder path"
          value={vaultInput}
          disabled={isMirrorBusy}
          placeholder="e.g. D:\Obsidian\TaskHUD"
          onChange={(event) => {
            onVaultInputChange(event.target.value);
          }}
          className="w-full rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-2 py-1 font-mono text-[11px] text-[var(--text-primary)] outline-none transition-colors placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] disabled:opacity-50"
        />

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={isMirrorBusy}
            onClick={() => {
              void onSaveObsidianVault();
            }}
            className="inline-flex flex-1 cursor-pointer items-center justify-center gap-1 rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2 py-1 text-[10.5px] font-semibold text-[var(--amber-light)] transition-colors hover:bg-[rgba(245,158,11,0.24)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <span>
              {mirrorAction === 'save' ? 'Saving...' : 'Enable / Save Vault'}
            </span>
          </button>

          <button
            type="button"
            disabled={!isMirrorEnabled || isMirrorBusy}
            onClick={() => {
              void onTriggerObsidianSync();
            }}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.04)] px-2 py-1 text-[10.5px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-45"
          >
            <RefreshCw
              className={`h-3 w-3 ${
                mirrorAction === 'sync' ? 'animate-spin' : ''
              }`}
              strokeWidth={1.9}
            />
            <span>Sync Now</span>
          </button>

          <button
            type="button"
            disabled={!isMirrorEnabled || isMirrorBusy}
            onClick={() => {
              void onDisableObsidianMirror();
            }}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border border-[rgba(252,165,165,0.24)] bg-[rgba(239,68,68,0.08)] px-2 py-1 text-[10.5px] text-[#fecaca] transition-colors hover:bg-[rgba(239,68,68,0.16)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <PowerOff className="h-3 w-3" strokeWidth={1.9} />
            <span>Disable Mirror</span>
          </button>
        </div>

        {mirrorFeedback ? (
          mirrorFeedback.kind === 'success' ? (
            <div
              role="status"
              className="flex items-center gap-1.5 rounded-[5px] border border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.10)] px-2 py-1 text-[10.5px] text-[#6ee7b7]"
            >
              <Check
                className="h-3 w-3 shrink-0 text-[var(--emerald)]"
                strokeWidth={2.2}
              />
              <span className="min-w-0 flex-1 break-words">
                {mirrorFeedback.message}
              </span>
            </div>
          ) : (
            <div
              role="alert"
              className="flex items-start gap-1.5 rounded-[5px] border border-[rgba(252,165,165,0.34)] bg-[rgba(239,68,68,0.12)] px-2 py-1.5 text-[10.5px] leading-[1.35] text-[#fecaca]"
            >
              <AlertCircle
                className="mt-0.5 h-3 w-3 shrink-0 text-[var(--danger)]"
                strokeWidth={2}
              />
              <span className="min-w-0 flex-1 break-words">
                {resolveFeedbackError(mirrorFeedback)}
              </span>
            </div>
          )
        ) : trimmedLastMirrorError ? (
          <div
            role="alert"
            className="flex items-start gap-1.5 rounded-[5px] border border-[rgba(252,165,165,0.34)] bg-[rgba(239,68,68,0.12)] px-2 py-1.5 text-[10.5px] leading-[1.35] text-[#fecaca]"
          >
            <AlertCircle
              className="mt-0.5 h-3 w-3 shrink-0 text-[var(--danger)]"
              strokeWidth={2}
            />
            <span className="min-w-0 flex-1 break-words">
              {trimmedLastMirrorError}
            </span>
          </div>
        ) : null}
      </div>

      <div className="h-px bg-[var(--hud-border-subtle)]" />

      {/* Section B: Manual Backup & Restore */}
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold text-[var(--text-primary)]">
            <HardDrive
              className="h-3.5 w-3.5 text-[var(--text-secondary)]"
              strokeWidth={1.9}
              aria-hidden="true"
            />
            Manual Backup & Restore
          </span>
          <span className="font-mono text-[9.5px] text-[var(--text-muted)]">
            JSON · Markdown
          </span>
        </div>

        <input
          id="hud-backup-path"
          type="text"
          aria-label="JSON file or Markdown folder path"
          value={backupPath}
          disabled={isBackupBusy}
          placeholder="e.g. D:\Backups\taskhud.json or folder"
          onChange={(event) => {
            onBackupPathChange(event.target.value);
          }}
          className="w-full rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-2 py-1 font-mono text-[11px] text-[var(--text-primary)] outline-none transition-colors placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] disabled:opacity-50"
        />

        <div className="grid grid-cols-2 gap-1.5">
          <button
            type="button"
            disabled={isBackupBusy}
            onClick={() => {
              void onManualBackup('exportJson');
            }}
            className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.04)] px-2 py-1.5 text-[11px] text-[var(--text-primary)] transition-colors hover:border-[var(--amber-border)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Upload className="h-3 w-3 text-[var(--amber)]" strokeWidth={1.9} />
            <span>
              {backupAction === 'exportJson' ? 'Exporting...' : 'Export JSON'}
            </span>
          </button>

          <button
            type="button"
            disabled={isBackupBusy}
            onClick={() => {
              void onManualBackup('importJson');
            }}
            className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.04)] px-2 py-1.5 text-[11px] text-[var(--text-primary)] transition-colors hover:border-[var(--amber-border)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Download className="h-3 w-3 text-[var(--sky)]" strokeWidth={1.9} />
            <span>
              {backupAction === 'importJson' ? 'Importing...' : 'Import JSON'}
            </span>
          </button>

          <button
            type="button"
            disabled={isBackupBusy}
            onClick={() => {
              void onManualBackup('exportMd');
            }}
            className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.04)] px-2 py-1.5 text-[11px] text-[var(--text-primary)] transition-colors hover:border-[var(--amber-border)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Upload
              className="h-3 w-3 text-[var(--emerald)]"
              strokeWidth={1.9}
            />
            <span>
              {backupAction === 'exportMd' ? 'Exporting...' : 'Export MD'}
            </span>
          </button>

          <button
            type="button"
            disabled={isBackupBusy}
            onClick={() => {
              void onManualBackup('importMd');
            }}
            className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.04)] px-2 py-1.5 text-[11px] text-[var(--text-primary)] transition-colors hover:border-[var(--amber-border)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Download
              className="h-3 w-3 text-[var(--emerald)]"
              strokeWidth={1.9}
            />
            <span>
              {backupAction === 'importMd' ? 'Importing...' : 'Import MD'}
            </span>
          </button>
        </div>

        {backupFeedback &&
          (backupFeedback.kind === 'success' ? (
            <div
              role="status"
              className="flex flex-col gap-0.5 rounded-[5px] border border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.10)] px-2 py-1.5 text-[10.5px] text-[#6ee7b7]"
            >
              <div className="flex items-start gap-1.5">
                <Check
                  className="mt-0.5 h-3 w-3 shrink-0 text-[var(--emerald)]"
                  strokeWidth={2.2}
                />
                <span className="hud-tabular min-w-0 flex-1 break-words">
                  {backupFeedback.message}
                </span>
              </div>
              {backupFeedback.detailPath && (
                <span
                  title={backupFeedback.detailPath}
                  className="truncate pl-[18px] font-mono text-[9.5px] text-[#6ee7b7]/80"
                >
                  {backupFeedback.detailPath}
                </span>
              )}
            </div>
          ) : (
            <div
              role="alert"
              className="flex items-start gap-1.5 rounded-[5px] border border-[rgba(252,165,165,0.34)] bg-[rgba(239,68,68,0.12)] px-2 py-1.5 text-[10.5px] leading-[1.35] text-[#fecaca]"
            >
              <AlertCircle
                className="mt-0.5 h-3 w-3 shrink-0 text-[var(--danger)]"
                strokeWidth={2}
              />
              <span className="min-w-0 flex-1 break-words">
                {resolveFeedbackError(backupFeedback)}
              </span>
            </div>
          ))}
      </div>
    </div>
  );
}
