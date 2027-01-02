//! Frozen Rust IPC DTOs (1-to-1 camelCase match with `src/types/hud.ts`).
//!
//! Spec reference: `docs/02-technical-spec.md` §4.
//!
//! Note for Tauri v2 command handlers:
//! `src/lib/ipc.ts` invokes commands with flat camelCase argument objects
//! (e.g. `invoke('project_update_context', { id, contextNote })`), which Tauri v2
//! automatically maps to snake_case command parameters (`id: String, context_note: String`).

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const HUD_WINDOW_LABEL: &str = "hud";
pub const HUD_WIDTH: f64 = 400.0;
pub const HUD_PILL_HEIGHT: f64 = 46.0;
pub const HUD_EXPANDED_MIN_HEIGHT: f64 = 260.0;
pub const HUD_EXPANDED_MAX_HEIGHT: f64 = 580.0;
pub const HUD_EXPANDED_DEFAULT_HEIGHT: f64 = 480.0;

pub const HUD_OPACITY_MIN: f64 = 0.40;
pub const HUD_OPACITY_MAX: f64 = 1.00;
pub const HUD_OPACITY_DEFAULT: f64 = 0.92;

pub const TASK_DESCRIPTION_MAX_CHARS: usize = 4000;
pub const WORKSPACE_PATH_MAX_CHARS: usize = 1024;
pub const ACTIVITY_EVENT_TYPE_MAX_CHARS: usize = 64;
pub const ACTIVITY_SOURCE_MAX_CHARS: usize = 64;
pub const ACTIVITY_SUMMARY_MAX_CHARS: usize = 500;

pub const DEFAULT_HOTKEY_TOGGLE: &str = "Ctrl+Alt+H";
pub const DEFAULT_HOTKEY_SWITCHER: &str = "Ctrl+Alt+Space";
pub const DEFAULT_HOTKEY_GHOST: &str = "Ctrl+Alt+G";

pub const EVENT_MODE_CHANGED: &str = "hud://mode-changed";
pub const EVENT_OPEN_SWITCHER: &str = "hud://open-switcher";
pub const EVENT_SHORTCUT_WARNING: &str = "hud://shortcut-warning";
pub const EVENT_ALWAYS_ON_TOP_CHANGED: &str = "hud://always-on-top-changed";
pub const EVENT_GHOST_MODE_CHANGED: &str = "hud://ghost-mode-changed";
pub const EVENT_HOTKEYS_UPDATED: &str = "hud://hotkeys-updated";
pub const EVENT_DATA_CHANGED: &str = "hud://data-changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectStatus {
    Active,
    Paused,
    Done,
}

impl ProjectStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Done => "done",
        }
    }
}

impl FromStr for ProjectStatus {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            "done" => Ok(Self::Done),
            other => Err(AppError::ValidationError(format!(
                "Invalid project status: '{other}'"
            ))),
        }
    }
}

impl TryFrom<&str> for ProjectStatus {
    type Error = AppError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HudMode {
    Pill,
    Expanded,
}

impl HudMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pill => "pill",
            Self::Expanded => "expanded",
        }
    }
}

impl FromStr for HudMode {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "pill" => Ok(Self::Pill),
            "expanded" => Ok(Self::Expanded),
            other => Err(AppError::ValidationError(format!(
                "Invalid HUD mode: '{other}'"
            ))),
        }
    }
}

impl TryFrom<&str> for HudMode {
    type Error = AppError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDto {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub parent_task_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub is_done: bool,
    pub is_pinned_next: bool,
    pub sort_order: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummaryDto {
    pub id: String,
    pub name: String,
    pub color: String,
    pub status: ProjectStatus,
    pub context_note: String,
    #[serde(default)]
    pub workspace_path: Option<String>,
    pub sort_order: i64,
    pub open_task_count: i64,
    pub done_task_count: i64,
    pub next_action: Option<TaskDto>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetailDto {
    pub project: ProjectSummaryDto,
    pub tasks: Vec<TaskDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetailUpdateDto {
    pub project: ProjectSummaryDto,
    pub tasks: Vec<TaskDto>,
    pub previous_was_pinned: bool,
    #[serde(default)]
    pub auto_completed_parent_id: Option<String>,
    #[serde(default)]
    pub parent_previous_was_pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityLogDto {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    pub event_type: String,
    pub source: String,
    pub summary: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDeleteResultDto {
    pub next_active_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowPositionDto {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeysDto {
    pub hotkey_toggle: String,
    pub hotkey_switcher: String,
    pub hotkey_ghost: String,
}

pub const BACKUP_SCHEMA_VERSION_V1: u32 = 1;
pub const BACKUP_SCHEMA_VERSION: u32 = 2;

fn default_show_in_taskbar() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HudSettingsDto {
    pub active_project_id: Option<String>,
    pub hud_mode: HudMode,
    pub opacity: f64,
    pub always_on_top: bool,
    pub window_x: Option<f64>,
    pub window_y: Option<f64>,
    pub hotkey_toggle: String,
    pub hotkey_switcher: String,
    pub hotkey_ghost: String,
    pub ghost_mode: bool,
    pub autostart_enabled: bool,
    #[serde(default)]
    pub obsidian_vault_dir: Option<String>,
    #[serde(default = "default_show_in_taskbar")]
    pub show_in_taskbar: bool,
}

impl Default for HudSettingsDto {
    fn default() -> Self {
        Self {
            active_project_id: None,
            hud_mode: HudMode::Expanded,
            opacity: HUD_OPACITY_DEFAULT,
            always_on_top: true,
            window_x: None,
            window_y: None,
            hotkey_toggle: DEFAULT_HOTKEY_TOGGLE.to_string(),
            hotkey_switcher: DEFAULT_HOTKEY_SWITCHER.to_string(),
            hotkey_ghost: DEFAULT_HOTKEY_GHOST.to_string(),
            ghost_mode: false,
            autostart_enabled: false,
            obsidian_vault_dir: None,
            show_in_taskbar: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HudBootstrapDto {
    pub settings: HudSettingsDto,
    pub projects: Vec<ProjectSummaryDto>,
    pub active_tasks: Vec<TaskDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedProjectDto {
    pub project: ProjectSummaryDto,
    pub tasks: Vec<TaskDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSnapshotDto {
    pub schema_version: u32,
    pub exported_at: i64,
    pub settings: HudSettingsDto,
    pub projects: Vec<ExportedProjectDto>,
    #[serde(default)]
    pub activity_logs: Vec<ActivityLogDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReportDto {
    pub projects_count: usize,
    pub tasks_count: usize,
    pub files_written: usize,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianSyncStatusDto {
    pub enabled: bool,
    pub vault_dir: Option<String>,
    pub last_synced_at: Option<i64>,
    pub synced_files: usize,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_status_from_str_and_try_from_valid() {
        let cases = [
            ("active", ProjectStatus::Active),
            ("paused", ProjectStatus::Paused),
            ("done", ProjectStatus::Done),
        ];

        for (raw, expected) in cases {
            assert_eq!(raw.parse::<ProjectStatus>().unwrap(), expected);
            assert_eq!(ProjectStatus::try_from(raw).unwrap(), expected);
            assert_eq!(
                expected.as_str().parse::<ProjectStatus>().unwrap(),
                expected
            );
        }
    }

    #[test]
    fn project_status_from_str_and_try_from_invalid() {
        for invalid in ["", "ACTIVE", "archived"] {
            let expected_msg = format!("Invalid project status: '{invalid}'");

            match invalid.parse::<ProjectStatus>() {
                Err(AppError::ValidationError(msg)) => assert_eq!(msg, expected_msg),
                other => panic!("expected ValidationError for '{invalid}', got {other:?}"),
            }

            match ProjectStatus::try_from(invalid) {
                Err(AppError::ValidationError(msg)) => assert_eq!(msg, expected_msg),
                other => panic!("expected ValidationError for '{invalid}', got {other:?}"),
            }
        }
    }

    #[test]
    fn hud_mode_from_str_and_try_from_valid() {
        let cases = [("pill", HudMode::Pill), ("expanded", HudMode::Expanded)];

        for (raw, expected) in cases {
            assert_eq!(raw.parse::<HudMode>().unwrap(), expected);
            assert_eq!(HudMode::try_from(raw).unwrap(), expected);
            assert_eq!(expected.as_str().parse::<HudMode>().unwrap(), expected);
        }
    }

    #[test]
    fn hud_mode_from_str_and_try_from_invalid() {
        for invalid in ["", "PILL", "minimized"] {
            let expected_msg = format!("Invalid HUD mode: '{invalid}'");

            match invalid.parse::<HudMode>() {
                Err(AppError::ValidationError(msg)) => assert_eq!(msg, expected_msg),
                other => panic!("expected ValidationError for '{invalid}', got {other:?}"),
            }

            match HudMode::try_from(invalid) {
                Err(AppError::ValidationError(msg)) => assert_eq!(msg, expected_msg),
                other => panic!("expected ValidationError for '{invalid}', got {other:?}"),
            }
        }
    }

    #[test]
    fn obsidian_sync_status_dto_defaults_missing_last_error_and_serializes_camel_case() {
        let legacy_json = r#"{"enabled":true,"vaultDir":"D:\\Vault","lastSyncedAt":1700000000000,"syncedFiles":3}"#;
        let parsed: ObsidianSyncStatusDto =
            serde_json::from_str(legacy_json).expect("deserialize legacy ObsidianSyncStatusDto");
        assert!(parsed.enabled);
        assert_eq!(parsed.vault_dir.as_deref(), Some("D:\\Vault"));
        assert_eq!(parsed.last_synced_at, Some(1_700_000_000_000));
        assert_eq!(parsed.synced_files, 3);
        assert_eq!(parsed.last_error, None);

        let with_err = ObsidianSyncStatusDto {
            last_error: Some("Duplicate project id in vault".to_string()),
            ..parsed
        };
        let serialized = serde_json::to_value(&with_err).expect("serialize status with error");
        assert_eq!(serialized["lastError"], "Duplicate project id in vault");
    }
}
