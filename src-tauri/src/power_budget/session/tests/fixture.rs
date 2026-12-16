use super::super::{Device, Engine, Feedback};
use crate::power_budget::{
    device::NotWritten,
    model::{Cpu, Gpu, Hardware, Limits, Request, Sample},
};
use anyhow::{Result, anyhow, bail, ensure};
use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub(super) fn limits(pl1_w: f64, pl2_w: f64) -> Limits {
    Limits { pl1_w, pl2_w }
}

pub(super) fn request(cpu: Option<Limits>, gpu_limit_mw: Option<u32>) -> Request {
    Request {
        cpu,
        gpu_limit_mw,
        average_target_w: None,
    }
}

pub(super) fn average(pl1: f64, pl2: f64) -> Request {
    Request {
        cpu: Some(limits(pl1, pl2)),
        gpu_limit_mw: None,
        average_target_w: Some(100.0),
    }
}

pub(super) fn sample(watts: f64, seconds: u64) -> Sample {
    Sample::Measured {
        watts,
        elapsed: Duration::from_secs(seconds),
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Write {
    Cpu(Limits),
    CpuRestore,
    Gpu(u32),
}

pub(super) struct Fake {
    pub hw: Hardware,
    pub inspections: u32,
    pub unplug_on_inspection: Option<u32>,
    pub corrupt_journal_on_inspection: Option<PathBuf>,
    pub sample: Sample,
    pub samples: u32,
    pub resets: u32,
    pub writes: Vec<Write>,
    pub gpu_fault_after_write: bool,
    pub gpu_readbacks: VecDeque<u32>,
    pub external_gpu_race: bool,
    pub cpu_restore_fault: bool,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            hw: Hardware {
                ac_online: Some(true),
                mode: Some(2),
                cpu: Some(
                    Cpu::from_raw(0, 0.125)
                        .with_limits(limits(60.0, 95.0))
                        .unwrap(),
                ),
                gpu: Some(Gpu {
                    id: "GPU-A".into(),
                    name: "独显".into(),
                    requested_mw: Some(100_000),
                    min_mw: Some(50_000),
                    max_mw: Some(130_000),
                    enforced_mw: Some(85_000),
                }),
                ..Hardware::default()
            },
            sample: sample(100.0, 1),
            inspections: 0,
            unplug_on_inspection: None,
            corrupt_journal_on_inspection: None,
            samples: 0,
            resets: 0,
            writes: Vec::new(),
            gpu_fault_after_write: false,
            gpu_readbacks: VecDeque::new(),
            external_gpu_race: false,
            cpu_restore_fault: false,
        }
    }
}

impl Fake {
    pub fn cpu(&self) -> &Cpu {
        self.hw.cpu.as_ref().unwrap()
    }
    pub fn gpu(&mut self) -> &mut Gpu {
        self.hw.gpu.as_mut().unwrap()
    }

    pub fn edit_field(&mut self, mask: u64, raw: u64) {
        let cpu = self.cpu();
        self.hw.cpu = Some(Cpu::from_raw((cpu.raw & !mask) | (raw & mask), cpu.unit));
    }
}

impl Device for Fake {
    fn inspect(&mut self) -> Result<Hardware> {
        self.inspections += 1;
        if self.unplug_on_inspection == Some(self.inspections) {
            self.hw.ac_online = Some(false);
        }
        if let Some(path) = self.corrupt_journal_on_inspection.take() {
            std::fs::write(path, b"conflict")?;
        }
        Ok(self.hw.clone())
    }
    fn preview_sample(&mut self) -> Sample {
        self.sample()
    }
    fn sample(&mut self) -> Sample {
        self.samples += 1;
        self.sample
    }
    fn reset_sampling(&mut self) {
        self.resets += 1;
    }

    fn set_cpu(&mut self, expected: &Cpu, target: Limits) -> Result<Cpu> {
        ensure!(self.cpu().same_fields(expected), "CPU CAS");
        let actual = self.cpu().with_limits(target)?;
        self.hw.cpu = Some(actual.clone());
        self.writes.push(Write::Cpu(actual.limits));
        Ok(actual)
    }

    fn restore_cpu(&mut self, expected: &Cpu, original: &Cpu) -> Result<()> {
        ensure!(self.cpu().same_fields(expected), "CPU restore CAS");
        self.writes.push(Write::CpuRestore);
        if std::mem::take(&mut self.cpu_restore_fault) {
            bail!("CPU 测试恢复失败");
        }
        self.edit_field(ccc_core::msr::power_field_mask(true, true), original.raw);
        Ok(())
    }

    fn set_gpu(&mut self, id: &str, expected_mw: u32, target_mw: u32) -> Result<u32> {
        if std::mem::take(&mut self.external_gpu_race) {
            self.gpu().requested_mw = Some(target_mw);
            return Err(NotWritten(anyhow!("外部程序先设置了同一目标")).into());
        }
        ensure!(
            self.gpu().id == id && self.gpu().requested_mw == Some(expected_mw),
            "GPU CAS"
        );
        let actual = self.gpu_readbacks.pop_front().unwrap_or(target_mw);
        self.gpu().requested_mw = Some(actual);
        self.writes.push(Write::Gpu(target_mw));
        if std::mem::take(&mut self.gpu_fault_after_write) {
            bail!("GPU 测试回读失败");
        }
        Ok(actual)
    }
}

pub(super) struct Rig {
    _directory: TempDir,
    pub path: PathBuf,
    pub engine: Engine,
    pub device: Fake,
    pub clock: Instant,
}

impl Rig {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("recovery.json");
        Self {
            engine: Engine::new(path.clone()),
            path,
            _directory: directory,
            device: Fake::default(),
            clock: Instant::now(),
        }
    }

    pub fn start(&mut self, request: Request) -> u64 {
        let preview = self
            .engine
            .preview(&mut self.device, request.clone())
            .unwrap();
        self.engine.start(&mut self.device, preview.token).unwrap();
        if request.average_target_w.is_some() {
            self.engine.feedback = Some(Feedback::new(self.clock));
        }
        preview.token
    }

    pub fn ticks(&mut self, seconds: u32, sample: Sample) {
        self.device.sample = sample;
        for _ in 0..seconds {
            self.clock += Duration::from_secs(1);
            self.engine.tick_at(&mut self.device, self.clock);
        }
    }

    pub fn measured(&mut self, seconds: u32, watts: f64) {
        self.ticks(seconds, sample(watts, 1));
    }
}
