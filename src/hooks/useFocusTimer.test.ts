import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FOCUS_TIMER_STORAGE_KEY } from '../lib/focusTimer';
import { useFocusTimer } from './useFocusTimer';

describe('useFocusTimer', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2027-01-02T00:00:00.000Z'));
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    window.localStorage.clear();
  });

  it('starts off by default with zero active timers and no storage write on clean mount', () => {
    const { result } = renderHook(() => useFocusTimer());
    expect(result.current.state.enabled).toBe(false);
    expect(result.current.state.status).toBe('idle');
    expect(result.current.state.presetMinutes).toBe(25);
    expect(vi.getTimerCount()).toBe(0);
    expect(window.localStorage.getItem(FOCUS_TIMER_STORAGE_KEY)).toBeNull();
  });

  it('persists prefs to localStorage and always remounts in idle state', () => {
    const { result, unmount } = renderHook(() => useFocusTimer());

    act(() => {
      result.current.setEnabled(true);
      result.current.selectPreset(50);
      result.current.start();
    });

    expect(result.current.state.status).toBe('running');
    expect(
      JSON.parse(window.localStorage.getItem(FOCUS_TIMER_STORAGE_KEY) ?? '{}'),
    ).toEqual({ enabled: true, presetMinutes: 50 });

    unmount();

    const remounted = renderHook(() => useFocusTimer());
    expect(remounted.result.current.state.enabled).toBe(true);
    expect(remounted.result.current.state.presetMinutes).toBe(50);
    expect(remounted.result.current.state.status).toBe('idle');
    expect(remounted.result.current.state.remainingMs).toBe(50 * 60_000);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('counts down on 1s interval, pauses, resumes, and cleans up timers', () => {
    const { result } = renderHook(() => useFocusTimer());

    act(() => {
      result.current.setEnabled(true);
      result.current.selectPreset(15);
      result.current.start();
    });
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(5_000);
    });
    expect(result.current.state.remainingMs).toBe(15 * 60_000 - 5_000);

    act(() => {
      result.current.pause();
    });
    expect(result.current.state.status).toBe('paused');
    expect(vi.getTimerCount()).toBe(0);

    act(() => {
      vi.advanceTimersByTime(10_000);
    });
    expect(result.current.state.remainingMs).toBe(15 * 60_000 - 5_000);

    act(() => {
      result.current.start();
    });
    expect(result.current.state.status).toBe('running');
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      result.current.reset();
    });
    expect(result.current.state.status).toBe('idle');
    expect(result.current.state.remainingMs).toBe(15 * 60_000);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('catches up immediately on visibilitychange using wall-clock time', () => {
    const { result } = renderHook(() => useFocusTimer());

    act(() => {
      result.current.setEnabled(true);
      result.current.selectPreset(15);
      result.current.start();
    });

    // Simulate OS sleep / tab suspension advancing wall clock without firing intervals.
    vi.setSystemTime(Date.now() + 120_000);
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    expect(result.current.state.remainingMs).toBe(15 * 60_000 - 120_000);
  });

  it('completes silently at 00:00 with zero popups, alerts, or focus stealing', () => {
    const notificationSpy = vi.fn();
    const originalNotification = globalThis.Notification;
    Object.defineProperty(globalThis, 'Notification', {
      configurable: true,
      writable: true,
      value: notificationSpy,
    });
    const alertSpy = vi.spyOn(window, 'alert').mockImplementation(() => {});
    const focusSpy = vi.spyOn(window, 'focus').mockImplementation(() => {});

    try {
      const { result } = renderHook(() => useFocusTimer());
      act(() => {
        result.current.setEnabled(true);
        result.current.selectPreset(15);
        result.current.start();
      });

      act(() => {
        vi.advanceTimersByTime(15 * 60_000);
      });

      expect(result.current.state.status).toBe('completed');
      expect(result.current.state.remainingMs).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
      expect(notificationSpy).not.toHaveBeenCalled();
      expect(alertSpy).not.toHaveBeenCalled();
      expect(focusSpy).not.toHaveBeenCalled();
    } finally {
      Object.defineProperty(globalThis, 'Notification', {
        configurable: true,
        writable: true,
        value: originalNotification,
      });
    }
  });

  it('stops interval and resets when disabled while running, and cleans up on unmount', () => {
    const { result, unmount } = renderHook(() => useFocusTimer());

    act(() => {
      result.current.toggleEnabled();
      result.current.start();
    });
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      result.current.toggleEnabled();
    });
    expect(result.current.state.enabled).toBe(false);
    expect(result.current.state.status).toBe('idle');
    expect(vi.getTimerCount()).toBe(0);

    act(() => {
      result.current.setEnabled(true);
      result.current.start();
    });
    expect(vi.getTimerCount()).toBe(1);

    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
