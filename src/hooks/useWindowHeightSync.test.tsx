import { act, render } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ipc } from '../lib/ipc';
import type { HudMode } from '../types/hud';
import { useWindowHeightSync } from './useWindowHeightSync';

interface HarnessProps {
  mode: HudMode;
  height: number;
  hasUndoToast?: boolean;
  switcherOpen?: boolean;
  detailOpen?: boolean;
  enabled?: boolean;
}

function HeightSyncHarness({
  mode,
  height,
  hasUndoToast = false,
  switcherOpen = false,
  detailOpen = false,
  enabled = true,
}: HarnessProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);

  useWindowHeightSync({
    containerRef,
    mode,
    hasUndoToast,
    switcherOpen,
    detailOpen,
    enabled,
  });

  return (
    <div
      data-testid="hud-container"
      ref={(node) => {
        containerRef.current = node;
        if (node) {
          node.getBoundingClientRect = () =>
            ({
              width: 400,
              height,
              top: 0,
              left: 0,
              bottom: height,
              right: 400,
              x: 0,
              y: 0,
              toJSON: () => ({}),
            }) as DOMRect;
        }
      }}
    />
  );
}

describe('useWindowHeightSync', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      return window.setTimeout(() => cb(performance.now()), 0);
    });
    vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => {
      window.clearTimeout(id);
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('resets lastSentHeightRef across expanded -> pill -> expanded mode switches so returning to the same height still resizes', () => {
    const resizeSpy = vi
      .spyOn(ipc, 'windowResizeExpanded')
      .mockResolvedValue(undefined);
    const setModeSpy = vi
      .spyOn(ipc, 'windowSetMode')
      .mockResolvedValue('pill');

    const { rerender } = render(
      <HeightSyncHarness mode="expanded" height={420} />,
    );

    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(resizeSpy).toHaveBeenCalledTimes(1);
    expect(resizeSpy).toHaveBeenLastCalledWith({ height: 420 });

    // Re-rendering in the same mode with the same height is deduplicated
    rerender(<HeightSyncHarness mode="expanded" height={420} hasUndoToast />);
    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(resizeSpy).toHaveBeenCalledTimes(1);

    // Collapse to pill mode -> resets lastSentHeightRef
    rerender(<HeightSyncHarness mode="pill" height={46} />);
    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(resizeSpy).toHaveBeenCalledTimes(1);
    expect(setModeSpy).not.toHaveBeenCalled();

    // Expand back to the exact same 420px height -> MUST call windowResizeExpanded again
    rerender(<HeightSyncHarness mode="expanded" height={420} />);
    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(resizeSpy).toHaveBeenCalledTimes(2);
    expect(resizeSpy).toHaveBeenLastCalledWith({ height: 420 });
  });

  it('expands temporarily in pill mode when UndoToast is shown and restores pill mode on dismiss', () => {
    const resizeSpy = vi
      .spyOn(ipc, 'windowResizeExpanded')
      .mockResolvedValue(undefined);
    const setModeSpy = vi
      .spyOn(ipc, 'windowSetMode')
      .mockResolvedValue('pill');

    const { rerender } = render(
      <HeightSyncHarness mode="pill" height={96} hasUndoToast />,
    );

    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(resizeSpy).toHaveBeenCalledTimes(1);
    expect(resizeSpy).toHaveBeenLastCalledWith({ height: 96 });

    rerender(<HeightSyncHarness mode="pill" height={46} hasUndoToast={false} />);
    act(() => {
      vi.advanceTimersByTime(50);
    });
    expect(setModeSpy).toHaveBeenCalledTimes(1);
    expect(setModeSpy).toHaveBeenLastCalledWith({ mode: 'pill' });
  });
});
