use super::{Controller, model::*, read, shortcut, startup};
use std::{cell::RefCell, fs};

#[test]
fn complete_contract_round_trips_and_rejects_missing_unknown_and_invalid_values() {
    let value = serde_json::to_value(Preferences::default()).unwrap();
    assert_eq!(
        serde_json::from_value::<Preferences>(value.clone()).unwrap(),
        Preferences::default()
    );
    let mut missing = value.clone();
    missing.as_object_mut().unwrap().remove("motion");
    assert!(serde_json::from_value::<Preferences>(missing).is_err());
    let mut unknown = value;
    unknown["oldTheme"] = "light".into();
    assert!(serde_json::from_value::<Preferences>(unknown).is_err());
    let mut settings = Preferences::default();
    settings.interface_scale = 101;
    assert!(settings.validate().is_err());
    settings.interface_scale = 100;
    for invalid in ["", " leading", "a\"b", "bad;css", "bad\nfont", "a\\b"] {
        settings.interface_font = invalid.into();
        assert!(settings.validate().is_err(), "{invalid}");
    }
}

#[test]
fn existing_preferences_enable_oem_close_and_keep_the_saved_window_choice() {
    let mut value = serde_json::to_value(Preferences::default()).unwrap();
    value["startMinimized"] = true.into();
    value.as_object_mut().unwrap().remove("closeOemOnStartup");
    let settings = serde_json::from_value::<Preferences>(value).unwrap();
    assert!(settings.auto_close_oem);
    assert!(settings.start_minimized);
}

#[test]
fn runtime_oem_close_tracks_saved_switch_and_skips_unreadable_preferences() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let controller = Controller::new(path.clone());
    assert_eq!(controller.with_oem_auto_close(|| Ok(1)).unwrap(), Some(1));

    let disabled = Preferences {
        auto_close_oem: false,
        ..Preferences::default()
    };
    controller.save(disabled, |_| Ok(())).unwrap();
    let forbidden = || panic!("关闭开关后不得检查或结束进程");
    assert_eq!(
        controller.with_oem_auto_close::<()>(forbidden).unwrap(),
        None
    );
    assert_eq!(
        Controller::new(path.clone())
            .with_oem_auto_close::<()>(forbidden)
            .unwrap(),
        None
    );

    controller.save(Preferences::default(), |_| Ok(())).unwrap();
    assert_eq!(controller.with_oem_auto_close(|| Ok(2)).unwrap(), Some(2));
    fs::write(&path, b"{broken").unwrap();
    assert_eq!(
        Controller::new(path)
            .with_oem_auto_close::<()>(forbidden)
            .unwrap(),
        None
    );
}

#[test]
fn only_absent_files_receive_defaults_and_damaged_files_are_preserved() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    assert_eq!(read(&path).unwrap(), Preferences::default());
    let bytes = b"{broken";
    fs::write(&path, bytes).unwrap();
    let controller = Controller::new(path.clone());
    assert!(controller.snapshot().is_err());
    assert!(
        controller
            .save(Preferences::default(), |_| panic!(
                "must not apply from unknown baseline"
            ))
            .is_err()
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn saved_preferences_are_complete_persistent_and_restart_state_tracks_startup() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let controller = Controller::new(path.clone());
    let settings = Preferences {
        theme: Theme::Dark,
        interface_font: "Segoe UI".into(),
        interface_scale: 125,
        motion: Motion::Reduce,
        close_behavior: CloseBehavior::Exit,
        always_on_top: true,
        start_minimized: true,
        auto_close_oem: false,
        startup_page: StartupPage::LastVisited,
        global_shortcut: "shift+control+KeyK".into(),
        hardware_acceleration: false,
        runtime_log_level: LogLevel::Warn,
    };
    let applied = RefCell::new(Vec::new());
    let snapshot = controller
        .save(settings.clone(), |next| {
            applied.borrow_mut().push(next.clone());
            Ok(())
        })
        .unwrap();
    assert_eq!(*applied.borrow(), vec![settings.clone()]);
    assert!(snapshot.restart_required);
    assert_eq!(read(&path).unwrap(), settings);
    let restarted = Controller::new(path).snapshot().unwrap();
    assert_eq!(restarted.settings, settings);
    assert!(!restarted.restart_required);
}

#[test]
fn failed_desktop_application_restores_previous_state_without_publishing_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let controller = Controller::new(path.clone());
    let applied = RefCell::new(Vec::new());
    let next = Preferences {
        always_on_top: true,
        ..Preferences::default()
    };
    let result = controller.save(next, |settings| {
        applied.borrow_mut().push(settings.always_on_top);
        if settings.always_on_top {
            anyhow::bail!("occupied shortcut");
        }
        Ok(())
    });
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("occupied shortcut")
    );
    assert_eq!(*applied.borrow(), vec![true, false]);
    assert!(!path.exists());
    assert!(!controller.snapshot().unwrap().settings.always_on_top);
}

#[test]
fn failed_persistence_restores_desktop_and_preserves_existing_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let original = serde_json::to_vec(&Preferences::default()).unwrap();
    fs::write(&path, &original).unwrap();
    let controller = Controller::new(path.clone());
    let handle = RefCell::new(None);
    let calls = RefCell::new(Vec::new());
    let result = controller.save(
        Preferences {
            always_on_top: true,
            ..Preferences::default()
        },
        |settings| {
            calls.borrow_mut().push(settings.always_on_top);
            if settings.always_on_top {
                *handle.borrow_mut() = Some(
                    std::fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0)
                        .open(&path)
                        .unwrap(),
                );
            }
            Ok(())
        },
    );
    drop(handle);
    assert!(result.is_err());
    assert_eq!(*calls.borrow(), vec![true, false]);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn file_damage_after_startup_is_rejected_before_desktop_changes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let controller = Controller::new(path.clone());
    let damaged = b"{damaged after startup";
    fs::write(&path, damaged).unwrap();
    let result = controller.save(
        Preferences {
            always_on_top: true,
            ..Preferences::default()
        },
        |_| panic!("damaged preferences must not execute desktop changes"),
    );
    assert!(format!("{:#}", result.unwrap_err()).contains("软件偏好文件损坏"));
    assert_eq!(fs::read(path).unwrap(), damaged);
}

#[test]
fn external_file_changes_require_a_new_read_and_are_never_overwritten() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let controller = Controller::new(path.clone());
    let external = Preferences {
        theme: Theme::Dark,
        ..Preferences::default()
    };
    let bytes = serde_json::to_vec(&external).unwrap();
    fs::write(&path, &bytes).unwrap();
    let result = controller.save(
        Preferences {
            always_on_top: true,
            ..Preferences::default()
        },
        |_| panic!("stale preferences must not execute desktop changes"),
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("请重新读取后再保存")
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(Controller::new(path).snapshot().unwrap().settings, external);
}

#[test]
fn rollback_failure_remains_visible_with_original_saved_state() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preferences.json");
    let controller = Controller::new(path);
    let result = controller.save(
        Preferences {
            always_on_top: true,
            ..Preferences::default()
        },
        |_| anyhow::bail!("desktop failed"),
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("恢复原桌面偏好失败")
    );
    let snapshot = controller.snapshot().unwrap();
    assert!(!snapshot.settings.always_on_top);
    assert!(
        snapshot
            .desktop_error
            .unwrap()
            .contains("恢复原桌面偏好失败")
    );
}

#[test]
fn shortcut_validation_matches_recorded_physical_chords() {
    for value in [
        "",
        "control+KeyK",
        "shift+control+Space",
        "alt+Digit7",
        "super+F12",
    ] {
        assert!(shortcut::parse(value).is_ok(), "{value}");
    }
    for value in [
        "KeyK",
        "shift+KeyK",
        "Ctrl+K",
        "control+shift+KeyK",
        "control+Tab",
        "control+F13",
        " control+KeyK",
    ] {
        assert!(shortcut::parse(value).is_err(), "{value}");
    }
}

#[test]
fn silent_start_requires_valid_desktop_settings_and_no_reveal() {
    let snapshot = |silent, error| Some(super::Snapshot {
        settings: Preferences { start_minimized: silent, ..Preferences::default() },
        desktop_error: error,
        restart_required: false,
    });
    assert!(!startup::should_open(snapshot(true, None), false));
    assert!(startup::should_open(snapshot(true, None), true));
    assert!(startup::should_open(snapshot(false, None), false));
    assert!(startup::should_open(snapshot(true, Some("快捷键冲突".into())), false));
    assert!(startup::should_open(None, false));
}

#[test]
fn acceleration_preserves_browser_defaults_custom_arguments_and_hidden_creation() {
    let config = tauri::utils::config::WindowConfig::default();
    assert!(!startup::configure(&config, true).visible);
    assert!(
        startup::configure(&config, true)
            .additional_browser_args
            .is_none()
    );
    let disabled = startup::configure(&config, false);
    let args = disabled.additional_browser_args.as_ref().unwrap();
    assert!(args.contains("msSmartScreenProtection"));
    assert!(args.ends_with("--disable-gpu"));
    let configured = startup::configure(&disabled, false);
    assert_eq!(
        configured.additional_browser_args,
        disabled.additional_browser_args
    );
    let custom = tauri::utils::config::WindowConfig {
        additional_browser_args: Some("--custom-flag".into()),
        ..config
    };
    assert_eq!(
        startup::configure(&custom, false)
            .additional_browser_args
            .unwrap(),
        "--custom-flag --disable-gpu"
    );
}

#[test]
fn every_log_threshold_maps_to_the_actual_logger_filter() {
    assert_eq!(LogLevel::Debug.filter(), log::LevelFilter::Debug);
    assert_eq!(LogLevel::Info.filter(), log::LevelFilter::Info);
    assert_eq!(LogLevel::Warn.filter(), log::LevelFilter::Warn);
    assert_eq!(LogLevel::Error.filter(), log::LevelFilter::Error);
    assert_eq!(LogLevel::Silent.filter(), log::LevelFilter::Off);
}

use std::os::windows::fs::OpenOptionsExt;

#[test]
fn shortcut_conflicts_preserve_previous_binding_and_clear_unregisters_it() {
    let previous = shortcut::parse("control+KeyK").unwrap();
    let next = shortcut::parse("alt+KeyJ").unwrap();
    let mut active = shortcut::Active {
        key: previous,
        cleanup: None,
    };
    let result = shortcut::replace(
        &mut active,
        next,
        |_| anyhow::bail!("occupied"),
        |_| panic!("must retain previous"),
    );
    assert!(result.is_err());
    assert_eq!(active.key, previous);
    let freed = RefCell::new(Vec::new());
    shortcut::replace(
        &mut active,
        None,
        |_| panic!("clearing must not register"),
        |key| {
            freed.borrow_mut().push(key);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(*freed.borrow(), vec![previous.unwrap()]);
    assert!(active.key.is_none());
}

#[test]
fn shortcut_replacement_registers_before_release_and_tracks_failed_cleanup() {
    let previous = shortcut::parse("control+KeyK").unwrap();
    let next = shortcut::parse("alt+KeyJ").unwrap();
    let mut active = shortcut::Active {
        key: previous,
        cleanup: None,
    };
    let operations = RefCell::new(Vec::new());
    shortcut::replace(
        &mut active,
        next,
        |key| {
            operations.borrow_mut().push((true, key));
            Ok(())
        },
        |key| {
            operations.borrow_mut().push((false, key));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        *operations.borrow(),
        vec![(true, next.unwrap()), (false, previous.unwrap())]
    );
    assert_eq!(active.key, next);
    let error = shortcut::replace(
        &mut active,
        previous,
        |_| Ok(()),
        |_| anyhow::bail!("release failed"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("清理新快捷键失败"));
    assert_eq!(active.key, next);
    assert_eq!(active.cleanup, previous);
    shortcut::replace(
        &mut active,
        next,
        |_| panic!("no second registration"),
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(active.key, next);
    assert!(active.cleanup.is_none());
}
