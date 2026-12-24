import { fireEvent, render } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useEscapeLayer } from './useEscapeLayer';

function Layer({ active, onEscape }: { active: boolean; onEscape: () => void }) {
  useEscapeLayer(active, onEscape);
  return null;
}

describe('useEscapeLayer', () => {
  it('dismisses only the most recently opened layer', () => {
    const first = vi.fn();
    const second = vi.fn();
    const tree = (firstActive: boolean, secondActive: boolean) => (
      <>
        <Layer active={firstActive} onEscape={first} />
        <Layer active={secondActive} onEscape={second} />
      </>
    );

    // Opened second-then-first: activation order wins over render order.
    const { rerender } = render(tree(false, true));
    rerender(tree(true, true));

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).not.toHaveBeenCalled();

    rerender(tree(false, true));
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).toHaveBeenCalledTimes(1);
  });

  it('ignores Esc already consumed by an input', () => {
    const onEscape = vi.fn();
    const { getByRole } = render(
      <>
        <Layer active onEscape={onEscape} />
        <input onKeyDown={(e) => e.preventDefault()} />
      </>,
    );
    fireEvent.keyDown(getByRole('textbox'), { key: 'Escape' });
    expect(onEscape).not.toHaveBeenCalled();
  });
});
