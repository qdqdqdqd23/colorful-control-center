use super::Fixture;
use crate::fanctl::custom::{Curves, ModeRequest, Store};
use ccc_core::fan::OemCurvePoints;

fn request(store: &Store, f: &Fixture, mode: u8) -> ModeRequest {
    let view = store.read(&f.hal).unwrap();
    ModeRequest {
        mode,
        expected_revision: view.mode_revision.unwrap(),
        custom_revision: (mode == 6).then(|| view.custom.unwrap().revision),
    }
}

fn draft(t2: f64) -> Curves {
    let points = OemCurvePoints {
        t2,
        d2: 40.0,
        t3: 85.0,
        d3: 80.0,
        ..Default::default()
    };
    Curves::TwoPoint {
        curves: [("cpu".into(), points.into())].into(),
    }
}

#[test]
fn manual_custom_selection_binds_the_displayed_draft_while_full_speed_ignores_it() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().join("custom.json"));
    let _write = f.hal.begin_write().unwrap();
    let original = f.device.0.lock().unwrap().fan_curves;
    let first = request(&store, &f, 6);
    store
        .save(&f.hal, &first.custom_revision.unwrap(), draft(65.0))
        .unwrap();
    let shown = request(&store, &f, 6);
    let full = request(&store, &f, 1);
    store
        .save(&f.hal, shown.custom_revision.as_ref().unwrap(), draft(70.0))
        .unwrap();
    let error = store.select_manual_mode(&f.hal, &shown).unwrap_err();
    assert!(error.to_string().contains("曲线配置已变化"));
    {
        let actual = f.device.0.lock().unwrap();
        assert_eq!(actual.fan_curves, original);
        assert!(actual.events.is_empty());
    }
    store.select_manual_mode(&f.hal, &full).unwrap();
    let fresh = request(&store, &f, 6);
    store.select_manual_mode(&f.hal, &fresh).unwrap();
    let actual = f.device.0.lock().unwrap();
    assert_eq!(actual.fan_curves[0][1], 70);
    assert_eq!(actual.fan_mode, 6);
}

#[test]
fn manual_mode_confirmation_rejects_an_external_preset_change() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().join("custom.json"));
    let _write = f.hal.begin_write().unwrap();
    let shown = request(&store, &f, 1);
    f.device.0.lock().unwrap().pages[1][1] = 2;
    assert!(
        store
            .select_manual_mode(&f.hal, &shown)
            .unwrap_err()
            .to_string()
            .contains("控制来源已变化")
    );
    assert!(f.device.0.lock().unwrap().events.is_empty());
}

#[test]
fn equal_live_rpm_draft_needs_no_write_and_never_claims_a_neighbor() {
    use crate::fanctl::{self, rpm};
    let f = Fixture::new();
    let original = super::fan_transaction_tests::install_rpm_tables(&f);
    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().join("custom.json"));
    let _write = f.hal.begin_write().unwrap();
    let profile = fanctl::read_profile(&f.hal).unwrap();
    let mut cpu = profile.rpm_fans[0].curve;
    let mut gpu = profile.rpm_fans[1].curve;
    cpu.points[0].rpm = 1000;
    cpu.points[0].down_rpm = 1000;
    gpu.points[0].rpm = 1250;
    gpu.points[0].down_rpm = 1250;
    rpm::apply(&f.hal, &[("gpu1".into(), gpu)].into()).unwrap();
    let table =
        ccc_core::rpm::encode_curve(original[..112].try_into().unwrap(), 0, 3, &cpu).unwrap();
    f.device
        .0
        .lock()
        .unwrap()
        .policy_tables
        .get_mut(&40)
        .unwrap()[..112]
        .copy_from_slice(&table);
    let seen = request(&store, &f, 6);
    store
        .save(
            &f.hal,
            &seen.custom_revision.unwrap(),
            Curves::RpmTable {
                curves: [("cpu".into(), cpu)].into(),
            },
        )
        .unwrap();
    assert!(!store.read(&f.hal).unwrap().custom.unwrap().pending);
    f.device.0.lock().unwrap().events.clear();
    store
        .select_manual_mode(&f.hal, &request(&store, &f, 6))
        .unwrap();
    assert!(!store.read(&f.hal).unwrap().custom.unwrap().pending);
    {
        let mut state = f.device.0.lock().unwrap();
        assert!(state.events.is_empty());
        state.policy_tables.get_mut(&40).unwrap()[128..240].copy_from_slice(&original[128..240]);
        state.fan_mode = 0;
    }
    let shown = store.read(&f.hal).unwrap().custom.unwrap();
    assert_eq!(
        shown.saved,
        Some(Curves::RpmTable {
            curves: [("cpu".into(), cpu)].into()
        })
    );
    store
        .select_manual_mode(&f.hal, &request(&store, &f, 6))
        .unwrap();
    let actual = fanctl::read_profile(&f.hal).unwrap();
    assert_eq!(
        (actual.rpm_fans[0].curve, actual.rpm_fans[1].curve),
        (cpu, profile.rpm_fans[1].curve)
    );
}
