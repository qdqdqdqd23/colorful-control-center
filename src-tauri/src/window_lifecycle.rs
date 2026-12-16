use crate::{keymap, monitoring, preferences, shutdown, tray, webview_cache};
use anyhow::{Context, Result, ensure};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
};
use windows::core::Interface;

struct Main {
    config: WindowConfig,
    creation: Mutex<()>,
    active: AtomicBool,
}

pub(crate) fn initialize(app: &AppHandle, config: WindowConfig, visible: bool) -> Result<()> {
    let main = Main {
        config,
        creation: Mutex::new(()),
        active: AtomicBool::new(false),
    };
    app.manage(main);
    if visible {
        let state = app.state::<Main>();
        let window = WebviewWindowBuilder::from_config(app, &state.config)?.build()?;
        bind(&window, &state.config);
        reveal(&window)?;
    }
    Ok(())
}

fn bind(window: &WebviewWindow, config: &WindowConfig) {
    preferences::bind_window(window, config);
    webview_cache::start(window.app_handle());
    let main = window.clone();
    let exit_during_preparation = exits(window.app_handle());
    window.on_window_event(move |event| {
        let app = main.app_handle();
        match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if shutdown::closing() {
                    return;
                }
                let exit = if crate::startup::ready(app) {
                    exits(app)
                } else {
                    exit_during_preparation
                };
                if exit {
                    shutdown::request();
                } else if let Err(error) = hide(&main) {
                    log::error!("[window] 隐藏失败：{error:#}");
                }
            }
            _ if shutdown::closing() => (),
            WindowEvent::Resized(_) => sync(&main, false),
            WindowEvent::Focused(false) | WindowEvent::Destroyed => stop_recording(app),
            _ => (),
        }
    });
}

fn exits(app: &AppHandle) -> bool {
    app.state::<preferences::Controller>()
        .snapshot()
        .is_ok_and(|snapshot| {
            snapshot.settings.close_behavior == preferences::model::CloseBehavior::Exit
        })
}

fn stop_recording(app: &AppHandle) {
    if let Some(controller) = app.try_state::<keymap::Controller>()
        && let Err(error) = controller.stop_recording()
    {
        log::error!("[keymap] 停止录制失败：{error:#}");
    }
}

pub(crate) fn request(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = show(&app) {
            log::error!("[window] 唤回失败：{error:#}");
        }
    });
}

pub(crate) fn show(app: &AppHandle) -> Result<()> {
    dispatch(app, false)
}

pub(crate) fn toggle(app: &AppHandle) -> Result<()> {
    dispatch(app, true)
}

fn dispatch(app: &AppHandle, toggle: bool) -> Result<()> {
    let _operation = shutdown::enter().context(shutdown::CLOSING)?;
    let main = app.try_state::<Main>().context("主窗口尚未初始化")?;
    let _guard = main
        .creation
        .lock()
        .map_err(|_| anyhow::anyhow!("建窗状态异常"))?;
    ensure!(!shutdown::closing(), shutdown::CLOSING);
    let (window, created) = match app.get_webview_window("main") {
        Some(window) => (window, false),
        None => (
            WebviewWindowBuilder::from_config(app, &main.config)?.build()?,
            true,
        ),
    };
    let (send, receive) = mpsc::channel();
    app.run_on_main_thread(move || {
        let result = (|| -> Result<()> {
            ensure!(!shutdown::closing(), shutdown::CLOSING);
            if created {
                bind(&window, &window.state::<Main>().config);
            } else if toggle && is_active(&window)? && window.is_focused()? {
                return hide(&window);
            }
            reveal(&window)
        })();
        let _ = send.send(result);
    })?;
    receive.recv().context("主窗口操作中断")?
}

fn reveal(window: &WebviewWindow) -> Result<()> {
    window.show().context("显示主窗口")?;
    if window.is_minimized()? {
        window.unminimize().context("恢复主窗口")?;
    }
    sync(window, false);
    window.set_focus().context("聚焦主窗口")?;
    if let Err(error) = tray::flush_navigation(window.app_handle(), false) {
        log::error!("[tray] 打开设置：{error:#}");
    }
    Ok(())
}

fn hide(window: &WebviewWindow) -> Result<()> {
    window.hide()?;
    sync(window, false);
    Ok(())
}

pub(crate) fn minimize(window: &WebviewWindow) -> Result<()> {
    window.minimize()?;
    sync(window, false);
    Ok(())
}

pub(crate) fn ready(window: &WebviewWindow) -> Result<()> {
    sync(window, true);
    tray::flush_navigation(window.app_handle(), true)
}

fn is_active(window: &WebviewWindow) -> Result<bool> {
    Ok(window.is_visible()? && !window.is_minimized()?)
}

fn sync(window: &WebviewWindow, initial: bool) {
    let active = match is_active(window) {
        Ok(active) => active,
        Err(error) => {
            log::warn!("[window] 读取可见性失败：{error:#}");
            return;
        }
    };
    let app = window.app_handle();
    let previous = app.state::<Main>().active.swap(active, Ordering::AcqRel);
    if previous == active && !initial {
        return;
    }
    if !active {
        stop_recording(app);
    }
    if let Err(error) = window.emit_to("main", "window-activity", active) {
        log::warn!("[window] 发送窗口活动状态失败：{error}");
    }
    set_webview_active(window, active);
    monitoring::wake(app);
}

fn target(active: bool) -> COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL {
    if active {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    }
}

pub(crate) fn set_webview_active(window: &WebviewWindow, active: bool) {
    let label = window.label().to_owned();
    if let Err(error) = window.with_webview(move |view| unsafe {
        let controller = view.controller();
        if let Err(error) = controller.SetIsVisible(active) {
            log::warn!("[window] {label} 切换 WebView 可见性失败：{error}");
        }
        let result = controller
            .CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_19>())
            .and_then(|core| core.SetMemoryUsageTargetLevel(target(active)));
        if let Err(error) = result {
            log::warn!("[window] {label} 设置 WebView 内存目标失败：{error}");
        }
    }) {
        log::warn!("[window] 调度 WebView 状态失败：{error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_normal_target_after_background() {
        assert_eq!(target(false), COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        assert_eq!(target(true), COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
    }

    #[test]
    #[ignore = "需要 Windows 桌面和 WebView2"]
    fn silent_start_and_hidden_webview_policy_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let mut context = tauri::generate_context!();
        let mut config = preferences::prepare_main(&mut context, "CCCWindowPolicyTest").unwrap();
        assert!(!context.config().app.windows[0].create);
        config.focus = false;
        config.visible = false;
        config.url = tauri::WebviewUrl::External("about:blank".parse().unwrap());
        config.data_directory = Some(directory.path().join("webview"));
        let app = tauri::Builder::default()
            .any_thread()
            .build(context)
            .unwrap();
        initialize(app.handle(), config, false).unwrap();
        assert!(app.webview_windows().is_empty());
        let main = app.state::<Main>();
        let window = WebviewWindowBuilder::from_config(app.handle(), &main.config)
            .unwrap()
            .build()
            .unwrap();
        for active in [false, true, false] {
            set_webview_active(&window, active);
            let (send, receive) = mpsc::channel();
            window
                .with_webview(move |view| unsafe {
                    let controller = view.controller();
                    let mut visible = windows::core::BOOL::default();
                    controller.IsVisible(&mut visible).unwrap();
                    let core = controller.CoreWebView2().unwrap();
                    let webview = core.cast::<ICoreWebView2_19>().unwrap();
                    let mut level = target(!active);
                    webview.MemoryUsageTargetLevel(&mut level).unwrap();
                    send.send((visible.as_bool(), level)).unwrap();
                })
                .unwrap();
            let observed = receive
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            assert_eq!(observed, (active, target(active)));
            assert!(!window.is_visible().unwrap());
        }
        window.destroy().unwrap();
    }
}
