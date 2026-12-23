import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach, vi } from 'vitest';

class MockResizeObserver implements ResizeObserver {
  private readonly callback: ResizeObserverCallback;

  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
  }

  observe(_target: Element, _options?: ResizeObserverOptions): void {
    // No-op in jsdom
    void this.callback;
  }

  unobserve(_target: Element): void {
    // No-op in jsdom
  }

  disconnect(): void {
    // No-op in jsdom
  }
}

if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = MockResizeObserver;
}

if (typeof Element !== 'undefined' && !Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = vi.fn();
}

export interface ClipboardMock {
  writeText: ReturnType<typeof vi.fn<(text: string) => Promise<void>>>;
  readText: ReturnType<typeof vi.fn<() => Promise<string>>>;
}

/**
 * Installs a controllable navigator.clipboard mock for tests that verify
 * 1-click copy flows without hitting browser clipboard permissions.
 */
export function mockClipboard(): ClipboardMock {
  const writeText = vi.fn<(text: string) => Promise<void>>().mockResolvedValue(undefined);
  const readText = vi.fn<() => Promise<string>>().mockResolvedValue('');

  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    writable: true,
    value: {
      writeText,
      readText,
    },
  });

  return { writeText, readText };
}

afterEach(() => {
  cleanup();
});
