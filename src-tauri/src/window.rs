//! Window manager, multi-monitor safe clamping, roll-up resize, and Win32 focus preservation.
//!
//! Spec reference: `docs/01-mvp-spec.md` §4 (Flow 1, Flow 4, Flow 5) and `docs/02-technical-spec.md` §5.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Monitor, Position, Size,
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

/// Minimum required logical overlap (width x height) with at least one connected monitor
/// before the window is considered off-screen and recovered to the primary monitor.
const MIN_INTERSECT_WIDTH: f64 = 120.0;
const MIN_INTERSECT_HEIGHT: f64 = 40.0;

/// Default top-right margin on the primary monitor (logical px).
const DEFAULT_RIGHT_MARGIN: f64 = 24.0;
const DEFAULT_TOP_MARGIN: f64 = 48.0;

/// Bottom margin reserved so expanding from Mini Pill to Expanded Card never drops behind the Windows Taskbar.
const TASKBAR_SAFE_BOTTOM_MARGIN: f64 = 48.0;

/// Debounce interval before persisting `WindowEvent::Moved` coordinates to SQLite.
const WINDOW_MOVE_DEBOUNCE_MS: u64 = 300;

/// Fallback display bounds if the OS reports zero monitors.
const FALLBACK_MONITOR_WIDTH: f64 = 1920.0;
const FALLBACK_MONITOR_HEIGHT: f64 = 1080.0;

/// Win32 reports coordinates near (-32000, -32000) when a window is minimized; ignore those.
const WINDOWS_MINIMIZED_SENTINEL: i32 = -30_000;

/// Pure logical rectangle representing a connected display for unit-testable clamping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalMonitorRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn safe_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

fn monitor_to_logical(monitor: &Monitor) -> LogicalMonitorRect {
    let scale = safe_scale(monitor.scale_factor());
    let pos = monitor.position();
    let size = monitor.size();
    LogicalMonitorRect {
        x: f64::from(pos.x) / scale,
        y: f64::from(pos.y) / scale,
        width: f64::from(size.width) / scale,
        height: f64::from(size.height) / scale,
    }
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

/// Computes the default top-right logical position on the given monitor (`right - width - 24`, `top + 48`).
pub fn default_position_for_monitor(
    primary: LogicalMonitorRect,
    width: f64,
    height: f64,
) -> WindowPositionDto {
    let raw_x = primary.x + primary.width - width - DEFAULT_RIGHT_MARGIN;
    let raw_y = primary.y + DEFAULT_TOP_MARGIN;
    clamp_into_monitor(raw_x, raw_y, width, height, primary)
}

fn clamp_into_monitor(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    monitor: LogicalMonitorRect,
) -> WindowPositionDto {
    let max_x = (monitor.x + monitor.width - width).max(monitor.x);
    let max_y = (monitor.y + monitor.height - height - TASKBAR_SAFE_BOTTOM_MARGIN).max(monitor.y);

    let safe_x = if x.is_finite() {
        x.clamp(monitor.x, max_x)
    } else {
        monitor.x
    };
    let safe_y = if y.is_finite() {
        y.clamp(monitor.y, max_y)
    } else {
        monitor.y
    };

    WindowPositionDto {
        x: safe_x,
        y: safe_y,
    }
}

fn intersection_size(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    monitor: LogicalMonitorRect,
) -> (f64, f64) {
    let left = x.max(monitor.x);
    let right = (x + width).min(monitor.x + monitor.width);
    let top = y.max(monitor.y);
    let bottom = (y + height).min(monitor.y + monitor.height);
    ((right - left).max(0.0), (bottom - top).max(0.0))
}

/// Pure multi-monitor safe clamping algorithm (`02-technical-spec.md` §5.3).
///
/// 1. If `desired` is provided and intersects at least one monitor by `>= 120 × 40` logical px,
///    select the monitor with the largest intersection area and clamp `(x, y)` inside it
///    while reserving `48px` at the bottom for the Windows Taskbar.
/// 2. Otherwise (first launch, non-finite coordinates, or disconnected secondary monitor),
///    reset cleanly to the primary monitor's top-right (`right - width - 24`, `top + 48`).
pub fn compute_safe_position(
    desired: Option<WindowPositionDto>,
    width: f64,
    height: f64,
    monitors: &[LogicalMonitorRect],
    primary: Option<LogicalMonitorRect>,
) -> WindowPositionDto {
    let fallback_primary =
        primary
            .or_else(|| monitors.first().copied())
            .unwrap_or(LogicalMonitorRect {
                x: 0.0,
                y: 0.0,
                width: FALLBACK_MONITOR_WIDTH,
                height: FALLBACK_MONITOR_HEIGHT,
            });

    if let Some(pos) = desired {
        if pos.x.is_finite() && pos.y.is_finite() {
            let mut best_monitor: Option<(f64, LogicalMonitorRect)> = None;

            for &monitor in monitors {
                let (inter_w, inter_h) = intersection_size(pos.x, pos.y, width, height, monitor);
                if inter_w >= MIN_INTERSECT_WIDTH && inter_h >= MIN_INTERSECT_HEIGHT {
                    let area = inter_w * inter_h;
                    match best_monitor {
                        Some((best_area, _)) if area <= best_area => {}
                        _ => best_monitor = Some((area, monitor)),
                    }
                }
            }

            if let Some((_, target)) = best_monitor {
                return clamp_into_monitor(pos.x, pos.y, width, height, target);
            }
        }
    }

    default_position_for_monitor(fallback_primary, width, height)
}

fn current_logical_position(window: &WebviewWindow) -> AppResult<WindowPositionDto> {
    let phys = window.outer_position().map_tauri_err()?;
    let scale = safe_scale(window.scale_factor().unwrap_or(1.0));
    Ok(WindowPositionDto {
        x: f64::from(phys.x) / scale,
        y: f64::from(phys.y) / scale,
    })
}

fn apply_safe_position(
    window: &WebviewWindow,
    desired: Option<WindowPositionDto>,
    width: f64,
    height: f64,
    always_move: bool,
) -> AppResult<WindowPositionDto> {
    let monitors: Vec<LogicalMonitorRect> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(monitor_to_logical)
        .collect();
    let primary = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| monitor_to_logical(&m));

    let safe = compute_safe_position(desired, width, height, &monitors, primary);
    let needs_move = always_move
        || match desired {
            Some(prev) => (prev.x - safe.x).abs() > 0.5 || (prev.y - safe.y).abs() > 0.5,
            None => true,
        };
    if needs_move {
        window
            .set_position(Position::Logical(LogicalPosition::new(safe.x, safe.y)))
            .map_tauri_err()?;
    }
    Ok(safe)
}

/// Returns the main `"hud"` `WebviewWindow`, or `AppError::WindowError` if unavailable.
pub fn get_hud_window(app: &AppHandle) -> AppResult<WebviewWindow> {
    app.get_webview_window(HUD_WINDOW_LABEL)
        .ok_or_else(|| AppError::WindowError(format!("Window '{HUD_WINDOW_LABEL}' not found")))
}

/// Applies persisted HUD mode, size, safe-clamped position, and always-on-top on startup.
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

    window
        .set_size(Size::Logical(LogicalSize::new(HUD_WIDTH, target_height)))
        .map_tauri_err()?;

    let desired = match (settings.window_x, settings.window_y) {
        (Some(x), Some(y)) => Some(WindowPositionDto { x, y }),
        _ => None,
    };

    let safe = apply_safe_position(&window, desired, HUD_WIDTH, target_height, true)?;

    // Persist recovered/default coordinates so subsequent launches reuse the safe position.
    if desired != Some(safe) {
        if let Some(state) = app.try_state::<AppState>() {
            let _ = state.with_db(|conn| settings_repo::save_window_position(conn, safe.x, safe.y));
        }
    }

    window
        .set_always_on_top(settings.always_on_top)
        .map_tauri_err()?;
    let _ = window.set_skip_taskbar(!settings.show_in_taskbar);
    Ok(())
}

/// Switches between Mini Pill (`400 × 46`) and Expanded Card (`400 × clamped_height`)
/// while preserving `400px` width and safe-clamping against the taskbar/monitor edges.
pub fn set_mode(app: &AppHandle, mode: HudMode, expanded_height: f64) -> AppResult<HudMode> {
    let window = get_hud_window(app)?;
    let clamped_expanded = clamp_expanded_height(expanded_height);
    let target_height = match mode {
        HudMode::Pill => HUD_PILL_HEIGHT,
        HudMode::Expanded => clamped_expanded,
    };

    let current_pos = current_logical_position(&window).ok();
    window
        .set_size(Size::Logical(LogicalSize::new(HUD_WIDTH, target_height)))
        .map_tauri_err()?;
    let _ = apply_safe_position(&window, current_pos, HUD_WIDTH, target_height, false)?;

    Ok(mode)
}

/// Adjusts the HUD height while locking width strictly to `400px`:
/// - In `HudMode::Pill`: clamps to `46..=580` (for Pill + UndoToast / QuickSwitcher) without
///   overwriting `state.last_expanded_height`.
/// - In `HudMode::Expanded` (or fallback): clamps to `260..=580` and updates `state.last_expanded_height`.
pub fn resize_expanded(app: &AppHandle, height: f64) -> AppResult<()> {
    let window = get_hud_window(app)?;

    let clamped_height = if let Some(state) = app.try_state::<AppState>() {
        let mode = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .map(|settings| settings.hud_mode)
            .unwrap_or(HudMode::Expanded);
        let clamped = clamp_height_for_mode(mode, height);
        if mode == HudMode::Expanded {
            state.set_last_expanded_height(clamped);
        }
        clamped
    } else {
        clamp_expanded_height(height)
    };

    let current_pos = current_logical_position(&window).ok();
    window
        .set_size(Size::Logical(LogicalSize::new(HUD_WIDTH, clamped_height)))
        .map_tauri_err()?;
    let _ = apply_safe_position(&window, current_pos, HUD_WIDTH, clamped_height, false)?;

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

/// Saves the current logical window coordinates (best-effort) and hides the HUD to the System Tray.
pub fn hide_to_tray(app: &AppHandle, state: &AppState) -> AppResult<()> {
    let window = get_hud_window(app)?;
    if let Ok(pos) = current_logical_position(&window) {
        if pos.x.is_finite() && pos.y.is_finite() {
            let _ = state.with_db(|conn| settings_repo::save_window_position(conn, pos.x, pos.y));
        }
    }
    window.hide().map_tauri_err()?;
    Ok(())
}

/// Resets the HUD to the primary monitor's top-right corner (`right - 400 - 24`, `top + 48`)
/// and persists the new coordinates to SQLite.
pub fn reset_position(app: &AppHandle, state: &AppState) -> AppResult<WindowPositionDto> {
    let window = get_hud_window(app)?;
    let scale = safe_scale(window.scale_factor().unwrap_or(1.0));
    let height = window
        .inner_size()
        .map(|size| f64::from(size.height) / scale)
        .unwrap_or(HUD_EXPANDED_DEFAULT_HEIGHT);

    let safe = apply_safe_position(&window, None, HUD_WIDTH, height, true)?;
    state.with_db(|conn| settings_repo::save_window_position(conn, safe.x, safe.y))?;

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

/// Captures the current foreground HWND (if it is not TaskHUD itself), temporarily suspends
/// Ghost Mode if active so the user can always interact with Quick Switcher, focuses the HUD,
/// and emits `hud://open-switcher` so the frontend opens the 400px in-place Quick Switcher.
pub fn open_for_switcher(app: &AppHandle, state: &AppState) -> AppResult<()> {
    let window = get_hud_window(app)?;

    #[cfg(target_os = "windows")]
    {
        let own_hwnd = win32::window_hwnd_isize(&window).unwrap_or(0);
        let fg_hwnd = win32::foreground_hwnd_isize();
        if fg_hwnd != 0 && fg_hwnd != own_hwnd {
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
/// - `CloseRequested`: prevents termination, persists coordinates, and hides to System Tray.
/// - `Moved`: debounces `300ms` via an atomic generation counter and single lightweight worker
///   thread (no tokio daemon) before writing `(x, y)` to SQLite.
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

            let scale = get_hud_window(&app_handle)
                .ok()
                .and_then(|win| win.scale_factor().ok())
                .map(safe_scale)
                .unwrap_or(1.0);
            let logical_x = f64::from(phys_pos.x) / scale;
            let logical_y = f64::from(phys_pos.y) / scale;

            if !logical_x.is_finite() || !logical_y.is_finite() {
                return;
            }

            {
                let mut guard = pending_pos
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = Some((logical_x, logical_y));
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
        GetForegroundWindow, IsWindow, SetForegroundWindow, ShowWindow, SW_SHOWNOACTIVATE,
    };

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

    fn primary_1080p() -> LogicalMonitorRect {
        LogicalMonitorRect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        }
    }

    fn secondary_right_1080p() -> LogicalMonitorRect {
        LogicalMonitorRect {
            x: 1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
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
    fn compute_safe_position_uses_primary_top_right_when_unset() {
        let primary = primary_1080p();
        let pos = compute_safe_position(
            None,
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
    fn compute_safe_position_clamps_bottom_above_taskbar_on_expand() {
        let primary = primary_1080p();
        // Pill was parked near the bottom (y = 980), then user expands to 480px tall.
        let desired = WindowPositionDto {
            x: 1480.0,
            y: 980.0,
        };
        let pos = compute_safe_position(
            Some(desired),
            HUD_WIDTH,
            HUD_EXPANDED_DEFAULT_HEIGHT,
            &[primary],
            Some(primary),
        );
        // Max Y = 1080 - 480 - 48 = 552
        assert_eq!(
            pos,
            WindowPositionDto {
                x: 1480.0,
                y: 552.0,
            }
        );
    }

    #[test]
    fn compute_safe_position_recovers_when_secondary_monitor_disconnected() {
        let primary = primary_1080p();
        // Previously saved on a disconnected right-hand monitor at x = 2300.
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
        // Slightly overhanging right edge of secondary monitor, but still >= 120x40 visible.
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
        // Clamped within secondary monitor: max_x = 1920 + 1920 - 400 = 3440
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
        // Only 80px horizontal overlap (< 120px threshold) -> treat as off-screen and recover.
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

        let tiny = LogicalMonitorRect {
            x: 10.0,
            y: 20.0,
            width: 320.0,
            height: 240.0,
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
}
