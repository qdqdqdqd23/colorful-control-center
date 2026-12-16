use super::*;
use crate::hal::oem_dchu::Dchu;
use ccc_core::msr::{
    MSR_PKG_POWER_LIMIT, MSR_PLATFORM_ENERGY_STATUS, MSR_RAPL_POWER_UNIT, MsrAccess,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

unsafe extern "system" fn unused_get(_: i32, _: *mut u8) -> i32 {
    0
}
unsafe extern "system" fn settings(page: i32, offset: i32, len: i32, out: *mut u8) -> i32 {
    if (page, offset, len) == (1, 1, 1) {
        unsafe { out.write(2) };
        return 4096;
    }
    0
}
unsafe extern "system" fn unused_set(_: i32, _: *const u8, _: i32) -> i32 {
    0
}
unsafe extern "system" fn unused_write(_: i32, _: i32, _: i32, _: *const u8) -> i32 {
    0
}

#[derive(Default)]
struct ReadOnly {
    energy_reads: AtomicUsize,
}

impl MsrAccess for ReadOnly {
    fn read(&self, address: u32) -> Result<u64, String> {
        match address {
            MSR_RAPL_POWER_UNIT => Ok(3 | (14 << 8)),
            MSR_PKG_POWER_LIMIT => Ok(480 | (720 << 32)),
            MSR_PLATFORM_ENERGY_STATUS => {
                Ok(self.energy_reads.fetch_add(1, Ordering::Relaxed) as u64)
            }
            _ => panic!("unexpected read"),
        }
    }

    fn write(&self, _: u32, _: u64) -> Result<(), String> {
        panic!("unexpected write")
    }
}

fn hardware() -> (Hal, Arc<ReadOnly>) {
    let registers = Arc::new(ReadOnly::default());
    let dchu = Dchu::test_io(unused_get, settings, unused_set, unused_write);
    (
        Hal::test_instance(dchu).with_test_msr(registers.clone()),
        registers,
    )
}

#[test]
fn budget_device_inspection_preserves_cpu_when_gpu_is_suspended_and_ac_is_unknown() {
    let (hal, registers) = hardware();
    hal.suspend_gpu(true).unwrap();
    let mut sampler = Sampler::default();
    let mut device = Native::new(&hal, &mut sampler, &|| Ok(()));
    let view = device.inspect().unwrap();
    assert_eq!(view.ac_online, None);
    assert_eq!(view.mode, Some(2));
    assert_eq!(
        view.cpu.unwrap().limits,
        Limits {
            pl1_w: 60.0,
            pl2_w: 90.0
        }
    );
    assert!(view.cpu_issue.is_none());
    assert!(view.gpu.is_none() && view.gpu_issue.unwrap().contains("暂停"));
    assert_eq!(registers.energy_reads.load(Ordering::Relaxed), 0);
    let rejected = device.set_gpu("GPU-A", 95_000, 90_000).unwrap_err();
    assert!(rejected.is::<NotWritten>());
}

#[test]
fn budget_device_caches_preview_but_reads_fresh_for_feedback() {
    let (hal, registers) = hardware();
    let mut sampler = Sampler::default();
    let mut device = Native::new(&hal, &mut sampler, &|| Ok(()));
    assert_eq!(device.preview_sample(), Sample::Sampling);
    assert_eq!(device.preview_sample(), Sample::Sampling);
    assert_eq!(registers.energy_reads.load(Ordering::Relaxed), 1);
    let _ = device.sample();
    assert_eq!(registers.energy_reads.load(Ordering::Relaxed), 2);
    let previous = Instant::now();
    let measured = Sample::Measured {
        watts: 50.0,
        elapsed: Duration::from_secs(1),
    };
    sampler.last = Some((previous - Duration::from_secs(4), measured));
    assert_eq!(sampler.latest(), Sample::Unavailable);
    sampler.last = Some((previous, measured));
    assert_eq!(sampler.latest(), measured);
    Native::new(&hal, &mut sampler, &|| Ok(())).reset_sampling();
    assert_eq!(sampler.latest(), Sample::Unavailable);
    assert_eq!(
        Native::new(&hal, &mut sampler, &|| Ok(())).sample(),
        Sample::Sampling
    );
    assert_eq!(registers.energy_reads.load(Ordering::Relaxed), 3);
}

#[test]
fn budget_idle_sampler_releases_an_expired_session_and_starts_from_a_fresh_baseline() {
    let (hal, registers) = hardware();
    let mut sampler = Sampler::default();
    assert_eq!(sampler.preview_sample(&hal), Sample::Sampling);
    let at = sampler.last.unwrap().0;
    sampler.last = Some((at, Sample::Unavailable));
    sampler.release_if_stale(at + Duration::from_millis(2999));
    assert_eq!(sampler.last, Some((at, Sample::Unavailable)));
    sampler.release_if_stale(at + Duration::from_secs(3));
    assert!(sampler.last.is_none());
    assert_eq!(sampler.preview_sample(&hal), Sample::Sampling);
    assert_eq!(registers.energy_reads.load(Ordering::Relaxed), 2);
}

#[test]
fn budget_ownership_blocks_overlapping_cpu_tuning_and_allows_other_fields() {
    use crate::powerctl::runtime::{Plan, Settings};
    let (hal, _) = hardware();
    let pl1 = Settings {
        pl1_w: Some(60.0),
        ..Settings::default()
    };
    let pl2 = Settings {
        pl2_w: Some(90.0),
        ..Settings::default()
    };
    hal.budget_cpu_fields.store(
        ccc_core::msr::power_field_mask(false, true),
        Ordering::Release,
    );
    let refusal = Plan::prepare(&hal, pl2).err().expect("PL2 is managed");
    assert!(refusal.to_string().contains("插电功耗分配"));
    Plan::prepare(&hal, pl1).unwrap();
    hal.budget_cpu_fields.store(0, Ordering::Release);
    Plan::prepare(&hal, pl2).unwrap();
}

#[test]
fn budget_device_refuses_an_interruption_between_cpu_preflight_and_the_actual_write() {
    let (hal, _) = hardware();
    let mut sampler = Sampler::default();
    let checks = std::cell::Cell::new(0);
    let barrier = || {
        checks.set(checks.get() + 1);
        anyhow::ensure!(checks.get() == 1, "供电状态已发生变化");
        Ok(())
    };
    let mut device = Native::new(&hal, &mut sampler, &barrier);
    let initial = device.inspect().unwrap().cpu.unwrap();
    assert_eq!(checks.get(), 0);
    let error = device
        .set_cpu(
            &initial,
            Limits {
                pl1_w: 55.0,
                pl2_w: 85.0,
            },
        )
        .unwrap_err();
    assert!(error.is::<NotWritten>());
    assert_eq!(checks.get(), 2);
}
