use super::*;
use std::sync::{Arc, atomic::Ordering};
#[path = "gpu_application_tests.rs"]
mod application;

fn setup(enabled: bool) -> Fixture {
    let mut f = Fixture::new();
    f.enable_gpu_power();
    {
        let mut data = f.gpu_environment.io.0.lock().unwrap();
        data.device.enabled = enabled;
        data.device.problem = if enabled { 0 } else { 22 };
        data.device.automatic_power_off = !enabled;
        data.firmware = enabled;
    }
    f
}
fn wanted(f: &Fixture, enabled: bool) -> ProfileSettings {
    ProfileSettings {
        gpu_power: Some(f.gpu_target(enabled)),
        ..Default::default()
    }
}
fn apply(f: &Fixture, settings: &ProfileSettings) -> Vec<ApplyStep> {
    apply_settings(&f.hal, &f.gpu, f.devices(), settings).unwrap()
}
fn success(steps: &[ApplyStep]) {
    assert!(
        steps.iter().all(|step| step.ok),
        "{}",
        steps
            .iter()
            .map(|s| format!("{}:{}", s.step, s.message))
            .collect::<Vec<_>>()
            .join("；")
    );
}
#[test]
fn capture_preserves_off_mixed_policy_and_never_reads_disabled_gpu() {
    let f = setup(false);
    f.gpu_environment
        .io
        .0
        .lock()
        .unwrap()
        .device
        .automatic_power_off = false;
    let settings = crate::profiles::capture_current(&f.hal, &f.gpu, f.devices(), &crate::profiles::ProfileGroup::ALL).unwrap();
    let target = settings.gpu_power.as_ref().unwrap();
    assert!(!target.values.enabled);
    assert!(!target.values.automatic_power_off);
    assert!(settings.gpu.is_none());
    let decoded: ProfileSettings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert!(decoded == settings);
    assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 0);
}
#[test]
fn unsupported_device_is_not_captured_or_fabricated() {
    let f = Fixture::new();
    let settings = crate::profiles::capture_current(&f.hal, &f.gpu, f.devices(), &crate::profiles::ProfileGroup::ALL).unwrap();
    assert!(settings.gpu_power.is_none());
    assert!(settings.gpu.is_some());
}
#[test]
fn strict_target_rejects_unknown_aliases_invalid_instances_and_conflicts() {
    let f = setup(true);
    let mut settings = wanted(&f, false);
    let mut encoded = serde_json::to_value(&settings).unwrap();
    encoded["gpuPower"]["enabled"] = false.into();
    assert!(serde_json::from_value::<ProfileSettings>(encoded).is_err());
    settings.gpu_power.as_mut().unwrap().id = "PCI\\VEN_10DE\\OTHER".into();
    assert!(crate::profiles::validate(&settings).is_err());
    settings = wanted(&f, false);
    settings.gpu = Some(crate::gpuctl::GpuClockSettings {
        core_offset_mhz: Some(60),
        mem_offset_mhz: None,
    });
    assert!(apply_settings(&f.hal, &f.gpu, f.devices(), &settings).is_err());
    assert!(f.gpu_environment.io.0.lock().unwrap().events.is_empty());
}

#[test]
fn removed_fan_targets_are_rejected_even_in_profiles_with_a_dust_schedule() {
    for enabled in [true, false] {
        let f = setup(enabled);
        let firmware_schedule = [1, 1, 9, 0, 0];
        {
            let mut state = f.device.0.lock().unwrap();
            state.bios[0] = 1;
            state.bios[10] |= 128;
            state.pages[4][81..86].copy_from_slice(&firmware_schedule);
        }
        let mut settings = wanted(&f, true);
        settings.pl1_w = Some(77.0);
        let mut source = serde_json::to_value(crate::profiles::ProfileFile {
            version: 1,
            name: "旧风扇档案".into(),
            saved_at_ms: 0,
            settings,
        })
        .unwrap();
        source["settings"]["dustSchedule"] =
            serde_json::json!({"weekdays":0,"hour":0,"onResume":false});
        source["settings"]["fanSoftwareCurves"] = serde_json::json!({});
        assert!(crate::profiles::import(&source.to_string()).is_err());
        let state = f.device.0.lock().unwrap();
        assert_eq!(state.pages[4][81..86], firmware_schedule);
        assert!(state.events.is_empty());
        assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn unchanged_target_requires_no_authorization() {
    let f = setup(true);
    success(&apply(&f, &wanted(&f, true)));
    assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 0);
    assert!(f.gpu_environment.io.0.lock().unwrap().events.is_empty());
}
#[test]
fn disabled_gpu_is_enabled_before_driver_offsets_and_other_targets() {
    let f = setup(false);
    let mut settings = wanted(&f, true);
    settings.pl1_w = Some(77.0);
    settings.gpu = Some(crate::gpuctl::GpuClockSettings {
        core_offset_mhz: Some(60),
        mem_offset_mhz: None,
    });
    let steps = apply(&f, &settings);
    success(&steps);
    assert_eq!(steps[0].step, "开启独显与策略");
    assert!(f.gpu_environment.io.device().enabled);
    assert_eq!(f.device.0.lock().unwrap().gpu_khz, 60_000);
    assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 1);
}
#[test]
fn unavailable_driver_after_enable_restores_off_and_writes_no_other_targets() {
    let mut f = setup(false);
    f.gpu = GpuController::new();
    let mut settings = wanted(&f, true);
    settings.pl1_w = Some(77.0);
    settings.gpu = Some(crate::gpuctl::GpuClockSettings {
        core_offset_mhz: Some(60),
        mem_offset_mhz: None,
    });
    let steps = apply(&f, &settings);
    assert!(steps.iter().any(|s| !s.ok && s.step == "档案开启后复核"));
    assert!(steps.iter().any(|s| s.ok && s.step == "恢复本次独显状态"));
    assert!(!f.gpu_environment.io.device().enabled);
    assert!(f.device.0.lock().unwrap().events.is_empty());
}
#[test]
fn profile_shutdown_and_later_enable_each_request_authorization() {
    let f = setup(true);
    f.gpu_environment
        .io
        .0
        .lock()
        .unwrap()
        .device
        .automatic_power_off = true;
    success(&apply(&f, &wanted(&f, false)));
    assert!(f.hal.gpu_suspended());
    success(&apply(&f, &wanted(&f, true)));
    assert!(!f.hal.gpu_suspended());
    assert!(!f.gpu_environment.io.device().automatic_power_off);
    assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 2);
}
#[test]
fn later_failure_restores_original_power_then_raw_offsets_in_same_authorization() {
    let f = setup(true);
    {
        let mut data = f.gpu_environment.io.0.lock().unwrap();
        data.device.automatic_power_off = true;
        let device = f.device.clone();
        data.node_hook = Some(Arc::new(move |enabled| {
            let mut state = device.0.lock().unwrap();
            state.events.push(format!("POWER:{enabled}"));
            state.gpu_khz = 0;
        }));
    }
    f.device.0.lock().unwrap().fail_gpu = true;
    let before = f.gpu_environment.io.device();
    let mut settings = wanted(&f, true);
    settings.pl1_w = Some(77.0);
    settings.gpu = Some(crate::gpuctl::GpuClockSettings {
        core_offset_mhz: Some(60),
        mem_offset_mhz: None,
    });
    let steps = apply(&f, &settings);
    assert!(steps.iter().any(|s| !s.ok && s.step == "GPU 偏移"));
    assert_eq!(f.gpu_environment.io.device(), before);
    let state = f.device.0.lock().unwrap();
    assert_eq!(state.gpu_khz, 135_000);
    let power = state
        .events
        .iter()
        .rposition(|s| s == "POWER:true")
        .unwrap();
    let offsets = state
        .events
        .iter()
        .rposition(|s| s == "GPU:135000")
        .unwrap();
    assert!(offsets > power);
    assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 1);
}
#[test]
fn active_output_rejection_is_before_cpu_or_authorization() {
    let f = setup(true);
    f.gpu_environment.io.0.lock().unwrap().device.can_disable = false;
    let mut settings = wanted(&f, false);
    settings.pl1_w = Some(77.0);
    assert!(apply_settings(&f.hal, &f.gpu, f.devices(), &settings).is_err());
    assert!(f.device.0.lock().unwrap().events.is_empty());
    assert_eq!(f.gpu_environment.authorizations.load(Ordering::SeqCst), 0);
}

#[test]
fn shutdown_recovery_uses_offsets_reread_after_authorization() {
    let f = setup(true);
    f.display.enable();
    let source = f.device.clone();
    f.gpu_environment.io.0.lock().unwrap().authorize_hook = Some(Box::new(move || {
        source.0.lock().unwrap().gpu_khz = 222_500;
    }));
    let device = f.device.clone();
    let display = f.display.io.clone();
    f.gpu_environment.io.0.lock().unwrap().node_hook = Some(Arc::new(move |enabled| {
        device.0.lock().unwrap().gpu_khz = 0;
        if !enabled {
            display.0.lock().unwrap().displays[0].current.frequency = 144;
        }
    }));
    let mut settings = wanted(&f, false);
    settings.display = f.display.controller.capture().unwrap();
    let steps = apply(&f, &settings);
    assert!(steps.iter().any(|s| s.step == "显示刷新率复核" && !s.ok));
    assert!(f.gpu_environment.io.device().enabled);
    assert_eq!(f.device.0.lock().unwrap().gpu_khz, 222_500);
}
