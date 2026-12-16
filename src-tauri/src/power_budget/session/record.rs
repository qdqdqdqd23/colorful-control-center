use super::super::model::{Cpu, Gpu, Hardware, Limits, Preview, Request};
use crate::hal::nvidia::valid_limit_mw;
use crate::powerctl::runtime;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::PathBuf};

pub(super) fn validate_request(request: &Request) -> Result<()> {
    ensure!(
        request.cpu.is_some() || request.gpu_limit_mw.is_some(),
        "请选择 CPU 或 GPU 功耗上限"
    );
    if let Some(cpu) = request.cpu {
        runtime::validate(&runtime::Settings {
            pl1_w: Some(cpu.pl1_w),
            pl2_w: Some(cpu.pl2_w),
            ..Default::default()
        })?;
    }
    if let Some(watts) = request.average_target_w {
        ensure!(request.cpu.is_some(), "整机平均功耗目标需要 CPU 调节范围");
        ensure!(
            watts.is_finite() && watts > 0.0,
            "整机平均功耗目标必须为正数"
        );
    }
    if let Some(mw) = request.gpu_limit_mw {
        ensure!(valid_limit_mw(mw).is_some(), "GPU 请求上限无效");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CpuLease {
    pub initial: Cpu,
    pub current: Cpu,
    pub attempt: Option<Cpu>,
    pub fields: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct GpuLease {
    pub id: String,
    pub initial: u32,
    pub min: u32,
    pub max: u32,
    pub current: u32,
    pub attempt: Option<u32>,
}

impl GpuLease {
    fn capture(gpu: &Gpu) -> Result<Self> {
        let min = gpu.min_mw.context("GPU 驱动未报告最小请求上限")?;
        let max = gpu.max_mw.context("GPU 驱动未报告最大请求上限")?;
        let initial = gpu.requested_mw.context("GPU 驱动未报告可恢复的请求上限")?;
        Ok(Self {
            id: gpu.id.clone(),
            initial,
            min,
            max,
            current: initial,
            attempt: None,
        })
    }

    fn validate(&self, target: u32) -> Result<()> {
        ensure!(
            !self.id.trim().is_empty() && self.min > 0 && self.max < u32::MAX,
            "GPU 身份或驱动范围无效"
        );
        let range = self.min..=self.max;
        ensure!(
            range.contains(&self.initial) && range.contains(&target),
            "GPU 上限超出驱动可恢复范围"
        );
        ensure!(
            self.attempt
                .is_none_or(|value| value == self.initial || value == target),
            "GPU 恢复记录含未授权的目标"
        );
        ensure!(
            valid_limit_mw(self.current).is_some(),
            "GPU 恢复记录的回读值无效"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Record {
    version: u8,
    pub session_id: u64,
    pub mode: u8,
    pub request: Request,
    pub cpu: Option<CpuLease>,
    pub gpu: Option<GpuLease>,
}

impl Record {
    pub fn capture(token: u64, hardware: &Hardware, request: Request) -> Result<Self> {
        ensure!(
            hardware.ac_online == Some(true),
            "功耗分配需要确认已接交流电源"
        );
        let mode = hardware
            .mode
            .filter(|v| ccc_core::oem_events::is_power_mode(*v))
            .context("请先在预设模式中确认当前原厂档位")?;
        let cpu = request
            .cpu
            .map(|_| -> Result<_> {
                ensure!(
                    hardware.cpu_issue.is_none(),
                    "{}",
                    hardware.cpu_issue.as_deref().unwrap_or_default()
                );
                let initial = hardware.cpu.as_ref().context("无法读取 CPU 即时功耗上限")?;
                Ok(CpuLease {
                    initial: initial.clone(),
                    current: initial.clone(),
                    attempt: None,
                    fields: ccc_core::msr::power_field_mask(true, true),
                })
            })
            .transpose()?;
        let gpu = request
            .gpu_limit_mw
            .map(|_| -> Result<_> {
                ensure!(
                    hardware.gpu_issue.is_none(),
                    "{}",
                    hardware.gpu_issue.as_deref().unwrap_or_default()
                );
                GpuLease::capture(hardware.gpu.as_ref().context("无法读取所选 NVIDIA 独显")?)
            })
            .transpose()?;
        let record = Self {
            version: 1,
            session_id: token,
            mode,
            request,
            cpu,
            gpu,
        };
        record.validate()?;
        Ok(record)
    }

    pub fn preview(&self, hardware: &Hardware) -> Preview {
        Preview {
            token: self.session_id,
            mode: self.mode,
            request: self.request.clone(),
            cpu_before: self.cpu.as_ref().map(|c| c.initial.limits),
            gpu_before_mw: self.gpu.as_ref().map(|g| g.initial),
            gpu_id: self.gpu.as_ref().map(|g| g.id.clone()),
            gpu_name: self
                .gpu
                .as_ref()
                .and(hardware.gpu.as_ref())
                .map(|g| g.name.clone()),
        }
    }

    pub fn same_preview(&self, other: &Self) -> bool {
        let cpu_matches = match (&self.cpu, &other.cpu) {
            (Some(a), Some(b)) => a.initial.same_fields(&b.initial),
            (None, None) => true,
            _ => false,
        };
        self.mode == other.mode && self.gpu == other.gpu && cpu_matches
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1
                && self.session_id > 0
                && self.session_id < 1 << 53
                && ccc_core::oem_events::is_power_mode(self.mode),
            "无效的功耗分配恢复记录"
        );
        validate_request(&self.request)?;
        ensure!(
            self.cpu.is_some() || self.gpu.is_some(),
            "恢复记录缺少受控设备"
        );
        if let Some(lease) = &self.cpu {
            let ceiling = self.request.cpu.context("CPU 恢复记录缺少授权")?;
            ensure!(
                [(true, true), (true, false), (false, true)]
                    .into_iter()
                    .any(|(pl1, pl2)| lease.fields == ccc_core::msr::power_field_mask(pl1, pl2)),
                "CPU 恢复字段无效"
            );
            ensure!(
                (0..=15).any(|p| lease.initial.unit == ccc_core::msr::power_unit(p)),
                "CPU 功率单位无效"
            );
            let maximum = lease.initial.with_limits(ceiling)?.limits;
            for cpu in [&lease.initial, &lease.current]
                .into_iter()
                .chain(&lease.attempt)
            {
                ensure!(
                    cpu.unit == lease.initial.unit
                        && cpu.limits == Cpu::from_raw(cpu.raw, cpu.unit).limits
                        && cpu.limits.valid_baseline(),
                    "CPU 恢复记录与功耗编码不符"
                );
                if !cpu.same_fields(&lease.initial) {
                    validate_owned(cpu.limits, maximum, self.request.average_target_w.is_some())?;
                    ensure!(
                        cpu.same_fields(&lease.initial.with_limits(cpu.limits)?),
                        "CPU 恢复记录的限额启用位无效"
                    );
                }
            }
        }
        if let Some(gpu) = &self.gpu {
            gpu.validate(self.request.gpu_limit_mw.context("GPU 恢复记录缺少授权")?)?;
        }
        Ok(())
    }
}

fn validate_owned(limits: Limits, maximum: Limits, adjustable: bool) -> Result<()> {
    ensure!(
        if adjustable {
            limits.pl1_w >= crate::powerctl::PL_MIN_W
                && limits.pl1_w <= maximum.pl1_w
                && limits.pl2_w <= maximum.pl2_w
        } else {
            limits == maximum
        },
        "CPU 恢复记录超出本次功耗授权"
    );
    Ok(())
}

pub(super) struct Journal(pub PathBuf);

impl Journal {
    pub fn load(&self) -> Result<Option<Record>> {
        let file = match fs::File::open(&self.0) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            result => result.context("读取功耗分配恢复记录")?,
        };
        let mut bytes = Vec::new();
        file.take(16_385).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 16_384, "功耗分配恢复记录过大");
        let record: Record = serde_json::from_slice(&bytes).context("功耗分配恢复记录格式无效")?;
        record.validate()?;
        Ok(Some(record))
    }

    pub fn check(&self, expected: Option<&Record>) -> Result<()> {
        ensure!(
            self.load()?.as_ref() == expected,
            "功耗分配恢复记录已被外部修改"
        );
        Ok(())
    }

    pub fn replace(&self, expected: Option<&Record>, next: Option<&Record>) -> Result<()> {
        self.check(expected)?;
        if let Some(record) = next {
            record.validate()?;
            fs::create_dir_all(self.0.parent().context("恢复记录缺少目录")?)?;
            crate::storage::write(&self.0, &serde_json::to_vec(record)?)
                .context("保存功耗分配恢复记录")?;
        } else {
            fs::remove_file(&self.0).context("清理功耗分配恢复记录")?;
        }
        Ok(())
    }
}
