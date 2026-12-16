mod feedback;
mod record;
#[cfg(test)]
mod tests;
mod transaction;

use super::{
    device::Device,
    model::{Hardware, Preview, Request, Sample, Stage, Status},
};
use anyhow::{Context, Result, bail, ensure};
use feedback::{Decision, Feedback};
use record::{Journal, Record};
use std::{
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) struct Engine {
    journal: Journal,
    record: Option<Record>,
    pending: Option<Record>,
    sequence: u64,
    stage: Stage,
    detail: Option<String>,
    reason: String,
    external: Vec<String>,
    feedback: Option<Feedback>,
    pending_edit: Option<transaction::RecoveryEdit>,
}

impl Engine {
    pub(crate) fn new(path: PathBuf) -> Self {
        let mut engine = Self {
            journal: Journal(path),
            record: None,
            pending: None,
            stage: Stage::Idle,
            sequence: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros()
                .min((1u128 << 53) - 2) as u64,
            detail: None,
            reason: String::new(),
            external: Vec::new(),
            feedback: None,
            pending_edit: None,
        };
        let _ = engine.load_recovery();
        engine
    }

    fn load_recovery(&mut self) -> Result<()> {
        self.record = match self.journal.load() {
            Ok(record) => record,
            Err(error) => {
                self.stage = Stage::Recovery;
                let detail = format!("无法使用恢复记录 {}：{error:#}", self.journal.0.display());
                self.detail = Some(detail.clone());
                bail!(detail);
            }
        };
        if let Some(record) = &self.record {
            self.sequence = self.sequence.max(record.session_id);
            self.reason = "检测到上次中断的功耗分配".into();
            self.detail = Some(self.reason.clone());
            self.stage = Stage::Recovery;
        } else {
            self.stage = Stage::Idle;
            self.detail = None;
        }
        Ok(())
    }

    pub(crate) fn needs_tick(&self) -> bool {
        self.record.is_some() || self.stage == Stage::Recovery
    }

    pub(crate) fn reserved_cpu_fields(&self) -> u64 {
        self.record
            .as_ref()
            .and_then(|r| r.cpu.as_ref())
            .map_or(0, |cpu| cpu.fields)
    }

    pub(crate) fn status(&self) -> Status {
        let fields = self.reserved_cpu_fields();
        Status {
            session_id: self.record.as_ref().map(|r| r.session_id),
            active: self.record.as_ref().map(|r| r.request.clone()),
            stage: self.stage,
            detail: self.detail.clone(),
            average_w: self.feedback.as_ref().and_then(|f| f.average),
            owns_pl1: fields & ccc_core::msr::power_field_mask(true, false) != 0,
            owns_pl2: fields & ccc_core::msr::power_field_mask(false, true) != 0,
            applied_cpu: self
                .record
                .as_ref()
                .and_then(|r| r.cpu.as_ref())
                .filter(|_| matches!(self.stage, Stage::Running | Stage::Unreachable))
                .map(|cpu| cpu.current.limits),
        }
    }

    pub(crate) fn preview(
        &mut self,
        device: &mut impl Device,
        request: Request,
    ) -> Result<Preview> {
        self.pending = None;
        if self.record.is_none() {
            self.load_recovery()?;
        }
        ensure!(self.stage == Stage::Idle, "请先结束当前功耗分配并完成恢复");
        record::validate_request(&request)?;
        self.sequence = (self.sequence + 1) % (1 << 53);
        self.sequence = self.sequence.max(1);
        let hardware = device.inspect()?;
        let record = Record::capture(self.sequence, &hardware, request)?;
        require_platform(device, &record.request)?;
        let preview = record.preview(&hardware);
        self.pending = Some(record);
        Ok(preview)
    }

    pub(crate) fn start(&mut self, device: &mut impl Device, token: u64) -> Result<()> {
        ensure!(self.stage == Stage::Idle, "功耗分配已启动或正在恢复");
        ensure!(
            self.pending.as_ref().is_some_and(|r| r.session_id == token),
            "功耗分配预览已过期"
        );
        let pending = self.pending.take().context("请重新预览功耗分配")?;
        let current = Record::capture(token, &device.inspect()?, pending.request.clone())?;
        ensure!(
            pending.same_preview(&current),
            "供电、原厂档位或功耗设置已变化，请重新预览"
        );
        require_platform(device, &current.request)?;
        self.journal.replace(None, Some(&current))?;
        self.record = Some(current);
        self.stage = Stage::Recovery;
        self.external.clear();
        if let Err(error) = self.apply_initial(device) {
            let reason = format!("应用功耗分配失败：{error:#}");
            self.end(device, &reason)?;
            bail!(self.detail.clone().unwrap_or(reason));
        }
        self.feedback = pending.request.average_target_w.map(|_| {
            device.reset_sampling();
            device.sample();
            Feedback::new(Instant::now())
        });
        self.stage = Stage::Running;
        self.detail = None;
        Ok(())
    }

    pub(crate) fn stop(&mut self, device: &mut impl Device, session_id: u64) -> Result<()> {
        ensure!(
            self.record
                .as_ref()
                .is_some_and(|r| r.session_id == session_id),
            "功耗分配会话已变化，请刷新后重试"
        );
        self.end(device, "已停止功耗分配")
    }

    pub(crate) fn interrupt(&mut self, device: &mut impl Device, reason: &str) {
        self.pending = None;
        if self.record.is_some() {
            let _ = self.end(device, reason);
        } else {
            device.reset_sampling();
        }
    }

    pub(crate) fn tick(&mut self, device: &mut impl Device) {
        self.tick_at(device, Instant::now());
    }

    fn tick_at(&mut self, device: &mut impl Device, now: Instant) {
        if !self.needs_tick() {
            return;
        }
        if self.stage == Stage::Recovery {
            if self.record.is_none() && self.load_recovery().is_err() {
                return;
            }
            if self.record.is_some() {
                let _ = self.finish_recovery(device);
            }
            return;
        }
        if let Err(error) = self.regulate(device, now) {
            let _ = self.end(device, &format!("功耗分配已中断：{error:#}"));
        }
    }

    fn regulate(&mut self, device: &mut impl Device, now: Instant) -> Result<()> {
        let hardware = device.inspect()?;
        let record = self.record.as_ref().context("功耗分配会话缺失")?;
        verify_running(record, &hardware)?;
        let Some(target) = record.request.average_target_w else {
            return Ok(());
        };
        let current = record
            .cpu
            .as_ref()
            .context("缺少 CPU 调节基线")?
            .current
            .limits;
        let ceiling = record.request.cpu.context("缺少 CPU 上限")?;
        let feedback = self.feedback.as_mut().context("缺少平均功耗采样状态")?;
        let Some(decision) = feedback.observe(now, device.sample(), target, current, ceiling)?
        else {
            return Ok(());
        };
        match decision {
            Decision::AtFloor => {
                self.stage = Stage::Unreachable;
                self.detail = Some("CPU 已到调节下限，当前负载下无法达到整机平均目标".into());
            }
            Decision::Adjust(limits) => {
                self.write_cpu(device, limits)?;
                self.stage = Stage::Running;
                self.detail = None;
            }
            Decision::Hold => {
                self.stage = Stage::Running;
                self.detail = None;
            }
        }
        Ok(())
    }

    fn end(&mut self, device: &mut impl Device, reason: &str) -> Result<()> {
        self.pending = None;
        self.feedback = None;
        self.stage = Stage::Recovery;
        self.reason = reason.into();
        device.reset_sampling();
        self.finish_recovery(device)
    }

    fn finish_recovery(&mut self, device: &mut impl Device) -> Result<()> {
        if let Err(error) = self.restore(device) {
            let message = format!("{}。恢复待重试：{error:#}", self.reason);
            self.detail = Some(message.clone());
            bail!(message);
        }
        self.stage = Stage::Idle;
        let mut notes = vec![self.reason.clone()];
        notes.append(&mut self.external);
        self.detail = Some(notes.join("。"));
        Ok(())
    }
}

fn require_platform(device: &mut impl Device, request: &Request) -> Result<()> {
    if request.average_target_w.is_none() {
        return Ok(());
    }
    match device.preview_sample() {
        Sample::Measured { watts, .. } if watts.is_finite() && watts > 0.0 => Ok(()),
        Sample::Sampling => bail!("平台功耗采样中，请在取得读数后重试"),
        Sample::AccessDenied => bail!("读取平台功耗需要管理员权限"),
        _ => bail!("缺少有效的平台功耗读数，无法启用平均目标"),
    }
}

fn verify_running(record: &Record, hardware: &Hardware) -> Result<()> {
    ensure!(hardware.ac_online == Some(true), "交流供电已断开或无法确认");
    ensure!(
        hardware.mode == Some(record.mode),
        "原厂档位已更改或无法确认"
    );
    if let Some(cpu) = &record.cpu {
        ensure!(
            hardware.cpu_issue.is_none(),
            "{}",
            hardware.cpu_issue.as_deref().unwrap_or_default()
        );
        let live = hardware.cpu.as_ref().context("CPU 功耗上限读数中断")?;
        ensure!(
            live.same_fields(&cpu.current),
            "CPU 功耗上限已由其他设置更改"
        );
    }
    if let Some(gpu) = &record.gpu {
        ensure!(
            hardware.gpu_issue.is_none(),
            "{}",
            hardware.gpu_issue.as_deref().unwrap_or_default()
        );
        let live = hardware.gpu.as_ref().context("GPU 功耗上限读数中断")?;
        ensure!(
            live.id == gpu.id
                && live.requested_mw == Some(gpu.current)
                && live.min_mw == Some(gpu.min)
                && live.max_mw == Some(gpu.max),
            "独显身份、请求上限或驱动范围已变化"
        );
    }
    Ok(())
}
