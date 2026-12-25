//! The settings window.

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize};

/// Its label (tauri.conf.json).
const LABEL: &str = "main";

/// Width of the settings window in logical pixels; its height fills the work area.
const WIDTH: f64 = 640.0;

pub(super) fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Size the (still hidden) settings window to nearly the full height of the primary
/// monitor's work area, so the tabs fit without the user stretching it every time.
/// Runs once at startup; sizes the user picks later are kept until the app restarts.
pub(super) fn fit(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let (Ok(outer), Ok(inner)) = (window.outer_size(), window.inner_size()) else {
        return;
    };
    let scale = monitor.scale_factor();
    let work = monitor.work_area();
    let margin = (12.0 * scale) as u32;
    // Title bar and borders, so the outer frame fits the work area.
    let frame_height = outer.height.saturating_sub(inner.height);
    let frame_width = outer.width.saturating_sub(inner.width);
    let height = work
        .size
        .height
        .saturating_sub(margin * 2 + frame_height)
        .max(inner.height);
    let width = ((WIDTH * scale) as u32).min(work.size.width.saturating_sub(frame_width));
    let _ = window.set_size(PhysicalSize::new(width, height));
    let x = work.position.x + (work.size.width as i32 - (width + frame_width) as i32) / 2;
    let _ = window.set_position(PhysicalPosition::new(x, work.position.y + margin as i32));
}
