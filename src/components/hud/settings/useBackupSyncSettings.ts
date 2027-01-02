import { useCallback, useEffect, useRef, useState } from 'react';
import { normalizeIpcError } from '../../../lib/ipc';
import type {
  AppErrorDto,
  ObsidianSyncStatusDto,
  SyncReportDto,
} from '../../../types/hud';
import { formatLastSyncedTime } from './hotkeyUtils';
import type { InlineFeedback, ManualBackupAction } from './types';

export interface UseBackupSyncSettingsOptions {
  open: boolean;
  obsidianVaultDir: string | null;
  obsidianSyncStatus: ObsidianSyncStatusDto | null;
  error: AppErrorDto | null;
  onLoadObsidianStatus: () => Promise<ObsidianSyncStatusDto | null>;
  onSetObsidianVault: (
    vaultDir: string | null,
  ) => Promise<ObsidianSyncStatusDto | null>;
  onTriggerObsidianSync: () => Promise<ObsidianSyncStatusDto | null>;
  onExportJson: (path: string) => Promise<SyncReportDto | null>;
  onImportJson: (path: string) => Promise<SyncReportDto | null>;
  onExportMarkdown: (dir: string) => Promise<SyncReportDto | null>;
  onImportMarkdown: (dir: string) => Promise<SyncReportDto | null>;
}

export function useBackupSyncSettings({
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
}: UseBackupSyncSettingsOptions) {
  const [vaultInput, setVaultInput] = useState<string>(
    obsidianSyncStatus?.vaultDir ?? obsidianVaultDir ?? '',
  );
  const vaultDirtyRef = useRef(false);
  const [mirrorAction, setMirrorAction] = useState<
    'save' | 'sync' | 'disable' | null
  >(null);
  const [mirrorFeedback, setMirrorFeedback] = useState<InlineFeedback | null>(
    null,
  );

  const [backupPath, setBackupPath] = useState<string>('');
  const [backupAction, setBackupAction] = useState<ManualBackupAction | null>(
    null,
  );
  const [backupFeedback, setBackupFeedback] = useState<InlineFeedback | null>(
    null,
  );

  const prevOpenRef = useRef(false);

  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    prevOpenRef.current = open;

    if (justOpened) {
      setMirrorFeedback(null);
      setBackupFeedback(null);
      vaultDirtyRef.current = false;
      setVaultInput(obsidianSyncStatus?.vaultDir ?? obsidianVaultDir ?? '');
      void onLoadObsidianStatus();
    }
  }, [
    open,
    obsidianSyncStatus?.vaultDir,
    obsidianVaultDir,
    onLoadObsidianStatus,
  ]);

  useEffect(() => {
    if (open && !vaultDirtyRef.current) {
      setVaultInput(obsidianSyncStatus?.vaultDir ?? obsidianVaultDir ?? '');
    }
  }, [open, obsidianSyncStatus?.vaultDir, obsidianVaultDir]);

  const handleVaultInputChange = useCallback((value: string) => {
    vaultDirtyRef.current = true;
    setVaultInput(value);
    setMirrorFeedback(null);
  }, []);

  const handleBackupPathChange = useCallback((value: string) => {
    setBackupPath(value);
    setBackupFeedback(null);
  }, []);

  const handleSaveObsidianVault = useCallback(async () => {
    const trimmed = vaultInput.trim();
    if (!trimmed) {
      setMirrorFeedback({
        kind: 'error',
        message: 'Please enter an Obsidian Vault folder path.',
        fallback: 'Please enter an Obsidian Vault folder path.',
      });
      return;
    }

    setMirrorAction('save');
    setMirrorFeedback(null);
    try {
      const status = await onSetObsidianVault(trimmed);
      if (!status) {
        setMirrorFeedback({
          kind: 'error',
          fallback: 'Failed to enable Obsidian Mirror for this folder.',
        });
        return;
      }

      vaultDirtyRef.current = false;
      setVaultInput(status.vaultDir ?? trimmed);
      setMirrorFeedback({
        kind: 'success',
        message: `Mirror enabled · ${status.syncedFiles} ${status.syncedFiles === 1 ? 'file' : 'files'} synced.`,
      });
    } catch (err: unknown) {
      const normalized = normalizeIpcError(err);
      setMirrorFeedback({
        kind: 'error',
        message: normalized.message,
        fallback: 'Failed to enable Obsidian Mirror.',
      });
    } finally {
      setMirrorAction(null);
    }
  }, [vaultInput, onSetObsidianVault]);

  const handleTriggerObsidianSync = useCallback(async () => {
    setMirrorAction('sync');
    setMirrorFeedback(null);
    try {
      const status = await onTriggerObsidianSync();
      if (!status) {
        setMirrorFeedback({
          kind: 'error',
          fallback: 'Failed to sync right now.',
        });
        return;
      }

      setMirrorFeedback({
        kind: 'success',
        message: `Sync complete · ${status.syncedFiles} ${status.syncedFiles === 1 ? 'file' : 'files'}.`,
      });
    } catch (err: unknown) {
      const normalized = normalizeIpcError(err);
      setMirrorFeedback({
        kind: 'error',
        message: normalized.message,
        fallback: 'Failed to sync right now.',
      });
    } finally {
      setMirrorAction(null);
    }
  }, [onTriggerObsidianSync]);

  const handleDisableObsidianMirror = useCallback(async () => {
    setMirrorAction('disable');
    setMirrorFeedback(null);
    try {
      const status = await onSetObsidianVault(null);
      if (!status) {
        setMirrorFeedback({
          kind: 'error',
          fallback: 'Failed to disable Obsidian Mirror.',
        });
        return;
      }

      vaultDirtyRef.current = false;
      setVaultInput(status.vaultDir ?? '');
      setMirrorFeedback({
        kind: 'success',
        message: 'Obsidian 2-Way Mirror disabled.',
      });
    } catch (err: unknown) {
      const normalized = normalizeIpcError(err);
      setMirrorFeedback({
        kind: 'error',
        message: normalized.message,
        fallback: 'Failed to disable Obsidian Mirror.',
      });
    } finally {
      setMirrorAction(null);
    }
  }, [onSetObsidianVault]);

  const handleManualBackup = useCallback(
    async (action: ManualBackupAction) => {
      const trimmed = backupPath.trim();
      const isJson = action === 'exportJson' || action === 'importJson';
      if (!trimmed) {
        const emptyMsg = isJson
          ? 'Please enter a JSON file path.'
          : 'Please enter a Markdown folder path.';
        setBackupFeedback({
          kind: 'error',
          message: emptyMsg,
          fallback: emptyMsg,
        });
        return;
      }

      setBackupAction(action);
      setBackupFeedback(null);

      const actionMeta: Record<
        ManualBackupAction,
        {
          readonly label: string;
          readonly failFallback: string;
          readonly run: (target: string) => Promise<SyncReportDto | null>;
        }
      > = {
        exportJson: {
          label: 'Exported',
          failFallback: 'Failed to export JSON file.',
          run: onExportJson,
        },
        importJson: {
          label: 'Imported',
          failFallback: 'Failed to import JSON file.',
          run: onImportJson,
        },
        exportMd: {
          label: 'Exported',
          failFallback: 'Failed to export Markdown folder.',
          run: onExportMarkdown,
        },
        importMd: {
          label: 'Imported',
          failFallback: 'Failed to import Markdown folder.',
          run: onImportMarkdown,
        },
      };

      const meta = actionMeta[action];

      try {
        const report = await meta.run(trimmed);
        if (!report) {
          setBackupFeedback({
            kind: 'error',
            fallback: meta.failFallback,
          });
          return;
        }

        const projectWord = report.projectsCount === 1 ? 'project' : 'projects';
        const taskWord = report.tasksCount === 1 ? 'task' : 'tasks';
        const fileWord = report.filesWritten === 1 ? 'file' : 'files';
        setBackupFeedback({
          kind: 'success',
          message: `${meta.label} ${report.projectsCount} ${projectWord}, ${report.tasksCount} ${taskWord} (${report.filesWritten} ${fileWord})`,
          detailPath: report.path,
        });
      } catch (err: unknown) {
        const normalized = normalizeIpcError(err);
        setBackupFeedback({
          kind: 'error',
          message: normalized.message,
          fallback: meta.failFallback,
        });
      } finally {
        setBackupAction(null);
      }
    },
    [
      backupPath,
      onExportJson,
      onImportJson,
      onExportMarkdown,
      onImportMarkdown,
    ],
  );

  const resolveFeedbackError = useCallback(
    (feedback: InlineFeedback): string => {
      if (feedback.kind !== 'error') {
        return '';
      }
      return feedback.message ?? error?.message ?? feedback.fallback;
    },
    [error?.message],
  );

  const lastMirrorError = obsidianSyncStatus?.lastError?.trim() || null;

  return {
    isMirrorEnabled: Boolean(obsidianSyncStatus?.enabled),
    syncedFilesCount: obsidianSyncStatus?.syncedFiles ?? 0,
    lastSyncedLabel: formatLastSyncedTime(
      obsidianSyncStatus?.lastSyncedAt ?? null,
    ),
    lastMirrorError,
    vaultInput,
    mirrorAction,
    isMirrorBusy: mirrorAction !== null,
    mirrorFeedback,
    backupPath,
    backupAction,
    isBackupBusy: backupAction !== null,
    backupFeedback,
    handleVaultInputChange,
    handleBackupPathChange,
    handleSaveObsidianVault,
    handleTriggerObsidianSync,
    handleDisableObsidianMirror,
    handleManualBackup,
    resolveFeedbackError,
  };
}
