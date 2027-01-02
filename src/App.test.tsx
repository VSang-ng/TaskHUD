import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { ipc } from './lib/ipc';
import { useHudStore } from './stores/useHudStore';
import type { ProjectSummaryDto, TaskDto } from './types/hud';

const MOCK_PROJECTS: ProjectSummaryDto[] = [
  {
    id: 'p-active',
    name: 'Alpha API',
    color: '#F59E0B',
    status: 'active',
    contextNote: '',
    sortOrder: 0,
    openTaskCount: 1,
    doneTaskCount: 0,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
  },
  {
    id: 'p-paused',
    name: 'Beta Mobile',
    color: '#38BDF8',
    status: 'paused',
    contextNote: '',
    sortOrder: 100,
    openTaskCount: 0,
    doneTaskCount: 0,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
  },
];

describe('App quick switcher focus', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    useHudStore.setState((state) => ({
      bootstrap: async () => {},
      switcherOpen: false,
      projects: [],
      activeTasks: [],
      settings: {
        ...state.settings,
        hudMode: 'pill',
        activeProjectId: null,
      },
    }));
  });

  it('returns focus to the trigger when the switcher was opened by click', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByTitle('Open Quick Switcher'));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByTitle('Open Quick Switcher')).toHaveFocus();
  });

  it('does not grab focus when the switcher was opened by the global hotkey', async () => {
    const user = userEvent.setup();
    render(<App />);
    act(() => useHudStore.getState().openSwitcher());
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(document.body).toHaveFocus();
  });

  it('routes + @beta !Fix auth through App & useHudStore without switching activeProjectId', async () => {
    useHudStore.setState((state) => ({
      projects: MOCK_PROJECTS,
      activeTasks: [],
      settings: {
        ...state.settings,
        hudMode: 'pill',
        activeProjectId: 'p-active',
      },
    }));

    const created: TaskDto = {
      id: 't-new',
      projectId: 'p-paused',
      title: 'Fix auth',
      description: '',
      isDone: false,
      isPinnedNext: false,
      sortOrder: 100,
      createdAt: 1_700_000_001_000,
      updatedAt: 1_700_000_001_000,
      completedAt: null,
    };
    const pinned: TaskDto = { ...created, isPinnedNext: true };

    const createSpy = vi.spyOn(ipc, 'taskCreate').mockResolvedValue(created);
    const pinSpy = vi.spyOn(ipc, 'taskPinAsNext').mockResolvedValue([pinned]);

    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByTitle(/Quick Switcher/i));
    const input = screen.getByRole('textbox', {
      name: 'Switch project or type + task title to quick capture',
    });
    await user.type(input, '+ @beta !Fix auth{Enter}');

    await waitFor(() => {
      expect(createSpy).toHaveBeenCalledWith({
        projectId: 'p-paused',
        title: 'Fix auth',
        description: undefined,
      });
      expect(pinSpy).toHaveBeenCalledWith({ id: 't-new' });
    });

    const state = useHudStore.getState();
    expect(state.settings.activeProjectId).toBe('p-active');
    expect(state.activeTasks).toHaveLength(0);
    const beta = state.projects.find((p) => p.id === 'p-paused');
    expect(beta?.openTaskCount).toBe(1);
    expect(beta?.nextAction?.id).toBe('t-new');
    expect(beta?.nextAction?.isPinnedNext).toBe(true);
  });
});
