import { describe, expect, it } from 'vitest';
import {
  DEFAULT_FOCUS_TIMER_PRESET_MINUTES,
  FOCUS_TIMER_STORAGE_KEY,
  createInitialFocusTimerState,
  formatFocusTimerRemaining,
  getFocusTimerProgress,
  isFocusTimerActive,
  loadFocusTimerPrefs,
  pauseFocusTimer,
  resetFocusTimer,
  saveFocusTimerPrefs,
  selectFocusTimerPreset,
  setFocusTimerEnabled,
  startFocusTimer,
  tickFocusTimer,
  type FocusTimerPresetMinutes,
} from './focusTimer';

function makeMemoryStorage(initial: Record<string, string> = {}): Storage {
  const map = new Map<string, string>(Object.entries(initial));
  return {
    get length() {
      return map.size;
    },
    clear() {
      map.clear();
    },
    getItem(key: string) {
      return map.get(key) ?? null;
    },
    key(index: number) {
      return Array.from(map.keys())[index] ?? null;
    },
    removeItem(key: string) {
      map.delete(key);
    },
    setItem(key: string, value: string) {
      map.set(key, value);
    },
  };
}

function makeThrowingStorage(): Storage {
  return {
    get length() {
      return 0;
    },
    clear() {
      throw new Error('storage blocked');
    },
    getItem() {
      throw new Error('storage blocked');
    },
    key() {
      throw new Error('storage blocked');
    },
    removeItem() {
      throw new Error('storage blocked');
    },
    setItem() {
      throw new Error('storage blocked');
    },
  };
}

describe('focusTimer state transitions', () => {
  it('defaults to disabled, 25m preset, idle', () => {
    const state = createInitialFocusTimerState();
    expect(state).toEqual({
      enabled: false,
      status: 'idle',
      presetMinutes: DEFAULT_FOCUS_TIMER_PRESET_MINUTES,
      durationMs: 25 * 60_000,
      remainingMs: 25 * 60_000,
      endsAtMs: null,
    });
    expect(isFocusTimerActive(state)).toBe(false);
    expect(getFocusTimerProgress(state)).toBe(0);
  });

  it('ignores start/pause/tick when disabled', () => {
    const disabled = createInitialFocusTimerState({ enabled: false });
    expect(startFocusTimer(disabled, 1_000)).toBe(disabled);
    expect(pauseFocusTimer(disabled, 2_000)).toBe(disabled);
    expect(tickFocusTimer(disabled, 3_000)).toBe(disabled);
  });

  it('toggles enabled and resets active state cleanly', () => {
    const enabled = setFocusTimerEnabled(createInitialFocusTimerState(), true);
    expect(enabled.enabled).toBe(true);
    expect(setFocusTimerEnabled(enabled, true)).toBe(enabled);

    const running = startFocusTimer(enabled, 10_000);
    expect(running.status).toBe('running');

    const disabledAgain = setFocusTimerEnabled(running, false);
    expect(disabledAgain).toEqual({
      enabled: false,
      status: 'idle',
      presetMinutes: 25,
      durationMs: 25 * 60_000,
      remainingMs: 25 * 60_000,
      endsAtMs: null,
    });
  });

  it('handles preset selection rules', () => {
    const base = createInitialFocusTimerState({
      enabled: true,
      presetMinutes: 25,
    });

    const running = startFocusTimer(base, 1_000);
    // Re-clicking active preset while running is a no-op.
    expect(selectFocusTimerPreset(running, 25)).toBe(running);

    // Switching to another preset resets cleanly to idle.
    const switched = selectFocusTimerPreset(running, 15);
    expect(switched).toEqual({
      enabled: true,
      status: 'idle',
      presetMinutes: 15,
      durationMs: 15 * 60_000,
      remainingMs: 15 * 60_000,
      endsAtMs: null,
    });

    // Re-clicking active preset while paused is also a no-op.
    const paused = pauseFocusTimer(startFocusTimer(switched, 0), 30_000);
    expect(paused.status).toBe('paused');
    expect(selectFocusTimerPreset(paused, 15)).toBe(paused);

    // Clicking active preset while completed resets to idle.
    const completed = tickFocusTimer(startFocusTimer(switched, 0), 15 * 60_000);
    expect(completed.status).toBe('completed');
    const resetViaPreset = selectFocusTimerPreset(completed, 15);
    expect(resetViaPreset.status).toBe('idle');
    expect(resetViaPreset.remainingMs).toBe(15 * 60_000);
    expect(resetViaPreset.endsAtMs).toBeNull();

    // Invalid runtime value is ignored.
    const invalidPreset = 99 as FocusTimerPresetMinutes;
    expect(selectFocusTimerPreset(switched, invalidPreset)).toBe(switched);
  });

  it('runs start -> tick -> pause -> resume -> complete -> restart cycle', () => {
    const initial = createInitialFocusTimerState({
      enabled: true,
      presetMinutes: 15,
    });
    const durationMs = 15 * 60_000;

    const running = startFocusTimer(initial, 100_000);
    expect(running.status).toBe('running');
    expect(running.endsAtMs).toBe(100_000 + durationMs);
    expect(isFocusTimerActive(running)).toBe(true);
    // Repeated start while running is a no-op.
    expect(startFocusTimer(running, 105_000)).toBe(running);

    const ticked = tickFocusTimer(running, 100_000 + 225_000);
    expect(ticked.remainingMs).toBe(durationMs - 225_000);
    expect(getFocusTimerProgress(ticked)).toBeCloseTo(0.25, 5);
    // Same timestamp tick is a no-op.
    expect(tickFocusTimer(ticked, 100_000 + 225_000)).toBe(ticked);

    const paused = pauseFocusTimer(ticked, 100_000 + 450_000);
    expect(paused.status).toBe('paused');
    expect(paused.remainingMs).toBe(durationMs - 450_000);
    expect(paused.endsAtMs).toBeNull();
    expect(isFocusTimerActive(paused)).toBe(true);
    expect(getFocusTimerProgress(paused)).toBeCloseTo(0.5, 5);
    // Pausing when paused or ticking when paused is a no-op.
    expect(pauseFocusTimer(paused, 100_000 + 500_000)).toBe(paused);
    expect(tickFocusTimer(paused, 100_000 + 500_000)).toBe(paused);

    const resumed = startFocusTimer(paused, 2_000_000);
    expect(resumed.status).toBe('running');
    expect(resumed.remainingMs).toBe(durationMs - 450_000);
    expect(resumed.endsAtMs).toBe(2_000_000 + (durationMs - 450_000));

    const completed = tickFocusTimer(resumed, 2_000_000 + durationMs);
    expect(completed.status).toBe('completed');
    expect(completed.remainingMs).toBe(0);
    expect(completed.endsAtMs).toBeNull();
    expect(isFocusTimerActive(completed)).toBe(false);
    expect(getFocusTimerProgress(completed)).toBe(1);

    // Starting after completion begins a fresh full session.
    const restarted = startFocusTimer(completed, 5_000_000);
    expect(restarted.status).toBe('running');
    expect(restarted.remainingMs).toBe(durationMs);
    expect(restarted.endsAtMs).toBe(5_000_000 + durationMs);
  });

  it('completes directly if pause is called at or past endsAtMs', () => {
    const initial = createInitialFocusTimerState({
      enabled: true,
      presetMinutes: 15,
    });
    const running = startFocusTimer(initial, 0);
    const pausedPastEnd = pauseFocusTimer(running, 15 * 60_000 + 5_000);
    expect(pausedPastEnd.status).toBe('completed');
    expect(pausedPastEnd.remainingMs).toBe(0);
    expect(pausedPastEnd.endsAtMs).toBeNull();
  });

  it('clamps backward clock jumps safely', () => {
    const initial = createInitialFocusTimerState({
      enabled: true,
      presetMinutes: 25,
    });
    const running = startFocusTimer(initial, 10_000);
    const jumped = tickFocusTimer(running, 5_000);
    expect(jumped.status).toBe('running');
    expect(jumped.remainingMs).toBe(25 * 60_000);
    expect(jumped.endsAtMs).toBe(5_000 + 25 * 60_000);
  });

  it('resets active state cleanly and no-ops when already idle', () => {
    const initial = createInitialFocusTimerState({
      enabled: true,
      presetMinutes: 50,
    });
    expect(resetFocusTimer(initial)).toBe(initial);

    const running = startFocusTimer(initial, 1_000);
    const reset = resetFocusTimer(running);
    expect(reset).toEqual(initial);
  });
});

describe('formatFocusTimerRemaining', () => {
  it('formats MM:SS using Math.ceil and clamps invalid values to 00:00', () => {
    expect(formatFocusTimerRemaining(25 * 60_000)).toBe('25:00');
    expect(formatFocusTimerRemaining(61_001)).toBe('01:02');
    expect(formatFocusTimerRemaining(1)).toBe('00:01');
    expect(formatFocusTimerRemaining(0)).toBe('00:00');
    expect(formatFocusTimerRemaining(-5_000)).toBe('00:00');
    expect(formatFocusTimerRemaining(Number.NaN)).toBe('00:00');
    expect(formatFocusTimerRemaining(Number.POSITIVE_INFINITY)).toBe('00:00');
  });
});

describe('focusTimer storage helpers', () => {
  it('returns defaults when storage is empty, corrupt, or unavailable', () => {
    expect(loadFocusTimerPrefs(null)).toEqual({
      enabled: false,
      presetMinutes: 25,
    });
    expect(loadFocusTimerPrefs(makeMemoryStorage())).toEqual({
      enabled: false,
      presetMinutes: 25,
    });
    expect(
      loadFocusTimerPrefs(
        makeMemoryStorage({ [FOCUS_TIMER_STORAGE_KEY]: '{not-json' }),
      ),
    ).toEqual({
      enabled: false,
      presetMinutes: 25,
    });
    expect(
      loadFocusTimerPrefs(
        makeMemoryStorage({
          [FOCUS_TIMER_STORAGE_KEY]: JSON.stringify({
            enabled: 'yes',
            presetMinutes: 42,
          }),
        }),
      ),
    ).toEqual({
      enabled: false,
      presetMinutes: 25,
    });
    expect(loadFocusTimerPrefs(makeThrowingStorage())).toEqual({
      enabled: false,
      presetMinutes: 25,
    });
  });

  it('persists and loads valid prefs and ignores throwing storage on save', () => {
    const storage = makeMemoryStorage();
    saveFocusTimerPrefs({ enabled: true, presetMinutes: 50 }, storage);
    expect(loadFocusTimerPrefs(storage)).toEqual({
      enabled: true,
      presetMinutes: 50,
    });

    expect(() =>
      saveFocusTimerPrefs(
        { enabled: true, presetMinutes: 15 },
        makeThrowingStorage(),
      ),
    ).not.toThrow();
  });
});
