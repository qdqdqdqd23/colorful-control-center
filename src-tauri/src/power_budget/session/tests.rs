mod feedback;
mod fixture;
mod recovery;

use super::{Sample, Stage};
use ccc_core::msr::power_field_mask;
use fixture::{Rig, Write, average, limits, request};

#[test]
fn confirmed_transaction_uses_requested_gpu_limit_and_restores_exact_raw_cpu_fields() {
    let mut rig = Rig::new();
    rig.device.edit_field(1 << 15, 0);
    let baseline = rig.device.cpu().clone();
    let request = request(Some(limits(70.0, 100.0)), Some(80_000));
    let preview = rig.engine.preview(&mut rig.device, request).unwrap();
    assert_eq!(preview.gpu_before_mw, Some(100_000));
    assert_eq!(preview.gpu_id.as_deref(), Some("GPU-A"));
    assert!(rig.device.writes.is_empty());
    rig.device.gpu().enforced_mw = Some(65_000);
    rig.device.edit_field(1 << 24, 1 << 24);
    rig.engine.start(&mut rig.device, preview.token).unwrap();
    assert_eq!(
        rig.engine.reserved_cpu_fields(),
        power_field_mask(true, true)
    );
    assert_eq!(
        rig.device.writes,
        [Write::Gpu(80_000), Write::Cpu(limits(70.0, 100.0))]
    );
    assert!(rig.engine.stop(&mut rig.device, preview.token + 1).is_err());
    rig.engine.stop(&mut rig.device, preview.token).unwrap();
    assert_eq!(
        rig.device.writes[2..],
        [Write::CpuRestore, Write::Gpu(100_000)]
    );
    assert_eq!(rig.device.cpu().raw, baseline.raw | 1 << 24);
    assert_eq!(rig.engine.status().stage, Stage::Idle);
    assert_eq!(rig.engine.reserved_cpu_fields(), 0);
    assert!(!rig.path.exists());
    assert!(!rig.engine.needs_tick());
}

#[test]
fn domains_and_platform_are_independent_and_noops_do_not_write() {
    let mut rig = Rig::new();
    rig.device.hw.gpu = None;
    rig.device.hw.gpu_issue = Some("独显暂停".into());
    rig.device.sample = Sample::Unavailable;
    let id = rig.start(request(Some(limits(60.0, 95.0)), None));
    rig.engine.tick(&mut rig.device);
    rig.engine.stop(&mut rig.device, id).unwrap();
    assert!(rig.device.writes.is_empty());
    assert_eq!(rig.device.samples, 0);

    let mut rig = Rig::new();
    rig.device.hw.cpu = None;
    rig.device.hw.cpu_issue = Some("CPU 无访问权限".into());
    let id = rig.start(request(None, Some(75_000)));
    assert_eq!(rig.engine.reserved_cpu_fields(), 0);
    assert_eq!(rig.engine.status().applied_cpu, None);
    rig.engine.stop(&mut rig.device, id).unwrap();
    assert_eq!(rig.device.writes, [Write::Gpu(75_000), Write::Gpu(100_000)]);
}

#[test]
fn invalid_requests_fail_and_unavailable_gpu_request_is_never_replaced_by_enforced() {
    let mut rig = Rig::new();
    let invalid = [
        request(None, None),
        request(None, Some(10_000)),
        request(None, Some(u32::MAX)),
        request(Some(limits(80.0, 60.0)), None),
        request(Some(limits(34.0, 60.0)), None),
        request(Some(limits(f64::NAN, 60.0)), None),
        super::Request {
            average_target_w: Some(f64::INFINITY),
            ..average(45.0, 60.0)
        },
        super::Request {
            average_target_w: Some(0.0),
            ..average(45.0, 60.0)
        },
        super::Request {
            average_target_w: Some(120.0),
            ..request(None, Some(80_000))
        },
    ];
    for request in invalid {
        assert!(rig.engine.preview(&mut rig.device, request).is_err());
    }
    rig.device.gpu().requested_mw = Some(135_000);
    assert!(
        rig.engine
            .preview(&mut rig.device, request(None, Some(80_000)))
            .is_err()
    );
    rig.device.gpu().requested_mw = None;
    assert!(
        rig.engine
            .preview(&mut rig.device, request(None, Some(80_000)))
            .is_err()
    );
    rig.device.sample = Sample::Sampling;
    assert!(
        rig.engine
            .preview(&mut rig.device, average(45.0, 60.0))
            .is_err()
    );
    assert!(rig.device.writes.is_empty() && !rig.path.exists());
}

#[test]
fn preview_expires_on_replacement_power_mode_or_selected_device_change() {
    let mut rig = Rig::new();
    let r = request(Some(limits(45.0, 60.0)), Some(80_000));
    let first = rig
        .engine
        .preview(&mut rig.device, r.clone())
        .unwrap()
        .token;
    let second = rig
        .engine
        .preview(&mut rig.device, r.clone())
        .unwrap()
        .token;
    assert!(rig.engine.start(&mut rig.device, first).is_err());
    rig.device.hw.mode = Some(1);
    assert!(rig.engine.start(&mut rig.device, second).is_err());
    let preview = rig.engine.preview(&mut rig.device, r.clone()).unwrap();
    rig.device.hw.ac_online = Some(false);
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    rig.device.hw.ac_online = Some(true);
    let preview = rig.engine.preview(&mut rig.device, r.clone()).unwrap();
    rig.device.gpu().id = "GPU-B".into();
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    let preview = rig.engine.preview(&mut rig.device, r.clone()).unwrap();
    rig.device.gpu().max_mw = Some(125_000);
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    let preview = rig.engine.preview(&mut rig.device, r.clone()).unwrap();
    rig.device.edit_field(1 << 15, 0);
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    let preview = rig.engine.preview(&mut rig.device, r).unwrap();
    rig.engine.interrupt(&mut rig.device, "系统进入休眠");
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    assert!(rig.device.writes.is_empty() && !rig.path.exists());
}

#[test]
fn confirmed_cas_rejection_never_claims_an_external_write_to_the_same_target() {
    let mut rig = Rig::new();
    let preview = rig
        .engine
        .preview(&mut rig.device, request(None, Some(75_000)))
        .unwrap();
    rig.device.external_gpu_race = true;
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    assert_eq!(rig.device.gpu().requested_mw, Some(75_000));
    assert!(rig.device.writes.is_empty() && !rig.path.exists());
}

#[test]
fn unplugging_between_preview_confirmation_and_the_write_leaves_hardware_untouched() {
    let mut rig = Rig::new();
    let preview = rig
        .engine
        .preview(&mut rig.device, request(None, Some(80_000)))
        .unwrap();
    rig.device.unplug_on_inspection = Some(rig.device.inspections + 2);
    assert!(rig.engine.start(&mut rig.device, preview.token).is_err());
    assert_eq!(rig.device.hw.ac_online, Some(false));
    assert_eq!(rig.device.gpu().requested_mw, Some(100_000));
    assert!(rig.device.writes.is_empty() && !rig.path.exists());
}
