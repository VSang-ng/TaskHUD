import { useCallback, useEffect, useRef, useState } from 'react';
import { HUD_LIMITS, HUD_TIMINGS } from '../lib/constants';

export type ContextSaveStatus = 'idle' | 'saving' | 'saved' | 'error';

export interface UseDebouncedContextSaveOptions {
  projectId: string;
  initialValue: string;
  onSave: (projectId: string, note: string) => Promise<unknown> | void;
  delayMs?: number;
}

export interface UseDebouncedContextSaveResult {
  value: string;
  onChange: (nextValue: string) => void;
  saveStatus: ContextSaveStatus;
  flush: () => void;
}

interface PendingSave {
  projectId: string;
  value: string;
}

/**
 * Debounced auto-save hook for the per-project Context Breadcrumb note.
 * Guarantees pending edits are flushed immediately on unmount or project switch
 * so no keystrokes are ever lost.
 */
export function useDebouncedContextSave({
  projectId,
  initialValue,
  onSave,
  delayMs = HUD_TIMINGS.CONTEXT_DEBOUNCE_MS,
}: UseDebouncedContextSaveOptions): UseDebouncedContextSaveResult {
  const [value, setValue] = useState<string>(initialValue);
  const [saveStatus, setSaveStatus] = useState<ContextSaveStatus>('idle');

  const isMountedRef = useRef<boolean>(true);
  const onSaveRef = useRef(onSave);
  useEffect(() => {
    onSaveRef.current = onSave;
  }, [onSave]);

  const activeProjectIdRef = useRef<string>(projectId);
  const lastSavedValueRef = useRef<string>(initialValue);
  const draftValueRef = useRef<string>(initialValue);
  const pendingRef = useRef<PendingSave | null>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const saveSeqRef = useRef<number>(0);
  const lastSavedSeqRef = useRef<number>(0);

  const clearScheduledTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const executeSave = useCallback((targetProjectId: string, targetValue: string) => {
    const seq = ++saveSeqRef.current;

    if (isMountedRef.current && targetProjectId === activeProjectIdRef.current) {
      setSaveStatus('saving');
    }

    const handleFailure = () => {
      if (
        seq === saveSeqRef.current &&
        targetProjectId === activeProjectIdRef.current
      ) {
        if (
          pendingRef.current === null &&
          draftValueRef.current === targetValue
        ) {
          pendingRef.current = {
            projectId: targetProjectId,
            value: targetValue,
          };
        }
        if (isMountedRef.current) {
          setSaveStatus('error');
        }
      }
    };

    Promise.resolve()
      .then(() => onSaveRef.current(targetProjectId, targetValue))
      .then((result) => {
        if (result === null || result === false) {
          handleFailure();
          return;
        }

        if (
          targetProjectId === activeProjectIdRef.current &&
          seq >= lastSavedSeqRef.current
        ) {
          lastSavedSeqRef.current = seq;
          lastSavedValueRef.current = targetValue;
        }
        if (
          isMountedRef.current &&
          seq === saveSeqRef.current &&
          targetProjectId === activeProjectIdRef.current
        ) {
          setSaveStatus('saved');
        }
      })
      .catch(() => {
        handleFailure();
      });
  }, []);

  const flush = useCallback(() => {
    clearScheduledTimer();
    const pending = pendingRef.current;
    if (!pending) {
      return;
    }
    pendingRef.current = null;
    executeSave(pending.projectId, pending.value);
  }, [clearScheduledTimer, executeSave]);

  // Flush any pending edit for the previous project before switching projects,
  // or sync external initialValue updates when no local edit is pending.
  useEffect(() => {
    if (activeProjectIdRef.current !== projectId) {
      flush();
      activeProjectIdRef.current = projectId;
      lastSavedSeqRef.current = 0;
      lastSavedValueRef.current = initialValue;
      draftValueRef.current = initialValue;
      setValue(initialValue);
      setSaveStatus('idle');
      return;
    }

    if (pendingRef.current === null && initialValue !== lastSavedValueRef.current) {
      lastSavedValueRef.current = initialValue;
      draftValueRef.current = initialValue;
      setValue(initialValue);
      setSaveStatus('idle');
    }
  }, [projectId, initialValue, flush]);

  // Flush pending edit on unmount so edits are never lost.
  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      flush();
    };
  }, [flush]);

  const onChange = useCallback(
    (nextValue: string) => {
      const clamped =
        nextValue.length > HUD_LIMITS.CONTEXT_NOTE_MAX
          ? nextValue.slice(0, HUD_LIMITS.CONTEXT_NOTE_MAX)
          : nextValue;

      draftValueRef.current = clamped;
      setValue(clamped);
      clearScheduledTimer();

      if (clamped === lastSavedValueRef.current) {
        pendingRef.current = null;
        setSaveStatus('idle');
        return;
      }

      pendingRef.current = { projectId, value: clamped };
      setSaveStatus('saving');

      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        flush();
      }, delayMs);
    },
    [clearScheduledTimer, delayMs, flush, projectId],
  );

  return {
    value,
    onChange,
    saveStatus,
    flush,
  };
}
