use super::{FanProfile, OffsetSource, checkpoint, firmware_guard, saved};
use crate::hal::{Hal, oem_dchu::Dchu};
use anyhow::{Context, Result, bail, ensure};
use ccc_core::{
    fan::{oem_duty_byte, oem_duty_percent},
    msr::with_recovery,
    settings,
};

pub(super) fn read_state(
    io: &Dchu,
    reviewed: bool,
    caps: &[u8],
    profile: &mut FanProfile,
) -> Result<()> {
    let raw = io
        .read_fan_offset(reviewed)
        .context("无法确认 EC 即时风扇偏移")?;
    let pct = oem_duty_percent(raw);
    profile.offset_raw = Some(raw);
    profile.offset_pct = Some(pct);
    if saved::keeps_mode(caps) {
        profile.offset_slot = Some(saved::mode_slot(crate::powerctl::mode::current_mode(io)?)?);
    }
    let target = saved::offset(profile.offset_slot, pct);
    profile.offset_needs_save = read_fields(io, &target)? != target;
    Ok(())
}

fn read_fields(io: &Dchu, fields: &[settings::Patch]) -> Result<Vec<settings::Patch>> {
    fields
        .iter()
        .map(|field| {
            let value = io
                .read_settings(4, field.offset as i32, field.data.len())
                .context("读取已保存的风扇偏移")?;
            Ok(settings::Patch::new(field.offset, value))
        })
        .collect()
}

#[derive(Clone, PartialEq)]
pub(crate) struct OffsetCheckpoint {
    mode: u8,
    slot: Option<usize>,
    raw: u8,
    fields: Vec<settings::Patch>,
}

impl OffsetCheckpoint {
    pub(crate) fn capture(hal: &Hal) -> Result<Self> {
        super::ensure_manual_allowed(hal)?;
        let mut current = super::read_firmware_profile(hal)?;
        super::update_offset_availability(&mut current);
        if let Some(reason) = current.offset_blocked_reason {
            bail!("{reason}");
        }
        let before = Self {
            mode: current.current_mode,
            slot: current.offset_slot,
            raw: current.offset_raw.context("未读取 EC 即时风扇偏移")?,
            fields: Vec::new(),
        };
        hal.with_dchu(|io| {
            before.check_owner(io)?;
            ensure!(
                io.read_fan_offset(hal.reviewed_dsdt)? == before.raw,
                "风扇偏移已变化，请重新调整"
            );
            let fields = read_fields(io, &saved::offset(before.slot, 0))?;
            Ok(Self { fields, ..before })
        })
    }

    pub(crate) fn source(&self) -> OffsetSource {
        OffsetSource {
            mode: self.mode,
            slot: self.slot,
            offset_pct: oem_duty_percent(self.raw),
        }
    }

    pub(crate) fn raw(&self) -> u8 {
        self.raw
    }

    fn check_owner(&self, io: &Dchu) -> Result<()> {
        firmware_guard::ensure_idle(io)?;
        ensure!(
            io.read_fan_mode()? == self.mode,
            "风扇档位已变化，请重新调整"
        );
        ensure!(
            saved::slot(io)? == self.slot,
            "风扇偏移记忆槽已变化，请重新调整"
        );
        Ok(())
    }

    fn verify(&self, io: &Dchu, reviewed: bool, raw: u8, fields: &[settings::Patch]) -> Result<()> {
        self.check_owner(io)?;
        ensure!(
            io.read_fan_offset(reviewed)? == raw && read_fields(io, fields)? == fields,
            "风扇偏移或保存值已变化，请重新读取"
        );
        Ok(())
    }

    fn recover(&self, io: &Dchu, reviewed: bool) -> Result<()> {
        self.check_owner(io)?;
        let errors = checkpoint::restore_settings_and_offset(
            io,
            reviewed,
            &self.fields,
            Some(self.raw),
            || self.check_owner(io),
        );
        ensure!(errors.is_empty(), "{}", errors.join("；"));
        Ok(())
    }

    pub(crate) fn restore(&self, hal: &Hal) -> Result<()> {
        super::ensure_manual_allowed(hal)?;
        hal.with_dchu(|io| self.recover(io, hal.reviewed_dsdt))
    }

    pub(crate) fn apply(&self, hal: &Hal, pct: u8) -> Result<()> {
        ensure!(pct <= 100, "风扇偏移范围 0–100%");
        let source = self.source();
        let target = saved::offset(source.slot, pct);
        hal.with_dchu(|io| {
            let reviewed = hal.reviewed_dsdt;
            self.verify(io, reviewed, self.raw, &self.fields)?;
            let attempt = (|| -> Result<()> {
                let raw = if pct != source.offset_pct {
                    write_offset_target(io, reviewed, pct, &target, || self.check_owner(io))?
                } else {
                    if self.fields != target {
                        settings::write_verified(io, 4, &target, None)
                            .map_err(anyhow::Error::msg)?;
                    }
                    self.raw
                };
                self.verify(io, reviewed, raw, &target)
            })();
            if let Err(error) = attempt {
                let recovery = self.recover(io, reviewed).map_err(|e| format!("{e:#}"));
                bail!(with_recovery(format!("{error:#}"), recovery));
            }
            Ok(())
        })
    }
}

pub(crate) fn set_manual_offset(
    hal: &Hal,
    expected: OffsetSource,
    pct: u32,
) -> Result<()> {
    ensure!(pct <= 100, "风扇偏移范围 0–100%");
    let before = OffsetCheckpoint::capture(hal)?;
    let source = before.source();
    ensure!(source.mode == expected.mode, "风扇档位已变化，请重新调整");
    ensure!(
        source.slot == expected.slot,
        "风扇偏移记忆槽已变化，请重新调整"
    );
    ensure!(
        source.offset_pct == expected.offset_pct,
        "风扇偏移已变化，请重新调整"
    );
    let pct = pct as u8;
    before.apply(hal, pct)
}

pub(super) fn write_offset_target(
    io: &Dchu,
    reviewed_dsdt: bool,
    pct: u8,
    patches: &[settings::Patch],
    check: impl Fn() -> Result<()>,
) -> Result<u8> {
    let raw = oem_duty_byte(f64::from(pct));
    io.set_fan_offset_verified(reviewed_dsdt, raw)?;
    check()?;
    settings::write_verified(io, 4, patches, None).map_err(anyhow::Error::msg)?;
    Ok(raw)
}
