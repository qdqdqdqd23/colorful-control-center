use super::*;

fn pair() -> Vec<Step> {
    vec![
        Step::Key {
            scan_code: 0xe01d,
            pressed: true,
            delay_after_ms: 17,
        },
        Step::Key {
            scan_code: 0xe01d,
            pressed: false,
            delay_after_ms: 29,
        },
    ]
}

fn config(action: Action) -> Configuration {
    Configuration {
        devices: vec![DeviceSettings {
            device: Device::Keyboard,
            enabled: true,
            bindings: vec![Binding {
                trigger: 30,
                action,
            }],
        }],
    }
}

#[test]
fn keyboard_actions_keep_extended_scan_codes_and_delays() {
    let cfg = config(Action::Keys { steps: pair() });
    validate(&cfg).unwrap();
    assert!(matches!(
        &cfg.devices[0].bindings[0].action,
        Action::Keys { steps } if steps[0] == pair()[0]
    ));
    let pause = config(Action::Keys {
        steps: vec![
            Step::Key {
                scan_code: PAUSE_SCAN_CODE,
                pressed: true,
                delay_after_ms: 3,
            },
            Step::Key {
                scan_code: PAUSE_SCAN_CODE,
                pressed: false,
                delay_after_ms: 0,
            },
        ],
    });
    validate(&pause).unwrap();
    assert!(validate_code(Device::Keyboard, 0xe077).is_err());
    assert!(validate_code(Device::Keyboard, 0xe078).is_err());
}

#[test]
fn mouse_triggers_and_actions_restrict_to_the_five_supported_buttons() {
    for button in [1, 4, 16, 64, 256] {
        let cfg = Configuration {
            devices: vec![DeviceSettings {
                device: Device::Mouse,
                enabled: false,
                bindings: vec![Binding {
                    trigger: button,
                    action: Action::Keys {
                        steps: vec![Step::MouseClick {
                            button,
                            make_delay_ms: 3,
                            break_delay_ms: 4,
                        }],
                    },
                }],
            }],
        };
        validate(&cfg).unwrap();
    }
    for button in [0, 2, 3, 255] {
        assert!(validate_code(Device::Mouse, button).is_err());
    }
}

#[test]
fn text_macros_preserve_unicode_and_reject_empty_or_embedded_nulls() {
    let click = Click {
        scan_code: 0x1d,
        make_delay_ms: 1,
        break_delay_ms: 2,
    };
    validate(&config(Action::Text {
        text: "中文🌀".into(),
        before: vec![click.clone()],
        after: vec![click],
    }))
    .unwrap();
    for text in ["", "a\0b"] {
        assert!(
            validate(&config(Action::Text {
                text: text.into(),
                before: vec![],
                after: vec![],
            }))
            .is_err()
        );
    }
}

#[test]
fn direct_program_launch_requires_a_complete_path_without_an_event_number() {
    validate(&config(Action::Launch {
        path: r"C:\Apps\Editor.exe".into(),
    }))
    .unwrap();
    for path in ["", "a\0b", r"C:\", "editor.exe", r"C:editor.exe", r"C:\run.cmd", r"C:\app.exe -v"] {
        assert!(validate(&config(Action::Launch { path: path.into() })).is_err());
    }
}

#[test]
fn exact_sequence_capacity_is_accepted_and_unbalanced_steps_are_rejected() {
    let steps: Vec<_> = (0..128).flat_map(|_| pair()).collect();
    validate_steps(&steps).unwrap();
    let mut too_many = steps;
    too_many.extend(pair());
    assert!(validate_steps(&too_many).is_err());
    assert!(validate_steps(&[]).is_err());
    assert!(validate_steps(&pair()[..1]).is_err());
    assert!(validate_steps(&pair()[1..]).is_err());
    let steps = vec![pair()[0].clone(), pair()[0].clone(), pair()[1].clone()];
    validate_steps(&steps).unwrap();
}

#[test]
fn duplicate_devices_triggers_and_reserved_prefixes_are_rejected() {
    let mut cfg = config(Action::Disable);
    cfg.devices.push(cfg.devices[0].clone());
    assert!(validate(&cfg).is_err());
    let mut cfg = config(Action::Disable);
    let duplicate = cfg.devices[0].bindings[0].clone();
    cfg.devices[0].bindings.push(duplicate);
    assert!(validate(&cfg).is_err());
    for code in [0, 0xe077, 0xe078] {
        let mut cfg = config(Action::Disable);
        cfg.devices[0].bindings[0].trigger = code;
        assert!(validate(&cfg).is_err());
    }
}

#[test]
fn delay_values_keep_the_full_u32_range() {
    let cfg = config(Action::Keys {
        steps: vec![
            Step::Key {
                scan_code: 1,
                pressed: true,
                delay_after_ms: u32::MAX,
            },
            Step::Key {
                scan_code: 1,
                pressed: false,
                delay_after_ms: 0,
            },
        ],
    });
    validate(&cfg).unwrap();
}
