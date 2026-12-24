import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import App from './App';
import { useHudStore } from './stores/useHudStore';

describe('App quick switcher focus', () => {
  beforeEach(() => {
    useHudStore.setState((state) => ({
      bootstrap: async () => {},
      switcherOpen: false,
      settings: { ...state.settings, hudMode: 'pill' },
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
});
