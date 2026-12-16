//! 插电功耗会话。后台与命令共用 HAL 写锁、设备身份和同一个能量采样基线。
mod device;
pub(crate) mod model;
mod session;

use crate::{hal::Hal, shutdown};
use anyhow::{Result, anyhow, bail};
use device::{Device, Native, Sampler};
use model::{Hardware, Preview, Request, Stage, View};
use session::Engine;
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) const RECORD_NAME: &str = "power-budget-recovery.json";
const INTERVAL: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(3);

struct State {
    engine: Engine,
    sampler: Sampler,
}

pub(crate) struct Controller {
    state: Mutex<State>,
    interruption: AtomicU8,
}

impl Controller {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            state: Mutex::new(State {
                engine: Engine::new(path),
                sampler: Sampler::default(),
            }),
            interruption: AtomicU8::new(0),
        }
    }

    fn access<T>(
        &self,
        hal: &Hal,
        operation: impl FnOnce(&mut Engine, &mut Native<'_>) -> Result<T>,
    ) -> Result<T> {
        let _write = hal.begin_write()?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("功耗分配事务异常，请重新启动应用"))?;
        let State { engine, sampler } = &mut *state;
        let result = operation(
            engine,
            &mut Native::new(hal, sampler, &|| self.ensure_stable()),
        );
        hal.budget_cpu_fields
            .store(engine.reserved_cpu_fields(), Ordering::Release);
        result
    }

    pub(crate) fn read(&self, hal: &Hal) -> Result<View> {
        self.access(hal, |engine, device| {
            let status = engine.status();
            let controlling_average = status
                .active
                .as_ref()
                .is_some_and(|r| r.average_target_w.is_some())
                && matches!(status.stage, Stage::Running | Stage::Unreachable);
            let hardware = device.inspect().unwrap_or_else(|error| Hardware {
                cpu_issue: Some(format!("{error:#}")),
                gpu_issue: Some(format!("{error:#}")),
                ..Hardware::default()
            });
            let sample = if controlling_average {
                device.latest()
            } else {
                device.preview_sample()
            };
            Ok(View::from_hardware(hardware, sample, status))
        })
    }

    pub(crate) fn preview(&self, hal: &Hal, request: Request) -> Result<Preview> {
        self.access(hal, |engine, device| {
            self.ensure_stable()?;
            let preview = engine.preview(device, request)?;
            self.ensure_stable()?;
            Ok(preview)
        })
    }

    pub(crate) fn start(&self, hal: &Hal, token: u64) -> Result<()> {
        self.access(hal, |engine, device| {
            self.ensure_stable()?;
            engine.start(device, token)?;
            if self.ensure_stable().is_err() {
                let reason = "供电或睡眠状态在确认期间发生变化";
                engine.interrupt(device, reason);
                bail!("{}", engine.status().detail.as_deref().unwrap_or(reason));
            }
            Ok(())
        })
    }

    pub(crate) fn stop(&self, hal: &Hal, id: u64) -> Result<()> {
        self.access(hal, |engine, device| engine.stop(device, id))
    }

    fn ensure_stable(&self) -> Result<()> {
        if self.interruption.load(Ordering::Acquire) != 0 {
            bail!("供电或睡眠状态正在变化，请稍后重新预览");
        }
        Ok(())
    }

    pub(crate) fn power_event(&self, event: crate::hal::power_events::Event) -> bool {
        use crate::hal::power_events::{Event, Source};
        let reason = match event {
            Event::Suspend => 1,
            Event::Resume => 2,
            Event::Source(Source::Battery | Source::Ups | Source::Unknown) => 3,
            _ => return false,
        };
        self.interruption.store(reason, Ordering::Release);
        true
    }

    fn needs_tick(&self) -> bool {
        self.state.lock().is_ok_and(|mut state| {
            let active = state.engine.needs_tick();
            if !active {
                state.sampler.release_if_stale(Instant::now());
            }
            active
        })
    }

    fn service(&self, hal: &Hal, delayed: bool) -> Result<()> {
        self.access(hal, |engine, device| {
            let reason = match self.interruption.swap(0, Ordering::AcqRel) {
                1 => Some("系统进入睡眠"),
                2 => Some("系统已从睡眠恢复"),
                3 => Some("交流供电已中断"),
                _ if delayed => Some("功耗控制采样已中断"),
                _ => None,
            };
            if let Some(reason) = reason {
                engine.interrupt(device, reason);
            } else {
                engine.tick(device);
            }
            Ok(())
        })
    }

    pub(crate) fn recover_startup(&self, hal: &Hal) -> Result<()> {
        if self.needs_tick() {
            self.service(hal, false)?;
        }
        Ok(())
    }

    pub(crate) fn release_on_exit(&self, hal: &Hal) -> Result<()> {
        self.access(hal, |engine, device| {
            engine.interrupt(device, "应用退出");
            let status = engine.status();
            if status.stage == Stage::Recovery {
                bail!("{}", status.detail.as_deref().unwrap_or("功耗分配仍需恢复"));
            }
            Ok(())
        })
    }

    pub(crate) fn service_deadline(&self, hal: &Hal, next: &mut Option<Instant>) {
        let event = self.interruption.load(Ordering::Acquire) != 0;
        if !event && !self.needs_tick() {
            *next = None;
            return;
        }
        let now = Instant::now();
        if !event && next.is_some_and(|at| now < at) {
            return;
        }
        let Some(_operation) = shutdown::enter() else {
            return;
        };
        let delayed = next.is_some_and(|at| now.saturating_duration_since(at) > MAX_DELAY);
        if let Err(error) = self.service(hal, delayed) {
            log::error!("[power-budget] 后台功耗控制：{error:#}");
        }
        *next = self.needs_tick().then(|| Instant::now() + INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hal::power_events::{Event, Source};

    #[test]
    fn power_events_invalidate_confirmation_even_after_ac_returns() {
        let dir = tempfile::tempdir().unwrap();
        for event in [
            Event::Suspend,
            Event::Resume,
            Event::Source(Source::Battery),
            Event::Source(Source::Ups),
            Event::Source(Source::Unknown),
        ] {
            let budget = Controller::new(dir.path().join(RECORD_NAME));
            assert!(!budget.power_event(Event::DisplayAwake(false)));
            assert!(budget.ensure_stable().is_ok());
            assert!(budget.power_event(event));
            assert!(!budget.power_event(Event::Source(Source::Ac)));
            assert!(budget.ensure_stable().is_err());
        }
    }
}
