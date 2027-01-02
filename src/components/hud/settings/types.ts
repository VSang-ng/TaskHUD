import type { HotkeysDto } from '../../../types/hud';

export interface HotkeyUpdateResult {
  ok: boolean;
  warnings: string[];
  error?: string;
}

export type SettingsTab = 'general' | 'sync';
export type HotkeyField = keyof HotkeysDto;
export type ManualBackupAction =
  | 'exportJson'
  | 'importJson'
  | 'exportMd'
  | 'importMd';

export type InlineFeedback =
  | {
      readonly kind: 'success';
      readonly message: string;
      readonly detailPath?: string;
    }
  | {
      readonly kind: 'error';
      readonly message?: string;
      readonly fallback: string;
    };
