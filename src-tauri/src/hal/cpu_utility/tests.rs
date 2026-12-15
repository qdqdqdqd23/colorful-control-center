use super::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
enum Event {
    Primed,
    Value(u32, f64),
    Error,
}
#[derive(Default)]
struct Data {
    events: VecDeque<Event>,
    calls: usize,
    resets: usize,
}
#[derive(Clone)]
struct Memory(Arc<Mutex<Data>>);
impl Memory {
    fn new(events: impl IntoIterator<Item = Event>) -> Self {
        Self(Arc::new(Mutex::new(Data {
            events: events.into_iter().collect(),
            ..Data::default()
        })))
    }
}
impl Counter for Memory {
    fn collect(&mut self) -> Result<Option<Sample>> {
        let mut data = self.0.lock().unwrap();
        data.calls += 1;
        match data.events.pop_front().expect("测试没有提供CPU计数器样本") {
            Event::Primed => Ok(None),
            Event::Value(status, value) => Ok(Some(Sample {
                utility: (status, value),
                clocks: None,
            })),
            Event::Error => bail!("隔离计数器失败"),
        }
    }
    fn reset(&mut self) {
        self.0.lock().unwrap().resets += 1;
    }
}
#[test]
fn first_sample_is_unknown_then_short_requests_reuse_the_timestamped_reading() {
    let io = Memory::new([Event::Primed, Event::Value(1, 42.7)]);
    let mut sampler = Sampler::with_counter(io.clone());
    let start = Instant::now();
    assert_eq!(sampler.sample(start, 1000).unwrap(), None);
    assert_eq!(
        sampler
            .sample(start + Duration::from_millis(300), 1300)
            .unwrap(),
        None
    );
    let reading = sampler.sample(start + INTERVAL, 1750).unwrap().unwrap();
    assert_eq!((reading.value_pct, reading.sampled_at_ms), (42.7, 1750));
    assert_eq!(reading.clock_mhz, None);
    assert_eq!(
        sampler
            .sample(start + Duration::from_millis(900), 1900)
            .unwrap(),
        Some(reading)
    );
    assert_eq!(io.0.lock().unwrap().calls, 2);
}
#[test]
fn failure_clears_old_value_throttles_retries_and_requires_new_baseline() {
    let io = Memory::new([
        Event::Primed,
        Event::Value(0, 35.0),
        Event::Error,
        Event::Primed,
        Event::Value(1, 55.0),
    ]);
    let mut sampler = Sampler::with_counter(io.clone());
    let t = Instant::now();
    assert!(sampler.sample(t, 1000).unwrap().is_none());
    assert!(sampler.sample(t + INTERVAL, 1750).unwrap().is_some());
    assert!(sampler.sample(t + INTERVAL * 2, 2500).is_err());
    assert!(
        sampler
            .sample(t + INTERVAL * 2 + Duration::from_millis(20), 2520)
            .is_err()
    );
    assert_eq!(io.0.lock().unwrap().calls, 3);
    assert!(sampler.sample(t + INTERVAL * 3, 3250).unwrap().is_none());
    assert_eq!(
        sampler
            .sample(t + INTERVAL * 4, 4000)
            .unwrap()
            .unwrap()
            .value_pct,
        55.0
    );
    assert_eq!(io.0.lock().unwrap().resets, 1);
}
#[test]
fn counter_status_and_numeric_boundaries_never_turn_invalid_data_into_zero() {
    for (status, value) in [
        (2, 0.0),
        (0xc0000bc6, 20.0),
        (0, -0.01),
        (0, f64::NAN),
        (0, f64::INFINITY),
    ] {
        let io = Memory::new([Event::Value(status, value)]);
        let mut sampler = Sampler::with_counter(io.clone());
        assert!(sampler.sample(Instant::now(), 1000).is_err());
        assert_eq!(io.0.lock().unwrap().resets, 1);
    }
    assert_eq!(validate_value(0, 0.0).unwrap(), 0.0);
    assert_eq!(validate_value(1, 127.0).unwrap(), 100.0);
}
fn clock_sample(p_busy: f64, e_busy: f64) -> ClockSample {
    ClockSample {
        logical_processors: 2,
        busy: [((0, 0), (0, p_busy)), ((1, 0), (1, e_busy))].into(),
        performance: [((1, 0), (0, 125.0)), ((0, 0), (1, 188.0))].into(),
        base_clock: [((0, 0), (0, 2500.0)), ((1, 0), (1, 1800.0))].into(),
    }
}

#[test]
fn hybrid_clocks_use_matching_logical_instances_and_only_busy_time() {
    assert_eq!(clock_sample(0.5, 0.0).estimate(), Some((4700.0, 4700.0)));
    assert_eq!(clock_sample(0.0, 100.0).estimate(), Some((2250.0, 2250.0)));
    assert_eq!(clock_sample(75.0, 25.0).estimate(), Some((4087.5, 4700.0)));
    assert_eq!(clock_sample(0.0, 0.0).estimate(), None);
}

#[test]
fn missing_clock_input_is_only_acceptable_for_a_known_idle_processor() {
    let mut sample = clock_sample(0.0, 100.0);
    sample.performance.remove(&(0, 0));
    assert_eq!(sample.estimate(), Some((2250.0, 2250.0)));
    sample.busy.insert((0, 0), (0, 1.0));
    assert_eq!(sample.estimate(), None);
    sample.busy.remove(&(0, 0));
    assert_eq!(sample.estimate(), None);
}

#[test]
fn estimates_have_the_same_timestamp_and_a_distinct_peak_contract() {
    let json = serde_json::to_value(
        reading_from(
            Sample {
                utility: (0, 45.0),
                clocks: Some(clock_sample(75.0, 25.0)),
            },
            1000,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(json["valuePct"], 45.0);
    assert_eq!(json["sampledAtMs"], 1000);
    assert_eq!(json["clockMhz"], 4087.5);
    assert_eq!(json["maxActiveClockMhz"], 4700.0);
}

#[test]
fn invalid_clock_keeps_utility_and_leaves_both_estimates_empty() {
    for (status, value) in [
        (2, 2220.0),
        (0xc0000bc6, 2220.0),
        (0, -1.0),
        (0, 0.0),
        (0, f64::NAN),
        (0, f64::INFINITY),
    ] {
        let mut clocks = clock_sample(100.0, 100.0);
        clocks.base_clock.insert((1, 0), (status, value));
        let reading = reading_from(
            Sample {
                utility: (0, 45.0),
                clocks: Some(clocks),
            },
            1000,
        )
        .unwrap();
        assert_eq!(reading.value_pct, 45.0);
        assert_eq!(reading.clock_mhz, None);
        assert_eq!(reading.max_active_clock_mhz, None);
    }
}
#[test]
fn long_gap_and_clock_reversal_discard_previous_window_and_sample_again() {
    let io = Memory::new([
        Event::Primed,
        Event::Value(0, 25.0),
        Event::Primed,
        Event::Value(0, 40.0),
        Event::Primed,
    ]);
    let mut sampler = Sampler::with_counter(io.clone());
    let t = Instant::now();
    sampler.sample(t, 1000).unwrap();
    sampler.sample(t + INTERVAL, 1750).unwrap();
    assert!(
        sampler
            .sample(t + Duration::from_secs(8), 9000)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        sampler
            .sample(t + Duration::from_secs(9), 10000)
            .unwrap()
            .unwrap()
            .value_pct,
        40.0
    );
    assert!(
        sampler
            .sample(t + Duration::from_secs(10), 900)
            .unwrap()
            .is_none()
    );
    assert_eq!(io.0.lock().unwrap().resets, 2);
}
#[test]
fn concurrent_requests_share_one_counter_sample() {
    let io = Memory::new([Event::Value(0, 27.0)]);
    let sampler = Arc::new(Mutex::new(Sampler::with_counter(io.clone())));
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let now = Instant::now();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let sampler = sampler.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                sampler.lock().unwrap().sample(now, 1000).unwrap().unwrap()
            })
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap().value_pct, 27.0);
    }
    assert_eq!(io.0.lock().unwrap().calls, 1);
}
#[test]
fn missing_test_provider_is_explicitly_unavailable() {
    assert!(
        Sampler::default()
            .sample(Instant::now(), 1000)
            .unwrap_err()
            .to_string()
            .contains("未注入")
    );
}

unsafe extern "system" fn buffer(_: i32, _: *mut u8) -> i32 {
    0
}
unsafe extern "system" fn read(_: i32, _: i32, _: i32, _: *mut u8) -> i32 {
    0
}
unsafe extern "system" fn set(_: i32, _: *const u8, _: i32) -> i32 {
    0
}
unsafe extern "system" fn write(_: i32, _: i32, _: i32, _: *const u8) -> i32 {
    0
}
#[test]
fn display_sampling_is_separate_from_fan_and_safety_snapshots() {
    let io = Memory::new([Event::Value(0, 42.0)]);
    let hal = super::super::Hal::test_instance(
        super::super::oem_dchu::Dchu::test_io(buffer, read, set, write),
    );
    *hal.cpu_utility.lock().unwrap() = Sampler::with_counter(io.clone());
    assert!(hal.snapshot().cpu_utility.is_none());
    assert_eq!(io.0.lock().unwrap().calls, 0);
    let mut display = crate::hal::DisplaySampling::default();
    assert_eq!(
        hal.display_snapshot(
            &mut display,
            Instant::now(),
            crate::hal::DisplayScope::Window
        )
        .cpu_utility
        .unwrap()
        .value_pct,
        42.0
    );
    assert_eq!(io.0.lock().unwrap().calls, 1);
    assert!(hal.snapshot().cpu_utility.is_none());
    assert_eq!(io.0.lock().unwrap().calls, 1);
}
