use super::*;
use crate::hal::key_events::{InputEvent, KeyEvent, MouseEvent};
use ccc_core::keymap::{Action, Binding, Configuration, Device, DeviceSettings};
use mapping::{Compiled, State, Transition};
use std::{sync::Arc, time::Instant};

fn configuration(keyboard: bool, mouse: bool) -> Configuration {
    Configuration {
        devices: vec![
            DeviceSettings {
                device: Device::Keyboard,
                enabled: keyboard,
                bindings: vec![Binding {
                    trigger: 30,
                    action: Action::Disable,
                }],
            },
            DeviceSettings {
                device: Device::Mouse,
                enabled: mouse,
                bindings: vec![Binding {
                    trigger: 4,
                    action: Action::Disable,
                }],
            },
        ],
    }
}

fn key(scan: u16, down: bool, injected: bool) -> InputEvent {
    InputEvent::Key(KeyEvent {
        scan,
        down,
        injected,
        at: Instant::now(),
    })
}

fn mouse(button: u16, down: bool, injected: bool) -> InputEvent {
    InputEvent::Mouse(MouseEvent {
        button,
        down,
        injected,
    })
}

#[test]
fn configuration_roundtrips_with_one_revision_and_rejects_stale_writes() {
    let directory = tempfile::tempdir().unwrap();
    let controller = Controller::new(directory.path().join("keymap.json"));
    let initial = controller.read().unwrap();
    assert_eq!(initial.revision, "empty");
    assert_eq!(initial.configuration, model::empty_configuration());
    let target = configuration(true, false);
    controller
        .apply(&Request {
            expected_revision: initial.revision.clone(),
            configuration: target.clone(),
        })
        .unwrap();
    let applied = controller.read().unwrap();
    assert_eq!(applied.configuration, target);
    assert_ne!(applied.revision, initial.revision);
    assert!(
        controller
            .apply(&Request {
                expected_revision: initial.revision,
                configuration: configuration(false, true),
            })
            .is_err()
    );
    let loaded = store::FileStore(directory.path().join("keymap.json"))
        .load()
        .unwrap();
    assert_eq!(loaded.configuration(), target);
}

#[test]
fn mapping_consumes_only_the_matched_press_repeat_and_release() {
    let mut config = configuration(true, true);
    config.devices[0].bindings[0].action = Action::Text {
        text: "测试".into(), before: vec![], after: vec![],
    };
    let compiled = Arc::new(Compiled::new(&config).unwrap().unwrap());
    let mut state = State::new(compiled);
    assert!(matches!(state.handle(key(30, true, false)), Transition::Run(_)));
    assert!(matches!(state.handle(key(30, true, false)), Transition::Consume));
    assert!(matches!(state.handle(key(31, true, false)), Transition::Pass));
    assert!(matches!(state.handle(key(30, false, false)), Transition::Consume));
    assert!(matches!(state.handle(key(30, false, false)), Transition::Pass));
    assert!(matches!(state.handle(key(30, true, true)), Transition::Pass));
    assert!(matches!(state.handle(key(30, false, true)), Transition::Pass));
}

#[test]
fn overlapping_disabled_mouse_and_keyboard_inputs_are_consumed_independently() {
    let compiled = Arc::new(Compiled::new(&configuration(true, true)).unwrap().unwrap());
    let mut state = State::new(compiled);
    assert!(matches!(state.handle(mouse(4, true, false)), Transition::Consume));
    assert!(matches!(state.handle(key(30, true, false)), Transition::Consume));
    assert!(matches!(state.handle(key(30, false, false)), Transition::Consume));
    assert!(matches!(state.handle(mouse(4, false, false)), Transition::Consume));
    assert!(matches!(state.handle(mouse(4, true, true)), Transition::Pass));
    assert!(matches!(state.handle(mouse(4, false, true)), Transition::Pass));
}

#[test]
fn disabled_device_bindings_pass_through_unchanged() {
    let compiled = Arc::new(Compiled::new(&configuration(false, true)).unwrap().unwrap());
    let mut state = State::new(compiled);
    assert!(matches!(state.handle(key(30, true, false)), Transition::Pass));
    assert!(matches!(state.handle(mouse(4, true, false)), Transition::Consume));
    assert!(matches!(state.handle(mouse(4, false, false)), Transition::Consume));
}

#[test]
fn empty_enabled_groups_do_not_install_an_input_hook() {
    assert!(Compiled::new(&model::empty_configuration()).unwrap().is_none());
}
