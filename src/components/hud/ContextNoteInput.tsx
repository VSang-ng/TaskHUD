import { Check, Copy } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useDebouncedContextSave } from '../../hooks/useDebouncedContextSave';
import { HUD_LIMITS, HUD_TIMINGS } from '../../lib/constants';

export interface ContextNoteInputProps {
  projectId: string;
  value: string;
  onSave: (projectId: string, note: string) => Promise<unknown> | void;
}

const FILE_LINE_REGEX = /[\w./\\-]+\.[a-zA-Z0-9]+:\d+/;

/**
 * Extracts the first `file/path.ext:line` reference if present,
 * otherwise falls back to the trimmed full context note.
 */
// eslint-disable-next-line react-refresh/only-export-components -- pure helper exported for unit testing
export function extractContextCopyText(note: string): string {
  const match = note.match(FILE_LINE_REGEX);
  if (match && match[0]) {
    return match[0];
  }
  return note.trim();
}

async function copyTextToClipboard(text: string): Promise<boolean> {
  if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fallback below for restricted WebView focus states
    }
  }

  try {
    const textarea = document.createElement('textarea');
    textarea.value = text;
    textarea.setAttribute('readonly', '');
    textarea.style.position = 'fixed';
    textarea.style.opacity = '0';
    textarea.style.pointerEvents = 'none';
    document.body.appendChild(textarea);
    textarea.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

export function ContextNoteInput({ projectId, value, onSave }: ContextNoteInputProps) {
  const {
    value: draft,
    onChange,
    saveStatus,
    flush,
  } = useDebouncedContextSave({
    projectId,
    initialValue: value,
    onSave,
    delayMs: HUD_TIMINGS.CONTEXT_DEBOUNCE_MS,
  });

  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  // Clear copy feedback when switching projects.
  useEffect(() => {
    setCopied(false);
    if (copyTimerRef.current !== null) {
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
  }, [projectId]);

  const copyPayload = useMemo(() => extractContextCopyText(draft), [draft]);
  const hasFileLineRef = useMemo(() => FILE_LINE_REGEX.test(draft), [draft]);
  const canCopy = copyPayload.length > 0;

  const handleCopy = useCallback(async () => {
    if (!canCopy) return;
    const ok = await copyTextToClipboard(copyPayload);
    if (!ok) return;

    setCopied(true);
    if (copyTimerRef.current !== null) {
      clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = setTimeout(() => {
      setCopied(false);
      copyTimerRef.current = null;
    }, HUD_TIMINGS.COPY_FEEDBACK_MS);
  }, [canCopy, copyPayload]);

  const statusLabel =
    saveStatus === 'saving'
      ? 'Saving...'
      : saveStatus === 'error'
        ? 'Save error'
        : 'Auto-saved';

  const statusColorClass =
    saveStatus === 'error'
      ? 'text-[var(--danger)]'
      : saveStatus === 'saved'
        ? 'text-[#6ee7b7]'
        : 'text-[var(--text-muted)]';

  const showCharCount = draft.length >= 420;

  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-start gap-[7px] rounded-[7px] border border-[var(--hud-border-subtle)] bg-[var(--surface-context)] py-[7px] pl-[10px] pr-[8px] transition-colors focus-within:border-[var(--hud-border-strong)]">
        <span
          className="shrink-0 font-mono text-[12px] leading-[1.45] text-[var(--text-muted)]"
          aria-hidden="true"
        >
          ↳
        </span>

        <textarea
          rows={2}
          value={draft}
          maxLength={HUD_LIMITS.CONTEXT_NOTE_MAX}
          onChange={(e) => onChange(e.target.value)}
          onBlur={flush}
          placeholder="Working on... (e.g. src/auth/token.rs:124 — missing test)"
          aria-label="Working context note"
          className="min-w-0 flex-1 resize-none border-none bg-transparent font-mono text-[11px] leading-[1.48] text-[#a8b3c2] outline-none placeholder:text-[var(--text-muted)]"
        />

        <button
          type="button"
          onClick={() => {
            void handleCopy();
          }}
          disabled={!canCopy}
          title={
            !canCopy
              ? 'Nothing to copy'
              : hasFileLineRef
                ? `Copy path:line (${copyPayload})`
                : 'Copy path:line or note'
          }
          aria-label={
            copied
              ? 'Copied context note'
              : hasFileLineRef
                ? `Copy path ${copyPayload}`
                : 'Copy context note'
          }
          className={`mt-[1px] inline-flex h-[24px] w-[24px] shrink-0 items-center justify-center rounded-[5px] border transition-colors ${
            copied
              ? 'cursor-pointer border-[rgba(16,185,129,0.35)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]'
              : canCopy
                ? 'cursor-pointer border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] text-[var(--text-secondary)] hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)]'
                : 'cursor-not-allowed border-[rgba(255,255,255,0.05)] bg-transparent text-[var(--text-muted)] opacity-50'
          }`}
        >
          {copied ? (
            <Check className="h-[12px] w-[12px]" strokeWidth={2.2} aria-hidden="true" />
          ) : (
            <Copy className="h-[12px] w-[12px]" strokeWidth={1.8} aria-hidden="true" />
          )}
        </button>
      </div>

      <div className="flex items-center justify-between px-[2px] font-mono text-[9.5px] text-[var(--text-muted)]">
        <span className="truncate">
          Context ·{' '}
          {copied ? (
            <span className="text-[#6ee7b7]">Copied!</span>
          ) : (
            <span>1-click copy path:line</span>
          )}
        </span>
        <span className="hud-tabular flex shrink-0 items-center gap-2">
          {showCharCount ? (
            <span
              className={
                draft.length >= HUD_LIMITS.CONTEXT_NOTE_MAX ? 'text-[var(--amber)]' : ''
              }
            >
              {draft.length}/{HUD_LIMITS.CONTEXT_NOTE_MAX}
            </span>
          ) : null}
          <span className={statusColorClass}>{statusLabel}</span>
        </span>
      </div>
    </div>
  );
}
