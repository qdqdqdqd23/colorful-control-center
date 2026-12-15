use super::*;

#[test]
fn factory_rpm_profile_is_archivable_but_blocked_before_manual_or_background_execution() {
    let fixture = Fixture::new();
    let original = install_rpm_tables(&fixture);
    fixture.device.0.lock().unwrap().fan_mode = 6;
    let profile = fanctl::read_profile(&fixture.hal).unwrap();
    let mut settings = ProfileSettings::default();
    crate::profiles::model::capture_fan(&profile, &mut settings, false).unwrap();
    crate::profiles::validate(&settings).unwrap();
    let preview = review::preview_manual(&fixture.hal, &fixture.gpu, fixture.devices(), &settings).unwrap();
    assert!(preview.blocked.unwrap().contains("20–100%"));
    let context = fixture.devices().mode_context(&fixture.hal, &fixture.gpu).unwrap();
    assert!(crate::profiles::preview_authorization(&context, &settings).is_err());
    assert!(apply_settings(&fixture.hal, &fixture.gpu, fixture.devices(), &settings).is_err());
    let device = fixture.device.0.lock().unwrap();
    assert_eq!(device.policy_tables[&40], original);
    assert!(device.events.is_empty());
}

#[test]
fn returning_to_custom_keeps_firmware_tables_until_explicit_draft_selection() {
    let f = Fixture::new();
    let factory = install_rpm_tables(&f);
    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().join("draft.json"));
    let _gate = f.hal.begin_write().unwrap();
    let mut points = fanctl::read_profile(&f.hal).unwrap().rpm_fans[0].curve;
    let save = |points| {
        let revision = store.read(&f.hal).unwrap().custom.unwrap().revision;
        store
            .save(
                &f.hal,
                &revision,
                Curves::RpmTable {
                    curves: [("cpu".into(), points)].into(),
                },
            )
            .unwrap();
    };
    points.points[0].rpm = 1000;
    points.points[0].down_rpm = 1000;
    save(points);
    store.select_mode(&f.hal, 6).unwrap();
    points.points[0].rpm = 1250;
    points.points[0].down_rpm = 1250;
    save(points);
    powerctl::mode::checkpoint(&f.hal, 2)
        .unwrap()
        .execute(&f.hal)
        .unwrap();
    f.device.0.lock().unwrap().policy_tables.insert(40, factory);
    let back = powerctl::mode::checkpoint(&f.hal, 3).unwrap();
    assert_eq!(back.target.fan.mode(), Some(6));
    back.execute(&f.hal).unwrap();
    let actual = fanctl::read_profile(&f.hal).unwrap();
    assert_eq!(actual.rpm_fans[0].curve.points[0].rpm, 0);
    assert!(store.read(&f.hal).unwrap().custom.unwrap().pending);
    store.select_mode(&f.hal, 6).unwrap();
    assert_eq!(fanctl::read_profile(&f.hal).unwrap().rpm_fans[0].curve, points);
    assert!(!store.read(&f.hal).unwrap().custom.unwrap().pending);
    let d = f.device.0.lock().unwrap();
    assert_eq!(d.policy_tables[&40][128..240], factory[128..240]);
}

#[test]
fn unreadable_rpm_table_blocks_custom_but_full_speed_stays_available() {
    let f = Fixture::new();
    install_rpm_tables(&f);
    f.device.0.lock().unwrap().policy_tables.remove(&40);
    let _gate = f.hal.begin_write().unwrap();
    let profile = fanctl::read_profile(&f.hal).unwrap();
    assert!(profile.curve_read_error.is_some());
    assert!(fanctl::set_mode(&f.hal, 6).is_err());
    assert!(f.device.0.lock().unwrap().events.is_empty());
    assert_eq!(fanctl::set_mode(&f.hal, 1).unwrap(), 1);
}

#[test]
fn changed_firmware_table_rejects_stale_preflight() {
    let f = Fixture::new();
    install_rpm_tables(&f);
    let _gate = f.hal.begin_write().unwrap();
    let mut points = fanctl::read_profile(&f.hal).unwrap().rpm_fans[0].curve;
    points.points[0].rpm = 1000;
    points.points[0].down_rpm = 1000;
    fanctl::rpm::apply(&f.hal, &[("cpu".into(), points)].into()).unwrap();
    let plan = powerctl::mode::checkpoint(&f.hal, 3).unwrap();
    points.points[0].rpm = 1250;
    points.points[0].down_rpm = 1250;
    fanctl::rpm::edit(&f.hal, &[("cpu".into(), points)].into()).unwrap();
    f.device.0.lock().unwrap().events.clear();
    assert!(plan.execute(&f.hal).is_err());
    assert!(f.device.0.lock().unwrap().events.is_empty());
}
