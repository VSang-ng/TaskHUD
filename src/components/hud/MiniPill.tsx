import type { ReactNode } from 'react';
import { Check, ChevronDown, Ghost, Maximize2, Zap } from 'lucide-react';
import { DEFAULT_HOTKEYS } from '../../lib/constants';
import {
  getFocusTimerProgress,
  isFocusTimerActive,
  type FocusTimerState,
} from '../../lib/focusTimer';
import type { ProjectSummaryDto, TaskDto } from '../../types/hud';
import { IconButton } from '../ui/IconButton';
import { ProjectDot } from '../ui/ProjectDot';

export interface MiniPillProps {
  project: ProjectSummaryDto | null;
  nextAction: TaskDto | null;
  ghostMode?: boolean;
  hotkeyGhost?: string;
  onOpenSwitcher: () => void;
  onCompleteNextAction: (taskId: string) => void;
  onExpand: () => void;
  focusTimer?: FocusTimerState | null;
  undoToastSlot?: ReactNode;
}

const EMPTY_NEXT_ACTION_TEXT = 'All tasks completed!';

export function MiniPill({
  project,
  nextAction,
  ghostMode = false,
  hotkeyGhost = DEFAULT_HOTKEYS.GHOST,
  onOpenSwitcher,
  onCompleteNextAction,
  onExpand,
  focusTimer = null,
  undoToastSlot,
}: MiniPillProps) {
  const projectLabel = project?.name ?? 'No active project';
  const dotColor = project?.color ?? '#64748B';
  const showTimerBar = Boolean(focusTimer && isFocusTimerActive(focusTimer));
  const timerProgress = focusTimer ? getFocusTimerProgress(focusTimer) : 0;
  const isTimerPaused = focusTimer?.status === 'paused';

  return (
    <div className="flex w-[400px] flex-col">
      <div
        className={`hud-shell relative flex h-[46px] w-[400px] items-center gap-[9px] pl-[11px] pr-[10px] ${
          ghostMode
            ? 'hud-shell-ghost border-dashed border-amber-400/55'
            : ''
        }`}
      >
        <button
          type="button"
          data-switcher-trigger
          onClick={onOpenSwitcher}
          title={
            project
              ? `${project.name} — Click to open Quick Switcher`
              : 'Open Quick Switcher'
          }
          className={`inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-[6px] border border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.045)] px-2 py-1 text-[11.5px] font-semibold text-[var(--text-primary)] transition-colors hover:bg-[rgba(255,255,255,0.085)] ${
            ghostMode ? 'max-w-[104px]' : 'max-w-[132px]'
          }`}
        >
          <ProjectDot color={dotColor} size="md" />
          <span className="truncate">{projectLabel}</span>
          <ChevronDown
            className="h-3 w-3 shrink-0 text-[var(--text-secondary)]"
            strokeWidth={2}
          />
        </button>

        <div
          data-tauri-drag-region
          aria-hidden="true"
          className="h-[18px] w-px shrink-0 bg-white/10"
        />

        <div
          data-tauri-drag-region
          title={nextAction ? nextAction.title : EMPTY_NEXT_ACTION_TEXT}
          className="flex h-full min-w-0 flex-1 cursor-grab items-center gap-1.5 active:cursor-grabbing"
        >
          {nextAction ? (
            <>
              <Zap
                className="pointer-events-none h-3 w-3 shrink-0 fill-[var(--amber)] text-[var(--amber)]"
                strokeWidth={1.8}
              />
              <span className="pointer-events-none truncate text-[12px] font-medium text-[var(--text-primary)]">
                {nextAction.title}
              </span>
            </>
          ) : (
            <span className="pointer-events-none truncate text-[12px] font-medium text-[var(--emerald)]">
              {EMPTY_NEXT_ACTION_TEXT}
            </span>
          )}
        </div>

        {ghostMode ? (
          <span
            role="status"
            title={`Ghost Click-Through active — press ${hotkeyGhost} to interact again`}
            className="inline-flex max-w-[130px] shrink-0 items-center gap-1 rounded-[5px] border border-amber-400/40 bg-[rgba(245,158,11,0.14)] px-1.5 py-[2px] font-mono text-[9.5px] font-semibold text-amber-300"
          >
            <Ghost
              className="h-2.5 w-2.5 shrink-0 text-[var(--amber)]"
              strokeWidth={2.1}
              aria-hidden="true"
            />
            <span className="truncate">GHOST · {hotkeyGhost}</span>
          </span>
        ) : (
          <div className="flex shrink-0 items-center gap-[3px]">
            {nextAction && (
              <IconButton
                variant="amber"
                size="sm"
                label="Complete Next Action"
                onClick={() => onCompleteNextAction(nextAction.id)}
              >
                <Check className="h-3.5 w-3.5" strokeWidth={2.3} />
              </IconButton>
            )}

            <IconButton
              variant="ghost"
              size="sm"
              label="Expand HUD"
              onClick={onExpand}
            >
              <Maximize2 className="h-3 w-3" strokeWidth={1.9} />
            </IconButton>
          </div>
        )}

        {showTimerBar && (
          <div
            role="progressbar"
            aria-label="Focus timer progress"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(timerProgress * 100)}
            data-testid="mini-pill-focus-timer-bar"
            className="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] bg-[rgba(245,158,11,0.14)]"
          >
            <div
              data-testid="mini-pill-focus-timer-fill"
              className={`h-full w-full origin-left bg-[#F59E0B] transition-transform duration-300 ease-linear ${
                isTimerPaused ? 'opacity-45' : ''
              }`}
              style={{ transform: `scaleX(${timerProgress})` }}
            />
          </div>
        )}
      </div>

      {undoToastSlot && <div className="mt-1.5 w-[400px]">{undoToastSlot}</div>}
    </div>
  );
}
