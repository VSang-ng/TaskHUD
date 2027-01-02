import {
  AlertCircle,
  AlertTriangle,
  Check,
  Keyboard,
  RotateCcw,
} from 'lucide-react';
import type { HotkeysDto } from '../../../types/hud';
import { HOTKEY_FIELDS } from './hotkeyUtils';
import type { HotkeyField } from './types';

export interface HotkeysSectionProps {
  draft: HotkeysDto;
  recordingField: HotkeyField | null;
  recordHint: string | null;
  validationError: string | null;
  saveWarnings: string[];
  saveMessage: string | null;
  isSaving: boolean;
  onCancelRecording: () => void;
  onFieldChange: (key: HotkeyField, value: string) => void;
  onToggleRecord: (key: HotkeyField) => void;
  onSave: () => void;
  onResetDefaults: () => void;
}

export function HotkeysSection({
  draft,
  recordingField,
  recordHint,
  validationError,
  saveWarnings,
  saveMessage,
  isSaving,
  onCancelRecording,
  onFieldChange,
  onToggleRecord,
  onSave,
  onResetDefaults,
}: HotkeysSectionProps) {
  return (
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
                    onCancelRecording();
                  }
                }}
                onChange={(event) => {
                  onFieldChange(key, event.target.value);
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
                  onToggleRecord(key);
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
          <span className="min-w-0 flex-1 break-words">{validationError}</span>
        </div>
      )}

      {saveWarnings.length > 0 && (
        <div
          role="status"
          className="flex flex-col gap-1 rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2 py-1.5 text-[10.5px] leading-[1.35] text-[#fde68a]"
        >
          {saveWarnings.map((warning, idx) => (
            <div key={`${warning}-${idx}`} className="flex items-start gap-1.5">
              <AlertTriangle
                className="mt-0.5 h-3 w-3 shrink-0 text-[var(--amber)]"
                strokeWidth={2}
              />
              <span className="min-w-0 flex-1 break-words">{warning}</span>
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
          onClick={onResetDefaults}
          className="inline-flex cursor-pointer items-center gap-1 rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-2.5 py-1 text-[11px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-50"
        >
          <RotateCcw className="h-3 w-3" strokeWidth={1.9} />
          <span>Reset Defaults</span>
        </button>

        <button
          type="button"
          disabled={isSaving}
          onClick={onSave}
          className="inline-flex cursor-pointer items-center gap-1 rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-3 py-1 text-[11px] font-semibold text-[var(--amber-light)] transition-colors hover:bg-[rgba(245,158,11,0.24)] disabled:cursor-not-allowed disabled:opacity-50"
        >
          {isSaving ? 'Saving...' : 'Save Hotkeys'}
        </button>
      </div>
    </div>
  );
}
