import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HUD_TIMINGS } from '../../lib/constants';
import { flushAllPendingSaves } from '../../lib/flushRegistry';
import { mockClipboard } from '../../test/setup';
import {
  ContextNoteInput,
  extractContextCopyText,
} from './ContextNoteInput';

describe('extractContextCopyText', () => {
  it('extracts Unix file:line reference from a context note', () => {
    expect(
      extractContextCopyText('src/auth/token.rs:124 — missing test coverage'),
    ).toBe('src/auth/token.rs:124');
  });

  it('extracts Windows file:line reference with backslashes', () => {
    expect(
      extractContextCopyText('Inspect src\\window.rs:42 before resize'),
    ).toBe('src\\window.rs:42');
  });

  it('falls back to trimmed plain prose when no file:line pattern exists', () => {
    expect(extractContextCopyText('  Waiting on design sign-off  ')).toBe(
      'Waiting on design sign-off',
    );
  });

  it('returns an empty string for blank input', () => {
    expect(extractContextCopyText('')).toBe('');
    expect(extractContextCopyText('   \t\n  ')).toBe('');
  });
});

describe('ContextNoteInput', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('debounces typing and triggers onSave after 400ms', async () => {
    vi.useFakeTimers();
    const onSave = vi.fn().mockResolvedValue(undefined);

    render(
      <ContextNoteInput
        projectId="proj-1"
        value=""
        onSave={onSave}
      />,
    );

    const textarea = screen.getByRole('textbox', {
      name: 'Working context note',
    });

    fireEvent.change(textarea, {
      target: { value: 'src/auth/token.rs:124 — verify refresh' },
    });

    expect(onSave).not.toHaveBeenCalled();

    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS - 1);
    });
    expect(onSave).not.toHaveBeenCalled();

    await act(async () => {
      vi.advanceTimersByTime(1);
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(1);
    expect(onSave).toHaveBeenCalledWith(
      'proj-1',
      'src/auth/token.rs:124 — verify refresh',
    );
  });

  it('flushes pending edits immediately on blur without duplicate save after 400ms', async () => {
    vi.useFakeTimers();
    const onSave = vi.fn().mockResolvedValue(undefined);

    render(
      <ContextNoteInput
        projectId="proj-1"
        value="Initial note"
        onSave={onSave}
      />,
    );

    const textarea = screen.getByRole('textbox', {
      name: 'Working context note',
    });

    fireEvent.change(textarea, {
      target: { value: 'src\\window.rs:42 — check ghost toggle' },
    });
    expect(onSave).not.toHaveBeenCalled();

    await act(async () => {
      fireEvent.blur(textarea);
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(1);
    expect(onSave).toHaveBeenCalledWith(
      'proj-1',
      'src\\window.rs:42 — check ghost toggle',
    );

    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
    });
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it('copies extracted path:line on 1-click Copy and displays Copied! feedback', async () => {
    vi.useFakeTimers();
    const clipboard = mockClipboard();
    const onSave = vi.fn();

    render(
      <ContextNoteInput
        projectId="proj-1"
        value="src/auth/token.rs:124 — check expiry edge case"
        onSave={onSave}
      />,
    );

    const copyButton = screen.getByRole('button', {
      name: 'Copy path src/auth/token.rs:124',
    });

    await act(async () => {
      fireEvent.click(copyButton);
      await Promise.resolve();
    });

    expect(clipboard.writeText).toHaveBeenCalledTimes(1);
    expect(clipboard.writeText).toHaveBeenCalledWith('src/auth/token.rs:124');
    expect(screen.getByText('Copied!')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(HUD_TIMINGS.COPY_FEEDBACK_MS);
    });
    expect(screen.queryByText('Copied!')).not.toBeInTheDocument();
  });

  it('disables the Copy button when the context note is empty', () => {
    render(
      <ContextNoteInput
        projectId="proj-1"
        value="   "
        onSave={vi.fn()}
      />,
    );

    const copyButton = screen.getByRole('button', {
      name: 'Copy context note',
    });
    expect(copyButton).toBeDisabled();
  });

  it('shows Save error when onSave returns null, keeps dirty state, and retries cleanly on blur', async () => {
    vi.useFakeTimers();
    const onSave = vi
      .fn()
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce({ id: 'proj-1', contextNote: 'Retry note' });

    render(
      <ContextNoteInput
        projectId="proj-1"
        value="Initial note"
        onSave={onSave}
      />,
    );

    const textarea = screen.getByRole('textbox', {
      name: 'Working context note',
    });

    fireEvent.change(textarea, { target: { value: 'Retry note' } });

    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(1);
    expect(screen.getByText('Save error')).toBeInTheDocument();
    expect(screen.queryByText('Auto-saved')).not.toBeInTheDocument();

    // Blur retries the failed dirty note without requiring a new keystroke
    await act(async () => {
      fireEvent.blur(textarea);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(2);
    expect(onSave).toHaveBeenNthCalledWith(2, 'proj-1', 'Retry note');
    expect(screen.getByText('Auto-saved')).toBeInTheDocument();
    expect(screen.queryByText('Save error')).not.toBeInTheDocument();
  });

  it('shows Save error when onSave returns false or rejects, does not advance lastSavedValue, and retries on next edit', async () => {
    vi.useFakeTimers();
    const onSave = vi
      .fn()
      .mockResolvedValueOnce(false)
      .mockRejectedValueOnce(new Error('SQLite busy'))
      .mockResolvedValueOnce({ id: 'proj-1', contextNote: 'Edited again' });

    render(
      <ContextNoteInput
        projectId="proj-1"
        value="Original"
        onSave={onSave}
      />,
    );

    const textarea = screen.getByRole('textbox', {
      name: 'Working context note',
    });

    // 1. Return false -> Save error
    fireEvent.change(textarea, { target: { value: 'First attempt' } });
    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(1);
    expect(screen.getByText('Save error')).toBeInTheDocument();
    expect(screen.queryByText('Auto-saved')).not.toBeInTheDocument();

    // Re-entering the same failed text after editing elsewhere still treats it as dirty
    // because lastSavedValueRef did not advance to 'First attempt'
    fireEvent.change(textarea, { target: { value: 'Second attempt' } });
    fireEvent.change(textarea, { target: { value: 'First attempt' } });

    // 2. Rejecting promise -> Save error
    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(2);
    expect(onSave).toHaveBeenNthCalledWith(2, 'proj-1', 'First attempt');
    expect(screen.getByText('Save error')).toBeInTheDocument();
    expect(screen.queryByText('Auto-saved')).not.toBeInTheDocument();

    // 3. Subsequent edit retries and succeeds
    fireEvent.change(textarea, { target: { value: 'Edited again' } });
    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledTimes(3);
    expect(onSave).toHaveBeenNthCalledWith(3, 'proj-1', 'Edited again');
    expect(screen.getByText('Auto-saved')).toBeInTheDocument();
  });

  it('flushAllPendingSaves() awaits an in-flight save and flushes any trailing edit before resolving', async () => {
    vi.useFakeTimers();

    let resolveFirstSave!: (value: unknown) => void;
    const firstSavePromise = new Promise((resolve) => {
      resolveFirstSave = resolve;
    });
    let resolveTrailingSave!: (value: unknown) => void;
    const trailingSavePromise = new Promise((resolve) => {
      resolveTrailingSave = resolve;
    });

    const onSave = vi
      .fn()
      .mockReturnValueOnce(firstSavePromise)
      .mockReturnValueOnce(trailingSavePromise);

    render(
      <ContextNoteInput projectId="proj-1" value="" onSave={onSave} />,
    );

    const textarea = screen.getByRole('textbox', {
      name: 'Working context note',
    });

    // Trigger first save so it is in-flight
    fireEvent.change(textarea, { target: { value: 'First in-flight note' } });
    await act(async () => {
      vi.advanceTimersByTime(HUD_TIMINGS.CONTEXT_DEBOUNCE_MS);
      await Promise.resolve();
    });
    expect(onSave).toHaveBeenCalledTimes(1);

    // Queue a trailing dirty edit while the first save is still in flight
    fireEvent.change(textarea, { target: { value: 'Trailing note before quit' } });

    let flushResolved = false;
    const flushPromise = flushAllPendingSaves().then(() => {
      flushResolved = true;
    });

    await act(async () => {
      await Promise.resolve();
    });
    expect(flushResolved).toBe(false);

    // Resolve first in-flight save -> trailing save must now start
    await act(async () => {
      resolveFirstSave({ id: 'proj-1', contextNote: 'First in-flight note' });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(onSave).toHaveBeenCalledTimes(2);
    expect(onSave).toHaveBeenNthCalledWith(
      2,
      'proj-1',
      'Trailing note before quit',
    );
    expect(flushResolved).toBe(false);

    // Resolve trailing save -> flushAllPendingSaves resolves
    await act(async () => {
      resolveTrailingSave({
        id: 'proj-1',
        contextNote: 'Trailing note before quit',
      });
      await flushPromise;
    });

    expect(flushResolved).toBe(true);
    expect(screen.getByText('Auto-saved')).toBeInTheDocument();
  });
});
