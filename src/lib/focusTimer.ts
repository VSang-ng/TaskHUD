export const FOCUS_TIMER_PRESETS_MINUTES = [15, 25, 50] as const;

export type FocusTimerPresetMinutes =
  (typeof FOCUS_TIMER_PRESETS_MINUTES)[number];

export const DEFAULT_FOCUS_TIMER_PRESET_MINUTES: FocusTimerPresetMinutes = 25;
export const FOCUS_TIMER_TICK_MS = 1000;
export const FOCUS_TIMER_STORAGE_KEY = 'taskhud:focus-timer:prefs:v1';

export type FocusTimerStatus = 'idle' | 'running' | 'paused' | 'completed';

export interface FocusTimerPrefs {
  readonly enabled: boolean;
  readonly presetMinutes: FocusTimerPresetMinutes;
}

export interface FocusTimerState {
  readonly enabled: boolean;
  readonly status: FocusTimerStatus;
  readonly presetMinutes: FocusTimerPresetMinutes;
  readonly durationMs: number;
  readonly remainingMs: number;
  readonly endsAtMs: number | null;
}

const DEFAULT_PREFS: FocusTimerPrefs = {
  enabled: false,
  presetMinutes: DEFAULT_FOCUS_TIMER_PRESET_MINUTES,
};

function presetToDurationMs(presetMinutes: FocusTimerPresetMinutes): number {
  return presetMinutes * 60_000;
}

function resolveDefaultStorage(): Storage | null {
  try {
    if (typeof window === 'undefined' || !window.localStorage) {
      return null;
    }
    return window.localStorage;
  } catch {
    return null;
  }
}

export function isFocusTimerPresetMinutes(
  value: unknown,
): value is FocusTimerPresetMinutes {
  return (
    typeof value === 'number' &&
    FOCUS_TIMER_PRESETS_MINUTES.some((preset) => preset === value)
  );
}

export function createInitialFocusTimerState(
  prefs?: Partial<FocusTimerPrefs>,
): FocusTimerState {
  const enabled = prefs?.enabled === true;
  const presetMinutes = isFocusTimerPresetMinutes(prefs?.presetMinutes)
    ? prefs.presetMinutes
    : DEFAULT_FOCUS_TIMER_PRESET_MINUTES;
  const durationMs = presetToDurationMs(presetMinutes);

  return {
    enabled,
    status: 'idle',
    presetMinutes,
    durationMs,
    remainingMs: durationMs,
    endsAtMs: null,
  };
}

export function setFocusTimerEnabled(
  state: FocusTimerState,
  enabled: boolean,
): FocusTimerState {
  if (state.enabled === enabled) {
    return state;
  }

  return {
    ...state,
    enabled,
    status: 'idle',
    remainingMs: state.durationMs,
    endsAtMs: null,
  };
}

export function selectFocusTimerPreset(
  state: FocusTimerState,
  presetMinutes: FocusTimerPresetMinutes,
): FocusTimerState {
  if (!isFocusTimerPresetMinutes(presetMinutes)) {
    return state;
  }

  if (state.presetMinutes === presetMinutes) {
    if (state.status !== 'completed') {
      return state;
    }
    return {
      ...state,
      status: 'idle',
      remainingMs: state.durationMs,
      endsAtMs: null,
    };
  }

  const durationMs = presetToDurationMs(presetMinutes);
  return {
    ...state,
    presetMinutes,
    durationMs,
    remainingMs: durationMs,
    status: 'idle',
    endsAtMs: null,
  };
}

export function startFocusTimer(
  state: FocusTimerState,
  nowMs: number = Date.now(),
): FocusTimerState {
  if (!state.enabled || state.status === 'running') {
    return state;
  }

  const baseRemainingMs =
    state.status === 'paused' && state.remainingMs > 0
      ? Math.min(state.durationMs, state.remainingMs)
      : state.durationMs;

  return {
    ...state,
    status: 'running',
    remainingMs: baseRemainingMs,
    endsAtMs: nowMs + baseRemainingMs,
  };
}

export function pauseFocusTimer(
  state: FocusTimerState,
  nowMs: number = Date.now(),
): FocusTimerState {
  if (!state.enabled || state.status !== 'running') {
    return state;
  }

  const rawRemaining =
    state.endsAtMs !== null ? state.endsAtMs - nowMs : state.remainingMs;
  const clampedRemaining = Math.min(
    state.durationMs,
    Math.max(0, rawRemaining),
  );

  if (clampedRemaining <= 0) {
    return {
      ...state,
      status: 'completed',
      remainingMs: 0,
      endsAtMs: null,
    };
  }

  return {
    ...state,
    status: 'paused',
    remainingMs: clampedRemaining,
    endsAtMs: null,
  };
}

export function resetFocusTimer(state: FocusTimerState): FocusTimerState {
  if (
    state.status === 'idle' &&
    state.remainingMs === state.durationMs &&
    state.endsAtMs === null
  ) {
    return state;
  }

  return {
    ...state,
    status: 'idle',
    remainingMs: state.durationMs,
    endsAtMs: null,
  };
}

export function tickFocusTimer(
  state: FocusTimerState,
  nowMs: number = Date.now(),
): FocusTimerState {
  if (!state.enabled || state.status !== 'running' || state.endsAtMs === null) {
    return state;
  }

  const rawRemaining = state.endsAtMs - nowMs;

  if (rawRemaining <= 0) {
    return {
      ...state,
      status: 'completed',
      remainingMs: 0,
      endsAtMs: null,
    };
  }

  if (rawRemaining > state.durationMs) {
    return {
      ...state,
      remainingMs: state.durationMs,
      endsAtMs: nowMs + state.durationMs,
    };
  }

  if (rawRemaining === state.remainingMs) {
    return state;
  }

  return {
    ...state,
    remainingMs: rawRemaining,
  };
}

export function isFocusTimerActive(state: FocusTimerState): boolean {
  return (
    state.enabled && (state.status === 'running' || state.status === 'paused')
  );
}

export function getFocusTimerProgress(state: FocusTimerState): number {
  if (state.durationMs <= 0 || state.status === 'idle') {
    return 0;
  }
  if (state.status === 'completed') {
    return 1;
  }

  const ratio = (state.durationMs - state.remainingMs) / state.durationMs;
  return Math.min(1, Math.max(0, ratio));
}

export function formatFocusTimerRemaining(remainingMs: number): string {
  const safeMs = Number.isFinite(remainingMs) ? Math.max(0, remainingMs) : 0;
  const totalSeconds = Math.ceil(safeMs / 1000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;

  return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
}

export function loadFocusTimerPrefs(storage?: Storage | null): FocusTimerPrefs {
  const target = storage === undefined ? resolveDefaultStorage() : storage;
  if (!target) {
    return DEFAULT_PREFS;
  }

  try {
    const raw = target.getItem(FOCUS_TIMER_STORAGE_KEY);
    if (!raw) {
      return DEFAULT_PREFS;
    }

    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== 'object' || parsed === null) {
      return DEFAULT_PREFS;
    }

    const candidate = parsed as Record<string, unknown>;
    const enabled = candidate.enabled === true;
    const presetMinutes = isFocusTimerPresetMinutes(candidate.presetMinutes)
      ? candidate.presetMinutes
      : DEFAULT_FOCUS_TIMER_PRESET_MINUTES;

    return { enabled, presetMinutes };
  } catch {
    return DEFAULT_PREFS;
  }
}

export function saveFocusTimerPrefs(
  prefs: FocusTimerPrefs,
  storage?: Storage | null,
): void {
  const target = storage === undefined ? resolveDefaultStorage() : storage;
  if (!target) {
    return;
  }

  try {
    const sanitized: FocusTimerPrefs = {
      enabled: prefs.enabled === true,
      presetMinutes: isFocusTimerPresetMinutes(prefs.presetMinutes)
        ? prefs.presetMinutes
        : DEFAULT_FOCUS_TIMER_PRESET_MINUTES,
    };
    target.setItem(FOCUS_TIMER_STORAGE_KEY, JSON.stringify(sanitized));
  } catch {
    // Ignore storage quota or privacy errors
  }
}
