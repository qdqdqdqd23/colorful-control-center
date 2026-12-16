use super::super::{Engine, Stage, record::Journal};
use super::fixture::{Rig, Write, limits, request};
use ccc_core::msr::power_field_mask;
use std::fs;

#[test]
fn partial_application_compensates_independent_domains_then_retries_after_restart() {
    let mut rig = Rig::new();
    let preview = rig
        .engine
        .preview(
            &mut rig.device,
            request(Some(limits(45.0, 75.0)), Some(120_000)),
        )
        .unwrap();
    rig.device.gpu_fault_after_write = true;
    rig.device.cpu_restore_fault = true;
    let error = rig
        .engine
        .start(&mut rig.device, preview.token)
        .unwrap_err()
        .to_string();
    assert!(error.contains("GPU 测试回读失败") && error.contains("CPU 测试恢复失败"));
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    assert_eq!(rig.device.gpu().requested_mw, Some(100_000));
    let remaining = Journal(rig.path.clone()).load().unwrap().unwrap();
    assert!(remaining.cpu.is_some() && remaining.gpu.is_none());
    let count = rig.device.writes.len();
    rig.engine = Engine::new(rig.path.clone());
    assert!(rig.engine.needs_tick());
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.writes[count..], [Write::CpuRestore]);
    assert_eq!(rig.device.cpu().limits, limits(60.0, 95.0));
    assert!(!rig.path.exists());
}

#[test]
fn restart_settles_a_partial_unverified_cpu_write_without_touching_unissued_gpu() {
    let mut rig = Rig::new();
    rig.device.edit_field(1 << 15, 0);
    let baseline = rig.device.cpu().clone();
    rig.engine
        .preview(
            &mut rig.device,
            request(Some(limits(45.0, 70.0)), Some(80_000)),
        )
        .unwrap();
    let mut record = rig.engine.pending.take().unwrap();
    let intended = baseline.with_limits(record.request.cpu.unwrap()).unwrap();
    record.cpu.as_mut().unwrap().attempt = Some(intended.clone());
    Journal(rig.path.clone())
        .replace(None, Some(&record))
        .unwrap();
    rig.device
        .edit_field(power_field_mask(true, false), intended.raw);
    rig.device.gpu().requested_mw = Some(80_000);
    rig.engine = Engine::new(rig.path.clone());
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.cpu().raw, baseline.raw);
    assert_eq!(rig.device.gpu().requested_mw, Some(80_000));
    assert_eq!(rig.device.writes, [Write::CpuRestore]);
    assert_eq!(rig.engine.status().stage, Stage::Idle);
}

#[test]
fn scope_change_never_writes_and_relinquishes_external_fields_permanently() {
    let mut rig = Rig::new();
    rig.start(request(Some(limits(45.0, 70.0)), Some(80_000)));
    let writes = rig.device.writes.len();
    rig.device.hw.ac_online = Some(false);
    rig.device.hw.mode = Some(1);
    let foreign = rig.device.cpu().with_limits(limits(48.0, 70.0)).unwrap();
    rig.device
        .edit_field(power_field_mask(true, false), foreign.raw);
    rig.device.gpu().requested_mw = Some(77_000);
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    assert!(
        rig.engine
            .status()
            .detail
            .unwrap()
            .contains("请接回交流电源")
    );
    assert_eq!(rig.device.writes.len(), writes);
    assert_eq!(
        rig.engine.reserved_cpu_fields(),
        power_field_mask(false, true)
    );
    rig.engine = Engine::new(rig.path.clone());
    assert_eq!(
        rig.engine.reserved_cpu_fields(),
        power_field_mask(false, true)
    );
    rig.device.hw.ac_online = Some(true);
    rig.engine.tick(&mut rig.device);
    assert!(
        rig.engine
            .status()
            .detail
            .unwrap()
            .contains("请切回原厂性能档位")
    );
    let incidental_match = rig.device.cpu().with_limits(limits(45.0, 70.0)).unwrap();
    rig.device
        .edit_field(power_field_mask(true, false), incidental_match.raw);
    rig.device.gpu().requested_mw = Some(80_000);
    rig.device.hw.mode = Some(2);
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.cpu().limits, limits(45.0, 95.0));
    assert_eq!(rig.device.gpu().requested_mw, Some(80_000));
    assert_eq!(rig.device.writes[writes..], [Write::CpuRestore]);
    assert!(!rig.path.exists());
}

#[test]
fn corrupt_or_replaced_journal_fails_closed_without_writing_hardware() {
    let mut rig = Rig::new();
    fs::write(&rig.path, br#"{"version":0}"#).unwrap();
    rig.engine = Engine::new(rig.path.clone());
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    assert!(rig.engine.status().detail.unwrap().contains("恢复记录"));
    rig.engine.tick(&mut rig.device);
    assert!(
        rig.engine
            .preview(&mut rig.device, request(None, Some(80_000)))
            .is_err()
    );
    assert!(rig.device.writes.is_empty());
    fs::remove_file(&rig.path).unwrap();
    assert!(rig.engine.needs_tick());
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.engine.status().stage, Stage::Idle);
    let id = rig.start(request(None, Some(80_000)));
    let saved = fs::read(&rig.path).unwrap();
    fs::write(&rig.path, b"invalid").unwrap();
    let count = rig.device.writes.len();
    assert!(rig.engine.stop(&mut rig.device, id).is_err());
    assert_eq!(rig.device.writes.len(), count);
    fs::write(&rig.path, saved).unwrap();
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.engine.status().stage, Stage::Idle);
}

#[test]
fn startup_only_recovers_the_verified_gpu_and_never_reapplies_a_session() {
    let mut rig = Rig::new();
    rig.start(request(None, Some(80_000)));
    rig.engine = Engine::new(rig.path.clone());
    rig.device.gpu().id = "GPU-other".into();
    rig.engine.tick(&mut rig.device);
    assert!(rig.engine.needs_tick());
    assert_eq!(rig.device.writes, [Write::Gpu(80_000)]);
    rig.device.gpu().id = "GPU-A".into();
    rig.device.hw.ac_online = None;
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    rig.device.hw.ac_online = Some(true);
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.writes, [Write::Gpu(80_000), Write::Gpu(100_000)]);
    assert_eq!(rig.engine.status().stage, Stage::Idle);
}

#[test]
fn conflicting_external_short_limit_blocks_only_the_still_owned_long_limit() {
    let mut rig = Rig::new();
    rig.start(request(Some(limits(45.0, 70.0)), Some(80_000)));
    let foreign = rig.device.cpu().with_limits(limits(45.0, 55.0)).unwrap();
    rig.device
        .edit_field(power_field_mask(false, true), foreign.raw);
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    assert!(
        rig.engine
            .status()
            .detail
            .unwrap()
            .contains("持续和短时上限的顺序")
    );
    assert_eq!(rig.device.cpu().limits, limits(45.0, 55.0));
    assert_eq!(rig.device.gpu().requested_mw, Some(100_000));
    let compatible = rig.device.cpu().with_limits(limits(45.0, 80.0)).unwrap();
    rig.device
        .edit_field(power_field_mask(false, true), compatible.raw);
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.cpu().limits, limits(60.0, 80.0));
    assert_eq!(rig.engine.status().stage, Stage::Idle);
}

#[test]
fn cpu_recovery_repairs_an_invalid_live_pair_without_overwriting_the_external_field() {
    let mut rig = Rig::new();
    let id = rig.start(request(Some(limits(45.0, 70.0)), None));
    let external = rig.device.cpu().with_limits(limits(80.0, 95.0)).unwrap();
    rig.device
        .edit_field(power_field_mask(true, false), external.raw);
    assert_eq!(rig.device.cpu().limits, limits(80.0, 70.0));
    rig.device.hw.cpu_issue = Some("CPU 持续与短时功耗上限的初始读数无效".into());
    rig.engine.stop(&mut rig.device, id).unwrap();
    assert_eq!(rig.device.cpu().limits, limits(80.0, 95.0));
    assert_eq!(
        rig.device.writes,
        [Write::Cpu(limits(45.0, 70.0)), Write::CpuRestore]
    );
    assert_eq!(rig.engine.status().stage, Stage::Idle);
    assert!(!rig.path.exists());
}

#[test]
fn mismatched_gpu_application_and_rollback_reads_remain_owned_after_restart() {
    let mut rig = Rig::new();
    let preview = rig
        .engine
        .preview(&mut rig.device, request(None, Some(80_000)))
        .unwrap();
    rig.device.gpu_readbacks.extend([79_500, 99_500]);
    let error = rig
        .engine
        .start(&mut rig.device, preview.token)
        .unwrap_err()
        .to_string();
    assert!(error.contains("79500 mW") && error.contains("99500 mW"));
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    let entry = Journal(rig.path.clone())
        .load()
        .unwrap()
        .unwrap()
        .gpu
        .unwrap();
    assert_eq!(entry.current, 99_500);
    assert_eq!(entry.attempt, None);
    rig.engine = Engine::new(rig.path.clone());
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.gpu().requested_mw, Some(100_000));
    assert_eq!(
        rig.device.writes,
        [Write::Gpu(80_000), Write::Gpu(100_000), Write::Gpu(100_000)]
    );
    assert!(!rig.path.exists());
}

#[test]
fn unknown_gpu_write_outcome_preserves_the_record_and_does_not_overwrite_a_third_value() {
    let mut rig = Rig::new();
    let preview = rig
        .engine
        .preview(&mut rig.device, request(None, Some(80_000)))
        .unwrap();
    rig.device.gpu_readbacks.push_back(79_500);
    rig.device.gpu_fault_after_write = true;
    let error = rig
        .engine
        .start(&mut rig.device, preview.token)
        .unwrap_err()
        .to_string();
    assert!(error.contains("GPU 测试回读失败") && error.contains("无法确认独显上次写入的结果"));
    rig.engine = Engine::new(rig.path.clone());
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    assert_eq!(rig.device.gpu().requested_mw, Some(79_500));
    assert!(rig.path.exists());
    rig.device.gpu().requested_mw = Some(100_000);
    rig.engine.tick(&mut rig.device);
    assert!(!rig.path.exists());
    assert_eq!(rig.device.writes, [Write::Gpu(80_000)]);
}

#[test]
fn a_failed_record_cleanup_cannot_reclaim_an_external_value_on_retry() {
    let mut rig = Rig::new();
    let id = rig.start(request(None, Some(80_000)));
    let saved = fs::read(&rig.path).unwrap();
    rig.device.gpu().requested_mw = Some(75_000);
    rig.device.corrupt_journal_on_inspection = Some(rig.path.clone());
    assert!(rig.engine.stop(&mut rig.device, id).is_err());
    assert_eq!(rig.engine.status().stage, Stage::Recovery);
    rig.device.gpu().requested_mw = Some(80_000);
    fs::write(&rig.path, saved).unwrap();
    rig.engine.tick(&mut rig.device);
    assert_eq!(rig.device.gpu().requested_mw, Some(80_000));
    assert_eq!(rig.device.writes, [Write::Gpu(80_000)]);
    assert_eq!(rig.engine.status().stage, Stage::Idle);
}
