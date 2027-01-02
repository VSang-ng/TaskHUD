export interface ProjectColorOption {
  readonly id: string;
  readonly label: string;
  readonly hex: string;
}

/**
 * Curated Obsidian-safe project dot palette (matching docs/ui-prototype.html).
 */
export const PROJECT_COLORS: readonly ProjectColorOption[] = [
  { id: 'amber', label: 'Amber', hex: '#F59E0B' },
  { id: 'emerald', label: 'Emerald', hex: '#10B981' },
  { id: 'sky', label: 'Sky', hex: '#38BDF8' },
  { id: 'violet', label: 'Violet', hex: '#A78BFA' },
  { id: 'rose', label: 'Rose', hex: '#FB7185' },
  { id: 'slate', label: 'Slate', hex: '#64748B' },
] as const;

export const DEFAULT_PROJECT_COLOR = '#F59E0B';

/**
 * Unified 400px HUD geometry across Mini Pill, Expanded Card, and Quick Switcher.
 */
export const HUD_DIMENSIONS = {
  WIDTH: 400,
  PILL_HEIGHT: 46,
  EXPANDED_MIN_HEIGHT: 260,
  EXPANDED_MAX_HEIGHT: 580,
  EXPANDED_DEFAULT_HEIGHT: 480,
} as const;

/**
 * Background-only alpha bounds for --hud-alpha.
 */
export const HUD_OPACITY = {
  MIN: 0.4,
  MAX: 1.0,
  DEFAULT: 0.92,
  STEP: 0.01,
} as const;

/**
 * Interaction and persistence timings (milliseconds).
 */
export const HUD_TIMINGS = {
  UNDO_DURATION_MS: 4000,
  CONTEXT_DEBOUNCE_MS: 400,
  WINDOW_MOVE_DEBOUNCE_MS: 300,
  COPY_FEEDBACK_MS: 1600,
} as const;

/**
 * Schema validation limits matching SQLite CHECK constraints in 02-technical-spec.md §2.1.
 */
export const HUD_LIMITS = {
  PROJECT_NAME_MAX: 80,
  TASK_TITLE_MAX: 240,
  TASK_DESCRIPTION_MAX: 4000,
  CONTEXT_NOTE_MAX: 500,
  WORKSPACE_PATH_MAX: 1024,
  ACTIVITY_SUMMARY_MAX: 500,
} as const;

/**
 * Default global hotkeys (matching Rust defaults in src-tauri/src/shortcuts.rs).
 */
export const DEFAULT_HOTKEYS = {
  TOGGLE: 'Ctrl+Alt+H',
  SWITCHER: 'Ctrl+Alt+Space',
  GHOST: 'Ctrl+Alt+G',
} as const;

/**
 * One-way Tauri event names emitted from Rust (Tray / Global Hotkeys) to Frontend.
 */
export const HUD_EVENTS = {
  MODE_CHANGED: 'hud://mode-changed',
  OPEN_SWITCHER: 'hud://open-switcher',
  SHORTCUT_WARNING: 'hud://shortcut-warning',
  ALWAYS_ON_TOP_CHANGED: 'hud://always-on-top-changed',
  GHOST_MODE_CHANGED: 'hud://ghost-mode-changed',
  HOTKEYS_UPDATED: 'hud://hotkeys-updated',
  DATA_CHANGED: 'hud://data-changed',
  FLUSH_BEFORE_QUIT: 'hud://flush-before-quit',
} as const;
