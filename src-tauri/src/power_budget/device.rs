use super::model::{Cpu, Hardware, Limits, Sample};
use crate::hal::platform_power;
use crate::{battery, hal::Hal, powerctl::mode};
use anyhow::Result;
use std::fmt;
use std::time::{Duration, Instant};

mod cpu;

const SAMPLE_TTL: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub(crate) struct NotWritten(pub anyhow::Error);

impl fmt::Display for NotWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for NotWritten {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

fn mutation<T>(
    check_write: &dyn Fn() -> Result<()>,
    operation: impl FnOnce(&mut dyn FnMut() -> Result<()>) -> Result<T>,
) -> Result<T> {
    let mut attempted = false;
    let result = check_write().and_then(|_| {
        operation(&mut || {
            check_write()?;
            attempted = true;
            Ok(())
        })
    });
    result.map_err(|error| {
        if attempted {
            error
        } else {
            NotWritten(error).into()
        }
    })
}

#[derive(Default)]
pub(crate) struct Sampler {
    platform: platform_power::Sampler,
    last: Option<(Instant, Sample)>,
}

impl Sampler {
    fn recent(&self, now: Instant, age: Duration) -> Option<Sample> {
        self.last.and_then(|(at, reading)| {
            now.checked_duration_since(at)
                .filter(|&elapsed| elapsed < age)
                .map(|_| reading)
        })
    }

    pub(crate) fn latest(&self) -> Sample {
        self.recent(Instant::now(), SAMPLE_TTL).unwrap_or_default()
    }

    pub(crate) fn release_if_stale(&mut self, now: Instant) {
        if self
            .last
            .is_some_and(|(at, _)| now.saturating_duration_since(at) >= SAMPLE_TTL)
        {
            *self = Self::default();
        }
    }

    fn preview_sample(&mut self, hal: &Hal) -> Sample {
        if let Some(cached) = self.recent(Instant::now(), Duration::from_millis(750)) {
            return cached;
        }
        self.read(hal)
    }

    fn read(&mut self, hal: &Hal) -> Sample {
        let reading = self.platform.sample(hal, Instant::now);
        self.last = Some((Instant::now(), reading));
        reading
    }
}

pub(crate) trait Device {
    fn inspect(&mut self) -> Result<Hardware>;
    fn preview_sample(&mut self) -> Sample;
    fn sample(&mut self) -> Sample;
    fn reset_sampling(&mut self);
    fn set_cpu(&mut self, expected: &Cpu, target: Limits) -> Result<Cpu>;
    fn restore_cpu(&mut self, expected: &Cpu, original: &Cpu) -> Result<()>;
    fn set_gpu(&mut self, id: &str, expected_mw: u32, target_mw: u32) -> Result<u32>;
}

pub(crate) struct Native<'a> {
    hal: &'a Hal,
    sampler: &'a mut Sampler,
    check_write: &'a dyn Fn() -> Result<()>,
}

impl<'a> Native<'a> {
    pub(crate) fn new(
        hal: &'a Hal,
        sampler: &'a mut Sampler,
        check_write: &'a dyn Fn() -> Result<()>,
    ) -> Self {
        Self {
            hal,
            sampler,
            check_write,
        }
    }

    pub(crate) fn latest(&self) -> Sample {
        self.sampler.latest()
    }

    fn inspect_gpu(&self, hardware: &mut Hardware) {
        match self.hal.budget_gpu() {
            Ok(Some(state)) => {
                hardware.gpu = Some(state.gpu);
                hardware.gpu_issue = state.issue;
                hardware.gpu_access_denied = state.access_denied;
                if hardware.gpu_issue.is_none() {
                    match crate::hal::authorization::elevated() {
                        Ok(true) => {}
                        Ok(false) => {
                            hardware.gpu_issue = Some("调整独显功耗上限需要管理员权限".into());
                            hardware.gpu_access_denied = true;
                        }
                        Err(error) => {
                            hardware.gpu_issue =
                                Some(format!("独显功耗写入权限检查失败：{error:#}"))
                        }
                    }
                }
            }
            Ok(None) if self.hal.gpu_suspended() => {
                hardware.gpu_issue = Some("独显已暂停访问".into())
            }
            Ok(None) => hardware.gpu_issue = Some("没有可访问的 NVIDIA 独显".into()),
            Err(error)
                if matches!(
                    error.downcast_ref(),
                    Some(nvml_wrapper::error::NvmlError::NoPermission)
                ) =>
            {
                hardware.gpu_issue = Some("读取独显功耗上限需要管理员权限".into());
                hardware.gpu_access_denied = true;
            }
            Err(error) => hardware.gpu_issue = Some(format!("独显功耗上限读取失败：{error:#}")),
        }
    }
}

impl Device for Native<'_> {
    fn inspect(&mut self) -> Result<Hardware> {
        let ac_online = match battery::system_power() {
            Ok(power) => power.ac_online,
            Err(error) => {
                log::debug!("[power-budget] 供电状态读取失败：{error:#}");
                None
            }
        };
        let mode = match self.hal.with_dchu(|io| mode::current_mode(io)) {
            Ok(mode) if ccc_core::oem_events::is_power_mode(mode) => Some(mode),
            Ok(mode) => {
                log::debug!("[power-budget] 未识别的原厂性能模式：{mode}");
                None
            }
            Err(error) => {
                log::debug!("[power-budget] 原厂模式读取失败：{error:#}");
                None
            }
        };
        let (cpu, cpu_issue, cpu_access_denied) =
            match self.hal.open_msr().and_then(|io| cpu::read(&io)) {
                Ok(cpu) => {
                    let issue = cpu::check_baseline(&cpu).err().map(|e| e.to_string());
                    (Some(cpu), issue, false)
                }
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) =>
                {
                    (
                        None,
                        Some("读取 CPU 即时功耗上限需要管理员权限".into()),
                        true,
                    )
                }
                Err(error) => (
                    None,
                    Some(format!("CPU 即时功耗上限读取失败：{error:#}")),
                    false,
                ),
            };
        let mut hardware = Hardware {
            ac_online,
            mode,
            cpu,
            cpu_issue,
            cpu_access_denied,
            ..Hardware::default()
        };
        self.inspect_gpu(&mut hardware);
        Ok(hardware)
    }

    fn preview_sample(&mut self) -> Sample {
        self.sampler.preview_sample(self.hal)
    }

    fn sample(&mut self) -> Sample {
        self.sampler.read(self.hal)
    }

    fn reset_sampling(&mut self) {
        *self.sampler = Sampler::default();
    }

    fn set_cpu(&mut self, expected: &Cpu, target: Limits) -> Result<Cpu> {
        mutation(self.check_write, |begin| {
            cpu::set(&self.hal.open_msr()?, expected, target, begin)
        })
    }

    fn restore_cpu(&mut self, expected: &Cpu, original: &Cpu) -> Result<()> {
        mutation(self.check_write, |begin| {
            cpu::restore(&self.hal.open_msr()?, expected, original, begin)
        })
    }

    fn set_gpu(&mut self, id: &str, expected_mw: u32, target_mw: u32) -> Result<u32> {
        mutation(self.check_write, |begin| {
            self.hal.set_budget_gpu(id, expected_mw, target_mw, begin)
        })
    }
}

#[cfg(test)]
mod tests;
