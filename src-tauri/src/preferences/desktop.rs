use super::{
    model::{Preferences, Theme},
    shortcut,
};
use anyhow::{Context, Result};
use tauri::{AppHandle, Manager};

pub fn apply(app: &AppHandle, settings: &Preferences) -> Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        apply_window(&window, settings)?;
    }
    shortcut::apply(app, &settings.global_shortcut)?;
    log::set_max_level(settings.runtime_log_level.filter());
    Ok(())
}

pub(super) fn apply_window(window: &tauri::WebviewWindow, settings: &Preferences) -> Result<()> {
    window
        .set_zoom(f64::from(settings.interface_scale) / 100.0)
        .context("应用界面缩放失败")?;
    window
        .set_always_on_top(settings.always_on_top)
        .context("应用窗口置顶失败")?;
    window
        .set_theme(match settings.theme {
            Theme::System => None,
            Theme::Light => Some(tauri::Theme::Light),
            Theme::Dark => Some(tauri::Theme::Dark),
        })
        .context("应用窗口主题失败")?;
    Ok(())
}
