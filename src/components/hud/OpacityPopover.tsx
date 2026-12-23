import { useEffect, useRef } from 'react';
import type { RefObject } from 'react';
import { HUD_OPACITY } from '../../lib/constants';

export interface OpacityPopoverProps {
  open: boolean;
  opacity: number;
  onChangeOpacity: (opacity: number) => void;
  onClose: () => void;
  anchorRef?: RefObject<HTMLElement | null>;
}

const OPACITY_PRESETS: readonly number[] = [0.55, 0.75, 0.92, 1.0];

export function OpacityPopover({
  open,
  opacity,
  onChangeOpacity,
  onClose,
  anchorRef,
}: OpacityPopoverProps) {
  const popoverRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) {
      return;
    }

    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (!target) {
        return;
      }
      if (popoverRef.current?.contains(target)) {
        return;
      }
      if (anchorRef?.current?.contains(target)) {
        return;
      }
      onClose();
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        onClose();
      }
    };

    document.addEventListener('mousedown', handleMouseDown);
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [open, onClose, anchorRef]);

  if (!open) {
    return null;
  }

  const percent = Math.round(opacity * 100);
  const minPercent = Math.round(HUD_OPACITY.MIN * 100);
  const maxPercent = Math.round(HUD_OPACITY.MAX * 100);

  return (
    <div
      ref={popoverRef}
      role="dialog"
      aria-label="HUD background opacity"
      className="absolute right-2 top-[34px] z-50 w-[232px] rounded-[8px] border border-[var(--hud-border-strong)] bg-[#14171c]/98 p-2.5 shadow-[0_16px_36px_rgba(0,0,0,0.62)]"
    >
      <div className="mb-2 flex items-center justify-between">
        <span className="text-[11px] font-medium text-[var(--text-secondary)]">
          Background Opacity
        </span>
        <span className="hud-tabular font-mono text-[11.5px] font-semibold text-[var(--text-primary)]">
          {percent}%
        </span>
      </div>

      <input
        type="range"
        min={minPercent}
        max={maxPercent}
        step={1}
        value={percent}
        aria-label="Background opacity slider"
        onChange={(event) => {
          const nextPercent = Number(event.target.value);
          onChangeOpacity(nextPercent / 100);
        }}
        className="mb-2.5 h-1.5 w-full cursor-pointer accent-[var(--amber)]"
      />

      <div className="grid grid-cols-4 gap-1">
        {OPACITY_PRESETS.map((preset) => {
          const presetPercent = Math.round(preset * 100);
          const isSelected = Math.abs(opacity - preset) < 0.015;
          return (
            <button
              key={presetPercent}
              type="button"
              onClick={() => onChangeOpacity(preset)}
              className={`hud-tabular cursor-pointer rounded-[5px] border py-1 font-mono text-[10.5px] transition-colors ${
                isSelected
                  ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] font-semibold text-[var(--amber-light)]'
                  : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
              }`}
            >
              {presetPercent}%
            </button>
          );
        })}
      </div>

      <p className="mt-2 font-mono text-[9.5px] text-[var(--text-muted)]">
        Background-only alpha · Text stays 100% sharp
      </p>
    </div>
  );
}
