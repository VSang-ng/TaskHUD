import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ProjectSummaryDto } from '../../types/hud';
import { QuickSwitcherModal } from './QuickSwitcherModal';

function makeProject(
  overrides: Partial<ProjectSummaryDto> = {},
): ProjectSummaryDto {
  return {
    id: 'proj-1',
    name: 'TaskHUD Core',
    color: '#F59E0B',
    status: 'active',
    contextNote: 'src/App.tsx:10',
    sortOrder: 0,
    openTaskCount: 2,
    doneTaskCount: 1,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
    ...overrides,
  };
}

const SAMPLE_PROJECTS: ProjectSummaryDto[] = [
  makeProject({
    id: 'proj-active',
    name: 'Alpha API',
    status: 'active',
    openTaskCount: 3,
  }),
  makeProject({
    id: 'proj-paused',
    name: 'Beta Mobile',
    status: 'paused',
    openTaskCount: 1,
  }),
  makeProject({
    id: 'proj-done',
    name: 'Gamma Archived',
    status: 'done',
    openTaskCount: 0,
  }),
];

describe('QuickSwitcherModal', () => {
  it('filters to active and paused projects while excluding done projects', () => {
    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={vi.fn()}
        onQuickCapture={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(
      screen.getByText('Projects (1 Active · 1 Paused)'),
    ).toBeInTheDocument();
    expect(screen.getByText('Alpha API')).toBeInTheDocument();
    expect(screen.getByText('Beta Mobile')).toBeInTheDocument();
    expect(screen.queryByText('Gamma Archived')).not.toBeInTheDocument();
  });

  it('navigates projects with ArrowDown and selects on Enter', async () => {
    const user = userEvent.setup();
    const onSelectProject = vi.fn();
    const onClose = vi.fn();

    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={onSelectProject}
        onQuickCapture={vi.fn()}
        onClose={onClose}
      />,
    );

    const input = screen.getByRole('textbox', {
      name: 'Switch project or type + task title to quick capture',
    });
    await user.click(input);
    await user.keyboard('{ArrowDown}{Enter}');

    expect(onSelectProject).toHaveBeenCalledTimes(1);
    expect(onSelectProject).toHaveBeenCalledWith('proj-paused');
    expect(onClose).toHaveBeenCalledWith(true);
  });

  it('triggers onQuickCapture("Buy milk") and closes with restoreFocus = true', async () => {
    const user = userEvent.setup();
    const onQuickCapture = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={vi.fn()}
        onQuickCapture={onQuickCapture}
        onClose={onClose}
      />,
    );

    const input = screen.getByRole('textbox', {
      name: 'Switch project or type + task title to quick capture',
    });
    await user.type(input, '+ Buy milk{Enter}');

    await waitFor(() => {
      expect(onQuickCapture).toHaveBeenCalledTimes(1);
      expect(onQuickCapture).toHaveBeenCalledWith('Buy milk');
      expect(onClose).toHaveBeenCalledWith(true);
    });
  });

  it('shows inline error and stays open when onQuickCapture rejects', async () => {
    const user = userEvent.setup();
    const onQuickCapture = vi
      .fn()
      .mockRejectedValue(new Error('SQLite write failed'));
    const onClose = vi.fn();

    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={vi.fn()}
        onQuickCapture={onQuickCapture}
        onClose={onClose}
      />,
    );

    const input = screen.getByRole('textbox', {
      name: 'Switch project or type + task title to quick capture',
    });
    await user.type(input, '+ Buy milk{Enter}');

    expect(
      await screen.findByText('Failed to add task. Please try again.'),
    ).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('closes with restoreFocus = true on Esc', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={vi.fn()}
        onQuickCapture={vi.fn()}
        onClose={onClose}
      />,
    );

    const input = screen.getByRole('textbox', {
      name: 'Switch project or type + task title to quick capture',
    });
    await user.click(input);
    await user.keyboard('{Escape}');

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledWith(true);
  });

  it('keeps Tab focus inside the dialog in both directions', async () => {
    const user = userEvent.setup();
    render(
      <>
        <button type="button">Outside</button>
        <QuickSwitcherModal
          open={true}
          projects={SAMPLE_PROJECTS}
          activeProjectId="proj-active"
          onSelectProject={vi.fn()}
          onQuickCapture={vi.fn()}
          onClose={vi.fn()}
        />
      </>,
    );

    const input = screen.getByRole('textbox');
    const lastOption = screen.getByRole('option', { name: /Beta Mobile/ });
    await user.click(input);
    await user.tab({ shift: true });
    expect(lastOption).toHaveFocus();
    await user.tab();
    expect(input).toHaveFocus();
  });

  it('activates the focused Esc button on Enter instead of selecting a project', async () => {
    const user = userEvent.setup();
    const onSelectProject = vi.fn();
    const onClose = vi.fn();
    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={onSelectProject}
        onQuickCapture={vi.fn()}
        onClose={onClose}
      />,
    );

    await user.click(screen.getByRole('textbox'));
    await user.tab();
    await user.keyboard('{Enter}');
    expect(onSelectProject).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('still handles arrows and Esc after clicking an empty area', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <QuickSwitcherModal
        open={true}
        projects={SAMPLE_PROJECTS}
        activeProjectId="proj-active"
        onSelectProject={vi.fn()}
        onQuickCapture={vi.fn()}
        onClose={onClose}
      />,
    );

    await user.click(screen.getByText('Projects (1 Active · 1 Paused)'));
    await user.keyboard('{ArrowDown}');
    expect(screen.getByRole('option', { name: /Beta Mobile/ })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
