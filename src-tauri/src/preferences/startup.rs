use super::{Controller, desktop, placement};
use anyhow::Result;
use tauri::{AppHandle, Manager, utils::config::WindowConfig};

pub(crate) fn prepare_main(
    context: &mut tauri::Context<tauri::Wry>,
    main_class: &str,
) -> Result<WindowConfig> {
    let [config] = context.config_mut().app.windows.as_mut_slice() else {
        anyhow::bail!("需要唯一的主窗口配置");
    };
    anyhow::ensure!(config.label == "main", "主窗口配置缺失");
    config.create = false;
    config.window_classname = Some(main_class.into());
    Ok(config.clone())
}

pub(crate) fn initialize(app: &AppHandle, config: &WindowConfig, reveal: bool) -> Result<()> {
    let controller = app.state::<Controller>();
    if let Ok(snapshot) = controller.snapshot()
        && let Err(error) = desktop::apply(app, &snapshot.settings)
    {
        controller.report(Some(format!("启动桌面偏好应用失败：{error:#}")));
    }
    crate::window_lifecycle::initialize(
        app,
        configure(config, controller.acceleration),
        should_open(controller.snapshot().ok(), reveal),
    )
}

pub(super) fn should_open(snapshot: Option<super::Snapshot>, reveal: bool) -> bool {
    reveal
        || snapshot.is_none_or(|snapshot| {
            snapshot.desktop_error.is_some() || !snapshot.settings.start_minimized
        })
}

pub(crate) fn bind_window(window: &tauri::WebviewWindow, config: &WindowConfig) {
    if let Err(error) = placement::bind(window, config) {
        log::warn!("[window] 初始化主窗口布局失败：{error:#}");
    }
    let controller = window.state::<Controller>();
    if let Ok(snapshot) = controller.snapshot()
        && let Err(error) = desktop::apply_window(window, &snapshot.settings)
    {
        controller.report(Some(format!("启动窗口偏好应用失败：{error:#}")));
    }
}

pub(super) fn configure(config: &WindowConfig, acceleration: bool) -> WindowConfig {
    let mut config = config.clone();
    config.visible = false;
    if !acceleration {
        let args = config.additional_browser_args.get_or_insert_with(|| {
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection".into()
        });
        if !args.split_ascii_whitespace().any(|v| v == "--disable-gpu") {
            args.push_str(" --disable-gpu");
        }
    }
    config
}
