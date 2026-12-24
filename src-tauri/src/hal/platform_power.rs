use super::{Hal, msr::MsrIo};
use anyhow::Result;
use ccc_core::msr::{MSR_PLATFORM_ENERGY_STATUS, MSR_RAPL_POWER_UNIT, energy_unit};
use serde::Serialize;
use std::{
    io,
    time::{Duration, Instant},
};

const RETRY_DELAY: Duration = Duration::from_secs(5);
const MAX_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Reading {
    Measured {
        watts: f64,
        #[serde(skip)]
        elapsed: Duration,
    },
    Sampling,
    AccessDenied,
    #[default]
    Unavailable,
}

struct Session {
    io: MsrIo,
    joules_per_tick: f64,
    last: (Instant, u32),
}

#[derive(Default)]
pub(crate) struct Sampler {
    session: Option<Session>,
    retry: Option<(Instant, Reading)>,
}

impl Sampler {
    pub(super) fn stop(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn sample(&mut self, hal: &Hal, clock: impl Fn() -> Instant) -> Reading {
        #[cfg(not(test))]
        if self.session.is_none() && !has_supported_energy_unit() {
            return Reading::Unavailable;
        }
        let now = clock();
        if let Some((at, reading)) = self.retry
            && now < at
        {
            return reading;
        }
        self.retry = None;
        match self.read(hal, clock) {
            Ok(reading) => reading,
            Err(error) => {
                self.session = None;
                let reading = read_failure(&error);
                self.retry = Some((now + RETRY_DELAY, reading));
                log::debug!("[monitoring] 平台功耗读取失败：{error:#}");
                reading
            }
        }
    }

    fn read(&mut self, hal: &Hal, clock: impl FnOnce() -> Instant) -> Result<Reading> {
        if let Some(session) = &mut self.session {
            let current = session.io.read_msr(MSR_PLATFORM_ENERGY_STATUS)? as u32;
            let now = clock();
            let (at, previous) = std::mem::replace(&mut session.last, (now, current));
            return Ok(now
                .checked_duration_since(at)
                .and_then(|elapsed| {
                    average_watts(previous, current, session.joules_per_tick, elapsed)
                        .map(|watts| Reading::Measured { watts, elapsed })
                })
                .unwrap_or_default());
        }
        let io = hal.open_msr()?;
        let joules_per_tick = energy_unit(io.read_msr(MSR_RAPL_POWER_UNIT)?);
        let baseline = io.read_msr(MSR_PLATFORM_ENERGY_STATUS)? as u32;
        self.session = Some(Session {
            io,
            joules_per_tick,
            last: (clock(), baseline),
        });
        Ok(Reading::Sampling)
    }
}

#[cfg(not(test))]
fn has_supported_energy_unit() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        let signature = std::arch::x86_64::__cpuid(1).eax;
        let family = (signature >> 8) & 0xf;
        let model = ((signature >> 12) & 0xf0) | ((signature >> 4) & 0xf);
        supports_psys_energy_unit(family, model)
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

fn supports_psys_energy_unit(family: u32, model: u32) -> bool {
    // Alder Lake 0x9a and these Raptor Lake models use MSR_RAPL_POWER_UNIT for Psys.
    // 0x9a was verified with five increasing platform-energy samples on P15 23.
    family == 6 && matches!(model, 0x9a | 0xb7 | 0xba | 0xbf)
}

fn read_failure(error: &anyhow::Error) -> Reading {
    if error
        .downcast_ref::<io::Error>()
        .is_some_and(|cause| cause.kind() == io::ErrorKind::PermissionDenied)
    {
        Reading::AccessDenied
    } else {
        Reading::Unavailable
    }
}

fn average_watts(previous: u32, current: u32, unit: f64, elapsed: Duration) -> Option<f64> {
    let ticks = current.wrapping_sub(previous);
    if elapsed.is_zero() || elapsed > MAX_INTERVAL || ticks == 0 || ticks > u32::MAX / 2 {
        return None;
    }
    Some(f64::from(ticks) * unit / elapsed.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_power_uses_energy_delta_and_discards_invalid_intervals() {
        let unit = energy_unit(14 << 8);
        let second = Duration::from_secs(1);
        assert_eq!(average_watts(0, 2_097_152, unit, second), Some(128.0));
        assert_eq!(
            average_watts(u32::MAX - 8191, 8192, unit, second),
            Some(1.0)
        );
        assert_eq!(average_watts(4, 4, unit, second), None);
        assert_eq!(average_watts(20, 10, unit, second), None);
        assert_eq!(average_watts(0, 42, unit, Duration::ZERO), None);
        assert_eq!(average_watts(0, 42, unit, MAX_INTERVAL + second), None);
    }

    #[test]
    fn platform_power_keeps_device_permission_failure_distinct() {
        let error = anyhow::Error::from(io::Error::from_raw_os_error(5)).context("打开驱动失败");
        assert_eq!(read_failure(&error), Reading::AccessDenied);
        assert_eq!(
            read_failure(&anyhow::anyhow!("设备未上报")),
            Reading::Unavailable
        );
    }

    #[test]
    fn alder_lake_psys_support_does_not_open_unverified_models() {
        assert!(supports_psys_energy_unit(6, 0x9a));
        assert!(supports_psys_energy_unit(6, 0xba));
        assert!(!supports_psys_energy_unit(6, 0x97));
        assert!(!supports_psys_energy_unit(5, 0x9a));
    }
}
