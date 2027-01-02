import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  FOCUS_TIMER_TICK_MS,
  createInitialFocusTimerState,
  loadFocusTimerPrefs,
  pauseFocusTimer,
  resetFocusTimer,
  saveFocusTimerPrefs,
  selectFocusTimerPreset,
  setFocusTimerEnabled,
  startFocusTimer,
  tickFocusTimer,
  type FocusTimerPrefs,
  type FocusTimerPresetMinutes,
  type FocusTimerState,
} from '../lib/focusTimer';

export interface UseFocusTimerReturn {
  state: FocusTimerState;
  setEnabled: (enabled: boolean) => void;
  toggleEnabled: () => void;
  selectPreset: (presetMinutes: FocusTimerPresetMinutes) => void;
  start: () => void;
  pause: () => void;
  reset: () => void;
}

export function useFocusTimer(): UseFocusTimerReturn {
  const [state, setState] = useState<FocusTimerState>(() =>
    createInitialFocusTimerState(loadFocusTimerPrefs()),
  );

  const lastSavedPrefsRef = useRef<FocusTimerPrefs>({
    enabled: state.enabled,
    presetMinutes: state.presetMinutes,
  });

  useEffect(() => {
    const prev = lastSavedPrefsRef.current;
    if (
      prev.enabled === state.enabled &&
      prev.presetMinutes === state.presetMinutes
    ) {
      return;
    }

    const next: FocusTimerPrefs = {
      enabled: state.enabled,
      presetMinutes: state.presetMinutes,
    };
    lastSavedPrefsRef.current = next;
    saveFocusTimerPrefs(next);
  }, [state.enabled, state.presetMinutes]);

  const isRunning = state.enabled && state.status === 'running';

  useEffect(() => {
    if (!isRunning) {
      return;
    }

    const intervalId = window.setInterval(() => {
      setState((current) => tickFocusTimer(current, Date.now()));
    }, FOCUS_TIMER_TICK_MS);

    const handleVisibilityChange = () => {
      setState((current) => tickFocusTimer(current, Date.now()));
    };

    document.addEventListener('visibilitychange', handleVisibilityChange);

    return () => {
      window.clearInterval(intervalId);
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    };
  }, [isRunning]);

  const setEnabled = useCallback((enabled: boolean) => {
    setState((current) => setFocusTimerEnabled(current, enabled));
  }, []);

  const toggleEnabled = useCallback(() => {
    setState((current) => setFocusTimerEnabled(current, !current.enabled));
  }, []);

  const selectPreset = useCallback((presetMinutes: FocusTimerPresetMinutes) => {
    setState((current) => selectFocusTimerPreset(current, presetMinutes));
  }, []);

  const start = useCallback(() => {
    setState((current) => startFocusTimer(current, Date.now()));
  }, []);

  const pause = useCallback(() => {
    setState((current) => pauseFocusTimer(current, Date.now()));
  }, []);

  const reset = useCallback(() => {
    setState((current) => resetFocusTimer(current));
  }, []);

  return useMemo<UseFocusTimerReturn>(
    () => ({
      state,
      setEnabled,
      toggleEnabled,
      selectPreset,
      start,
      pause,
      reset,
    }),
    [state, setEnabled, toggleEnabled, selectPreset, start, pause, reset],
  );
}
