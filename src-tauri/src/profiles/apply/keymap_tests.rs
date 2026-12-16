use super::*;
use ccc_core::keymap::{Action, Binding, Configuration, Device, DeviceSettings};

fn configuration(enabled: bool) -> Configuration {
    Configuration {
        devices: vec![
            DeviceSettings {
                device: Device::Keyboard,
                enabled,
                bindings: vec![Binding {
                    trigger: 30,
                    action: Action::Disable,
                }],
            },
            DeviceSettings {
                device: Device::Mouse,
                enabled: false,
                bindings: vec![Binding {
                    trigger: 4,
                    action: Action::Disable,
                }],
            },
        ],
    }
}

#[test]
fn capture_reads_only_the_application_owned_mapping_configuration() {
    let fixture = Fixture::new();
    let before = fixture.keymap.read().unwrap();
    let scopes = fixture
        .devices()
        .scopes(&fixture.hal, &fixture.gpu)
        .unwrap();
    let captured = scopes.keymap.capture().unwrap();
    assert_eq!(captured.configuration, before.configuration);
    assert!(!captured.configuration.devices[0].enabled);
    assert!(!captured.configuration.devices[1].enabled);
}

#[test]
fn profile_only_changes_saved_configuration_at_commit_and_rejects_stale_plans() {
    let fixture = Fixture::new();
    let before = fixture.keymap.read().unwrap();
    let target = crate::keymap::Target {
        configuration: configuration(true),
    };
    let scopes = fixture
        .devices()
        .scopes(&fixture.hal, &fixture.gpu)
        .unwrap();
    let plan = scopes.keymap.prepare(&target).unwrap();
    assert_eq!(scopes.keymap.capture().unwrap().configuration, before.configuration);
    scopes.keymap.commit(&plan).unwrap();
    assert!(scopes.keymap.commit(&plan).is_err());
    drop(scopes);
    assert_eq!(
        fixture.keymap.read().unwrap().configuration,
        target.configuration
    );
}

#[test]
fn incomplete_profile_mapping_is_rejected_without_changing_saved_state() {
    let fixture = Fixture::new();
    let before = fixture.keymap.read().unwrap();
    let target = crate::keymap::Target {
        configuration: Configuration {
            devices: vec![DeviceSettings {
                device: Device::Keyboard,
                enabled: true,
                bindings: Vec::new(),
            }],
        },
    };
    let scopes = fixture
        .devices()
        .scopes(&fixture.hal, &fixture.gpu)
        .unwrap();
    assert!(scopes.keymap.prepare(&target).is_err());
    drop(scopes);
    assert_eq!(
        fixture.keymap.read().unwrap().configuration,
        before.configuration
    );
}
