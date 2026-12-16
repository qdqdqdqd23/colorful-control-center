use super::{AppHandle, Manager, Record, Result, cancelled, keymap, mpsc, store};
use crate::hotkeys::model::{NavigationKind, Status};
use anyhow::{anyhow, bail};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::Emitter;

fn finish(app: &AppHandle, status: &Mutex<Status>, id: u64, result: Result<()>) {
    let Ok(mut state) = status.lock() else {
        log::error!("[hotkeys] 导航状态锁异常");
        return;
    };
    if !state.navigation_pending(id) {
        return;
    }
    match result {
        Ok(()) => {
            state.navigation_ready(id);
            state.error = None;
            state.last_result = Some("已请求定位设置区域".into());
        }
        Err(error) => {
            state.error = Some(format!("显示设置区域失败：{error:#}"));
            log::warn!("[hotkeys] 导航：{error:#}");
        }
    }
    if let Err(error) = app.emit_to("main", "hotkeys-state", state.clone()) {
        state.error = Some(format!("发送热键导航状态失败：{error}"));
        log::warn!("[hotkeys] 导航状态：{error}");
    }
}
pub(super) fn request(
    app: &AppHandle,
    path: &Path,
    approved: &Record,
    status: &Arc<Mutex<Status>>,
    stopping: &mpsc::Receiver<()>,
    kind: NavigationKind,
) -> Result<bool> {
    if cancelled(stopping) {
        return Ok(true);
    }
    if store::load(path)?.record != *approved {
        bail!("热键导航策略许可已撤销");
    }
    if app.state::<keymap::Controller>().recording_active()? {
        return Ok(false);
    }
    crate::hal::oem_owner::ensure_owner_absent()?;
    let id = status
        .lock()
        .map_err(|_| anyhow!("热键运行状态异常"))?
        .queue_navigation(kind)?;
    let handle = app.clone();
    let state = status.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let pending = state
            .lock()
            .map(|status| status.navigation_pending(id))
            .unwrap_or(false);
        if pending {
            let result = crate::window_lifecycle::show(&handle);
            finish(&handle, &state, id, result);
        }
    });
    Ok(false)
}

#[cfg(test)]
#[path = "navigation/tests.rs"]
mod tests;
