import { useEffect, useRef } from 'react';

type EscapeHandlerRef = { current: () => void };

/** Open layers in activation order; only the last (topmost) one receives Esc. */
const layers: EscapeHandlerRef[] = [];

function handleWindowKeyDown(event: KeyboardEvent): void {
  // Inputs that consume Esc themselves (e.g. cancel inline edit) call preventDefault.
  if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) {
    return;
  }
  const top = layers[layers.length - 1];
  if (top) {
    event.preventDefault();
    top.current();
  }
}

/**
 * Registers `onEscape` on a shared stack while `active`, so one Esc press
 * dismisses exactly one layer regardless of which element has focus.
 */
export function useEscapeLayer(active: boolean, onEscape: () => void): void {
  const handlerRef = useRef(onEscape);

  useEffect(() => {
    handlerRef.current = onEscape;
  }, [onEscape]);

  useEffect(() => {
    if (!active) {
      return;
    }
    if (layers.length === 0) {
      window.addEventListener('keydown', handleWindowKeyDown);
    }
    layers.push(handlerRef);
    return () => {
      layers.splice(layers.indexOf(handlerRef), 1);
      if (layers.length === 0) {
        window.removeEventListener('keydown', handleWindowKeyDown);
      }
    };
  }, [active]);
}
