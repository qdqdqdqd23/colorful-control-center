use super::{
    super::{
        device::NotWritten,
        model::{Cpu, Hardware, Limits},
    },
    Device, Engine,
    record::{CpuLease, Record},
    verify_running,
};
use anyhow::{Context, Result, bail, ensure};
use ccc_core::msr::power_field_mask;

#[derive(Clone, Copy)]
pub(super) enum Domain {
    Cpu,
    Gpu,
}

#[derive(Clone, Copy)]
pub(super) enum RecoveryEdit {
    Unissued(Domain),
    CpuFields(u64),
    GpuReadback(u32),
    ReleaseGpu,
}

impl Record {
    // 双域同时变更时先收紧 GPU 上限，再允许 CPU 提高功耗。
    fn order(&self) -> [Domain; 2] {
        if self
            .gpu
            .as_ref()
            .zip(self.request.gpu_limit_mw)
            .is_some_and(|(lease, target)| target < lease.initial)
        {
            [Domain::Gpu, Domain::Cpu]
        } else {
            [Domain::Cpu, Domain::Gpu]
        }
    }
}

impl Engine {
    fn record(&self) -> Result<&Record> {
        self.record.as_ref().context("功耗分配恢复记录缺失")
    }

    fn update(&mut self, edit: impl FnOnce(&mut Record)) -> Result<()> {
        let current = self.record()?;
        let mut next = current.clone();
        edit(&mut next);
        let next = (next.cpu.is_some() || next.gpu.is_some()).then_some(next);
        self.journal.replace(Some(current), next.as_ref())?;
        self.record = next;
        Ok(())
    }

    pub(super) fn apply_initial(&mut self, device: &mut impl Device) -> Result<()> {
        let request = self.record()?.request.clone();
        for domain in self.record()?.order() {
            match domain {
                Domain::Cpu => {
                    if let Some(target) = request.cpu {
                        self.write_cpu(device, target)?;
                    }
                }
                Domain::Gpu => {
                    if let Some(target) = request.gpu_limit_mw {
                        self.write_gpu(device, target)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn write_cpu(&mut self, device: &mut impl Device, target: Limits) -> Result<()> {
        let record = self.record()?;
        let previous = record
            .cpu
            .as_ref()
            .context("缺少 CPU 功耗基线")?
            .current
            .clone();
        let intended = previous.with_limits(target)?;
        if previous.same_fields(&intended) {
            return Ok(());
        }
        // 写入或回读失败后，设备上可能是原值，也可能是目标值。
        self.update(|r| r.cpu.as_mut().unwrap().attempt = Some(intended.clone()))?;
        self.confirm_write(device, Domain::Cpu, verify_running)?;
        let actual = self.write_result(Domain::Cpu, device.set_cpu(&previous, target))?;
        ensure!(
            actual.same_fields(&intended),
            "CPU 上限写入后的回读与请求不符"
        );
        self.update(|r| {
            let lease = r.cpu.as_mut().unwrap();
            lease.current = actual;
            lease.attempt = None;
        })
    }

    fn write_gpu(&mut self, device: &mut impl Device, target: u32) -> Result<()> {
        let record = self.record()?;
        let lease = record.gpu.as_ref().context("缺少 GPU 功耗基线")?.clone();
        if lease.current == target {
            return Ok(());
        }
        self.update(|r| r.gpu.as_mut().unwrap().attempt = Some(target))?;
        self.confirm_write(device, Domain::Gpu, verify_running)?;
        self.set_gpu(device, &lease.id, lease.current, target)
    }

    fn set_gpu(
        &mut self,
        device: &mut impl Device,
        id: &str,
        expected: u32,
        target: u32,
    ) -> Result<()> {
        let actual = self.write_result(Domain::Gpu, device.set_gpu(id, expected, target))?;
        self.save_edit(RecoveryEdit::GpuReadback(actual))?;
        ensure!(
            actual == target,
            "独显功耗请求回读不一致：期望 {target} mW，实际 {actual} mW"
        );
        Ok(())
    }

    fn confirm_write(
        &mut self,
        device: &mut impl Device,
        domain: Domain,
        check: impl FnOnce(&Record, &Hardware) -> Result<()>,
    ) -> Result<()> {
        // 日志落盘期间也可能切换供电，写入前重新核对。
        let checked = device.inspect().and_then(|hw| check(self.record()?, &hw));
        if checked.is_err() {
            self.pending_edit = Some(RecoveryEdit::Unissued(domain));
        }
        checked
    }

    fn write_result<T>(&mut self, domain: Domain, result: Result<T>) -> Result<T> {
        if result.as_ref().is_err_and(|error| error.is::<NotWritten>()) {
            self.pending_edit = Some(RecoveryEdit::Unissued(domain));
        }
        result
    }

    fn save_edit(&mut self, edit: RecoveryEdit) -> Result<()> {
        // 保留已观察到的归属变化，日志临时不可写时只重试落盘。
        self.pending_edit = Some(edit);
        self.update(|r| match edit {
            RecoveryEdit::Unissued(Domain::Cpu) => r.cpu.as_mut().unwrap().attempt = None,
            RecoveryEdit::Unissued(Domain::Gpu) => r.gpu.as_mut().unwrap().attempt = None,
            RecoveryEdit::CpuFields(0) => r.cpu = None,
            RecoveryEdit::CpuFields(fields) => r.cpu.as_mut().unwrap().fields = fields,
            RecoveryEdit::GpuReadback(value) => {
                let lease = r.gpu.as_mut().unwrap();
                lease.current = value;
                lease.attempt = None;
            }
            RecoveryEdit::ReleaseGpu => r.gpu = None,
        })?;
        self.pending_edit = None;
        Ok(())
    }

    pub(super) fn restore(&mut self, device: &mut impl Device) -> Result<()> {
        if let Some(edit) = self.pending_edit {
            self.save_edit(edit)?;
        }
        let Some(record) = &self.record else {
            return Ok(());
        };
        let mut failures = Vec::new();
        for domain in record.order().into_iter().rev() {
            if self.record.is_none() {
                break;
            }
            self.journal.check(self.record.as_ref())?;
            let result = match domain {
                Domain::Cpu => self.restore_cpu(device),
                Domain::Gpu => self.restore_gpu(device),
            };
            if let Err(error) = result {
                failures.push(format!("{error:#}"));
                if self.pending_edit.is_some() {
                    break;
                }
            }
        }
        ensure!(failures.is_empty(), "{}", failures.join("。"));
        ensure!(self.record.is_none(), "尚有未恢复的功耗设置");
        Ok(())
    }

    fn note_external(&mut self, detail: &str) {
        if !self.external.iter().any(|s| s == detail) {
            self.external.push(detail.into());
        }
    }

    fn restore_cpu(&mut self, device: &mut impl Device) -> Result<()> {
        let record = self.record()?;
        let mode = record.mode;
        let Some(lease) = record.cpu.clone() else {
            return Ok(());
        };
        if lease.initial.same_fields(&lease.current) && lease.attempt.is_none() {
            return self.save_edit(RecoveryEdit::CpuFields(0));
        }
        let hardware = device.inspect()?;
        let live = hardware.cpu.as_ref().with_context(|| {
            hardware
                .cpu_issue
                .as_deref()
                .unwrap_or("请恢复 CPU 功耗设置的读取权限")
                .to_owned()
        })?;
        ensure!(
            live.unit == lease.initial.unit,
            "CPU 功率单位已变，仍保留原始恢复记录"
        );
        let (fields, external) = owned_cpu_fields(&lease, live);
        if external {
            self.note_external("保留了外部修改的 CPU 功耗设置");
        }
        if fields == 0 {
            return self.save_edit(RecoveryEdit::CpuFields(0));
        }
        if fields != lease.fields {
            // 放弃的字段以后即使再次等于本会话旧值，也继续归外部设置。
            self.save_edit(RecoveryEdit::CpuFields(fields))?;
            require_original_scope(mode, &device.inspect()?)?;
        } else {
            require_original_scope(mode, &hardware)?;
        }
        let original = Cpu::from_raw(
            (live.raw & !fields) | (lease.initial.raw & fields),
            live.unit,
        );
        ensure!(
            original.limits.valid_baseline(),
            "外部 CPU 设置与原始上限冲突，请检查持续和短时上限的顺序及读数"
        );
        device.restore_cpu(live, &original)?;
        self.save_edit(RecoveryEdit::CpuFields(0))
    }

    fn restore_gpu(&mut self, device: &mut impl Device) -> Result<()> {
        let record = self.record()?;
        let Some(lease) = record.gpu.clone() else {
            return Ok(());
        };
        if lease.initial == lease.current && lease.attempt.is_none() {
            return self.save_edit(RecoveryEdit::ReleaseGpu);
        }
        let hardware = device.inspect()?;
        let live = hardware.gpu.as_ref().with_context(|| {
            hardware
                .gpu_issue
                .as_deref()
                .unwrap_or("请恢复原 NVIDIA 独显的访问")
                .to_owned()
        })?;
        ensure!(live.id == lease.id, "请重新连接或启用原 NVIDIA 独显");
        let current = live.requested_mw.context("请恢复独显请求上限的读取权限")?;
        if current == lease.initial {
            return self.save_edit(RecoveryEdit::ReleaseGpu);
        }
        if current != lease.current && Some(current) != lease.attempt {
            ensure!(
                lease.attempt.is_none(),
                "无法确认独显上次写入的结果，请将请求上限恢复为 {} mW 后重试",
                lease.initial
            );
            self.note_external("保留了外部修改的 GPU 请求上限");
            return self.save_edit(RecoveryEdit::ReleaseGpu);
        }
        require_original_scope(record.mode, &hardware)?;
        if let Some(issue) = hardware.gpu_issue {
            bail!("GPU 恢复受限：{issue}");
        }
        ensure!(
            live.min_mw
                .zip(live.max_mw)
                .is_some_and(|(min, max)| (min..=max).contains(&lease.initial)),
            "GPU 驱动当前不允许恢复原请求上限"
        );
        self.update(|record| {
            let gpu = record.gpu.as_mut().unwrap();
            gpu.current = current;
            gpu.attempt = Some(lease.initial);
        })?;
        self.confirm_write(device, Domain::Gpu, |record, hardware| {
            require_original_scope(record.mode, hardware)
        })?;
        self.set_gpu(device, &lease.id, current, lease.initial)?;
        self.save_edit(RecoveryEdit::ReleaseGpu)
    }
}

fn owned_cpu_fields(lease: &CpuLease, live: &Cpu) -> (u64, bool) {
    let mut fields = 0;
    let mut external = false;
    for mask in [power_field_mask(true, false), power_field_mask(false, true)] {
        let actual = live.raw & mask;
        if lease.fields & mask == 0 || actual == lease.initial.raw & mask {
            continue;
        }
        if actual == lease.current.raw & mask
            || lease
                .attempt
                .as_ref()
                .is_some_and(|cpu| cpu.raw & mask == actual)
        {
            fields |= mask;
        } else {
            external = true;
        }
    }
    (fields, external)
}

fn require_original_scope(mode: u8, hardware: &Hardware) -> Result<()> {
    let name = crate::powerctl::mode::MODE_LABELS
        .get(usize::from(mode))
        .context("原厂档位记录无效")?;
    ensure!(
        hardware.ac_online.is_some(),
        "暂时无法确认供电，取得交流供电状态后会重新检查"
    );
    ensure!(
        hardware.ac_online == Some(true),
        "请接回交流电源，在原厂{name}档位下恢复本次设置的上限"
    );
    ensure!(
        hardware.mode.is_some(),
        "暂时无法读取原厂档位，恢复访问后会重新检查"
    );
    ensure!(
        hardware.mode == Some(mode),
        "请切回原厂{name}档位，以恢复该档位下本次设置的上限"
    );
    Ok(())
}
