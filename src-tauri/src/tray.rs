mod controls;
mod native;

use crate::{shutdown, window_lifecycle};
use anyhow::Result;
use native::{Action, MenuData, Tray};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

pub(crate) use controls::sample_tooltip;

#[derive(Serialize, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum NavigationRequest {
    Profile { name: String },
    Cooling,
}

#[derive(Default)]
struct Navigation {
    ready: bool,
    pending: Option<NavigationRequest>,
}

impl Navigation {
    fn take_ready(&mut self, connected: bool) -> Option<NavigationRequest> {
        self.ready |= connected;
        if self.ready {
            self.pending.take()
        } else {
            None
        }
    }
}

pub(crate) fn flush_navigation(app: &AppHandle, connected: bool) -> Result<()> {
    let request = app
        .state::<Mutex<Navigation>>()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take_ready(connected);
    if let Some(request) = request {
        app.emit_to("main", "tray-navigation-request", request)?;
    }
    Ok(())
}

pub(crate) fn start(app: &AppHandle) -> Result<()> {
    app.manage(Mutex::new(Navigation::default()));
    let handle = app.clone();
    let dispatch = move |action| match action {
        Action::Quit => shutdown::request(),
        Action::Control(control) => controls::dispatch(&handle, control),
        action if !shutdown::closing() => {
            let request = match action {
                Action::Profile(name) => Some(NavigationRequest::Profile { name }),
                Action::Cooling => Some(NavigationRequest::Cooling),
                _ => None,
            };
            if let Some(request) = request {
                handle
                    .state::<Mutex<Navigation>>()
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .pending = Some(request);
            }
            window_lifecycle::request(&handle);
        }
        _ => (),
    };
    let menu_handle = app.clone();
    app.manage(Tray::start(
        Some(tauri::utils::platform::WINDOWS_APP_ICON_RESOURCE_ID),
        dispatch,
        move || menu_data(&menu_handle),
        shutdown::closing,
    )?);
    Ok(())
}

fn menu_data(app: &AppHandle) -> MenuData {
    MenuData {
        controls: controls::menu_controls(app),
        profiles: match crate::profiles::list(app) {
            Ok(list) => Some(
                list.profiles
                    .into_iter()
                    .map(|profile| profile.name)
                    .collect(),
            ),
            Err(error) => {
                log::error!("[tray] 档案列表：{error:#}");
                None
            }
        },
    }
}

pub(crate) fn stop(app: &AppHandle) -> Result<()> {
    app.try_state::<Tray>().map_or(Ok(()), |tray| tray.stop())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_reveal_waits_for_listener_and_delivers_latest_navigation_once() {
        let mut navigation = Navigation {
            pending: Some(NavigationRequest::Cooling),
            ..Navigation::default()
        };
        assert!(navigation.take_ready(false).is_none());
        navigation.pending = Some(NavigationRequest::Profile {
            name: "办公".into(),
        });
        assert!(matches!(
            navigation.take_ready(true),
            Some(NavigationRequest::Profile { name }) if name == "办公"
        ));
        assert!(navigation.take_ready(true).is_none());
        navigation.pending = Some(NavigationRequest::Cooling);
        assert!(matches!(
            navigation.take_ready(false),
            Some(NavigationRequest::Cooling)
        ));
        assert!(navigation.take_ready(false).is_none());
    }
}
