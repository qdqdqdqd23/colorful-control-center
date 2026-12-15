use super::*;
use crate::profiles::{self, ProfileFile, ProfileGroup};
use ccc_core::fan::oem_duty_byte;

fn offset(pct: u8) -> ProfileSettings {
    ProfileSettings {
        fan_offset_pct: Some(pct),
        ..Default::default()
    }
}

#[test]
fn portable_fan_capture_preserves_distinct_editable_offsets_and_omits_inactive_ones() {
    let f = Fixture::new();
    let _gate = f.hal.begin_write().unwrap();
    let capture = |mode, pct| {
        {
            let mut state = f.device.0.lock().unwrap();
            state.fan_mode = mode;
            state.offset_raw = oem_duty_byte(f64::from(pct));
            state.pages[4][7] = pct;
        }
        let mut fields = ProfileSettings::default();
        profiles::model::capture_fan(&fanctl::read_profile(&f.hal).unwrap(), &mut fields, false)
            .unwrap();
        serde_json::to_value(fields).unwrap()
    };
    for (mode, pct) in [(0, 30), (0, 60), (0, 0)] {
        let fields = capture(mode, pct);
        assert_eq!(fields["fanMode"], mode);
        assert_eq!(fields["fanOffsetPct"], pct);
    }
    assert!(capture(1, 60).get("fanOffsetPct").is_none());
    assert!(f.device.0.lock().unwrap().events.is_empty());
}

#[test]
fn import_and_background_authorization_bind_only_explicit_portable_offset_targets() {
    let mut file = ProfileFile {
        version: 1,
        name: "Offset".into(),
        saved_at_ms: 1,
        settings: ProfileSettings {
            fan_mode: Some(0),
            ..Default::default()
        },
    };
    let previous = profiles::authorization::Binding::reviewed(&file, None).unwrap();
    assert_eq!(
        previous.digest,
        "f8043975be0cb9e417a6e47e38528f857f6044b6ea6196f0d1110f4b1378b16b"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Offset.json");
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let mut obsolete = previous.clone();
    obsolete.digest = "d6497a79e44e3ebfa7fe1f576324b81b47f0fc0915379fefba86958d851759d5".into();
    assert!(obsolete.load(dir.path()).is_err());
    assert!(
        previous
            .load(dir.path())
            .unwrap()
            .settings
            .fan_offset_pct
            .is_none()
    );
    file.settings = offset(30);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    assert!(previous.load(dir.path()).is_err());
    let bound = profiles::authorization::Binding::reviewed(&file, None).unwrap();
    assert_eq!(
        ProfileGroup::captured(&bound.load(dir.path()).unwrap().settings),
        [ProfileGroup::Performance]
    );
    file.settings = offset(60);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    assert!(bound.load(dir.path()).is_err());
    let mut json = serde_json::to_value(&file).unwrap();
    for fields in [
        serde_json::json!({"fanOffsetPct":-1}),
        serde_json::json!({"fanOffsetPct":101}),
        serde_json::json!({"fanOffsetPct":1.5}),
        serde_json::json!({"fanOffsetPct":30,"fanMode":6}),
        serde_json::json!({"fanOffsetPct":30,"fanMode":1}),
        serde_json::json!({"fanOffsetPct":30,"fanRpmCurves":{}}),
        serde_json::json!({"fanOffsetPct":30,"fanSoftwareCurves":{}}),
    ] {
        json["settings"] = fields;
        assert!(profiles::import(&json.to_string()).is_err());
    }
    for fields in [
        serde_json::json!({"fanOffsetPct":0}),
        serde_json::json!({"fanOffsetPct":100,"fanMode":8}),
    ] {
        json["settings"] = fields;
        assert!(profiles::import(&json.to_string()).is_ok());
    }
}

#[test]
fn portable_offset_applies_after_requested_mode_even_from_an_ineligible_source() {
    let f = Fixture::new();
    f.device.0.lock().unwrap().fan_mode = 6;
    let mut settings = offset(60);
    let blocked = review::preview_manual(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    assert!(blocked.blocked.unwrap().contains("加速偏移"));
    assert!(f.device.0.lock().unwrap().events.is_empty());
    settings.fan_mode = Some(0);
    let preview = review::preview_manual(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    assert!(preview.blocked.is_none() && preview.fan_offset_review.is_some());
    let steps = apply_settings(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    assert!(steps.iter().all(|s| s.ok));
    let state = f.device.0.lock().unwrap();
    assert_eq!(state.fan_mode, 0);
    assert_eq!(state.offset_raw, oem_duty_byte(60.0));
    assert_eq!(state.pages[4][7], 60);
}

#[test]
fn independent_offset_restores_only_its_exact_raw_byte_and_saved_slot_after_later_failure() {
    let f = Fixture::new();
    {
        let mut state = f.device.0.lock().unwrap();
        state.bios[20] |= 0x40;
        state.offset_raw = 76;
        state.pages[4][7] = 15;
        state.pages[4][74..78].copy_from_slice(&[2, 3, 4, 19]);
        state.fail_gpu = true;
    }
    let settings = ProfileSettings {
        gpu: Some(crate::gpuctl::GpuClockSettings {
            core_offset_mhz: Some(60),
            mem_offset_mhz: None,
        }),
        ..offset(60)
    };
    let steps = apply_settings(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    assert!(steps.iter().any(|s| s.step == "风扇加速偏移" && s.ok));
    assert!(steps.iter().any(|s| s.step == "恢复风扇加速偏移" && s.ok));
    let state = f.device.0.lock().unwrap();
    assert_eq!(state.offset_raw, 76);
    assert_eq!(state.pages[4][7], 15);
    assert_eq!(&state.pages[4][74..78], &[2, 3, 4, 19]);
    assert!(
        !state
            .events
            .iter()
            .any(|s| s.starts_with("FAN_MODE:") || s.starts_with("PAGE4:5:"))
    );
}

#[test]
fn reviewed_offset_detects_drift_even_when_the_rounded_ec_percent_matches() {
    let f = Fixture::new();
    f.device.0.lock().unwrap().offset_raw = 76;
    let settings = offset(60);
    let preview = review::preview_manual(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    let expected = preview.fan_offset_review.unwrap();
    f.device.0.lock().unwrap().offset_raw = 77;
    let result = transact(
        &f.hal,
        &f.gpu,
        f.devices(),
        &settings,
        ModeReview::Confirmed {
            permission: None,
            mode: None,
            offset: Some(&expected),
            source: None,
            display: None,
            gpu_power: None,
            graphics_mode: None,
        },
    );
    assert!(result.err().unwrap().to_string().contains("前态"));
    assert!(f.device.0.lock().unwrap().events.is_empty());
}

#[test]
fn preset_and_portable_offset_apply_to_the_destination_slot() {
    let f = Fixture::new();
    {
        let mut state = f.device.0.lock().unwrap();
        state.bios[20] |= 0x40;
        state.pages[4][76] = 30;
        state.pages[4][77] = 58;
        state.pages[4][7] = 58;
        state.offset_raw = oem_duty_byte(58.0);
    }
    let settings = ProfileSettings {
        oem_power_mode: Some(2),
        ..offset(60)
    };
    let steps = apply_settings(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    assert!(
        steps.iter().all(|s| s.ok),
        "{:?}",
        steps.iter().map(|s| &s.message).collect::<Vec<_>>()
    );
    let state = f.device.0.lock().unwrap();
    assert_eq!(state.pages[1][1], 2);
    assert_eq!(
        (state.pages[4][7], state.pages[4][76], state.pages[4][77]),
        (60, 60, 58)
    );
}

#[test]
fn startup_and_automatic_applications_bind_the_explicit_offset_and_take_a_fresh_source() {
    use profiles::application::{Controller, Origin, Permission, Runtime};
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let file = ProfileFile {
        version: 1,
        name: "独立偏移".into(),
        saved_at_ms: 1,
        settings: offset(60),
    };
    std::fs::write(
        dir.path().join("独立偏移.json"),
        serde_json::to_vec(&file).unwrap(),
    )
    .unwrap();
    let binding = profiles::authorization::Binding::reviewed(&file, None).unwrap();
    let controller = Controller::default();
    for (origin, initial) in [
        (Origin::Startup, 30),
        (Origin::Ac, 20),
        (Origin::Resume, 45),
    ] {
        f.device.0.lock().unwrap().offset_raw = oem_duty_byte(f64::from(initial));
        let context = f.devices().mode_context(&f.hal, &f.gpu).unwrap();
        let (mode, offset) = profiles::preview::background(&context, &file.settings).unwrap();
        assert!(mode.is_none());
        let rule = binding.clone();
        let path = dir.path().to_owned();
        let report = controller
            .begin(
                Runtime {
                    origin,
                    permission: Some(Permission::new(move || rule.load(&path).map(|_| ()))),
                    hal: &f.hal,
                    gpu: &f.gpu,
                    devices: f.devices(),
                    dir: dir.path(),
                },
                &file,
                None,
                None,
                None,
                None,
                offset.as_ref(),
            )
            .unwrap();
        assert!(report.targets_applied);
        assert!(
            report
                .steps
                .iter()
                .any(|s| s.step == "风扇加速偏移" && s.ok)
        );
        assert_eq!(f.device.0.lock().unwrap().offset_raw, oem_duty_byte(60.0));
    }
}

#[test]
fn rpm_portable_profile_compensates_applied_points_when_a_later_target_fails() {
    let f = Fixture::new();
    let initial = fan_transaction_tests::install_rpm_tables(&f);
    let mut points = fanctl::rpm::read(&f.hal).unwrap()[0].curve;
    points.points[0].rpm = 1250;
    points.points[0].down_rpm = 1250;
    let curves = [("cpu".to_string(), points)].into();
    f.device.0.lock().unwrap().fail_gpu = true;
    let settings = ProfileSettings {
        fan_rpm_curves: Some(curves),
        gpu: Some(crate::gpuctl::GpuClockSettings {
            core_offset_mhz: Some(60),
            mem_offset_mhz: None,
        }),
        ..Default::default()
    };
    let steps = apply_settings(&f.hal, &f.gpu, f.devices(), &settings).unwrap();
    assert!(steps.iter().any(|s| s.step == "十级 RPM 曲线" && s.ok));
    assert!(
        steps
            .iter()
            .any(|s| s.step == "恢复风扇" && s.ok)
    );
    assert_eq!(f.device.0.lock().unwrap().policy_tables[&40], initial);
}
