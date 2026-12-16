use super::*;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};
static SHARED_FIXTURE: Mutex<()> = Mutex::new(());
static FAIL: AtomicBool = AtomicBool::new(false);
static MEMORY_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static MEMORY_FAIL: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn healthy_buffer(command: i32, output: *mut u8) -> i32 {
    let mut bytes = [0; 257];
    match command {
        12 => {
            bytes[16] = 100;
            bytes[18] = 60;
            bytes[21] = 55;
            bytes[6..8].copy_from_slice(&720u16.to_be_bytes());
            bytes[24] = 49;
            bytes[36..38].copy_from_slice(&480u16.to_be_bytes());
            bytes[40] = 38;
        }
        13 => {
            bytes[12] = 4;
            bytes[50] = 15;
        }
        _ => return 0,
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len());
    }
    command
}
unsafe extern "system" fn buffer(command: i32, output: *mut u8) -> i32 {
    if FAIL.load(Ordering::SeqCst) {
        return 0;
    }
    unsafe { healthy_buffer(command, output) }
}
unsafe extern "system" fn read(page: i32, offset: i32, length: i32, output: *mut u8) -> i32 {
    MEMORY_READS.fetch_add(1, Ordering::SeqCst);
    if MEMORY_FAIL.load(Ordering::SeqCst) {
        return 0;
    }
    let bytes = match (page, offset, length) {
        (6, 23, 4) => 2400i32.to_le_bytes().to_vec(),
        (6, 230, 2) => 3200u16.to_le_bytes().to_vec(),
        _ => return 0,
    };
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
    4096
}
unsafe extern "system" fn set(_: i32, _: *const u8, _: i32) -> i32 {
    0
}
unsafe extern "system" fn write(_: i32, _: i32, _: i32, _: *const u8) -> i32 {
    0
}

#[test]
fn package_and_platform_power_are_only_sampled_for_the_window() {
    use super::cpu_package_power::Reading;
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(healthy_buffer, read, set, write));
    let now = Instant::now();
    let mut display = DisplaySampling::default();
    let tray = hal.display_snapshot(&mut display, now, DisplayScope::Tray);
    for snapshot in [tray, hal.snapshot()] {
        assert_eq!(snapshot.cpu_package_power, Reading::Unavailable);
        assert_eq!(
            snapshot.platform_power,
            super::platform_power::Reading::Unavailable
        );
    }
    let window = hal.display_snapshot(&mut display, now, DisplayScope::Window);
    let payload = serde_json::to_value(window).unwrap();
    assert_eq!(
        payload["cpuPackagePower"],
        serde_json::json!({"kind": "notReported"})
    );
    assert!(payload.get("batteryPowerW").is_none());
}

#[test]
fn platform_power_uses_read_only_window_samples_and_restarts_its_baseline() {
    use super::platform_power::{Reading, Sampler};
    use ccc_core::msr::{MSR_PLATFORM_ENERGY_STATUS, MSR_RAPL_POWER_UNIT, MsrAccess};
    use std::sync::{Arc, atomic::AtomicU32};

    #[derive(Default)]
    struct Energy {
        counter: AtomicU32,
        reads: Mutex<Vec<u32>>,
    }
    impl MsrAccess for Energy {
        fn read(&self, address: u32) -> Result<u64, String> {
            self.reads.lock().unwrap().push(address);
            match address {
                MSR_RAPL_POWER_UNIT => Ok(14 << 8),
                MSR_PLATFORM_ENERGY_STATUS => Ok(u64::from(self.counter.load(Ordering::SeqCst))),
                _ => panic!("unexpected MSR read {address:x}"),
            }
        }
        fn write(&self, address: u32, _: u64) -> Result<(), String> {
            panic!("unexpected MSR write {address:x}")
        }
    }

    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let energy = Arc::new(Energy::default());
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(healthy_buffer, read, set, write))
        .with_test_msr(energy.clone());
    let mut display = DisplaySampling::default();
    let now = Instant::now();
    let _ = hal.snapshot();
    let _ = hal.display_snapshot(&mut display, now, DisplayScope::Tray);
    assert!(energy.reads.lock().unwrap().is_empty());
    let window = hal.display_snapshot(&mut display, now, DisplayScope::Window);
    assert_eq!(
        serde_json::to_value(window).unwrap()["platformPower"],
        serde_json::json!({"kind": "sampling"})
    );
    assert_eq!(
        *energy.reads.lock().unwrap(),
        [MSR_RAPL_POWER_UNIT, MSR_PLATFORM_ENERGY_STATUS]
    );

    let mut sampler = Sampler::default();
    assert_eq!(sampler.sample(&hal, || now), Reading::Sampling);
    energy.counter.store(2_097_152, Ordering::SeqCst);
    let elapsed = Duration::from_secs(1);
    let reading = sampler.sample(&hal, || now + elapsed);
    assert_eq!(
        reading,
        Reading::Measured {
            watts: 128.0,
            elapsed
        }
    );
    assert_eq!(
        serde_json::to_value(reading).unwrap(),
        serde_json::json!({"kind": "measured", "watts": 128.0})
    );
    sampler.stop();
    assert_eq!(
        sampler.sample(&hal, || now + Duration::from_secs(2)),
        Reading::Sampling
    );
}

#[test]
fn display_snapshots_read_current_mode_and_keep_other_readings_when_it_fails() {
    static MODE: AtomicU8 = AtomicU8::new(3);
    unsafe extern "system" fn read_mode(
        page: i32,
        offset: i32,
        length: i32,
        output: *mut u8,
    ) -> i32 {
        let mode = MODE.load(Ordering::SeqCst);
        if (page, offset, length) != (1, 1, 1) || mode == u8::MAX {
            return 0;
        }
        unsafe { output.write(mode) };
        4096
    }
    let io = oem_dchu::Dchu::test_io(healthy_buffer, read_mode, set, write);
    let hal = Hal::test_instance(io);
    let mut sampling = DisplaySampling::default();
    let now = Instant::now();
    assert!(hal.snapshot().oem_power_mode.is_none());
    assert_eq!(
        hal.display_snapshot(&mut sampling, now, DisplayScope::Window)
            .oem_power_mode,
        Some(3)
    );
    MODE.store(2, Ordering::SeqCst);
    let changed =
        serde_json::to_value(hal.display_snapshot(&mut sampling, now, DisplayScope::Window))
            .unwrap();
    assert_eq!(changed["oemPowerMode"], 2);
    MODE.store(4, Ordering::SeqCst);
    assert!(
        hal.display_snapshot(&mut sampling, now, DisplayScope::Window)
            .oem_power_mode
            .is_none()
    );
    MODE.store(u8::MAX, Ordering::SeqCst);
    let failed = hal.display_snapshot(&mut sampling, now, DisplayScope::Window);
    assert!(failed.oem_power_mode.is_none());
    assert_eq!(failed.fan.cpu.temp_c, Some(60.0));
    assert!(
        failed
            .warnings
            .iter()
            .any(|warning| warning.contains("当前模式读取失败"))
    );
}

#[test]
fn current_transport_failure_clears_availability_and_old_readings_then_can_recover() {
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(buffer, read, set, write));
    FAIL.store(false, Ordering::SeqCst);
    MEMORY_READS.store(0, Ordering::SeqCst);
    let first = hal.snapshot();
    assert!(first.dchu_available);
    assert_eq!(first.fan.cpu.temp_c, Some(60.0));
    assert_eq!(first.oem_memory.unwrap().reported_clock_mhz, Some(2400));
    assert_eq!(MEMORY_READS.load(Ordering::SeqCst), 2);
    FAIL.store(true, Ordering::SeqCst);
    let failed = hal.snapshot();
    assert!(!failed.dchu_available);
    assert!(failed.fan.cpu.temp_c.is_none());
    assert!(failed.fan.cpu.rpm.is_none());
    assert!(failed.fan.gpu2.rpm.is_none());
    assert!(failed.fan.sys.temp_c.is_none());
    assert!(failed.oem_memory.is_none());
    assert_eq!(MEMORY_READS.load(Ordering::SeqCst), 2);
    assert!(
        failed
            .warnings
            .iter()
            .any(|warning| warning.contains("传感读取失败"))
    );
    FAIL.store(false, Ordering::SeqCst);
    let recovered = hal.snapshot();
    assert!(recovered.dchu_available);
    assert_eq!(recovered.fan.cpu.temp_c, Some(60.0));
    assert_eq!(recovered.oem_memory.unwrap().reported_clock_mhz, Some(2400));
    assert_eq!(MEMORY_READS.load(Ordering::SeqCst), 4);
}

#[test]
fn tray_history_reads_temperature_without_mode_or_firmware_memory() {
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    FAIL.store(false, Ordering::SeqCst);
    MEMORY_READS.store(0, Ordering::SeqCst);
    MEMORY_FAIL.store(false, Ordering::SeqCst);
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(buffer, read, set, write));
    let mut sampling = DisplaySampling::default();
    let now = Instant::now();
    let tray = hal.display_snapshot(&mut sampling, now, DisplayScope::Tray);
    assert_eq!(tray.fan.cpu.temp_c, Some(60.0));
    assert!(tray.oem_power_mode.is_none());
    assert!(tray.oem_memory.is_none());
    assert_eq!(MEMORY_READS.load(Ordering::SeqCst), 0);

    let window = hal.display_snapshot(&mut sampling, now, DisplayScope::Window);
    assert!(window.oem_memory.is_some());
    assert_eq!(MEMORY_READS.load(Ordering::SeqCst), 3);
}

#[test]
fn display_cache_reads_two_warm_fields_and_refreshes_independently() {
    use std::cell::RefCell;
    #[derive(Default)]
    struct Fixture {
        calls: Vec<i32>,
        disconnected: bool,
        report_error: bool,
        clock: i32,
    }
    thread_local! { static DISPLAY: RefCell<Fixture> = RefCell::new(Fixture::default()); }
    unsafe extern "system" fn packet(command: i32, output: *mut u8) -> i32 {
        DISPLAY.with_borrow_mut(|fixture| {
            fixture.calls.push(command);
            if fixture.disconnected {
                0
            } else {
                unsafe { healthy_buffer(command, output) }
            }
        })
    }
    unsafe extern "system" fn settings(
        page: i32,
        offset: i32,
        length: i32,
        output: *mut u8,
    ) -> i32 {
        DISPLAY.with_borrow_mut(|fixture| {
            fixture.calls.push(offset);
            let bytes = match (page, offset, length) {
                (1, 1, 1) => vec![3],
                (6, 23, 4) if !fixture.report_error => fixture.clock.to_le_bytes().to_vec(),
                (6, 230, 2) => 3200u16.to_le_bytes().to_vec(),
                _ => return 0,
            };
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
            4096
        })
    }
    DISPLAY.with_borrow_mut(|fixture| fixture.clock = 2400);
    let take = || DISPLAY.with_borrow_mut(|fixture| std::mem::take(&mut fixture.calls));
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(packet, settings, set, write));
    let t = Instant::now();
    let mut sampling = DisplaySampling::default();
    let mut sample = |seconds| {
        hal.display_snapshot(
            &mut sampling,
            t + Duration::from_secs(seconds),
            DisplayScope::Window,
        )
    };
    assert_eq!(sample(0).oem_memory.unwrap().reported_clock_mhz, Some(2400));
    assert_eq!(take(), [1, 12, 13, 23, 230]);
    assert_eq!(sample(1).oem_memory.unwrap().reported_clock_mhz, Some(2400));
    assert_eq!(take(), [1, 12]);
    DISPLAY.with_borrow_mut(|fixture| fixture.report_error = true);
    let memory = sample(5).oem_memory.unwrap();
    assert_eq!(memory.reported_clock_mhz, None);
    assert_eq!(memory.reference_clock_mhz, Some(3200));
    assert_eq!(take(), [1, 12, 23]);
    DISPLAY.with_borrow_mut(|fixture| {
        fixture.report_error = false;
        fixture.clock = 2600;
    });
    assert_eq!(sample(6).oem_memory.unwrap().reported_clock_mhz, Some(2600));
    assert_eq!(take(), [1, 12, 23]);
    DISPLAY.with_borrow_mut(|fixture| fixture.disconnected = true);
    assert!(sample(7).oem_memory.is_none());
    assert_eq!(take(), [1, 12]);
    DISPLAY.with_borrow_mut(|fixture| {
        fixture.disconnected = false;
        fixture.clock = 2700;
    });
    assert_eq!(sample(8).oem_memory.unwrap().reported_clock_mhz, Some(2700));
    assert_eq!(take(), [1, 12, 13, 23, 230]);
    sample(38);
    assert_eq!(take(), [1, 12, 13, 23, 230]);
    hal.snapshot();
    assert_eq!(take(), [12, 13, 23, 230]);
}
#[test]
fn tooltip_temperature_does_not_read_fan_inventory_or_shared_memory() {
    use std::sync::atomic::AtomicUsize;
    static EXTRA_READS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn temperature_only(command: i32, output: *mut u8) -> i32 {
        if command != 12 {
            EXTRA_READS.fetch_add(1, Ordering::SeqCst);
            return 0;
        }
        unsafe { healthy_buffer(command, output) }
    }
    unsafe extern "system" fn unexpected_read(_: i32, _: i32, _: i32, _: *mut u8) -> i32 {
        EXTRA_READS.fetch_add(1, Ordering::SeqCst);
        0
    }
    let io = oem_dchu::Dchu::test_io(temperature_only, unexpected_read, set, write);
    let mut hal = Hal::test_instance(io);
    hal.test_nvidia = Some(std::sync::Arc::new(|| {
        Ok(Some(NvidiaSnapshot {
            temp_c: Some(41.0),
            ..Default::default()
        }))
    }));
    assert_eq!(hal.tray_temperatures(), (Some(60.0), Some(41.0)));
    hal.suspend_gpu(true).unwrap();
    assert_eq!(hal.tray_temperatures(), (Some(60.0), None));
    assert_eq!(EXTRA_READS.load(Ordering::SeqCst), 0);
}

#[test]
fn isolated_missing_providers_never_load_real_dll_or_nvml() {
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(buffer, read, set, write));
    hal.dchu.lock().unwrap().take();
    let result = hal.snapshot();
    assert!(!result.dchu_available);
    assert!(result.nvidia.is_none());
    assert!(result.oem_memory.is_none());
    assert!(hal.dchu.lock().unwrap().is_none());
    assert!(hal.nvidia.lock().unwrap().is_empty());
}
#[test]
fn power_suspend_preserves_cpu_monitoring_and_marks_gpu_as_paused() {
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(buffer, read, set, write));
    FAIL.store(false, Ordering::SeqCst);
    hal.suspend_gpu(true).unwrap();
    let snapshot = hal.snapshot();
    assert!(snapshot.dchu_available);
    assert_eq!(snapshot.fan.cpu.temp_c, Some(60.0));
    assert_eq!(snapshot.oem_memory.unwrap().reported_clock_mhz, Some(2400));
    assert!(snapshot.nvidia_suspended);
    assert!(snapshot.nvidia.is_none());
    assert!(hal.nvidia.lock().unwrap().is_empty());
    hal.suspend_gpu(false).unwrap();
    assert!(!hal.snapshot().nvidia_suspended);
}

#[test]
fn shared_memory_failure_keeps_current_cpu_and_fan_transport_available() {
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let hal = Hal::test_instance(oem_dchu::Dchu::test_io(buffer, read, set, write));
    FAIL.store(false, Ordering::SeqCst);
    MEMORY_FAIL.store(true, Ordering::SeqCst);
    let failed = hal.snapshot();
    MEMORY_FAIL.store(false, Ordering::SeqCst);
    assert!(failed.dchu_available);
    assert_eq!(failed.fan.cpu.temp_c, Some(60.0));
    assert!(failed.fan.cpu.rpm.is_some());
    assert!(failed.oem_memory.is_none());
    assert_eq!(failed.warnings.len(), 2);
    assert!(hal.snapshot().oem_memory.is_some());
}

#[test]
fn serialized_sample_exposes_distinct_gpu2_and_system_channels() {
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let io = oem_dchu::Dchu::test_io(healthy_buffer, read, set, write);
    let snapshot = serde_json::to_value(Hal::test_instance(io).snapshot()).unwrap();
    assert_eq!(snapshot["fan"]["cpu"]["tempC"], 60.0);
    assert_eq!(snapshot["fan"]["gpu1"]["tempC"], 55.0);
    assert_eq!(snapshot["fan"]["gpu2"]["tempC"], 49.0);
    assert_eq!(snapshot["fan"]["gpu2"]["rpm"], 2995.0);
    assert_eq!(snapshot["fan"]["sys"]["tempC"], 38.0);
    assert_eq!(snapshot["fan"]["sys"]["rpm"], 4492.0);
    assert!(snapshot.get("cpuTempC").is_none());
}

#[test]
fn invalid_channel_map_does_not_fabricate_fan_data_or_drop_cpu_temperature() {
    unsafe extern "system" fn buffer_without_channel_map(command: i32, output: *mut u8) -> i32 {
        if command == 13 {
            return 0;
        }
        unsafe { healthy_buffer(command, output) }
    }
    let _fixture = SHARED_FIXTURE.lock().unwrap();
    let io = oem_dchu::Dchu::test_io(buffer_without_channel_map, read, set, write);
    let snapshot = Hal::test_instance(io).snapshot();
    assert!(snapshot.dchu_available);
    assert_eq!(snapshot.fan.cpu.temp_c, Some(60.0));
    assert!(snapshot.fan.cpu.rpm.is_none());
    assert!(snapshot.fan.gpu2.temp_c.is_none());
    assert!(snapshot.fan.sys.rpm.is_none());
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|w| w.contains("风扇通道读取失败"))
    );
}

#[test]
fn isolated_keyboard_inventory_requires_explicit_provider_and_keeps_errors() {
    let mut hal = Hal::test_instance(oem_dchu::Dchu::test_io(buffer, read, set, write));
    assert!(
        hal.usb_keyboard_present()
            .unwrap_err()
            .to_string()
            .contains("禁止回退系统查询")
    );
    for expected in [false, true] {
        hal.test_usb_keyboard = Some(std::sync::Arc::new(move || Ok(expected)));
        assert_eq!(hal.usb_keyboard_present().unwrap(), expected);
    }
    hal.test_usb_keyboard = Some(std::sync::Arc::new(|| {
        anyhow::bail!("fixture query failed")
    }));
    assert_eq!(
        hal.usb_keyboard_present().unwrap_err().to_string(),
        "fixture query failed"
    );
}
