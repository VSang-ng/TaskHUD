import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type {
  ObsidianSyncStatusDto,
  SyncReportDto,
} from '../../../types/hud';
import {
  SettingsPopover,
  type SettingsPopoverProps,
} from '../SettingsPopover';

function createProps(
  overrides: Partial<SettingsPopoverProps> = {},
): SettingsPopoverProps {
  return {
    open: true,
    ghostMode: false,
    autostartEnabled: false,
    showInTaskbar: true,
    focusTimerEnabled: false,
    hotkeys: {
      hotkeyToggle: 'Alt+Space',
      hotkeySwitcher: 'Alt+P',
      hotkeyGhost: 'Alt+G',
    },
    obsidianVaultDir: null,
    obsidianSyncStatus: {
      enabled: false,
      vaultDir: null,
      lastSyncedAt: null,
      syncedFiles: 0,
    },
    error: null,
    onToggleGhostMode: vi.fn(),
    onToggleAutostart: vi.fn(),
    onToggleShowInTaskbar: vi.fn(),
    onToggleFocusTimerEnabled: vi.fn(),
    onQuitApp: vi.fn(),
    onUpdateHotkeys: vi.fn().mockResolvedValue({ ok: true, warnings: [] }),
    onLoadObsidianStatus: vi.fn().mockResolvedValue(null),
    onSetObsidianVault: vi.fn().mockResolvedValue(null),
    onTriggerObsidianSync: vi.fn().mockResolvedValue(null),
    onExportJson: vi.fn().mockResolvedValue(null),
    onImportJson: vi.fn().mockResolvedValue(null),
    onExportMarkdown: vi.fn().mockResolvedValue(null),
    onImportMarkdown: vi.fn().mockResolvedValue(null),
    onClose: vi.fn(),
    ...overrides,
  };
}

describe('SettingsPopover modular tabs', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('preserves unsaved hotkey, vault, and backup form state across tab switches', () => {
    const props = createProps();
    render(<SettingsPopover {...props} />);

    const toggleInput = screen.getByLabelText('Show / Hide HUD');
    fireEvent.change(toggleInput, { target: { value: 'Ctrl+Alt+H' } });
    expect((toggleInput as HTMLInputElement).value).toBe('Ctrl+Alt+H');

    fireEvent.click(screen.getByRole('tab', { name: /Backup & Obsidian/i }));
    expect(props.onLoadObsidianStatus).toHaveBeenCalled();

    const vaultInput = screen.getByLabelText('Obsidian Vault folder path');
    const backupInput = screen.getByLabelText('JSON file or Markdown folder path');
    fireEvent.change(vaultInput, { target: { value: 'D:\\Obsidian\\Draft' } });
    fireEvent.change(backupInput, { target: { value: 'D:\\Backups\\hud.json' } });

    fireEvent.click(screen.getByRole('tab', { name: /General & Hotkeys/i }));
    expect(
      (screen.getByLabelText('Show / Hide HUD') as HTMLInputElement).value,
    ).toBe('Ctrl+Alt+H');

    fireEvent.click(screen.getByRole('tab', { name: /Backup & Obsidian/i }));
    expect(
      (screen.getByLabelText('Obsidian Vault folder path') as HTMLInputElement)
        .value,
    ).toBe('D:\\Obsidian\\Draft');
    expect(
      (
        screen.getByLabelText(
          'JSON file or Markdown folder path',
        ) as HTMLInputElement
      ).value,
    ).toBe('D:\\Backups\\hud.json');
  });

  it('renders and toggles Focus Timer switch on the General tab', () => {
    const onToggleFocusTimerEnabled = vi.fn();
    render(
      <SettingsPopover
        {...createProps({
          focusTimerEnabled: true,
          onToggleFocusTimerEnabled,
        })}
      />,
    );

    const toggle = screen.getByRole('switch', { name: 'Enable Focus Timer' });
    expect(toggle.getAttribute('aria-checked')).toBe('true');

    fireEvent.click(toggle);
    expect(onToggleFocusTimerEnabled).toHaveBeenCalledTimes(1);
  });

  it('records hotkeys, warns on missing modifiers, and cancels recording on Escape without closing popover', () => {
    const onClose = vi.fn();
    render(<SettingsPopover {...createProps({ onClose })} />);

    const [firstRecordButton] = screen.getAllByRole('button', {
      name: 'Record',
    });
    if (!firstRecordButton) {
      throw new Error('Expected Record button');
    }
    fireEvent.click(firstRecordButton);
    expect(
      screen.getByRole('button', { name: 'Press keys...' }),
    ).toBeTruthy();

    // Missing modifier key shows hint and stays recording.
    fireEvent.keyDown(window, { key: 'k', code: 'KeyK' });
    expect(
      screen.getByText(
        'Requires at least 1 modifier key (Ctrl, Alt, or Shift).',
      ),
    ).toBeTruthy();

    // Escape cancels recording before useEscapeLayer closes the popover.
    fireEvent.keyDown(window, { key: 'Escape', code: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Press keys...' })).toBeNull();

    // Start recording again and capture a valid combo.
    const [retryRecordButton] = screen.getAllByRole('button', {
      name: 'Record',
    });
    if (!retryRecordButton) {
      throw new Error('Expected Record button');
    }
    fireEvent.click(retryRecordButton);
    fireEvent.keyDown(window, {
      key: 'K',
      code: 'KeyK',
      ctrlKey: true,
      shiftKey: true,
    });
    expect(
      (screen.getByLabelText('Show / Hide HUD') as HTMLInputElement).value,
    ).toBe('Ctrl+Shift+K');

    // Pressing Escape when not recording closes the popover.
    fireEvent.keyDown(window, { key: 'Escape', code: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('validates duplicate hotkeys and saves valid updates', async () => {
    const onUpdateHotkeys = vi
      .fn()
      .mockResolvedValue({ ok: true, warnings: [] });
    render(<SettingsPopover {...createProps({ onUpdateHotkeys })} />);

    fireEvent.change(screen.getByLabelText('Quick Switcher'), {
      target: { value: 'Alt+Space' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save Hotkeys' }));
    expect(screen.getByRole('alert').textContent).toContain(
      'All 3 hotkeys must be unique.',
    );
    expect(onUpdateHotkeys).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('Quick Switcher'), {
      target: { value: 'Ctrl+Alt+P' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save Hotkeys' }));

    await waitFor(() => {
      expect(onUpdateHotkeys).toHaveBeenCalledWith({
        hotkeyToggle: 'Alt+Space',
        hotkeySwitcher: 'Ctrl+Alt+P',
        hotkeyGhost: 'Alt+G',
      });
      expect(screen.getByText('Hotkeys saved & applied.')).toBeTruthy();
    });
  });

  it('handles Obsidian mirror save, sync, and disable feedback', async () => {
    const enabledStatus: ObsidianSyncStatusDto = {
      enabled: true,
      vaultDir: 'D:\\Obsidian\\TaskHUD',
      lastSyncedAt: 1700000000000,
      syncedFiles: 3,
    };
    const disabledStatus: ObsidianSyncStatusDto = {
      enabled: false,
      vaultDir: null,
      lastSyncedAt: null,
      syncedFiles: 0,
    };

    const onSetObsidianVault = vi
      .fn()
      .mockResolvedValueOnce(enabledStatus)
      .mockResolvedValueOnce(disabledStatus);
    const onTriggerObsidianSync = vi.fn().mockResolvedValue(enabledStatus);

    const { rerender } = render(
      <SettingsPopover
        {...createProps({
          onSetObsidianVault,
          onTriggerObsidianSync,
        })}
      />,
    );

    fireEvent.click(screen.getByRole('tab', { name: /Backup & Obsidian/i }));
    fireEvent.change(screen.getByLabelText('Obsidian Vault folder path'), {
      target: { value: 'D:\\Obsidian\\TaskHUD' },
    });
    fireEvent.click(
      screen.getByRole('button', { name: 'Enable / Save Vault' }),
    );

    await waitFor(() => {
      expect(onSetObsidianVault).toHaveBeenCalledWith('D:\\Obsidian\\TaskHUD');
      expect(screen.getByText('Mirror enabled · 3 files synced.')).toBeTruthy();
    });

    rerender(
      <SettingsPopover
        {...createProps({
          obsidianVaultDir: enabledStatus.vaultDir,
          obsidianSyncStatus: enabledStatus,
          onSetObsidianVault,
          onTriggerObsidianSync,
        })}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Sync Now' }));
    await waitFor(() => {
      expect(onTriggerObsidianSync).toHaveBeenCalledTimes(1);
      expect(screen.getByText('Sync complete · 3 files.')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'Disable Mirror' }));
    await waitFor(() => {
      expect(onSetObsidianVault).toHaveBeenLastCalledWith(null);
      expect(
        screen.getByText('Obsidian 2-Way Mirror disabled.'),
      ).toBeTruthy();
    });
  });

  it('validates manual backup paths, displays report success, and uses error.message fallback', async () => {
    const report: SyncReportDto = {
      path: 'D:\\Backups\\taskhud.json',
      projectsCount: 2,
      tasksCount: 5,
      filesWritten: 1,
    };
    const onExportJson = vi
      .fn()
      .mockResolvedValueOnce(report)
      .mockResolvedValueOnce(null);

    render(
      <SettingsPopover
        {...createProps({
          error: { code: 'DB_ERROR', message: 'Disk is read-only' },
          onExportJson,
        })}
      />,
    );

    fireEvent.click(screen.getByRole('tab', { name: /Backup & Obsidian/i }));

    // Empty path triggers inline validation error.
    fireEvent.click(screen.getByRole('button', { name: 'Export JSON' }));
    expect(screen.getByRole('alert').textContent).toContain(
      'Please enter a JSON file path.',
    );

    // Valid path shows summary + detail path.
    fireEvent.change(
      screen.getByLabelText('JSON file or Markdown folder path'),
      { target: { value: 'D:\\Backups\\taskhud.json' } },
    );
    fireEvent.click(screen.getByRole('button', { name: 'Export JSON' }));

    await waitFor(() => {
      expect(
        screen.getByText('Exported 2 projects, 5 tasks (1 file)'),
      ).toBeTruthy();
      expect(screen.getByText('D:\\Backups\\taskhud.json')).toBeTruthy();
    });

    // Returning null falls back to prop `error.message`.
    fireEvent.click(screen.getByRole('button', { name: 'Export JSON' }));
    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain(
        'Disk is read-only',
      );
    });
  });

  it('surfaces obsidianSyncStatus.lastError as a role="alert" banner when no inline mirrorFeedback is active', async () => {
    const statusWithError: ObsidianSyncStatusDto = {
      enabled: true,
      vaultDir: 'D:\\Obsidian\\TaskHUD',
      lastSyncedAt: 1700000000000,
      syncedFiles: 2,
      lastError: 'Permission denied writing TaskHUD.md',
    };
    const recoveredStatus: ObsidianSyncStatusDto = {
      enabled: true,
      vaultDir: 'D:\\Obsidian\\TaskHUD',
      lastSyncedAt: 1700000005000,
      syncedFiles: 2,
      lastError: null,
    };
    const onTriggerObsidianSync = vi.fn().mockResolvedValue(recoveredStatus);

    const { rerender } = render(
      <SettingsPopover
        {...createProps({
          obsidianVaultDir: statusWithError.vaultDir,
          obsidianSyncStatus: statusWithError,
          onTriggerObsidianSync,
        })}
      />,
    );

    fireEvent.click(screen.getByRole('tab', { name: /Backup & Obsidian/i }));

    expect(screen.getByRole('alert').textContent).toContain(
      'Permission denied writing TaskHUD.md',
    );

    // Triggering manual sync sets inline mirrorFeedback, which takes precedence over background lastError
    fireEvent.click(screen.getByRole('button', { name: 'Sync Now' }));
    await waitFor(() => {
      expect(screen.getByText('Sync complete · 2 files.')).toBeTruthy();
    });
    expect(screen.queryByRole('alert')).toBeNull();

    // Whitespace-only lastError does not render an alert banner
    rerender(
      <SettingsPopover
        {...createProps({
          obsidianVaultDir: statusWithError.vaultDir,
          obsidianSyncStatus: { ...statusWithError, lastError: '   ' },
          onTriggerObsidianSync,
        })}
      />,
    );
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
