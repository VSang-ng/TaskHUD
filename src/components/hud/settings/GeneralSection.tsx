import { Ghost } from 'lucide-react';
import { Kbd } from '../../ui/Kbd';
import { SwitchControl } from './SwitchControl';

export interface GeneralSectionProps {
  ghostMode: boolean;
  ghostHotkey: string;
  autostartEnabled: boolean;
  showInTaskbar: boolean;
  focusTimerEnabled: boolean;
  onToggleGhostMode: () => void;
  onToggleAutostart: () => void;
  onToggleShowInTaskbar: () => void;
  onToggleFocusTimerEnabled?: () => void;
}

export function GeneralSection({
  ghostMode,
  ghostHotkey,
  autostartEnabled,
  showInTaskbar,
  focusTimerEnabled,
  onToggleGhostMode,
  onToggleAutostart,
  onToggleShowInTaskbar,
  onToggleFocusTimerEnabled,
}: GeneralSectionProps) {
  return (
    <>
      {/* Section 1: Ghost Click-Through Mode */}
      <div className="flex flex-col gap-1.5 pb-2.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-1.5">
            <Ghost
              className={`h-3.5 w-3.5 shrink-0 ${
                ghostMode
                  ? 'text-[var(--amber)]'
                  : 'text-[var(--text-secondary)]'
              }`}
              strokeWidth={1.9}
              aria-hidden="true"
            />
            <span className="truncate text-[11.5px] font-semibold text-[var(--text-primary)]">
              Ghost Click-Through Mode
            </span>
            <Kbd highlight={ghostMode} className="shrink-0">
              {ghostHotkey}
            </Kbd>
          </div>
          <SwitchControl
            checked={ghostMode}
            label="Toggle Ghost Click-Through Mode"
            onToggle={onToggleGhostMode}
          />
        </div>
        <p className="text-[10.5px] leading-[1.38] text-[var(--text-muted)]">
          Clicks pass through to apps below; press hotkey or open Quick Switcher
          to interact again
        </p>
      </div>

      <div className="h-px bg-[var(--hud-border-subtle)]" />

      {/* Section 2: Autostart Windows */}
      <div className="flex items-center justify-between gap-2 py-2.5">
        <div className="flex min-w-0 flex-col">
          <span className="text-[11.5px] font-semibold text-[var(--text-primary)]">
            Start with Windows
          </span>
          <span className="text-[10px] text-[var(--text-muted)]">
            Launch quietly to the System Tray on sign-in
          </span>
        </div>
        <SwitchControl
          checked={autostartEnabled}
          label="Start with Windows"
          onToggle={onToggleAutostart}
        />
      </div>

      <div className="h-px bg-[var(--hud-border-subtle)]" />

      {/* Section 3: Show icon on Windows Taskbar */}
      <div className="flex items-center justify-between gap-2 py-2.5">
        <div className="flex min-w-0 flex-col">
          <span className="text-[11.5px] font-semibold text-[var(--text-primary)]">
            Show Icon in Taskbar
          </span>
          <span className="text-[10px] text-[var(--text-muted)]">
            Display TaskHUD icon on the Windows Taskbar
          </span>
        </div>
        <SwitchControl
          checked={showInTaskbar}
          label="Show Icon in Taskbar"
          onToggle={onToggleShowInTaskbar}
        />
      </div>

      <div className="h-px bg-[var(--hud-border-subtle)]" />

      {/* Section 3b: Opt-in Focus Timer */}
      <div className="flex items-center justify-between gap-2 py-2.5">
        <div className="flex min-w-0 flex-col">
          <span className="text-[11.5px] font-semibold text-[var(--text-primary)]">
            Focus Timer
          </span>
          <span className="text-[10px] text-[var(--text-muted)]">
            Opt-in silent Pomodoro timer with Mini Pill hairline bar
          </span>
        </div>
        <SwitchControl
          checked={focusTimerEnabled}
          label="Enable Focus Timer"
          onToggle={() => {
            onToggleFocusTimerEnabled?.();
          }}
        />
      </div>
    </>
  );
}
