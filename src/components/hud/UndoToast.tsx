import { Check, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { HUD_TIMINGS } from '../../lib/constants';
import type { UndoToastState } from '../../types/hud';

export interface UndoToastProps {
  toast: UndoToastState | null;
  onUndo: () => void;
  onDismiss: () => void;
}

export function UndoToast({ toast, onUndo, onDismiss }: UndoToastProps) {
  const [barScale, setBarScale] = useState<number>(1);
  const [remainingMs, setRemainingMs] = useState<number>(HUD_TIMINGS.UNDO_DURATION_MS);
  const [isAnimating, setIsAnimating] = useState<boolean>(false);
  const onDismissRef = useRef(onDismiss);
  const onUndoRef = useRef(onUndo);

  useEffect(() => {
    onDismissRef.current = onDismiss;
  }, [onDismiss]);

  useEffect(() => {
    onUndoRef.current = onUndo;
  }, [onUndo]);

  const toastExpiresAt = toast?.expiresAt ?? null;
  const toastTaskId = toast?.taskId ?? null;
  const hasToast = toast !== null;

  // Drive smooth CSS countdown progress bar + auto-dismiss timeout (zero setInterval polling).
  // Keyed strictly on taskId + expiresAt so editing a task's title or changing callback identity
  // never resets the 4s countdown, while replacing a toast with a new expiresAt always does.
  useEffect(() => {
    if (toastTaskId === null || toastExpiresAt === null) return;

    const now = Date.now();
    const msLeft = Math.max(0, toastExpiresAt - now);
    const initialRatio = Math.min(1, msLeft / HUD_TIMINGS.UNDO_DURATION_MS);

    setIsAnimating(false);
    setRemainingMs(msLeft);
    setBarScale(initialRatio);

    let innerFrameId = 0;
    const outerFrameId = requestAnimationFrame(() => {
      innerFrameId = requestAnimationFrame(() => {
        setIsAnimating(true);
        setBarScale(0);
      });
    });

    const dismissTimer = setTimeout(() => {
      onDismissRef.current();
    }, msLeft);

    return () => {
      cancelAnimationFrame(outerFrameId);
      if (innerFrameId !== 0) {
        cancelAnimationFrame(innerFrameId);
      }
      clearTimeout(dismissTimer);
    };
  }, [toastTaskId, toastExpiresAt]);

  // Support Ctrl+Z undo while toast is visible (unless user is typing in an input/textarea).
  useEffect(() => {
    if (!hasToast) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
      if (e.key.toLowerCase() !== 'z') return;

      const target = e.target;
      if (
        target instanceof HTMLElement &&
        target.closest('input, textarea, [contenteditable="true"]')
      ) {
        return;
      }

      e.preventDefault();
      onUndoRef.current();
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [hasToast]);

  if (!toast) {
    return null;
  }

  const isParentAutoComplete = Boolean(toast.autoCompletedParentId);
  const labelText = isParentAutoComplete
    ? `Auto-completed: ${toast.autoCompletedParentTitle || toast.title}`
    : `Completed: ${toast.title}`;
  const tooltipText = isParentAutoComplete
    ? `Completed last subtask "${toast.title}" and auto-completed "${toast.autoCompletedParentTitle || toast.title}"`
    : toast.title;

  return (
    <div
      role="status"
      aria-live="polite"
      className="relative w-full overflow-hidden rounded-[7px] border border-[rgba(16,185,129,0.32)] bg-[rgba(20,24,30,0.96)] shadow-[0_10px_24px_rgba(0,0,0,0.45)]"
    >
      <div className="flex items-center justify-between gap-2 px-[10px] py-[6px] text-[11px] text-[#cbd5e1]">
        <span className="flex min-w-0 items-center gap-1.5">
          <Check
            className="h-[12px] w-[12px] shrink-0 text-[var(--emerald)]"
            strokeWidth={2.5}
            aria-hidden="true"
          />
          <span className="truncate" title={tooltipText}>
            {labelText}
          </span>
        </span>

        <div className="flex shrink-0 items-center gap-1">
          <button
            type="button"
            onClick={onUndo}
            className="cursor-pointer whitespace-nowrap rounded-[4px] border border-[rgba(16,185,129,0.36)] bg-[rgba(16,185,129,0.14)] px-[7px] py-[2px] font-mono text-[10px] font-semibold text-[#6ee7b7] transition-colors hover:bg-[rgba(16,185,129,0.24)]"
          >
            Undo · Ctrl+Z
          </button>

          <button
            type="button"
            onClick={onDismiss}
            title="Dismiss"
            aria-label="Dismiss"
            className="inline-flex h-[20px] w-[20px] cursor-pointer items-center justify-center rounded-[4px] text-[var(--text-muted)] transition-colors hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)]"
          >
            <X className="h-[11px] w-[11px]" aria-hidden="true" />
          </button>
        </div>
      </div>

      <div className="h-[2px] w-full bg-[rgba(16,185,129,0.12)]" aria-hidden="true">
        <div
          key={`${toast.taskId}-${toast.expiresAt}`}
          className="h-full origin-left bg-[var(--emerald)]"
          style={{
            transform: `scaleX(${barScale})`,
            transition: isAnimating ? `transform ${remainingMs}ms linear` : 'none',
          }}
        />
      </div>
    </div>
  );
}
