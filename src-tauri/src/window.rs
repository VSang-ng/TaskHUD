//! Window manager, mixed-DPI physical-coordinate clamping against `Monitor::work_area()`,
//! roll-up resize, and Win32 focus preservation.
//!
//! Spec reference: `docs/01-mvp-spec.md` §4 (Flow 1, Flow 4, Flow 5) and `docs/02-technical-spec.md` §5.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, Monitor, PhysicalPosition, Position, Size,
    WebviewWindow, WindowEvent,
};

use crate::db::settings_repo;
use crate::error::{AppError, AppResult, TauriResultExt};
use crate::models::dto::{
    HudMode, HudSettingsDto, WindowPositionDto, EVENT_GHOST_MODE_CHANGED, EVENT_OPEN_SWITCHER,
    HUD_EXPANDED_DEFAULT_HEIGHT, HUD_EXPANDED_MAX_HEIGHT, HUD_EXPANDED_MIN_HEIGHT, HUD_PILL_HEIGHT,
    HUD_WIDTH, HUD_WINDOW_LABEL,
};
use crate::state::AppState;

/// App setting key recording the coordinate space of persisted `window_x`/`window_y`.
pub const KEY_WINDOW_POS_SPACE: &str = "window_pos_space";
/// Coordinate space marker indicating persisted coordinates are in OS physical pixels.
pub const WINDOW_POS_SPACE_PHYSICAL: &str = "physical";

/// Minimum required logical overlap (width x height, scaled per monitor DPI) with at least one
/// connected monitor's `work_area` before the window is considered off-screen and recovered.
const MIN_INTERSECT_WIDTH: f64 = 120.0;
const MIN_INTERSECT_HEIGHT: f64 = 40.0;

/// Default top-right margin inside the primary monitor's `work_area` (logical px, scaled by DPI).
const DEFAULT_RIGHT_MARGIN: f64 = 24.0;
const DEFAULT_TOP_MARGIN: f64 = 48.0;

/// Debounce interval before persisting `WindowEvent::Moved` coordinates to SQLite.
const WINDOW_MOVE_DEBOUNCE_MS: u64 = 300;

/// Fallback display bounds (physical px at 1.0x scale) if the OS reports zero monitors.
const FALLBACK_MONITOR_WIDTH: f64 = 1920.0;
const FALLBACK_MONITOR_HEIGHT: f64 = 1080.0;

/// Win32 reports coordinates near (-32000, -32000) when a window is minimized; ignore those.
const WINDOWS_MINIMIZED_SENTINEL: i32 = -30_000;

/// Pure physical-pixel work-area rectangle representing a connected display for
/// unit-testable, mixed-DPI-safe clamping (`Monitor::work_area()` + `scale_factor()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalMonitorRect {
    pub work_x: f64,
    pub work_y: f64,
    pub work_w: f64,
    pub work_h: f64,
    pub scale: f64,
}

fn safe_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

fn monitor_to_physical(monitor: &Monitor) -> PhysicalMonitorRect {
    let scale = safe_scale(monitor.scale_factor());
    let work = monitor.work_area();
    PhysicalMonitorRect {
        work_x: f64::from(work.position.x),
        work_y: f64::from(work.position.y),
        work_w: f64::from(work.size.width),
        work_h: f64::from(work.size.height),
        scale,
    }
}

fn physical_footprint(width: f64, height: f64, scale: f64) -> (f64, f64) {
    let s = safe_scale(scale);
    ((width * s).round(), (height * s).round())
}

/// Clamps an expanded card height strictly into `[260.0, 580.0]`, falling back to `480.0` for non-finite values.
pub fn clamp_expanded_height(height: f64) -> f64 {
    if !height.is_finite() {
        return HUD_EXPANDED_DEFAULT_HEIGHT;
    }
    height.clamp(HUD_EXPANDED_MIN_HEIGHT, HUD_EXPANDED_MAX_HEIGHT)
}

/// Clamps dynamic window height according to the active HUD mode:
/// - `HudMode::Pill`: `[46.0, 580.0]` (supports Pill + UndoToast ~90px and in-place QuickSwitcher ~340px).
/// - `HudMode::Expanded`: `[260.0, 580.0]`.
pub fn clamp_height_for_mode(mode: HudMode, height: f64) -> f64 {
    match mode {
        HudMode::Pill => {
            if !height.is_finite() {
                HUD_PILL_HEIGHT
            } else {
                height.clamp(HUD_PILL_HEIGHT, HUD_EXPANDED_MAX_HEIGHT)
            }
        }
        HudMode::Expanded => clamp_expanded_height(height),
    }
}

/// Computes the default top-right physical position inside the given monitor's `work_area`
/// (`work_right - w_phys - round(24 * scale)`, `work_top + round(48 * scale)`).
pub fn default_position_for_monitor(
    primary: PhysicalMonitorRect,
    width: f64,
    height: f64,
) -> WindowPositionDto {
    let scale = safe_scale(primary.scale);
    let (w_phys, _) = physical_footprint(width, height, scale);
    let right_margin = (DEFAULT_RIGHT_MARGIN * scale).round();
    let top_margin = (DEFAULT_TOP_MARGIN * scale).round();

    let raw_x = primary.work_x + primary.work_w - w_phys - right_margin;
    let raw_y = primary.work_y + top_margin;
    clamp_into_monitor(raw_x, raw_y, width, height, primary)
}

fn clamp_into_monitor(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    monitor: PhysicalMonitorRect,
) -> WindowPositionDto {
    let (w_phys, h_phys) = physical_footprint(width, height, monitor.scale);
    let max_x = (monitor.work_x + monitor.work_w - w_phys).max(monitor.work_x);
    let max_y = (monitor.work_y + monitor.work_h - h_phys).max(monitor.work_y);

    let safe_x = if x.is_finite() {
        x.clamp(monitor.work_x, max_x)
    } else {
        monitor.work_x
    };
    let safe_y = if y.is_finite() {
        y.clamp(monitor.work_y, max_y)
    } else {
        monitor.work_y
    };

    WindowPositionDto {
        x: safe_x.round(),
        y: safe_y.round(),
    }
}

fn intersection_size(
    x: f64,
    y: f64,
    w_phys: f64,
    h_phys: f64,
    monitor: PhysicalMonitorRect,
) -> (f64, f64) {
    let left = x.max(monitor.work_x);
    let right = (x + w_phys).min(monitor.work_x + monitor.work_w);
    let top = y.max(monitor.work_y);
    let bottom = (y + h_phys).min(monitor.work_y + monitor.work_h);
    ((right - left).max(0.0), (bottom - top).max(0.0))
}

fn best_matching_monitor(
    pos: WindowPositionDto,
    width: f64,
    height: f64,
    monitors: &[PhysicalMonitorRect],
) -> Option<PhysicalMonitorRect> {
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return None;
    }

    let mut best_monitor: Option<(f64, PhysicalMonitorRect)> = None;

    for &monitor in monitors {
        let scale = safe_scale(monitor.scale);
        let (w_phys, h_phys) = physical_footprint(width, height, scale);
        let min_inter_w = (MIN_INTERSECT_WIDTH * scale).round();
        let min_inter_h = (MIN_INTERSECT_HEIGHT * scale).round();
        let (inter_w, inter_h) = intersection_size(pos.x, pos.y, w_phys, h_phys, monitor);

        if inter_w >= min_inter_w && inter_h >= min_inter_h {
            // Normalize area into logical square pixels so mixed-DPI monitors compare fairly.
            let logical_area = (inter_w / scale) * (inter_h / scale);
            match best_monitor {
                Some((best_area, _)) if logical_area <= best_area => {}
                _ => best_monitor = Some((logical_area, monitor)),
            }
        }
    }

    best_monitor.map(|(_, m)| m)
}

/// Pure multi-monitor safe clamping algorithm in OS physical pixels (`02-technical-spec.md` §5.3).
///
/// 1. If `desired` (physical px) intersects at least one monitor's `work_area` by at least
///    `120 × 40` logical px (scaled by that monitor's DPI), select the monitor with the largest
///    logical intersection area and clamp `(x, y)` strictly inside its `work_area`.
/// 2. Otherwise (first launch, non-finite coordinates, or disconnected secondary monitor),
///    reset cleanly to the primary monitor's top-right `work_area` corner.
pub fn compute_safe_position(
    desired: Option<WindowPositionDto>,
    width: f64,
    height: f64,
    monitors: &[PhysicalMonitorRect],
    primary: Option<PhysicalMonitorRect>,
) -> WindowPositionDto {
    let fallback_primary =
        primary
            .or_else(|| monitors.first().copied())
            .unwrap_or(PhysicalMonitorRect {
                work_x: 0.0,
                work_y: 0.0,
                work_w: FALLBACK_MONITOR_WIDTH,
                work_h: FALLBACK_MONITOR_HEIGHT,
                scale: 1.0,
            });

    if let Some(pos) = desired {
        if let Some(target) = best_matching_monitor(pos, width, height, monitors) {
            return clamp_into_monitor(pos.x, pos.y, width, height, target);
        }
    }

    default_position_for_monitor(fallback_primary, width, height)
}

/// Converts legacy logical `(window_x, window_y)` coordinates persisted prior to v1.5 into
/// physical pixels using the primary monitor's scale factor.
///
/// Returns `Some(clamped_physical)` if the converted footprint intersects a connected monitor's
/// `work_area`, or `None` if off-screen / non-finite so the caller falls back safely to primary
/// top-right.
pub fn migrate_legacy_logical_position(
    legacy_pos: Option<WindowPositionDto>,
    width: f64,
    height: f64,
    monitors: &[PhysicalMonitorRect],
    primary: Option<PhysicalMonitorRect>,
) -> Option<WindowPositionDto> {
    let pos = legacy_pos?;
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return None;
    }

    let primary_scale = primary
        .or_else(|| monitors.first().copied())
        .map(|m| safe_scale(m.scale))
        .unwrap_or(1.0);

    let converted = WindowPositionDto {
        x: (pos.x * primary_scale).round(),
        y: (pos.y * primary_scale).round(),
    };

    best_matching_monitor(converted, width, height, monitors)
        .map(|target| clamp_into_monitor(converted.x, converted.y, width, height, target))
}

fn current_physical_position(window: &WebviewWindow) -> AppResult<WindowPositionDto> {
    let phys = window.outer_position().map_tauri_err()?;
    Ok(WindowPositionDto {
        x: f64::from(phys.x),
        y: f64::from(phys.y),
    })
}

fn collect_monitor_rects(
    window: &WebviewWindow,
) -> (Vec<PhysicalMonitorRect>, Option<PhysicalMonitorRect>) {
    let monitors: Vec<PhysicalMonitorRect> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(monitor_to_physical)
        .collect();
    let primary = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| monitor_to_physical(&m));
    (monitors, primary)
}

fn to_physical_position(pos: WindowPositionDto) -> Position {
    Position::Physical(PhysicalPosition::new(
        pos.x.round() as i32,
        pos.y.round() as i32,
    ))
}

/// Applies `Position::Physical` BEFORE `Size::Logical` for Windows Per-Monitor-V2 DPI safety,
/// and re-clamps if `scale_factor()` changed after moving across mixed-DPI monitors.
fn apply_safe_position_and_size(
    window: &WebviewWindow,
    desired: Option<WindowPositionDto>,
    width: f64,
    height: f64,
    always_move: bool,
) -> AppResult<WindowPositionDto> {
    let (monitors, primary) = collect_monitor_rects(window);
    let mut safe = compute_safe_position(desired, width, height, &monitors, primary);

    let scale_before = window.scale_factor().ok().map(safe_scale);
    let needs_move = always_move
        || match desired {
            Some(prev) => (prev.x - safe.x).abs() > 0.5 || (prev.y - safe.y).abs() > 0.5,
            None => true,
        };

    if needs_move {
        window
            .set_position(to_physical_position(safe))
            .map_tauri_err()?;
    }

    window
        .set_size(Size::Logical(LogicalSize::new(width, height)))
        .map_tauri_err()?;

    // If moving to a monitor with a different DPI triggered WM_DPICHANGED, re-clamp with the
    // updated scale factor so the window never drifts or clips outside the destination work_area.
    let scale_after = window.scale_factor().ok().map(safe_scale);
    let dpi_changed = match (scale_before, scale_after) {
        (Some(a), Some(b)) => (a - b).abs() > 0.001,
        _ => false,
    };

    if dpi_changed {
        let (updated_monitors, updated_primary) = collect_monitor_rects(window);
        let reclamped = compute_safe_position(
            Some(safe),
            width,
            height,
            &updated_monitors,
            updated_primary,
        );
        if (reclamped.x - safe.x).abs() > 0.5 || (reclamped.y - safe.y).abs() > 0.5 {
            window
                .set_position(to_physical_position(reclamped))
                .map_tauri_err()?;
            window
                .set_size(Size::Logical(LogicalSize::new(width, height)))
                .map_tauri_err()?;
            safe = reclamped;
        }
    }

    Ok(safe)
}

/// Returns the main `"hud"` `WebviewWindow`, or `AppError::WindowError` if unavailable.
pub fn get_hud_window(app: &AppHandle) -> AppResult<WebviewWindow> {
    app.get_webview_window(HUD_WINDOW_LABEL)
        .ok_or_else(|| AppError::WindowError(format!("Window '{HUD_WINDOW_LABEL}' not found")))
}

/// Applies persisted HUD mode, safe-clamped physical position, logical size, and always-on-top
/// on startup. Performs one-time migration from legacy pre-v1.5 logical coordinates to physical
/// pixels (`window_pos_space = "physical"`).
pub fn init_window_from_settings(app: &AppHandle, settings: &HudSettingsDto) -> AppResult<()> {
    let window = get_hud_window(app)?;

    let expanded_height = app
        .try_state::<AppState>()
        .map(|state| clamp_expanded_height(state.get_last_expanded_height()))
        .unwrap_or(HUD_EXPANDED_DEFAULT_HEIGHT);

    let target_height = match settings.hud_mode {
        HudMode::Pill => HUD_PILL_HEIGHT,
        HudMode::Expanded => expanded_height,
    };

    let raw_desired = match (settings.window_x, settings.window_y) {
        (Some(x), Some(y)) => Some(WindowPositionDto { x, y }),
        _ => None,
    };

    let needs_pos_space_migration = app
        .try_state::<AppState>()
        .and_then(|state| {
            state
                .with_db(|conn| settings_repo::get_value(conn, KEY_WINDOW_POS_SPACE))
                .ok()
        })
        .flatten()
        .as_deref()
        != Some(WINDOW_POS_SPACE_PHYSICAL);

    let desired = if needs_pos_space_migration {
        let (monitors, primary) = collect_monitor_rects(&window);
        migrate_legacy_logical_position(raw_desired, HUD_WIDTH, target_height, &monitors, primary)
    } else {
        raw_desired
    };

    let safe = apply_safe_position_and_size(&window, desired, HUD_WIDTH, target_height, true)?;

    // Persist migrated/recovered physical coordinates and mark space as `"physical"`.
    if needs_pos_space_migration || raw_desired != Some(safe) {
        if let Some(state) = app.try_state::<AppState>() {
            let _ = state.with_db(|conn| {
                settings_repo::save_window_position(conn, safe.x, safe.y)?;
                if needs_pos_space_migration {
                    settings_repo::set_value(
                        conn,
                        KEY_WINDOW_POS_SPACE,
                        WINDOW_POS_SPACE_PHYSICAL,
                    )?;
                }
                Ok(())
            });
        }
    }

    window
        .set_always_on_top(settings.always_on_top)
        .map_tauri_err()?;
    let _ = window.set_skip_taskbar(!settings.show_in_taskbar);

    // Reveal the initially-hidden window only after safe physical positioning and sizing
    // complete so startup never flashes at the wrong monitor/DPI or steals focus.
    show_window_no_activate(&window)?;
    Ok(())
}

/// Switches between Mini Pill (`400 × 46`) and Expanded Card (`400 × clamped_height`)
/// while preserving `400px` logical width and safe-clamping inside the monitor's `work_area`.
pub fn set_mode(app: &AppHandle, mode: HudMode, expanded_height: f64) -> AppResult<HudMode> {
    let window = get_hud_window(app)?;
    let clamped_expanded = clamp_expanded_height(expanded_height);
    let target_height = match mode {
        HudMode::Pill => HUD_PILL_HEIGHT,
        HudMode::Expanded => clamped_expanded,
    };

    let current_pos = current_physical_position(&window).ok();
    let _ = apply_safe_position_and_size(&window, current_pos, HUD_WIDTH, target_height, false)?;

    if let Some(state) = app.try_state::<AppState>() {
        state.set_hud_mode_cache(mode);
    }

    Ok(mode)
}

/// Adjusts the HUD height while locking logical width strictly to `400px`:
/// - In `HudMode::Pill`: clamps to `46..=580` (for Pill + UndoToast / QuickSwitcher) without
///   overwriting `state.last_expanded_height`.
/// - In `HudMode::Expanded` (or fallback): clamps to `260..=580` and updates `state.last_expanded_height`.
pub fn resize_expanded(app: &AppHandle, height: f64) -> AppResult<()> {
    let window = get_hud_window(app)?;

    let clamped_height = if let Some(state) = app.try_state::<AppState>() {
        let mode = state.get_hud_mode_cache();
        let clamped = clamp_height_for_mode(mode, height);
        if mode == HudMode::Expanded {
            state.set_last_expanded_height(clamped);
        }
        clamped
    } else {
        clamp_expanded_height(height)
    };

    let current_pos = current_physical_position(&window).ok();
    let _ = apply_safe_position_and_size(&window, current_pos, HUD_WIDTH, clamped_height, false)?;

    Ok(())
}

/// Sets the native Always-on-Top window flag.
pub fn set_always_on_top(app: &AppHandle, enabled: bool) -> AppResult<bool> {
    let window = get_hud_window(app)?;
    window.set_always_on_top(enabled).map_tauri_err()?;
    Ok(enabled)
}

/// Shows or hides the HUD icon on the Windows Taskbar (`skip_taskbar = !enabled`).
pub fn set_show_in_taskbar(app: &AppHandle, enabled: bool) -> AppResult<bool> {
    let window = get_hud_window(app)?;
    window.set_skip_taskbar(!enabled).map_tauri_err()?;
    Ok(enabled)
}

/// Enables or disables click-through Ghost Mode (`WS_EX_TRANSPARENT` via Tauri v2's
/// `set_ignore_cursor_events`), clears any pending switcher suspension so explicit user
/// intent always wins, updates `AppState`, syncs the System Tray checkmark, and emits
/// `hud://ghost-mode-changed`.
pub fn set_ghost_mode(app: &AppHandle, state: &AppState, enabled: bool) -> AppResult<bool> {
    let window = get_hud_window(app)?;
    window.set_ignore_cursor_events(enabled).map_tauri_err()?;
    state.set_ghost_suspended(false);
    state.set_ghost_mode_flag(enabled);
    crate::tray::sync_ghost_check(state, enabled);
    app.emit(EVENT_GHOST_MODE_CHANGED, enabled)
        .map_tauri_err()?;
    Ok(enabled)
}

/// Flips the current Ghost Mode state.
pub fn toggle_ghost_mode(app: &AppHandle, state: &AppState) -> AppResult<bool> {
    let next = !state.is_ghost_mode();
    set_ghost_mode(app, state, next)
}

/// Saves the current physical window coordinates (best-effort) and hides the HUD to the System Tray.
pub fn hide_to_tray(app: &AppHandle, state: &AppState) -> AppResult<()> {
    let window = get_hud_window(app)?;
    if let Ok(phys) = window.outer_position() {
        let is_minimized_sentinel =
            phys.x <= WINDOWS_MINIMIZED_SENTINEL && phys.y <= WINDOWS_MINIMIZED_SENTINEL;
        if !is_minimized_sentinel {
            let x = f64::from(phys.x);
            let y = f64::from(phys.y);
            if x.is_finite() && y.is_finite() {
                let _ = state.with_db(|conn| settings_repo::save_window_position(conn, x, y));
            }
        }
    }
    window.hide().map_tauri_err()?;
    Ok(())
}

/// Resets the HUD to the primary monitor's top-right `work_area` corner and persists the new
/// physical coordinates to SQLite.
pub fn reset_position(app: &AppHandle, state: &AppState) -> AppResult<WindowPositionDto> {
    let window = get_hud_window(app)?;
    let scale = safe_scale(window.scale_factor().unwrap_or(1.0));
    let height = window
        .inner_size()
        .map(|size| f64::from(size.height) / scale)
        .unwrap_or(HUD_EXPANDED_DEFAULT_HEIGHT);

    let safe = apply_safe_position_and_size(&window, None, HUD_WIDTH, height, true)?;
    state.with_db(|conn| {
        settings_repo::save_window_position(conn, safe.x, safe.y)?;
        settings_repo::set_value(conn, KEY_WINDOW_POS_SPACE, WINDOW_POS_SPACE_PHYSICAL)
    })?;

    if !window.is_visible().unwrap_or(true) {
        show_window_no_activate(&window)?;
    }

    Ok(safe)
}

/// Shows the HUD without activating or stealing keyboard focus if it is currently hidden.
pub(crate) fn show_no_activate_if_hidden(app: &AppHandle) -> AppResult<()> {
    let window = get_hud_window(app)?;
    if !window.is_visible().map_tauri_err()? {
        show_window_no_activate(&window)?;
    }
    Ok(())
}

/// Toggles HUD visibility without stealing keyboard focus from the active IDE/terminal.
///
/// On Windows, revealing the window uses `ShowWindow(hwnd, SW_SHOWNOACTIVATE)`.
pub fn toggle_visibility_no_activate(app: &AppHandle) -> AppResult<()> {
    let window = get_hud_window(app)?;
    if window.is_visible().map_tauri_err()? {
        window.hide().map_tauri_err()?;
    } else {
        show_window_no_activate(&window)?;
    }
    Ok(())
}

/// Captures the current foreground HWND (if it is neither TaskHUD itself nor a Windows Taskbar
/// window), temporarily suspends Ghost Mode if active so the user can always interact with
/// Quick Switcher, focuses the HUD, and emits `hud://open-switcher`.
pub fn open_for_switcher(app: &AppHandle, state: &AppState) -> AppResult<()> {
    let window = get_hud_window(app)?;

    #[cfg(target_os = "windows")]
    {
        let own_hwnd = win32::window_hwnd_isize(&window).unwrap_or(0);
        let fg_hwnd = win32::foreground_hwnd_isize();
        if fg_hwnd != 0 && fg_hwnd != own_hwnd && !win32::is_ignored_focus_target(fg_hwnd) {
            state.set_prev_hwnd(fg_hwnd);
        }
    }

    if state.is_ghost_mode() {
        window.set_ignore_cursor_events(false).map_tauri_err()?;
        state.set_ghost_suspended(true);
        state.set_ghost_mode_flag(false);
        crate::tray::sync_ghost_check(state, false);
        let _ = app.emit(EVENT_GHOST_MODE_CHANGED, false);
    }

    let _ = window.unminimize();
    window.show().map_tauri_err()?;
    window.set_focus().map_tauri_err()?;
    app.emit(EVENT_OPEN_SWITCHER, ()).map_tauri_err()?;
    Ok(())
}

/// Restores focus back to the foreground window saved prior to opening Quick Switcher,
/// and re-enables Ghost Mode if it was temporarily suspended for Quick Switcher.
pub fn restore_prev_focus(app: &AppHandle, state: &AppState) -> AppResult<()> {
    let prev_hwnd = state.take_prev_hwnd();

    #[cfg(target_os = "windows")]
    win32::restore_foreground_hwnd(prev_hwnd);

    #[cfg(not(target_os = "windows"))]
    let _ = prev_hwnd;

    if state.take_ghost_suspended() {
        set_ghost_mode(app, state, true)?;
    }

    Ok(())
}

/// Brings the existing HUD window to the front and focuses it (used by single-instance guard).
pub fn show_and_focus_existing(app: &AppHandle) -> AppResult<()> {
    let window = get_hud_window(app)?;
    let _ = window.unminimize();
    window.show().map_tauri_err()?;
    window.set_focus().map_tauri_err()?;
    Ok(())
}

/// Attaches native window listeners:
/// - `CloseRequested`: prevents termination, persists physical coordinates, and hides to System Tray.
/// - `Moved`: debounces `300ms` via an atomic generation counter and single lightweight worker
///   thread (no tokio daemon) before writing physical `(x, y)` to SQLite.
pub fn attach_window_events(app: &AppHandle) -> AppResult<()> {
    let window = get_hud_window(app)?;
    let app_handle = app.clone();
    let move_gen = Arc::new(AtomicU64::new(0));
    let worker_active = Arc::new(AtomicBool::new(false));
    let pending_pos: Arc<Mutex<Option<(f64, f64)>>> = Arc::new(Mutex::new(None));

    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if let Some(state) = app_handle.try_state::<AppState>() {
                let _ = hide_to_tray(&app_handle, &state);
            } else if let Ok(win) = get_hud_window(&app_handle) {
                let _ = win.hide();
            }
        }
        WindowEvent::Moved(phys_pos) => {
            // Skip Win32's sentinel coordinates emitted when a window is minimized.
            if phys_pos.x <= WINDOWS_MINIMIZED_SENTINEL && phys_pos.y <= WINDOWS_MINIMIZED_SENTINEL
            {
                return;
            }

            let phys_x = f64::from(phys_pos.x);
            let phys_y = f64::from(phys_pos.y);

            if !phys_x.is_finite() || !phys_y.is_finite() {
                return;
            }

            {
                let mut guard = pending_pos
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = Some((phys_x, phys_y));
            }
            move_gen.fetch_add(1, Ordering::SeqCst);

            if worker_active
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let gen_ref = Arc::clone(&move_gen);
                let active_ref = Arc::clone(&worker_active);
                let pos_ref = Arc::clone(&pending_pos);
                let handle_clone = app_handle.clone();

                std::thread::spawn(move || loop {
                    let seen_gen = gen_ref.load(Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(WINDOW_MOVE_DEBOUNCE_MS));

                    if gen_ref.load(Ordering::SeqCst) == seen_gen {
                        let coords = pos_ref
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .take();

                        if let Some((x, y)) = coords {
                            if let Some(state) = handle_clone.try_state::<AppState>() {
                                let _ = state.with_db(|conn| {
                                    settings_repo::save_window_position(conn, x, y)
                                });
                            }
                        }

                        active_ref.store(false, Ordering::SeqCst);

                        // Close the race window if a new move arrived right before clearing `worker_active`.
                        if gen_ref.load(Ordering::SeqCst) != seen_gen
                            && active_ref
                                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                .is_ok()
                        {
                            continue;
                        }
                        break;
                    }
                });
            }
        }
        _ => {}
    });

    Ok(())
}

/// Returns `true` for Windows Taskbar classes that must never be captured as the previous
/// foreground target to restore focus to after closing Quick Switcher.
pub(crate) fn is_taskbar_window_class(class_name: &str) -> bool {
    class_name.eq_ignore_ascii_case("Shell_TrayWnd")
        || class_name.eq_ignore_ascii_case("Shell_SecondaryTrayWnd")
}

fn show_window_no_activate(window: &WebviewWindow) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        win32::show_no_activate(window)
    }
    #[cfg(not(target_os = "windows"))]
    {
        window.show().map_tauri_err()?;
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use core::ffi::c_void;

    use tauri::WebviewWindow;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, IsWindow, SetForegroundWindow, ShowWindow,
        SW_SHOWNOACTIVATE,
    };

    use super::is_taskbar_window_class;
    use crate::error::{AppError, AppResult, TauriResultExt};

    pub fn window_hwnd_isize(window: &WebviewWindow) -> AppResult<isize> {
        let hwnd = window.hwnd().map_tauri_err()?;
        Ok(hwnd.0 as isize)
    }

    pub fn show_no_activate(window: &WebviewWindow) -> AppResult<()> {
        let hwnd = window.hwnd().map_tauri_err()?;
        let raw_hwnd: HWND = hwnd.0;
        if raw_hwnd.is_null() {
            return Err(AppError::WindowError(
                "Invalid window handle (null HWND)".to_string(),
            ));
        }

        // SAFETY: `raw_hwnd` comes from Tauri's live WebviewWindow and is verified non-null.
        // `SW_SHOWNOACTIVATE` displays the HUD without activating it or stealing IDE focus.
        unsafe {
            ShowWindow(raw_hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }

    pub fn foreground_hwnd_isize() -> isize {
        // SAFETY: `GetForegroundWindow` accepts no pointers and returns the active foreground HWND or null.
        let fg: HWND = unsafe { GetForegroundWindow() };
        fg as isize
    }

    pub fn is_ignored_focus_target(raw_isize: isize) -> bool {
        if raw_isize == 0 {
            return true;
        }
        let hwnd: HWND = raw_isize as *mut c_void;
        let mut buf = [0u16; 128];
        // SAFETY: `buf` is a valid writable UTF-16 buffer of length `buf.len()`; `GetClassNameW`
        // returns the number of code units written (excluding the null terminator), or 0 on error.
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return false;
        }
        let class_name = String::from_utf16_lossy(&buf[..len as usize]);
        is_taskbar_window_class(&class_name)
    }

    pub fn restore_foreground_hwnd(raw_isize: isize) {
        if raw_isize == 0 {
            return;
        }
        let hwnd: HWND = raw_isize as *mut c_void;
        // SAFETY: `IsWindow` verifies the handle still points to a live window before restoring focus.
        unsafe {
            if IsWindow(hwnd) != 0 {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1920x1080 primary @ 100% with standard 40px bottom taskbar (`work_h = 1040`).
    fn primary_1080p() -> PhysicalMonitorRect {
        PhysicalMonitorRect {
            work_x: 0.0,
            work_y: 0.0,
            work_w: 1920.0,
            work_h: 1040.0,
            scale: 1.0,
        }
    }

    /// 1920x1080 secondary to the right @ 100% with 40px bottom taskbar.
    fn secondary_right_1080p() -> PhysicalMonitorRect {
        PhysicalMonitorRect {
            work_x: 1920.0,
            work_y: 0.0,
            work_w: 1920.0,
            work_h: 1040.0,
            scale: 1.0,
        }
    }

    /// 2560x1440 primary @ 150% DPI with 60px physical bottom taskbar (`work_h = 1380`).
    fn primary_1440p_150pct() -> PhysicalMonitorRect {
        PhysicalMonitorRect {
            work_x: 0.0,
            work_y: 0.0,
            work_w: 2560.0,
            work_h: 1380.0,
            scale: 1.5,
        }
    }

    /// 1920x1080 secondary positioned immediately to the right of a 2560-wide primary @ 100% DPI.
    fn secondary_1080p_100pct_right_of_2560() -> PhysicalMonitorRect {
        PhysicalMonitorRect {
            work_x: 2560.0,
            work_y: 0.0,
            work_w: 1920.0,
            work_h: 1040.0,
            scale: 1.0,
        }
    }

    #[test]
    fn clamp_expanded_height_enforces_bounds_and_non_finite() {
        assert_eq!(clamp_expanded_height(100.0), HUD_EXPANDED_MIN_HEIGHT);
        assert_eq!(clamp_expanded_height(420.0), 420.0);
        assert_eq!(clamp_expanded_height(900.0), HUD_EXPANDED_MAX_HEIGHT);
        assert_eq!(clamp_expanded_height(f64::NAN), HUD_EXPANDED_DEFAULT_HEIGHT);
        assert_eq!(
            clamp_expanded_height(f64::INFINITY),
            HUD_EXPANDED_DEFAULT_HEIGHT
        );
    }

    #[test]
    fn compute_safe_position_uses_primary_top_right_scaled_when_unset() {
        let primary = primary_1440p_150pct();
        let pos = compute_safe_position(
            None,
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        // At 150% scale: w_phys = 600, right_margin = 36, top_margin = 72
        assert_eq!(
            pos,
            WindowPositionDto {
                x: 2560.0 - 600.0 - 36.0,
                y: 72.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_keeps_valid_in_bounds_position() {
        let primary = primary_1080p();
        let desired = WindowPositionDto {
            x: 1200.0,
            y: 120.0,
        };
        let pos = compute_safe_position(
            Some(desired),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        assert_eq!(pos, desired);
    }

    #[test]
    fn compute_safe_position_mixed_dpi_physical_restore_stays_on_secondary() {
        let primary = primary_1440p_150pct();
        let secondary = secondary_1080p_100pct_right_of_2560();
        // Window saved at physical (2900, 140) on the 100% secondary monitor.
        let desired = WindowPositionDto {
            x: 2900.0,
            y: 140.0,
        };
        let pos = compute_safe_position(
            Some(desired),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary, secondary],
            Some(primary),
        );
        assert_eq!(pos, desired);

        // Overhanging right edge of 100% secondary (max_x = 2560 + 1920 - 400 = 4080).
        let edge_desired = WindowPositionDto {
            x: 4250.0,
            y: 140.0,
        };
        let clamped = compute_safe_position(
            Some(edge_desired),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary, secondary],
            Some(primary),
        );
        assert_eq!(
            clamped,
            WindowPositionDto {
                x: 4080.0,
                y: 140.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_clamps_to_top_left_right_and_tall_taskbar_work_areas() {
        // 1. Top taskbar (64px tall -> work_y = 64, work_h = 1016)
        let top_bar = PhysicalMonitorRect {
            work_x: 0.0,
            work_y: 64.0,
            work_w: 1920.0,
            work_h: 1016.0,
            scale: 1.0,
        };
        let pos_top = compute_safe_position(
            Some(WindowPositionDto { x: 500.0, y: 10.0 }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[top_bar],
            Some(top_bar),
        );
        assert_eq!(pos_top, WindowPositionDto { x: 500.0, y: 64.0 });

        // 2. Left taskbar (80px wide -> work_x = 80, work_w = 1840)
        let left_bar = PhysicalMonitorRect {
            work_x: 80.0,
            work_y: 0.0,
            work_w: 1840.0,
            work_h: 1080.0,
            scale: 1.0,
        };
        let pos_left = compute_safe_position(
            Some(WindowPositionDto { x: 10.0, y: 120.0 }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[left_bar],
            Some(left_bar),
        );
        assert_eq!(pos_left, WindowPositionDto { x: 80.0, y: 120.0 });

        // 3. Right taskbar (96px wide -> work_w = 1824)
        let right_bar = PhysicalMonitorRect {
            work_x: 0.0,
            work_y: 0.0,
            work_w: 1824.0,
            work_h: 1080.0,
            scale: 1.0,
        };
        let pos_right = compute_safe_position(
            Some(WindowPositionDto {
                x: 1600.0,
                y: 100.0,
            }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[right_bar],
            Some(right_bar),
        );
        // max_x = 1824 - 400 = 1424
        assert_eq!(
            pos_right,
            WindowPositionDto {
                x: 1424.0,
                y: 100.0,
            }
        );

        // 4. Tall double-height bottom taskbar (120px tall -> work_h = 960)
        let tall_bottom = PhysicalMonitorRect {
            work_x: 0.0,
            work_y: 0.0,
            work_w: 1920.0,
            work_h: 960.0,
            scale: 1.0,
        };
        let pos_tall = compute_safe_position(
            Some(WindowPositionDto {
                x: 1480.0,
                y: 800.0,
            }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[tall_bottom],
            Some(tall_bottom),
        );
        // max_y = 960 - 480 = 480 (no hardcoded 48px magic margin needed)
        assert_eq!(
            pos_tall,
            WindowPositionDto {
                x: 1480.0,
                y: 480.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_recovers_when_secondary_monitor_disconnected() {
        let primary = primary_1080p();
        let desired = WindowPositionDto {
            x: 2300.0,
            y: 120.0,
        };
        let pos = compute_safe_position(
            Some(desired),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        assert_eq!(
            pos,
            WindowPositionDto {
                x: 1920.0 - HUD_WIDTH - 24.0,
                y: 48.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_preserves_valid_secondary_monitor_and_clamps_edges() {
        let primary = primary_1080p();
        let secondary = secondary_right_1080p();
        let desired = WindowPositionDto {
            x: 3600.0,
            y: 100.0,
        };
        let pos = compute_safe_position(
            Some(desired),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary, secondary],
            Some(primary),
        );
        assert_eq!(
            pos,
            WindowPositionDto {
                x: 3440.0,
                y: 100.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_recovers_when_overlap_below_minimum_threshold() {
        let primary = primary_1080p();
        // Only 80px horizontal overlap (< 120px threshold) -> recover to primary top-right.
        let desired = WindowPositionDto {
            x: 1920.0 - 80.0,
            y: 100.0,
        };
        let pos = compute_safe_position(
            Some(desired),
            HUD_WIDTH,
            HUD_PILL_HEIGHT,
            &[primary],
            Some(primary),
        );
        assert_eq!(
            pos,
            WindowPositionDto {
                x: 1920.0 - HUD_WIDTH - 24.0,
                y: 48.0,
            }
        );
    }

    #[test]
    fn migrate_legacy_logical_position_scales_by_primary_dpi_and_falls_back_when_offscreen() {
        let primary = primary_1440p_150pct();
        // Legacy logical (800, 100) on 150% primary -> physical (1200, 150), well inside 2560x1380.
        let migrated = migrate_legacy_logical_position(
            Some(WindowPositionDto { x: 800.0, y: 100.0 }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        assert_eq!(
            migrated,
            Some(WindowPositionDto {
                x: 1200.0,
                y: 150.0,
            })
        );

        // Legacy logical (2600, 100) -> physical (3900, 150), completely off-screen -> None fallback.
        let offscreen = migrate_legacy_logical_position(
            Some(WindowPositionDto {
                x: 2600.0,
                y: 100.0,
            }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        assert_eq!(offscreen, None);

        // Feeding None into compute_safe_position recovers cleanly to primary top-right.
        let recovered = compute_safe_position(
            offscreen,
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        assert_eq!(
            recovered,
            WindowPositionDto {
                x: 2560.0 - 600.0 - 36.0,
                y: 72.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_handles_empty_or_tiny_monitors_without_panic() {
        let fallback_pos =
            compute_safe_position(None, HUD_WIDTH, HUD_EXPANDED_DEFAULT_HEIGHT, &[], None);
        assert_eq!(
            fallback_pos,
            WindowPositionDto {
                x: FALLBACK_MONITOR_WIDTH - HUD_WIDTH - 24.0,
                y: 48.0,
            }
        );

        let tiny = PhysicalMonitorRect {
            work_x: 10.0,
            work_y: 20.0,
            work_w: 320.0,
            work_h: 240.0,
            scale: 1.0,
        };
        let tiny_pos = compute_safe_position(
            Some(WindowPositionDto { x: 10.0, y: 20.0 }),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[tiny],
            Some(tiny),
        );
        assert_eq!(tiny_pos, WindowPositionDto { x: 10.0, y: 20.0 });
    }

    #[test]
    fn clamp_height_for_mode_supports_pill_overlay_without_expanded_floor() {
        assert_eq!(clamp_height_for_mode(HudMode::Pill, 30.0), HUD_PILL_HEIGHT);
        assert_eq!(clamp_height_for_mode(HudMode::Pill, 90.0), 90.0);
        assert_eq!(clamp_height_for_mode(HudMode::Pill, 340.0), 340.0);
        assert_eq!(
            clamp_height_for_mode(HudMode::Pill, 700.0),
            HUD_EXPANDED_MAX_HEIGHT
        );
        assert_eq!(
            clamp_height_for_mode(HudMode::Pill, f64::NAN),
            HUD_PILL_HEIGHT
        );

        assert_eq!(
            clamp_height_for_mode(HudMode::Expanded, 90.0),
            HUD_EXPANDED_MIN_HEIGHT
        );
        assert_eq!(clamp_height_for_mode(HudMode::Expanded, 420.0), 420.0);
    }

    #[test]
    fn taskbar_window_classes_are_ignored_as_focus_targets() {
        assert!(is_taskbar_window_class("Shell_TrayWnd"));
        assert!(is_taskbar_window_class("shell_traywnd"));
        assert!(is_taskbar_window_class("Shell_SecondaryTrayWnd"));
        assert!(!is_taskbar_window_class("Chrome_WidgetWin_1"));
        assert!(!is_taskbar_window_class("CASCADIA_HOSTING_WINDOW_CLASS"));
    }
}
