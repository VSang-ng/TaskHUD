import { useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import {
  AlertCircle,
  AlertTriangle,
  Check,
  Download,
  FolderSync,
  Ghost,
  HardDrive,
  Keyboard,
  Power,
  PowerOff,
  RefreshCw,
  RotateCcw,
  Upload,
} from 'lucide-react';
import { useEscapeLayer } from '../../hooks/useEscapeLayer';
import { DEFAULT_HOTKEYS } from '../../lib/constants';
import { normalizeIpcError } from '../../lib/ipc';
import type {
  AppErrorDto,
  HotkeysDto,
  ObsidianSyncStatusDto,
  SettingsUpdateHotkeysInput,
  SyncReportDto,
} from '../../types/hud';
import { Kbd } from '../ui/Kbd';

export interface HotkeyUpdateResult {
  ok: boolean;
  warnings: string[];
  error?: string;
}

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

type SettingsTab = 'general' | 'sync';
type HotkeyField = keyof HotkeysDto;
type ManualBackupAction = 'exportJson' | 'importJson' | 'exportMd' | 'importMd';

type InlineFeedback =
  | {
      readonly kind: 'success';
      readonly message: string;
      readonly detailPath?: string;
    }
  | {
      readonly kind: 'error';
      readonly message?: string;
      readonly fallback: string;
    };

function formatLastSyncedTime(timestampMs: number | null): string | null {
  if (timestampMs === null || !Number.isFinite(timestampMs)) {
    return null;
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  return date.toLocaleTimeString('en-US', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}

const HOTKEY_FIELDS: readonly {
  readonly key: HotkeyField;
  readonly label: string;
  readonly placeholder: string;
}[] = [
  {
    key: 'hotkeyToggle',
    label: 'Show / Hide HUD',
    placeholder: DEFAULT_HOTKEYS.TOGGLE,
  },
  {
    key: 'hotkeySwitcher',
    label: 'Quick Switcher',
    placeholder: DEFAULT_HOTKEYS.SWITCHER,
  },
  {
    key: 'hotkeyGhost',
    label: 'Ghost Mode',
    placeholder: DEFAULT_HOTKEYS.GHOST,
  },
] as const;

const MODIFIER_KEYS: ReadonlySet<string> = new Set([
  'Control',
  'Alt',
  'Shift',
  'Meta',
  'AltGraph',
  'OS',
]);

const CODE_KEY_MAP: Readonly<Record<string, string>> = {
  Space: 'Space',
  Backquote: '`',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Tab: 'Tab',
  Enter: 'Enter',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Insert: 'Insert',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
};

function resolvePrimaryKey(event: KeyboardEvent): string | null {
  if (MODIFIER_KEYS.has(event.key)) {
    return null;
  }

  const mappedCode = CODE_KEY_MAP[event.code];
  if (mappedCode) {
    return mappedCode;
  }

  const letterMatch = /^Key([A-Z])$/.exec(event.code);
  if (letterMatch?.[1]) {
    return letterMatch[1];
  }

  const digitMatch = /^Digit([0-9])$/.exec(event.code);
  if (digitMatch?.[1]) {
    return digitMatch[1];
  }

  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(event.code)) {
    return event.code;
  }

  if (event.key === ' ') {
    return 'Space';
  }

  if (event.key.length === 1) {
    return event.key.toUpperCase();
  }

  return null;
}

function captureHotkeyCombo(
  event: KeyboardEvent,
): { status: 'ignore' } | { status: 'no-modifier' } | { status: 'ok'; combo: string } {
  const primary = resolvePrimaryKey(event);
  if (!primary) {
    return { status: 'ignore' };
  }

  const modifiers: string[] = [];
  if (event.ctrlKey) modifiers.push('Ctrl');
  if (event.altKey) modifiers.push('Alt');
  if (event.shiftKey) modifiers.push('Shift');
  if (event.metaKey) modifiers.push('Super');

  if (modifiers.length === 0) {
    return { status: 'no-modifier' };
  }

  return {
    status: 'ok',
    combo: `${modifiers.join('+')}+${primary}`,
  };
}

function normalizeComboForCompare(combo: string): string {
  return combo
    .split('+')
    .map((part) => part.trim().toLowerCase())
    .filter(Boolean)
    .join('+');
}

interface SwitchControlProps {
  checked: boolean;
  label: string;
  onToggle: () => void;
}

function SwitchControl({ checked, label, onToggle }: SwitchControlProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={onToggle}
      className={`relative inline-flex h-[18px] w-[32px] shrink-0 cursor-pointer items-center rounded-full border transition-colors ${
        checked
          ? 'border-[var(--amber-border)] bg-[rgba(245,158,11,0.32)]'
          : 'border-[rgba(255,255,255,0.14)] bg-[rgba(255,255,255,0.08)]'
      }`}
    >
      <span
        aria-hidden="true"
        className={`inline-block h-[12px] w-[12px] rounded-full transition-transform ${
          checked
            ? 'translate-x-[16px] bg-[var(--amber)]'
            : 'translate-x-[2px] bg-[#94a3b8]'
        }`}
      />
    </button>
  );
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
  const [draft, setDraft] = useState<HotkeysDto>(hotkeys);
  const [recordingField, setRecordingField] = useState<HotkeyField | null>(null);
  const [recordHint, setRecordHint] = useState<string | null>(null);
  const [validationError, setValidationError] = useState<string | null>(null);
  const [saveWarnings, setSaveWarnings] = useState<string[]>([]);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [isSaving, setIsSaving] = useState(false);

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

  // Reset inline feedback & refresh Obsidian sync status when transitioning closed -> open.
  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    prevOpenRef.current = open;

    if (!open) {
      setRecordingField(null);
      setRecordHint(null);
      return;
    }

    if (justOpened) {
      setDraft(hotkeys);
      setValidationError(null);
      setSaveWarnings([]);
      setSaveMessage(null);
      setRecordHint(null);
      setMirrorFeedback(null);
      setBackupFeedback(null);
      vaultDirtyRef.current = false;
      setVaultInput(obsidianSyncStatus?.vaultDir ?? obsidianVaultDir ?? '');
      void onLoadObsidianStatus();
    }
  }, [
    open,
    hotkeys,
    obsidianSyncStatus?.vaultDir,
    obsidianVaultDir,
    onLoadObsidianStatus,
  ]);

  // Keep draft inputs in sync if hotkeys change externally while open.
  useEffect(() => {
    if (open) {
      setDraft(hotkeys);
    }
  }, [open, hotkeys]);

  // Keep vault path input in sync with backend status while user is not editing it.
  useEffect(() => {
    if (open && !vaultDirtyRef.current) {
      setVaultInput(obsidianSyncStatus?.vaultDir ?? obsidianVaultDir ?? '');
    }
  }, [open, obsidianSyncStatus?.vaultDir, obsidianVaultDir]);

  // Close on click-outside; capture key combos while recording a hotkey.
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
      setRecordingField(null);
      onClose();
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (recordingField === null) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();

      if (
        event.key === 'Escape' &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey &&
        !event.metaKey
      ) {
        setRecordingField(null);
        setRecordHint(null);
        return;
      }

      const captured = captureHotkeyCombo(event);
      if (captured.status === 'ignore') {
        return;
      }
      if (captured.status === 'no-modifier') {
        setRecordHint('Requires at least 1 modifier key (Ctrl, Alt, or Shift).');
        return;
      }

      setDraft((prev) => ({ ...prev, [recordingField]: captured.combo }));
      setRecordingField(null);
      setRecordHint(null);
      setValidationError(null);
      setSaveMessage(null);
    };

    document.addEventListener('mousedown', handleMouseDown);
    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [open, recordingField, onClose, anchorRef]);

  useEscapeLayer(open, onClose);

  if (!open) {
    return null;
  }

  const persistHotkeys = async (
    next: SettingsUpdateHotkeysInput,
    successText: string,
  ) => {
    const trimmed: SettingsUpdateHotkeysInput = {
      hotkeyToggle: next.hotkeyToggle.trim(),
      hotkeySwitcher: next.hotkeySwitcher.trim(),
      hotkeyGhost: next.hotkeyGhost.trim(),
    };

    if (
      !trimmed.hotkeyToggle ||
      !trimmed.hotkeySwitcher ||
      !trimmed.hotkeyGhost
    ) {
      setValidationError('Please fill in all 3 hotkeys.');
      setSaveWarnings([]);
      setSaveMessage(null);
      return;
    }

    const normalized = new Set([
      normalizeComboForCompare(trimmed.hotkeyToggle),
      normalizeComboForCompare(trimmed.hotkeySwitcher),
      normalizeComboForCompare(trimmed.hotkeyGhost),
    ]);

    if (normalized.size < 3) {
      setValidationError('All 3 hotkeys must be unique.');
      setSaveWarnings([]);
      setSaveMessage(null);
      return;
    }

    setRecordingField(null);
    setRecordHint(null);
    setValidationError(null);
    setSaveWarnings([]);
    setSaveMessage(null);
    setIsSaving(true);

    try {
      const result = await onUpdateHotkeys(trimmed);
      if (!result.ok) {
        setValidationError(result.error ?? 'Failed to save hotkeys.');
        return;
      }

      setDraft(trimmed);
      setSaveWarnings(result.warnings);
      setSaveMessage(result.warnings.length === 0 ? successText : null);
    } finally {
      setIsSaving(false);
    }
  };

  const handleSave = () => {
    void persistHotkeys(draft, 'Hotkeys saved & applied.');
  };

  const handleResetDefaults = () => {
    const defaults: SettingsUpdateHotkeysInput = {
      hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
      hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
      hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
    };
    setDraft(defaults);
    void persistHotkeys(defaults, 'Default hotkeys restored.');
  };

  const handleSelectTab = (tab: SettingsTab) => {
    if (recordingField !== null) {
      setRecordingField(null);
      setRecordHint(null);
    }
    setActiveTab(tab);
    if (tab === 'sync') {
      void onLoadObsidianStatus();
    }
  };

  const isMirrorEnabled = Boolean(obsidianSyncStatus?.enabled);
  const syncedFilesCount = obsidianSyncStatus?.syncedFiles ?? 0;
  const lastSyncedLabel = formatLastSyncedTime(
    obsidianSyncStatus?.lastSyncedAt ?? null,
  );
  const isMirrorBusy = mirrorAction !== null;
  const isBackupBusy = backupAction !== null;

  const handleSaveObsidianVault = async () => {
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
  };

  const handleTriggerObsidianSync = async () => {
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
  };

  const handleDisableObsidianMirror = async () => {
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
  };

  const handleManualBackup = async (action: ManualBackupAction) => {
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
  };

  const resolveFeedbackError = (feedback: InlineFeedback): string => {
    if (feedback.kind !== 'error') {
      return '';
    }
    return feedback.message ?? error?.message ?? feedback.fallback;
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
          {isMirrorEnabled && (
            <span
              aria-hidden="true"
              className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--emerald)]"
            />
          )}
        </button>
      </div>

      {activeTab === 'general' ? (
        <div role="tabpanel" aria-label="General and Hotkeys">
          {/* Section 1: Ghost Click-Through Mode */}
          <div className="flex flex-col gap-1.5 pb-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-1.5">
                <Ghost
                  className={`h-3.5 w-3.5 shrink-0 ${
                    ghostMode
                      ? 'text-[var(--amber)]'
                      : 'text-[var(--text-secondary)]'
                  }`}
                  strokeWidth={1.9}
                  aria-hidden="true"
                />
                <span className="truncate text-[11.5px] font-semibold text-[var(--text-primary)]">
                  Ghost Click-Through Mode
                </span>
                <Kbd highlight={ghostMode} className="shrink-0">
                  {hotkeys.hotkeyGhost}
                </Kbd>
              </div>
              <SwitchControl
                checked={ghostMode}
                label="Toggle Ghost Click-Through Mode"
                onToggle={onToggleGhostMode}
              />
            </div>
            <p className="text-[10.5px] leading-[1.38] text-[var(--text-muted)]">
              Clicks pass through to apps below; press hotkey or open Quick
              Switcher to interact again
            </p>
          </div>

          <div className="h-px bg-[var(--hud-border-subtle)]" />

          {/* Section 2: Autostart Windows */}
          <div className="flex items-center justify-between gap-2 py-2.5">
            <div className="flex min-w-0 flex-col">
              <span className="text-[11.5px] font-semibold text-[var(--text-primary)]">
                Start with Windows
              </span>
              <span className="text-[10px] text-[var(--text-muted)]">
                Launch quietly to the System Tray on sign-in
              </span>
            </div>
            <SwitchControl
              checked={autostartEnabled}
              label="Start with Windows"
              onToggle={onToggleAutostart}
            />
          </div>

          <div className="h-px bg-[var(--hud-border-subtle)]" />

          {/* Section 3: Show icon on Windows Taskbar */}
          <div className="flex items-center justify-between gap-2 py-2.5">
            <div className="flex min-w-0 flex-col">
              <span className="text-[11.5px] font-semibold text-[var(--text-primary)]">
                Show Icon in Taskbar
              </span>
              <span className="text-[10px] text-[var(--text-muted)]">
                Display TaskHUD icon on the Windows Taskbar
              </span>
            </div>
            <SwitchControl
              checked={showInTaskbar}
              label="Show Icon in Taskbar"
              onToggle={onToggleShowInTaskbar}
            />
          </div>

          <div className="h-px bg-[var(--hud-border-subtle)]" />

          {/* Section 3b: Opt-in Focus Timer */}
          <div className="flex items-center justify-between gap-2 py-2.5">
            <div className="flex min-w-0 flex-col">
              <span className="text-[11.5px] font-semibold text-[var(--text-primary)]">
                Focus Timer
              </span>
              <span className="text-[10px] text-[var(--text-muted)]">
                Opt-in silent Pomodoro timer with Mini Pill hairline bar
              </span>
            </div>
            <SwitchControl
              checked={focusTimerEnabled}
              label="Enable Focus Timer"
              onToggle={() => {
                onToggleFocusTimerEnabled?.();
              }}
            />
          </div>

          <div className="h-px bg-[var(--hud-border-subtle)]" />

          {/* Section 4: Global Hotkeys */}
          <div className="flex flex-col gap-2 pt-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold text-[var(--text-primary)]">
                <Keyboard
                  className="h-3.5 w-3.5 text-[var(--text-secondary)]"
                  strokeWidth={1.9}
                  aria-hidden="true"
                />
                Global Hotkeys
              </span>
              <span className="font-mono text-[9.5px] text-[var(--text-muted)]">
                Apply immediately without restart
              </span>
            </div>

            <div className="flex flex-col gap-1.5">
              {HOTKEY_FIELDS.map(({ key, label, placeholder }) => {
                const isRecording = recordingField === key;
                return (
                  <div key={key} className="flex items-center gap-1.5">
                    <label
                      htmlFor={`hud-${key}`}
                      className="w-[104px] shrink-0 truncate text-[11px] text-[var(--text-secondary)]"
                    >
                      {label}
                    </label>

                    <input
                      id={`hud-${key}`}
                      type="text"
                      value={draft[key]}
                      disabled={isSaving}
                      placeholder={placeholder}
                      onFocus={() => {
                        if (recordingField !== null) {
                          setRecordingField(null);
                          setRecordHint(null);
                        }
                      }}
                      onChange={(event) => {
                        const value = event.target.value;
                        setDraft((prev) => ({ ...prev, [key]: value }));
                        setValidationError(null);
                        setSaveMessage(null);
                      }}
                      className={`min-w-0 flex-1 rounded-[5px] border bg-[rgba(255,255,255,0.03)] px-2 py-1 font-mono text-[11px] text-[var(--text-primary)] outline-none transition-colors placeholder:text-[var(--text-muted)] ${
                        isRecording
                          ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)]'
                          : 'border-[rgba(255,255,255,0.09)] focus:border-[var(--amber-border)]'
                      }`}
                    />

                    <button
                      type="button"
                      disabled={isSaving}
                      onClick={() => {
                        setValidationError(null);
                        setSaveMessage(null);
                        setRecordHint(null);
                        setRecordingField((prev) =>
                          prev === key ? null : key,
                        );
                      }}
                      className={`w-[88px] shrink-0 cursor-pointer whitespace-nowrap rounded-[5px] border px-1.5 py-1 text-center font-mono text-[10px] transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
                        isRecording
                          ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] font-semibold text-[var(--amber-light)]'
                          : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.04)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
                      }`}
                    >
                      {isRecording ? 'Press keys...' : 'Record'}
                    </button>
                  </div>
                );
              })}
            </div>

            {recordHint && (
              <p className="font-mono text-[10px] text-[var(--amber-light)]">
                {recordHint}
              </p>
            )}

            {validationError && (
              <div
                role="alert"
                className="flex items-start gap-1.5 rounded-[5px] border border-[rgba(252,165,165,0.34)] bg-[rgba(239,68,68,0.12)] px-2 py-1.5 text-[10.5px] leading-[1.35] text-[#fecaca]"
              >
                <AlertCircle
                  className="mt-0.5 h-3 w-3 shrink-0 text-[var(--danger)]"
                  strokeWidth={2}
                />
                <span className="min-w-0 flex-1 break-words">
                  {validationError}
                </span>
              </div>
            )}

            {saveWarnings.length > 0 && (
              <div
                role="status"
                className="flex flex-col gap-1 rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2 py-1.5 text-[10.5px] leading-[1.35] text-[#fde68a]"
              >
                {saveWarnings.map((warning, idx) => (
                  <div
                    key={`${warning}-${idx}`}
                    className="flex items-start gap-1.5"
                  >
                    <AlertTriangle
                      className="mt-0.5 h-3 w-3 shrink-0 text-[var(--amber)]"
                      strokeWidth={2}
                    />
                    <span className="min-w-0 flex-1 break-words">
                      {warning}
                    </span>
                  </div>
                ))}
              </div>
            )}

            {saveMessage && (
              <div
                role="status"
                className="flex items-center gap-1.5 rounded-[5px] border border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.10)] px-2 py-1 text-[10.5px] text-[#6ee7b7]"
              >
                <Check
                  className="h-3 w-3 shrink-0 text-[var(--emerald)]"
                  strokeWidth={2.2}
                />
                <span>{saveMessage}</span>
              </div>
            )}

            <div className="mt-0.5 flex items-center justify-between gap-2">
              <button
                type="button"
                disabled={isSaving}
                onClick={handleResetDefaults}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-2.5 py-1 text-[11px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RotateCcw className="h-3 w-3" strokeWidth={1.9} />
                <span>Reset Defaults</span>
              </button>

              <button
                type="button"
                disabled={isSaving}
                onClick={handleSave}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-3 py-1 text-[11px] font-semibold text-[var(--amber-light)] transition-colors hover:bg-[rgba(245,158,11,0.24)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {isSaving ? 'Saving...' : 'Save Hotkeys'}
              </button>
            </div>
          </div>
        </div>
      ) : (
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
                    isMirrorEnabled
                      ? 'bg-[var(--emerald)]'
                      : 'bg-[var(--slate)]'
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
                vaultDirtyRef.current = true;
                setVaultInput(event.target.value);
                setMirrorFeedback(null);
              }}
              className="w-full rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-2 py-1 font-mono text-[11px] text-[var(--text-primary)] outline-none transition-colors placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] disabled:opacity-50"
            />

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                disabled={isMirrorBusy}
                onClick={() => {
                  void handleSaveObsidianVault();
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
                  void handleTriggerObsidianSync();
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
                  void handleDisableObsidianMirror();
                }}
                className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border border-[rgba(252,165,165,0.24)] bg-[rgba(239,68,68,0.08)] px-2 py-1 text-[10.5px] text-[#fecaca] transition-colors hover:bg-[rgba(239,68,68,0.16)] disabled:cursor-not-allowed disabled:opacity-40"
              >
                <PowerOff className="h-3 w-3" strokeWidth={1.9} />
                <span>Disable Mirror</span>
              </button>
            </div>

            {mirrorFeedback &&
              (mirrorFeedback.kind === 'success' ? (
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
              ))}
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
                setBackupPath(event.target.value);
                setBackupFeedback(null);
              }}
              className="w-full rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-2 py-1 font-mono text-[11px] text-[var(--text-primary)] outline-none transition-colors placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] disabled:opacity-50"
            />

            <div className="grid grid-cols-2 gap-1.5">
              <button
                type="button"
                disabled={isBackupBusy}
                onClick={() => {
                  void handleManualBackup('exportJson');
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
                  void handleManualBackup('importJson');
                }}
                className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.04)] px-2 py-1.5 text-[11px] text-[var(--text-primary)] transition-colors hover:border-[var(--amber-border)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Download
                  className="h-3 w-3 text-[var(--sky)]"
                  strokeWidth={1.9}
                />
                <span>
                  {backupAction === 'importJson' ? 'Importing...' : 'Import JSON'}
                </span>
              </button>

              <button
                type="button"
                disabled={isBackupBusy}
                onClick={() => {
                  void handleManualBackup('exportMd');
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
                  void handleManualBackup('importMd');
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
