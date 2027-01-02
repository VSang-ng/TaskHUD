import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../App';
import type { UseFocusTimerReturn } from '../../hooks/useFocusTimer';
import { DEFAULT_HOTKEYS } from '../../lib/constants';
import {
  createInitialFocusTimerState,
  startFocusTimer,
  type FocusTimerState,
} from '../../lib/focusTimer';
import { useHudStore } from '../../stores/useHudStore';
import type { ProjectSummaryDto, TaskDto } from '../../types/hud';
import { FocusTimerBar } from './FocusTimerBar';
import { MiniPill } from './MiniPill';
import { SettingsPopover } from './SettingsPopover';

function makeFocusTimerHookValue(
  state: FocusTimerState,
): UseFocusTimerReturn {
  return {
    state,
    setEnabled: vi.fn(),
    toggleEnabled: vi.fn(),
    selectPreset: vi.fn(),
    start: vi.fn(),
    pause: vi.fn(),
    reset: vi.fn(),
  };
}

describe('MiniPill focus timer hairline', () => {
  const sampleTask: TaskDto = {
    id: 'task-1',
    projectId: 'proj-1',
    title: 'Verify focus hairline',
    description: '',
    isDone: false,
    isPinnedNext: false,
    sortOrder: 0,
    createdAt: 1,
    updatedAt: 1,
    completedAt: null,
  };
  const sampleProject: ProjectSummaryDto = {
    id: 'proj-1',
    name: 'TaskHUD',
    color: '#F59E0B',
    status: 'active',
    contextNote: '',
    sortOrder: 0,
    openTaskCount: 1,
    doneTaskCount: 0,
    nextAction: sampleTask,
    updatedAt: 1,
  };
  const baseProps = {
    project: sampleProject,
    nextAction: sampleTask,
    onOpenSwitcher: vi.fn(),
    onCompleteNextAction: vi.fn(),
    onExpand: vi.fn(),
  };

  it('hides hairline when omitted, disabled, idle, or completed', () => {
    const { rerender } = render(<MiniPill {...baseProps} />);
    expect(
      screen.queryByTestId('mini-pill-focus-timer-bar'),
    ).not.toBeInTheDocument();

    rerender(
      <MiniPill
        {...baseProps}
        focusTimer={createInitialFocusTimerState({ enabled: false })}
      />,
    );
    expect(
      screen.queryByTestId('mini-pill-focus-timer-bar'),
    ).not.toBeInTheDocument();

    rerender(
      <MiniPill
        {...baseProps}
        focusTimer={createInitialFocusTimerState({ enabled: true })}
      />,
    );
    expect(
      screen.queryByTestId('mini-pill-focus-timer-bar'),
    ).not.toBeInTheDocument();

    rerender(
      <MiniPill
        {...baseProps}
        focusTimer={{
          ...createInitialFocusTimerState({ enabled: true }),
          status: 'completed',
          remainingMs: 0,
        }}
      />,
    );
    expect(
      screen.queryByTestId('mini-pill-focus-timer-bar'),
    ).not.toBeInTheDocument();
  });

  it('renders 2px Signal Amber bottom hairline while running, preserving 400x46 pill with no timer text', () => {
    const runningState: FocusTimerState = {
      enabled: true,
      status: 'running',
      presetMinutes: 25,
      durationMs: 25 * 60_000,
      remainingMs: 25 * 60_000 * 0.6,
      endsAtMs: 1_000_000,
    };

    const { container } = render(
      <MiniPill {...baseProps} focusTimer={runningState} />,
    );

    const shell = container.querySelector('.hud-shell');
    expect(shell).toHaveClass('relative', 'h-[46px]', 'w-[400px]');

    const bar = screen.getByTestId('mini-pill-focus-timer-bar');
    expect(bar).toHaveAttribute('role', 'progressbar');
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '100');
    expect(bar).toHaveAttribute('aria-valuenow', '40');
    expect(bar).toHaveClass(
      'pointer-events-none',
      'absolute',
      'inset-x-0',
      'bottom-0',
      'h-[2px]',
    );

    const fill = screen.getByTestId('mini-pill-focus-timer-fill');
    expect(fill).toHaveClass('bg-[#F59E0B]');
    expect(fill).not.toHaveClass('opacity-45');
    expect(fill).toHaveStyle({ transform: 'scaleX(0.4)' });
    expect(screen.queryByText(/\d{2}:\d{2}/)).not.toBeInTheDocument();
  });

  it('dims hairline when paused and coexists cleanly with Ghost Mode', () => {
    const pausedState: FocusTimerState = {
      enabled: true,
      status: 'paused',
      presetMinutes: 15,
      durationMs: 15 * 60_000,
      remainingMs: 15 * 60_000 * 0.5,
      endsAtMs: null,
    };

    render(
      <MiniPill
        {...baseProps}
        ghostMode={true}
        hotkeyGhost={DEFAULT_HOTKEYS.GHOST}
        focusTimer={pausedState}
      />,
    );

    expect(screen.getByRole('status')).toHaveTextContent(
      `GHOST · ${DEFAULT_HOTKEYS.GHOST}`,
    );
    const fill = screen.getByTestId('mini-pill-focus-timer-fill');
    expect(fill).toHaveClass('opacity-45');
  });
});

describe('FocusTimerBar', () => {
  it('renders presets, readout, Start/Pause/Reset states, and Done badge', () => {
    const idleHook = makeFocusTimerHookValue(
      createInitialFocusTimerState({ enabled: true, presetMinutes: 25 }),
    );
    const { rerender } = render(<FocusTimerBar focusTimer={idleHook} />);

    expect(screen.getByText('25:00')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '15m' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
    expect(screen.getByRole('button', { name: '25m' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    expect(screen.getByRole('button', { name: '50m' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
    expect(screen.getByRole('button', { name: 'Start' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Reset' })).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: '15m' }));
    expect(idleHook.selectPreset).toHaveBeenCalledWith(15);

    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(idleHook.start).toHaveBeenCalledTimes(1);

    const runningHook = makeFocusTimerHookValue(
      startFocusTimer(
        createInitialFocusTimerState({ enabled: true, presetMinutes: 15 }),
        0,
      ),
    );
    rerender(<FocusTimerBar focusTimer={runningHook} />);
    expect(screen.getByRole('button', { name: 'Pause' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Reset' })).toBeEnabled();

    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(runningHook.pause).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }));
    expect(runningHook.reset).toHaveBeenCalledTimes(1);

    const completedHook = makeFocusTimerHookValue({
      ...createInitialFocusTimerState({ enabled: true, presetMinutes: 15 }),
      status: 'completed',
      remainingMs: 0,
    });
    rerender(<FocusTimerBar focusTimer={completedHook} />);
    expect(screen.getByText('00:00')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Done');
  });
});

describe('SettingsPopover Focus Timer toggle', () => {
  it('renders Enable Focus Timer switch in General & Hotkeys and calls handler', () => {
    const onToggleFocusTimerEnabled = vi.fn();
    render(
      <SettingsPopover
        open={true}
        ghostMode={false}
        autostartEnabled={false}
        showInTaskbar={true}
        focusTimerEnabled={false}
        hotkeys={{
          hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
          hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
          hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
        }}
        obsidianVaultDir={null}
        obsidianSyncStatus={null}
        onToggleGhostMode={vi.fn()}
        onToggleAutostart={vi.fn()}
        onToggleShowInTaskbar={vi.fn()}
        onToggleFocusTimerEnabled={onToggleFocusTimerEnabled}
        onQuitApp={vi.fn()}
        onUpdateHotkeys={vi.fn().mockResolvedValue({ ok: true, warnings: [] })}
        onLoadObsidianStatus={vi.fn().mockResolvedValue(null)}
        onSetObsidianVault={vi.fn().mockResolvedValue(null)}
        onTriggerObsidianSync={vi.fn().mockResolvedValue(null)}
        onExportJson={vi.fn().mockResolvedValue(null)}
        onImportJson={vi.fn().mockResolvedValue(null)}
        onExportMarkdown={vi.fn().mockResolvedValue(null)}
        onImportMarkdown={vi.fn().mockResolvedValue(null)}
        onClose={vi.fn()}
      />,
    );

    const toggle = screen.getByRole('switch', { name: 'Enable Focus Timer' });
    expect(toggle).toHaveAttribute('aria-checked', 'false');
    fireEvent.click(toggle);
    expect(onToggleFocusTimerEnabled).toHaveBeenCalledTimes(1);
  });
});

describe('App focus timer integration', () => {
  const initialStoreState = useHudStore.getState();

  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2027-01-02T00:00:00.000Z'));
    window.localStorage.clear();
    useHudStore.setState((state) => ({
      bootstrap: async () => {},
      switcherOpen: false,
      settingsOpen: false,
      opacityOpen: false,
      selectedTaskId: null,
      settings: { ...state.settings, hudMode: 'expanded' },
      setHudMode: async (hudMode) => {
        useHudStore.setState((prev) => ({
          settingsOpen: false,
          opacityOpen: false,
          settings: { ...prev.settings, hudMode },
        }));
      },
    }));
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.restoreAllMocks();
    window.localStorage.clear();
    useHudStore.setState({
      bootstrap: initialStoreState.bootstrap,
      setHudMode: initialStoreState.setHudMode,
      switcherOpen: initialStoreState.switcherOpen,
      settingsOpen: initialStoreState.settingsOpen,
      opacityOpen: initialStoreState.opacityOpen,
      selectedTaskId: initialStoreState.selectedTaskId,
      settings: initialStoreState.settings,
    });
  });

  it('opts in via Settings, starts 15m timer, shows ticking MiniPill hairline, and resets on opt-out', () => {
    const setIntervalSpy = vi.spyOn(window, 'setInterval');
    const clearIntervalSpy = vi.spyOn(window, 'clearInterval');

    const { unmount } = render(<App />);

    // Strictly off by default.
    expect(
      screen.queryByRole('region', { name: 'Focus Timer' }),
    ).not.toBeInTheDocument();

    // Open Settings and opt in.
    fireEvent.click(
      screen.getByRole('button', {
        name: 'Settings (Hotkeys, Backup & Obsidian)',
      }),
    );
    fireEvent.click(screen.getByRole('switch', { name: 'Enable Focus Timer' }));
    expect(
      screen.getByRole('region', { name: 'Focus Timer' }),
    ).toBeInTheDocument();

    // Close Settings before interacting with FocusTimerBar.
    fireEvent.click(
      screen.getByRole('button', {
        name: 'Settings (Hotkeys, Backup & Obsidian)',
      }),
    );
    expect(
      screen.queryByRole('dialog', { name: 'TaskHUD Settings' }),
    ).not.toBeInTheDocument();

    // Select 15m and start.
    fireEvent.click(screen.getByRole('button', { name: '15m' }));
    expect(screen.getByText('15:00')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(setIntervalSpy).toHaveBeenCalledTimes(1);
    const activeIntervalId = setIntervalSpy.mock.results[0]?.value;

    // Collapse to MiniPill and verify hairline ticks forward.
    fireEvent.click(screen.getByRole('button', { name: 'Collapse to Mini Pill' }));
    expect(screen.getByTestId('mini-pill-focus-timer-bar')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(90_000);
    });
    expect(screen.getByTestId('mini-pill-focus-timer-bar')).toHaveAttribute(
      'aria-valuenow',
      '10',
    );

    // Expand again and confirm time progressed.
    fireEvent.click(screen.getByRole('button', { name: 'Expand HUD' }));
    expect(screen.getByText('13:30')).toBeInTheDocument();

    // Timer continues uninterrupted while QuickSwitcherModal opens and closes (Q15).
    act(() => {
      useHudStore.getState().openSwitcher();
    });
    act(() => {
      vi.advanceTimersByTime(30_000);
    });
    act(() => {
      useHudStore.setState({ switcherOpen: false });
    });
    expect(screen.getByText('13:00')).toBeInTheDocument();

    // Opt out and confirm interval cleanup & reset to idle.
    fireEvent.click(
      screen.getByRole('button', {
        name: 'Settings (Hotkeys, Backup & Obsidian)',
      }),
    );
    fireEvent.click(screen.getByRole('switch', { name: 'Enable Focus Timer' }));
    expect(
      screen.queryByRole('region', { name: 'Focus Timer' }),
    ).not.toBeInTheDocument();
    expect(clearIntervalSpy).toHaveBeenCalledWith(activeIntervalId);

    // Advance time while opted out, then re-enable: timer stayed idle at 15:00 with no new interval.
    act(() => {
      vi.advanceTimersByTime(60_000);
    });
    fireEvent.click(screen.getByRole('switch', { name: 'Enable Focus Timer' }));
    expect(screen.getByText('15:00')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Start' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Reset' })).toBeDisabled();
    expect(setIntervalSpy).toHaveBeenCalledTimes(1);

    // Restart and verify unmount clears the active interval cleanly.
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(setIntervalSpy).toHaveBeenCalledTimes(2);
    const restartedIntervalId = setIntervalSpy.mock.results[1]?.value;
    unmount();
    expect(clearIntervalSpy).toHaveBeenCalledWith(restartedIntervalId);
  });
});
