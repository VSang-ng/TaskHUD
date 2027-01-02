import { useCallback, useEffect, useRef, useState } from 'react';
import { DEFAULT_HOTKEYS } from '../../../lib/constants';
import type {
  HotkeysDto,
  SettingsUpdateHotkeysInput,
} from '../../../types/hud';
import { captureHotkeyCombo, normalizeComboForCompare } from './hotkeyUtils';
import type { HotkeyField, HotkeyUpdateResult } from './types';

export interface UseHotkeysSettingsOptions {
  open: boolean;
  hotkeys: HotkeysDto;
  onUpdateHotkeys: (
    input: SettingsUpdateHotkeysInput,
  ) => Promise<HotkeyUpdateResult>;
}

export function useHotkeysSettings({
  open,
  hotkeys,
  onUpdateHotkeys,
}: UseHotkeysSettingsOptions) {
  const [draft, setDraft] = useState<HotkeysDto>(hotkeys);
  const [recordingField, setRecordingField] = useState<HotkeyField | null>(
    null,
  );
  const [recordHint, setRecordHint] = useState<string | null>(null);
  const [validationError, setValidationError] = useState<string | null>(null);
  const [saveWarnings, setSaveWarnings] = useState<string[]>([]);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [isSaving, setIsSaving] = useState(false);

  const prevOpenRef = useRef(false);

  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    prevOpenRef.current = open;

    if (!open) {
      setRecordingField(null);
      setRecordHint(null);
      return;
    }

    if (justOpened) {
      setDraft(hotkeys);
      setValidationError(null);
      setSaveWarnings([]);
      setSaveMessage(null);
      setRecordHint(null);
    }
  }, [open, hotkeys]);

  useEffect(() => {
    if (open) {
      setDraft(hotkeys);
    }
  }, [open, hotkeys]);

  const cancelRecording = useCallback(() => {
    setRecordingField(null);
    setRecordHint(null);
  }, []);

  useEffect(() => {
    if (!open || recordingField === null) {
      return;
    }

    const handleKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();

      if (
        event.key === 'Escape' &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey &&
        !event.metaKey
      ) {
        setRecordingField(null);
        setRecordHint(null);
        return;
      }

      const captured = captureHotkeyCombo(event);
      if (captured.status === 'ignore') {
        return;
      }
      if (captured.status === 'no-modifier') {
        setRecordHint(
          'Requires at least 1 modifier key (Ctrl, Alt, or Shift).',
        );
        return;
      }

      setDraft((prev) => ({ ...prev, [recordingField]: captured.combo }));
      setRecordingField(null);
      setRecordHint(null);
      setValidationError(null);
      setSaveMessage(null);
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [open, recordingField]);

  const persistHotkeys = useCallback(
    async (next: SettingsUpdateHotkeysInput, successText: string) => {
      const trimmed: SettingsUpdateHotkeysInput = {
        hotkeyToggle: next.hotkeyToggle.trim(),
        hotkeySwitcher: next.hotkeySwitcher.trim(),
        hotkeyGhost: next.hotkeyGhost.trim(),
      };

      if (
        !trimmed.hotkeyToggle ||
        !trimmed.hotkeySwitcher ||
        !trimmed.hotkeyGhost
      ) {
        setValidationError('Please fill in all 3 hotkeys.');
        setSaveWarnings([]);
        setSaveMessage(null);
        return;
      }

      const normalized = new Set([
        normalizeComboForCompare(trimmed.hotkeyToggle),
        normalizeComboForCompare(trimmed.hotkeySwitcher),
        normalizeComboForCompare(trimmed.hotkeyGhost),
      ]);

      if (normalized.size < 3) {
        setValidationError('All 3 hotkeys must be unique.');
        setSaveWarnings([]);
        setSaveMessage(null);
        return;
      }

      setRecordingField(null);
      setRecordHint(null);
      setValidationError(null);
      setSaveWarnings([]);
      setSaveMessage(null);
      setIsSaving(true);

      try {
        const result = await onUpdateHotkeys(trimmed);
        if (!result.ok) {
          setValidationError(result.error ?? 'Failed to save hotkeys.');
          return;
        }

        setDraft(trimmed);
        setSaveWarnings(result.warnings);
        setSaveMessage(result.warnings.length === 0 ? successText : null);
      } finally {
        setIsSaving(false);
      }
    },
    [onUpdateHotkeys],
  );

  const handleFieldChange = useCallback((key: HotkeyField, value: string) => {
    setDraft((prev) => ({ ...prev, [key]: value }));
    setValidationError(null);
    setSaveMessage(null);
  }, []);

  const handleToggleRecord = useCallback((key: HotkeyField) => {
    setValidationError(null);
    setSaveMessage(null);
    setRecordHint(null);
    setRecordingField((prev) => (prev === key ? null : key));
  }, []);

  const handleSave = useCallback(() => {
    void persistHotkeys(draft, 'Hotkeys saved & applied.');
  }, [draft, persistHotkeys]);

  const handleResetDefaults = useCallback(() => {
    const defaults: SettingsUpdateHotkeysInput = {
      hotkeyToggle: DEFAULT_HOTKEYS.TOGGLE,
      hotkeySwitcher: DEFAULT_HOTKEYS.SWITCHER,
      hotkeyGhost: DEFAULT_HOTKEYS.GHOST,
    };
    setDraft(defaults);
    void persistHotkeys(defaults, 'Default hotkeys restored.');
  }, [persistHotkeys]);

  return {
    draft,
    recordingField,
    recordHint,
    validationError,
    saveWarnings,
    saveMessage,
    isSaving,
    cancelRecording,
    handleFieldChange,
    handleToggleRecord,
    handleSave,
    handleResetDefaults,
  };
}
