import { useCallback, useEffect, useRef, useState } from 'react';
import { HUD_LIMITS, HUD_TIMINGS } from '../lib/constants';
import { registerFlushHandler } from '../lib/flushRegistry';
import type { TaskDto, TaskUpdateDetailsInput } from '../types/hud';

export type TaskDetailsSaveStatus = 'idle' | 'saving' | 'saved' | 'error';

export interface UseDebouncedTaskDetailsSaveOptions {
  taskId: string;
  initialTitle: string;
  initialDescription: string;
  onSave: (input: TaskUpdateDetailsInput) => Promise<TaskDto | null> | void;
  delayMs?: number;
}

export interface UseDebouncedTaskDetailsSaveResult {
  title: string;
  description: string;
  titleEmptyError: boolean;
  saveStatus: TaskDetailsSaveStatus;
  onTitleChange: (nextTitle: string) => void;
  onDescriptionChange: (nextDescription: string) => void;
  onTitleBlur: () => void;
  flush: () => Promise<void>;
}

interface PendingTaskDetails {
  taskId: string;
  title?: string;
  description?: string;
  rearmedFromFailure?: boolean;
}

/**
 * Ref-backed debounced auto-save hook for TaskDetailView (title + description).
 * Guarantees pending edits are flushed immediately on blur, Back, Esc, task switch,
 * or unmount so keystrokes are never lost.
 */
export function useDebouncedTaskDetailsSave({
  taskId,
  initialTitle,
  initialDescription,
  onSave,
  delayMs = HUD_TIMINGS.CONTEXT_DEBOUNCE_MS,
}: UseDebouncedTaskDetailsSaveOptions): UseDebouncedTaskDetailsSaveResult {
  const [title, setTitle] = useState<string>(initialTitle);
  const [description, setDescription] = useState<string>(initialDescription);
  const [saveStatus, setSaveStatus] = useState<TaskDetailsSaveStatus>('idle');

  const isMountedRef = useRef<boolean>(true);
  const onSaveRef = useRef(onSave);
  useEffect(() => {
    onSaveRef.current = onSave;
  }, [onSave]);

  const activeTaskIdRef = useRef<string>(taskId);
  const lastSavedTitleRef = useRef<string>(initialTitle);
  const lastSavedDescriptionRef = useRef<string>(initialDescription);
  const draftTitleRef = useRef<string>(initialTitle);
  const draftDescriptionRef = useRef<string>(initialDescription);
  const pendingRef = useRef<PendingTaskDetails | null>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const inFlightPromiseRef = useRef<Promise<void> | null>(null);
  const saveSeqRef = useRef<number>(0);

  const clearScheduledTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const buildPendingForCurrentTask = useCallback(
    (targetTaskId: string): PendingTaskDetails | null => {
      const trimmedTitle = draftTitleRef.current
        .trim()
        .slice(0, HUD_LIMITS.TASK_TITLE_MAX);
      const nextDescription = draftDescriptionRef.current.slice(
        0,
        HUD_LIMITS.TASK_DESCRIPTION_MAX,
      );

      const titleChanged =
        trimmedTitle.length > 0 && trimmedTitle !== lastSavedTitleRef.current;
      const descChanged = nextDescription !== lastSavedDescriptionRef.current;

      if (!titleChanged && !descChanged) {
        return null;
      }

      return {
        taskId: targetTaskId,
        ...(titleChanged ? { title: trimmedTitle } : {}),
        ...(descChanged ? { description: nextDescription } : {}),
      };
    },
    [],
  );

  const executeSave = useCallback(
    (payload: PendingTaskDetails): Promise<void> => {
      const seq = ++saveSeqRef.current;
      const input: TaskUpdateDetailsInput = { id: payload.taskId };
      if (payload.title !== undefined) {
        input.title = payload.title;
      }
      if (payload.description !== undefined) {
        input.description = payload.description;
      }

      if (input.title === undefined && input.description === undefined) {
        return Promise.resolve();
      }

      if (isMountedRef.current && payload.taskId === activeTaskIdRef.current) {
        setSaveStatus('saving');
      }

      const handleFailure = () => {
        if (
          seq === saveSeqRef.current &&
          payload.taskId === activeTaskIdRef.current
        ) {
          if (pendingRef.current === null) {
            const retryPending = buildPendingForCurrentTask(payload.taskId);
            if (retryPending) {
              pendingRef.current = {
                ...retryPending,
                rearmedFromFailure: true,
              };
            }
          }
          if (isMountedRef.current) {
            setSaveStatus('error');
          }
        }
      };

      const savePromise = Promise.resolve()
        .then(
          async (): Promise<TaskDto | null | void> =>
            await onSaveRef.current(input),
        )
        .then((result) => {
          if (result === null) {
            handleFailure();
            return;
          }

          if (payload.taskId === activeTaskIdRef.current) {
            if (result && typeof result === 'object') {
              lastSavedTitleRef.current = result.title;
              lastSavedDescriptionRef.current = result.description;
            } else {
              if (payload.title !== undefined) {
                lastSavedTitleRef.current = payload.title;
              }
              if (payload.description !== undefined) {
                lastSavedDescriptionRef.current = payload.description;
              }
            }
          }

          if (
            isMountedRef.current &&
            seq === saveSeqRef.current &&
            payload.taskId === activeTaskIdRef.current
          ) {
            setSaveStatus('saved');
          }
        })
        .catch(() => {
          handleFailure();
        })
        .finally(() => {
          if (inFlightPromiseRef.current === savePromise) {
            inFlightPromiseRef.current = null;
          }
        });

      inFlightPromiseRef.current = savePromise;
      return savePromise;
    },
    [buildPendingForCurrentTask],
  );

  const flush = useCallback(async (): Promise<void> => {
    clearScheduledTimer();

    if (inFlightPromiseRef.current === null && pendingRef.current !== null) {
      const pending = pendingRef.current;
      pendingRef.current = null;
      await executeSave(pending);
    }

    while (
      inFlightPromiseRef.current !== null ||
      (pendingRef.current !== null && !pendingRef.current.rearmedFromFailure)
    ) {
      if (inFlightPromiseRef.current !== null) {
        await inFlightPromiseRef.current;
      } else if (
        pendingRef.current !== null &&
        !pendingRef.current.rearmedFromFailure
      ) {
        clearScheduledTimer();
        const trailing = pendingRef.current;
        pendingRef.current = null;
        await executeSave(trailing);
      }
    }
  }, [clearScheduledTimer, executeSave]);

  const scheduleSave = useCallback(
    (targetTaskId: string) => {
      clearScheduledTimer();
      const nextPending = buildPendingForCurrentTask(targetTaskId);

      if (!nextPending) {
        pendingRef.current = null;
        if (draftTitleRef.current.trim().length > 0) {
          setSaveStatus('idle');
        }
        return;
      }

      pendingRef.current = nextPending;
      setSaveStatus('saving');

      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        void flush();
      }, delayMs);
    },
    [buildPendingForCurrentTask, clearScheduledTimer, delayMs, flush],
  );

  // Flush any pending edit before switching tasks, or sync external updates when idle.
  useEffect(() => {
    if (activeTaskIdRef.current !== taskId) {
      void flush();
      activeTaskIdRef.current = taskId;
      lastSavedTitleRef.current = initialTitle;
      lastSavedDescriptionRef.current = initialDescription;
      draftTitleRef.current = initialTitle;
      draftDescriptionRef.current = initialDescription;
      setTitle(initialTitle);
      setDescription(initialDescription);
      setSaveStatus('idle');
      return;
    }

    if (pendingRef.current === null) {
      let synced = false;
      if (initialTitle !== lastSavedTitleRef.current) {
        lastSavedTitleRef.current = initialTitle;
        draftTitleRef.current = initialTitle;
        setTitle(initialTitle);
        synced = true;
      }
      if (initialDescription !== lastSavedDescriptionRef.current) {
        lastSavedDescriptionRef.current = initialDescription;
        draftDescriptionRef.current = initialDescription;
        setDescription(initialDescription);
        synced = true;
      }
      if (synced) {
        setSaveStatus('idle');
      }
    }
  }, [taskId, initialTitle, initialDescription, flush]);

  // Register with the global flush registry so app quit awaits pending saves.
  useEffect(() => {
    return registerFlushHandler(flush);
  }, [flush]);

  // Flush pending edit on unmount so edits are never lost.
  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      void flush();
    };
  }, [flush]);

  const onTitleChange = useCallback(
    (nextTitle: string) => {
      const clamped =
        nextTitle.length > HUD_LIMITS.TASK_TITLE_MAX
          ? nextTitle.slice(0, HUD_LIMITS.TASK_TITLE_MAX)
          : nextTitle;
      draftTitleRef.current = clamped;
      setTitle(clamped);
      scheduleSave(taskId);
    },
    [scheduleSave, taskId],
  );

  const onDescriptionChange = useCallback(
    (nextDescription: string) => {
      const clamped =
        nextDescription.length > HUD_LIMITS.TASK_DESCRIPTION_MAX
          ? nextDescription.slice(0, HUD_LIMITS.TASK_DESCRIPTION_MAX)
          : nextDescription;
      draftDescriptionRef.current = clamped;
      setDescription(clamped);
      scheduleSave(taskId);
    },
    [scheduleSave, taskId],
  );

  const onTitleBlur = useCallback(() => {
    const trimmed = draftTitleRef.current.trim();
    if (trimmed.length === 0) {
      // Revert blank title cleanly to last persisted value
      draftTitleRef.current = lastSavedTitleRef.current;
      setTitle(lastSavedTitleRef.current);
      scheduleSave(taskId);
      return;
    }
    if (trimmed !== draftTitleRef.current) {
      draftTitleRef.current = trimmed;
      setTitle(trimmed);
    }
    void flush();
  }, [flush, scheduleSave, taskId]);

  return {
    title,
    description,
    titleEmptyError: title.trim().length === 0,
    saveStatus,
    onTitleChange,
    onDescriptionChange,
    onTitleBlur,
    flush,
  };
}
