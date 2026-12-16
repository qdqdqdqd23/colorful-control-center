use super::super::model::{Limits, Sample};
use crate::powerctl::PL_MIN_W;
use anyhow::{Result, bail, ensure};
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(5);
const MAX_GAP: Duration = Duration::from_secs(3);

pub(super) struct Feedback {
    last: Instant,
    missing_since: Option<Instant>,
    duration: Duration,
    energy: f64,
    headroom_windows: u8,
    pub average: Option<f64>,
}

pub(super) enum Decision {
    Hold,
    Adjust(Limits),
    AtFloor,
}

impl Feedback {
    pub fn new(now: Instant) -> Self {
        Self {
            last: now,
            missing_since: None,
            duration: Duration::ZERO,
            energy: 0.0,
            headroom_windows: 0,
            average: None,
        }
    }

    pub fn observe(
        &mut self,
        now: Instant,
        sample: Sample,
        target: f64,
        current: Limits,
        ceiling: Limits,
    ) -> Result<Option<Decision>> {
        let waited = now.saturating_duration_since(self.last);
        self.last = now;
        ensure!(waited <= MAX_GAP, "平台功耗采样中断，已停止平均目标调节");
        let (watts, elapsed) = match sample {
            Sample::Measured { watts, elapsed } if watts.is_finite() && watts > 0.0 => {
                (watts, elapsed)
            }
            Sample::Measured { .. } => bail!("平台上报了无效功耗，已停止调节"),
            Sample::AccessDenied => bail!("平台功耗采样失去访问权限"),
            Sample::Unavailable | Sample::Sampling => {
                let since = self.missing_since.get_or_insert(now - waited);
                ensure!(
                    now.duration_since(*since) < MAX_GAP,
                    "平台功耗持续缺测，已停止调节"
                );
                self.duration = Duration::ZERO;
                self.energy = 0.0;
                self.average = None;
                self.headroom_windows = 0;
                return Ok(None);
            }
        };
        self.missing_since = None;
        self.duration += elapsed;
        self.energy += watts * elapsed.as_secs_f64();
        if self.duration < WINDOW {
            return Ok(None);
        }
        let average = self.energy / self.duration.as_secs_f64();
        ensure!(average.is_finite(), "平台平均功耗无效");
        self.average = Some(average);
        self.duration = Duration::ZERO;
        self.energy = 0.0;
        let error = average - target;
        let band = (target * 0.02).max(2.0);
        if error > band {
            self.headroom_windows = 0;
            let step = (error / 2.0).round().clamp(1.0, 5.0);
            let lower = Limits {
                pl1_w: (current.pl1_w - step).max(PL_MIN_W),
                pl2_w: (current.pl2_w - step).max(PL_MIN_W),
            };
            return Ok(Some(if lower == current {
                Decision::AtFloor
            } else {
                Decision::Adjust(lower)
            }));
        }
        if error < -band * 2.0 {
            self.headroom_windows += 1;
            if self.headroom_windows >= 2 {
                self.headroom_windows = 0;
                let higher = Limits {
                    pl1_w: (current.pl1_w + 2.0).min(ceiling.pl1_w),
                    pl2_w: (current.pl2_w + 2.0).min(ceiling.pl2_w),
                };
                if higher != current {
                    return Ok(Some(Decision::Adjust(higher)));
                }
            }
        } else {
            self.headroom_windows = 0;
        }
        Ok(Some(Decision::Hold))
    }
}
