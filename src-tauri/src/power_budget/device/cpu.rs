use super::{Cpu, Limits};
use crate::powerctl::runtime;
use anyhow::{Result, anyhow, ensure};
use ccc_core::msr::{self, MSR_PKG_POWER_LIMIT, MSR_RAPL_POWER_UNIT, MsrAccess};

impl Cpu {
    pub(crate) fn from_raw(raw: u64, unit: f64) -> Self {
        let (pl1_w, pl2_w) = msr::decode_power_limits(raw, unit);
        Self {
            raw,
            unit,
            limits: Limits { pl1_w, pl2_w },
        }
    }

    pub(crate) fn same_fields(&self, other: &Self) -> bool {
        let mask = msr::power_field_mask(true, true);
        self.unit == other.unit && self.raw & mask == other.raw & mask
    }

    pub(crate) fn with_limits(&self, target: Limits) -> Result<Self> {
        runtime::validate(&runtime::Settings {
            pl1_w: Some(target.pl1_w),
            pl2_w: Some(target.pl2_w),
            ..Default::default()
        })?;
        ensure!(
            self.unit.is_finite() && self.unit > 0.0,
            "RAPL 功率单位无效"
        );
        let at_most = |watts: f64| (watts / self.unit).floor() * self.unit;
        let raw = msr::encode_power_limit(
            self.raw,
            Some(at_most(target.pl1_w)),
            Some(at_most(target.pl2_w)),
            self.unit,
        )
        .map_err(|e| anyhow!(e))?;
        Ok(Self::from_raw(raw, self.unit))
    }
}

pub(super) fn read(io: &impl MsrAccess) -> Result<Cpu> {
    let unit = msr::power_unit(io.read(MSR_RAPL_POWER_UNIT).map_err(|e| anyhow!(e))?);
    Ok(Cpu::from_raw(
        io.read(MSR_PKG_POWER_LIMIT).map_err(|e| anyhow!(e))?,
        unit,
    ))
}

pub(super) fn check_baseline(cpu: &Cpu) -> Result<()> {
    ensure!(
        cpu.raw & (1 << 63) == 0,
        "CPU 功耗上限已被固件锁定（MSR 0x610 bit63）"
    );
    ensure!(
        cpu.limits.valid_baseline(),
        "CPU 持续与短时功耗上限的初始读数无效"
    );
    Ok(())
}

fn check_owner(current: &Cpu, expected: &Cpu) -> Result<()> {
    ensure!(current.unit == expected.unit, "CPU RAPL 功率单位已变化");
    ensure!(
        current.same_fields(expected),
        "CPU 功耗上限或启用状态已被外部更改"
    );
    Ok(())
}

pub(super) fn set(
    io: &impl MsrAccess,
    expected: &Cpu,
    target: Limits,
    begin: &mut dyn FnMut() -> Result<()>,
) -> Result<Cpu> {
    let current = read(io)?;
    check_owner(&current, expected)?;
    check_baseline(&current)?;
    let next = current.with_limits(target)?;
    if next.raw != current.raw {
        begin()?;
        msr::write_power_verified(io, next.raw, msr::power_field_mask(true, true))
            .map_err(|e| anyhow!(e))?;
    }
    Ok(next)
}

pub(super) fn restore(
    io: &impl MsrAccess,
    expected: &Cpu,
    original: &Cpu,
    begin: &mut dyn FnMut() -> Result<()>,
) -> Result<()> {
    let current = read(io)?;
    ensure!(
        current.unit == original.unit,
        "CPU RAPL 功率单位已变化，无法恢复"
    );
    let mask = msr::power_field_mask(true, true);
    if current.raw & mask == original.raw & mask {
        return Ok(());
    }
    check_owner(&current, expected)?;
    ensure!(
        current.raw & (1 << 63) == 0,
        "CPU 功耗上限已被固件锁定，无法恢复"
    );
    let raw = (current.raw & !mask) | (original.raw & mask);
    begin()?;
    msr::write_power_verified(io, raw, mask).map_err(|e| anyhow!(e))
}

#[cfg(test)]
mod tests;
