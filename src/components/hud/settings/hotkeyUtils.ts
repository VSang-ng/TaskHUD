import { DEFAULT_HOTKEYS } from '../../../lib/constants';
import type { HotkeyField } from './types';

export const HOTKEY_FIELDS: readonly {
  readonly key: HotkeyField;
  readonly label: string;
  readonly placeholder: string;
}[] = [
  {
    key: 'hotkeyToggle',
    label: 'Show / Hide HUD',
    placeholder: DEFAULT_HOTKEYS.TOGGLE,
  },
  {
    key: 'hotkeySwitcher',
    label: 'Quick Switcher',
    placeholder: DEFAULT_HOTKEYS.SWITCHER,
  },
  {
    key: 'hotkeyGhost',
    label: 'Ghost Mode',
    placeholder: DEFAULT_HOTKEYS.GHOST,
  },
] as const;

const MODIFIER_KEYS: ReadonlySet<string> = new Set([
  'Control',
  'Alt',
  'Shift',
  'Meta',
  'AltGraph',
  'OS',
]);

const CODE_KEY_MAP: Readonly<Record<string, string>> = {
  Space: 'Space',
  Backquote: '`',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Tab: 'Tab',
  Enter: 'Enter',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Insert: 'Insert',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
};

function resolvePrimaryKey(event: KeyboardEvent): string | null {
  if (MODIFIER_KEYS.has(event.key)) {
    return null;
  }

  const mappedCode = CODE_KEY_MAP[event.code];
  if (mappedCode) {
    return mappedCode;
  }

  const letterMatch = /^Key([A-Z])$/.exec(event.code);
  if (letterMatch?.[1]) {
    return letterMatch[1];
  }

  const digitMatch = /^Digit([0-9])$/.exec(event.code);
  if (digitMatch?.[1]) {
    return digitMatch[1];
  }

  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(event.code)) {
    return event.code;
  }

  if (event.key === ' ') {
    return 'Space';
  }

  if (event.key.length === 1) {
    return event.key.toUpperCase();
  }

  return null;
}

export function captureHotkeyCombo(
  event: KeyboardEvent,
):
  | { status: 'ignore' }
  | { status: 'no-modifier' }
  | { status: 'ok'; combo: string } {
  const primary = resolvePrimaryKey(event);
  if (!primary) {
    return { status: 'ignore' };
  }

  const modifiers: string[] = [];
  if (event.ctrlKey) modifiers.push('Ctrl');
  if (event.altKey) modifiers.push('Alt');
  if (event.shiftKey) modifiers.push('Shift');
  if (event.metaKey) modifiers.push('Super');

  if (modifiers.length === 0) {
    return { status: 'no-modifier' };
  }

  return {
    status: 'ok',
    combo: `${modifiers.join('+')}+${primary}`,
  };
}

export function normalizeComboForCompare(combo: string): string {
  return combo
    .split('+')
    .map((part) => part.trim().toLowerCase())
    .filter(Boolean)
    .join('+');
}

export function formatLastSyncedTime(timestampMs: number | null): string | null {
  if (timestampMs === null || !Number.isFinite(timestampMs)) {
    return null;
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  return date.toLocaleTimeString('en-US', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}
