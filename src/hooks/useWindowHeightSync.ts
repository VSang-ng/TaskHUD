import { useEffect, useRef } from 'react';
import type { RefObject } from 'react';
import { HUD_DIMENSIONS } from '../lib/constants';
import { ipc } from '../lib/ipc';
import type { HudMode } from '../types/hud';

export interface UseWindowHeightSyncOptions {
  containerRef: RefObject<HTMLElement | null>;
  mode: HudMode;
  hasUndoToast?: boolean;
  switcherOpen?: boolean;
  detailOpen?: boolean;
  enabled?: boolean;
}

const RESIZE_DEBOUNCE_MS = 32;

function clampExpandedHeight(rawHeight: number): number {
  const rounded = Math.ceil(rawHeight);
  return Math.min(
    HUD_DIMENSIONS.EXPANDED_MAX_HEIGHT,
    Math.max(HUD_DIMENSIONS.EXPANDED_MIN_HEIGHT, rounded),
  );
}

function clampPillWithToastHeight(rawHeight: number): number {
  const rounded = Math.ceil(rawHeight);
  return Math.min(
    HUD_DIMENSIONS.EXPANDED_MAX_HEIGHT,
    Math.max(HUD_DIMENSIONS.PILL_HEIGHT, rounded),
  );
}

/**
 * Synchronizes the Tauri HUD window height with the rendered container height.
 *
 * - In `expanded` mode (or when the in-place Quick Switcher is open): observes
 *   the container via ResizeObserver and calls `window_resize_expanded` clamped
 *   to `260..580px`, deduplicated through RAF + debounce.
 * - In `pill` mode: when an UndoToast is visible underneath the 46px pill,
 *   expands the window height to fit the pill + toast; when the toast dismisses
 *   (or switcher closes while still in pill mode), restores the exact 46px pill
 *   height.
 */
export function useWindowHeightSync({
  containerRef,
  mode,
  hasUndoToast = false,
  switcherOpen = false,
  detailOpen = false,
  enabled = true,
}: UseWindowHeightSyncOptions): void {
  const lastSentHeightRef = useRef<number | null>(null);
  const pillExpandedTemporarilyRef = useRef<boolean>(false);
  const prevModeRef = useRef<HudMode>(mode);

  useEffect(() => {
    if (prevModeRef.current !== mode) {
      prevModeRef.current = mode;
      lastSentHeightRef.current = null;
    }

    if (!enabled) {
      return;
    }

    const shouldMeasureExpanded =
      mode === 'expanded' || switcherOpen || detailOpen;
    const shouldMeasurePillToast =
      mode === 'pill' && !switcherOpen && !detailOpen && hasUndoToast;

    if (!shouldMeasureExpanded && !shouldMeasurePillToast) {
      if (pillExpandedTemporarilyRef.current) {
        pillExpandedTemporarilyRef.current = false;
        lastSentHeightRef.current = HUD_DIMENSIONS.PILL_HEIGHT;
        void ipc.windowSetMode({ mode: 'pill' }).catch(() => {
          // Ignore outside Tauri runtime
        });
      }
      return;
    }

    const element = containerRef.current;
    if (!element) {
      return;
    }

    let rafId: number | null = null;
    let debounceId: ReturnType<typeof setTimeout> | null = null;
    let disposed = false;

    const flushResize = () => {
      if (disposed || !containerRef.current) {
        return;
      }

      const measured = containerRef.current.getBoundingClientRect().height;
      if (measured <= 0) {
        return;
      }

      const targetHeight = shouldMeasureExpanded
        ? clampExpandedHeight(measured)
        : clampPillWithToastHeight(measured);

      if (lastSentHeightRef.current === targetHeight) {
        return;
      }

      lastSentHeightRef.current = targetHeight;
      if (mode === 'pill') {
        pillExpandedTemporarilyRef.current = true;
      } else {
        pillExpandedTemporarilyRef.current = false;
      }

      void ipc.windowResizeExpanded({ height: targetHeight }).catch(() => {
        // Ignore outside Tauri runtime (e.g., plain browser preview)
      });
    };

    const scheduleMeasure = () => {
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
      }
      if (debounceId !== null) {
        clearTimeout(debounceId);
      }

      rafId = requestAnimationFrame(() => {
        rafId = null;
        debounceId = setTimeout(() => {
          debounceId = null;
          flushResize();
        }, RESIZE_DEBOUNCE_MS);
      });
    };

    scheduleMeasure();

    if (typeof ResizeObserver === 'undefined') {
      return () => {
        disposed = true;
        if (rafId !== null) cancelAnimationFrame(rafId);
        if (debounceId !== null) clearTimeout(debounceId);
      };
    }

    const observer = new ResizeObserver(() => {
      scheduleMeasure();
    });
    observer.observe(element);

    return () => {
      disposed = true;
      observer.disconnect();
      if (rafId !== null) cancelAnimationFrame(rafId);
      if (debounceId !== null) clearTimeout(debounceId);
    };
  }, [containerRef, mode, hasUndoToast, switcherOpen, detailOpen, enabled]);
}
