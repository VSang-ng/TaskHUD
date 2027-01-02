import { Pause, Play, RotateCcw, Timer } from 'lucide-react';
import type { UseFocusTimerReturn } from '../../hooks/useFocusTimer';
import {
  FOCUS_TIMER_PRESETS_MINUTES,
  formatFocusTimerRemaining,
  getFocusTimerProgress,
  isFocusTimerActive,
} from '../../lib/focusTimer';

export interface FocusTimerBarProps {
  focusTimer: UseFocusTimerReturn;
}

export function FocusTimerBar({ focusTimer }: FocusTimerBarProps) {
  const { state, selectPreset, start, pause, reset } = focusTimer;
  const active = isFocusTimerActive(state);
  const isRunning = state.status === 'running';
  const isPaused = state.status === 'paused';
  const isCompleted = state.status === 'completed';
  const isIdle = state.status === 'idle';
  const progress = getFocusTimerProgress(state);
  const formattedTime = formatFocusTimerRemaining(state.remainingMs);

  return (
    <section
      aria-label="Focus Timer"
      className="relative shrink-0 border-t border-[rgba(255,255,255,0.06)] bg-[var(--surface-context)] px-[11px] py-[7px]"
    >
      {active && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 top-0 h-[2px] bg-[rgba(245,158,11,0.14)]"
        >
          <div
            className={`h-full w-full origin-left bg-[#F59E0B] transition-transform duration-300 ease-linear ${
              isPaused ? 'opacity-45' : ''
            }`}
            style={{ transform: `scaleX(${progress})` }}
          />
        </div>
      )}

      <div className="flex items-center justify-between gap-1.5">
        <div className="flex min-w-0 shrink-0 items-center gap-1.5">
          <Timer
            className={`h-3.5 w-3.5 shrink-0 ${
              isRunning
                ? 'text-[var(--amber)]'
                : isCompleted
                  ? 'text-[var(--emerald)]'
                  : 'text-[var(--text-secondary)]'
            }`}
            strokeWidth={1.9}
            aria-hidden="true"
          />
          <span className="hud-tabular font-mono text-[12px] font-semibold text-[var(--text-primary)]">
            {formattedTime}
          </span>
          {isCompleted && (
            <span
              role="status"
              className="inline-flex shrink-0 items-center rounded-full border border-[rgba(16,185,129,0.34)] bg-[rgba(16,185,129,0.12)] px-1.5 py-[1px] font-mono text-[9.5px] font-semibold text-[#6ee7b7]"
            >
              Done
            </span>
          )}
        </div>

        <div
          role="group"
          aria-label="Focus timer presets"
          className="flex shrink-0 items-center gap-1"
        >
          {FOCUS_TIMER_PRESETS_MINUTES.map((preset) => {
            const isSelected = state.presetMinutes === preset;
            return (
              <button
                key={preset}
                type="button"
                aria-pressed={isSelected}
                onClick={() => selectPreset(preset)}
                className={`hud-tabular cursor-pointer whitespace-nowrap rounded-[5px] border px-1.5 py-[2px] font-mono text-[10px] transition-colors ${
                  isSelected
                    ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] font-semibold text-[var(--amber-light)]'
                    : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
                }`}
              >
                {preset}m
              </button>
            );
          })}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <button
            type="button"
            onClick={isRunning ? pause : start}
            className={`inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-[5px] border px-2 py-[3px] text-[10.5px] font-semibold transition-colors ${
              isRunning
                ? 'border-[rgba(255,255,255,0.14)] bg-[rgba(255,255,255,0.08)] text-[var(--text-primary)] hover:bg-[rgba(255,255,255,0.12)]'
                : 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)] hover:bg-[rgba(245,158,11,0.24)]'
            }`}
          >
            {isRunning ? (
              <>
                <Pause className="h-3 w-3 shrink-0" strokeWidth={2} aria-hidden="true" />
                <span>Pause</span>
              </>
            ) : (
              <>
                <Play className="h-3 w-3 shrink-0" strokeWidth={2} aria-hidden="true" />
                <span>Start</span>
              </>
            )}
          </button>

          <button
            type="button"
            disabled={isIdle}
            onClick={reset}
            className="inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-[5px] border border-[rgba(255,255,255,0.09)] bg-[rgba(255,255,255,0.03)] px-1.5 py-[3px] text-[10.5px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RotateCcw className="h-3 w-3 shrink-0" strokeWidth={1.9} aria-hidden="true" />
            <span>Reset</span>
          </button>
        </div>
      </div>
    </section>
  );
}
