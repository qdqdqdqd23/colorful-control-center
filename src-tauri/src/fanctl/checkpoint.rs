use super::{CurveKind, FAN_MODE_AUTO, FanProfile, saved};
use crate::{
    hal::{Hal, oem_dchu::Dchu},
    powerctl::mode::boost,
};
use anyhow::{Result, anyhow, bail, ensure};
use ccc_core::{
    fan::{OemCurveTable, oem_duty_percent, oem_page4_offsets},
    msr::with_recovery,
    settings::{self, Patch},
};
mod storage;
pub(crate) use storage::StoredCheckpoint;

#[derive(Clone, PartialEq)]
pub struct FanCheckpoint {
    table: Option<OemCurveTable>,
    rpm_pairs: Option<Vec<ccc_core::rpm::Pair>>,
    fields: Vec<Patch>,
    option_writes_mode: Option<bool>,
    mode: u8,
    offset_raw: Option<u8>,
}

impl FanCheckpoint {
    pub(crate) fn mode(&self) -> u8 {
        self.mode
    }
    pub(crate) fn offset(&self) -> Option<u8> {
        self.offset_raw.map(oem_duty_percent)
    }
    pub(crate) fn entertainment_quiet(&self) -> Option<bool> {
        self.fields
            .iter()
            .find(|patch| patch.offset == saved::ENTERTAINMENT_QUIET_OFFSET)
            .map(|patch| patch.data == [1])
    }
    pub(crate) fn remember_entertainment_quiet(&mut self, enabled: bool) {
        settings::remember(
            &mut self.fields,
            vec![Patch::new(
                saved::ENTERTAINMENT_QUIET_OFFSET,
                [u8::from(enabled)],
            )],
        );
    }
    pub(crate) fn saved_settings_differ(&self, other: &Self) -> bool {
        self.table != other.table
            || self.rpm_pairs != other.rpm_pairs
            || self
                .fields
                .iter()
                .filter(|patch| patch.offset >= 16)
                .ne(other.fields.iter().filter(|patch| patch.offset >= 16))
    }
    fn owned_fields(&self) -> &[Patch] {
        // 纯 DTT 读取基础模式以识别自动策略，保存字段仍由原功能管理。
        if self.option_writes_mode == Some(false) {
            &[]
        } else {
            &self.fields
        }
    }

    pub(crate) fn remember_missing(&mut self, later: &Self) {
        if self.option_writes_mode.is_none() {
            if let Some(enabled) = later.entertainment_quiet() {
                self.remember_entertainment_quiet(enabled);
            }
            return;
        }
        let mut fields = later.fields.clone();
        for prior in self.owned_fields() {
            if let Some(enclosing) = fields.iter_mut().find(|f| {
                f.offset <= prior.offset
                    && prior.offset + prior.data.len() <= f.offset + f.data.len()
            }) {
                let start = prior.offset - enclosing.offset;
                enclosing.data[start..start + prior.data.len()].copy_from_slice(&prior.data);
            } else {
                fields.push(prior.clone());
            }
        }
        self.fields = fields;
        self.option_writes_mode = later
            .option_writes_mode
            .map(|writes| writes || self.option_writes_mode == Some(true));
    }

    pub(super) fn curve_table(&self) -> Result<OemCurveTable> {
        self.table
            .ok_or_else(|| anyhow!("缺少已读取的即时固件曲线"))
    }
}

pub fn checkpoint(hal: &Hal, include_curve: bool) -> Result<FanCheckpoint> {
    capture(hal, &super::read_firmware_profile(hal)?, include_curve)
}

pub(super) fn capture(
    hal: &Hal,
    current: &FanProfile,
    include_curve: bool,
) -> Result<FanCheckpoint> {
    capture_hardware(hal, current, include_curve, None)
}

pub(crate) fn checkpoint_for_options(
    hal: &Hal,
    power_mode: u8,
    changes_fan: bool,
) -> Result<FanCheckpoint> {
    let current = super::read_firmware_profile(hal)?;
    capture_hardware(hal, &current, true, Some((power_mode, changes_fan)))
}

fn capture_hardware(
    hal: &Hal,
    current: &FanProfile,
    include_curve: bool,
    option: Option<(u8, bool)>,
) -> Result<FanCheckpoint> {
    let custom = include_curve && current.custom_supported;
    let rpm_pairs = (custom && current.curve_kind == CurveKind::RpmTable)
        .then(|| super::rpm::checkpoint(hal).map(|snapshot| snapshot.pairs))
        .transpose()?;
    let (table, fields, offset_raw) = hal.with_dchu(|io| {
        ensure!(
            io.read_fan_mode()? == current.current_mode,
            "EC 风扇档位已变化，请重新读取"
        );
        let table = (custom && current.curve_kind == CurveKind::TwoPoint)
            .then(|| io.read_fan_curve_table(hal.reviewed_dsdt))
            .transpose()?;
        let fields = if let Some((power_mode, changes_fan)) = option {
            super::ensure_preset(io, power_mode)?;
            let mut fields = vec![Patch::new(
                saved::MODE_OFFSET,
                io.read_settings(4, saved::MODE_OFFSET as i32, 1)?,
            )];
            if changes_fan && let Some(slot) = super::preset_slot(io, power_mode)? {
                let offset = saved::MODE_SLOTS_OFFSET + slot;
                fields.push(Patch::new(offset, io.read_settings(4, offset as i32, 1)?));
            }
            fields
        } else {
            full_settings(io, current, table.is_some())?
        };
        let offset_raw = current
            .offset_raw
            .map(|_| io.read_fan_offset(hal.reviewed_dsdt))
            .transpose()?;
        Ok((table, fields, offset_raw))
    })?;
    Ok(FanCheckpoint {
        table,
        rpm_pairs,
        fields,
        option_writes_mode: option.map(|(_, changes_fan)| changes_fan),
        mode: current.current_mode,
        offset_raw,
    })
}

fn full_settings(io: &Dchu, current: &FanProfile, two_point: bool) -> Result<Vec<Patch>> {
    let page = io.read_settings(4, 0, 256)?;
    let mut fields = [saved::MODE_OFFSET, saved::FAN_OFFSET]
        .map(|offset| Patch::new(offset, [page[offset]]))
        .to_vec();
    if two_point {
        for (index, _) in current
            .fans
            .iter()
            .enumerate()
            .filter(|(_, fan)| fan.present)
        {
            let (duty, temp, slope) = oem_page4_offsets(index);
            fields.extend([
                Patch::new(duty, page[duty..duty + 4].to_vec()),
                Patch::new(temp, page[temp..temp + 4].to_vec()),
                Patch::new(slope, page[slope..slope + 6].to_vec()),
            ]);
        }
    }
    fields.extend(saved::capture_slots(io)?);
    Ok(fields)
}

pub(super) fn edit_curve_table(
    hal: &Hal,
    power_mode: u8,
    before: &FanCheckpoint,
    table: &OemCurveTable,
    patches: &[Patch],
) -> Result<()> {
    let original = before.curve_table()?;
    hal.with_dchu(|io| {
        let check = || super::ensure_preset(io, power_mode);
        check()?;
        super::require_custom_mode(io.read_fan_mode()?)?;
        let result = (|| -> Result<()> {
            io.write_fan_curve_table(hal.reviewed_dsdt, table)?;
            check()?;
            super::require_custom_mode(io.read_fan_mode()?)?;
            settings::apply(io, 4, patches, None).map_err(anyhow::Error::msg)?;
            check()
        })();
        if let Err(error) = result {
            let recovery = check()
                .and_then(|()| io.write_fan_curve_table(hal.reviewed_dsdt, &original))
                .map_err(|error| format!("恢复即时曲线：{error:#}"));
            bail!(with_recovery(format!("{error:#}"), recovery));
        }
        Ok(())
    })
}

pub(super) fn transact(
    hal: &Hal,
    power_mode: u8,
    before: &FanCheckpoint,
    attempt: impl FnOnce(&Dchu) -> Result<()>,
) -> Result<()> {
    hal.with_dchu(|io| {
        super::ensure_preset(io, power_mode)?;
        ensure!(
            io.read_fan_mode()? == before.mode,
            "EC 风扇档位已变化，请重新读取"
        );
        Ok(())
    })?;
    if let Err(error) = hal.with_dchu(|io| {
        super::ensure_preset(io, power_mode)?;
        attempt(io)
    }) {
        let recovery = hal
            .with_dchu(|io| super::ensure_preset(io, power_mode))
            .and_then(|()| restore_checkpoint(hal, before))
            .map_err(|error| format!("{error:#}"));
        bail!(with_recovery(format!("{error:#}"), recovery));
    }
    Ok(())
}

pub fn restore_checkpoint(hal: &Hal, before: &FanCheckpoint) -> Result<()> {
    super::ensure_manual_allowed(hal)?;
    let errors = hal.with_dchu(|io| Ok(restore_hardware(hal, io, before)))?;
    if !errors.is_empty() {
        bail!(errors.join("；"));
    }
    Ok(())
}

fn restore_hardware(hal: &Hal, io: &Dchu, before: &FanCheckpoint) -> Vec<String> {
    let mut errors = Vec::new();
    record_error(
        &mut errors,
        "即时风扇策略",
        restore_policy(hal, io, before.mode, &before.fields),
    );
    if let Err(error) = restore_values(hal, io, before, &mut errors, || Ok(())) {
        errors.push(format!("{error:#}"));
    }
    errors
}

pub(crate) fn preserve_after_mode_command(
    hal: &Hal,
    power_mode: u8,
    before: &FanCheckpoint,
) -> Result<()> {
    hal.with_dchu(|io| {
        let check = || super::ensure_preset(io, power_mode);
        check()?;
        let (mode, automatic) = original_policy(hal, before.mode, &before.fields);
        if !io.observe_fan_policy(mode, automatic)? {
            check()?;
            restore_policy(hal, io, before.mode, &before.fields)?;
        }
        let mut errors = Vec::new();
        restore_values(hal, io, before, &mut errors, check)?;
        ensure!(errors.is_empty(), "{}", errors.join("；"));
        check()
    })
}

fn restore_values(
    hal: &Hal,
    io: &Dchu,
    before: &FanCheckpoint,
    errors: &mut Vec<String>,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    restore_curves(hal, io, before, errors, &check)?;
    errors.extend(restore_settings_and_offset(
        io,
        hal.reviewed_dsdt,
        before.owned_fields(),
        before.offset_raw,
        &check,
    ));
    check()?;
    let (mode, automatic) = original_policy(hal, before.mode, &before.fields);
    record_error(
        errors,
        "复核即时风扇策略",
        io.read_fan_mode().and_then(|actual| {
            ensure!(
                actual == mode || automatic && actual == super::FAN_MODE_FIRMWARE_SILENT,
                "恢复后风扇档位为 {actual}，原策略为 {mode}"
            );
            Ok(())
        }),
    );
    Ok(())
}

pub(crate) fn preserve_option_values(
    hal: &Hal,
    power_mode: u8,
    before: &FanCheckpoint,
) -> Result<()> {
    hal.with_dchu(|io| {
        let check = || super::ensure_preset(io, power_mode);
        let mut errors = Vec::new();
        restore_curves(hal, io, before, &mut errors, &check)?;
        errors.extend(restore_settings_and_offset(
            io,
            hal.reviewed_dsdt,
            &[],
            before.offset_raw,
            check,
        ));
        ensure!(errors.is_empty(), "{}", errors.join("；"));
        check()
    })
}

fn restore_curves(
    hal: &Hal,
    io: &Dchu,
    before: &FanCheckpoint,
    errors: &mut Vec<String>,
    check: &impl Fn() -> Result<()>,
) -> Result<()> {
    if let Some(pairs) = &before.rpm_pairs {
        check()?;
        record_error(errors, "十级 RPM 表", super::rpm::restore_pairs(io, pairs));
    }
    if let Some(table) = &before.table {
        check()?;
        record_error(
            errors,
            "固件曲线",
            io.write_fan_curve_table(hal.reviewed_dsdt, table),
        );
    }
    Ok(())
}

pub(super) fn restore_settings_and_offset(
    io: &Dchu,
    reviewed_dsdt: bool,
    fields: &[Patch],
    offset: Option<u8>,
    check: impl Fn() -> Result<()>,
) -> Vec<String> {
    let mut errors = Vec::new();
    for field in fields {
        if let Err(error) = check() {
            errors.push(format!("{error:#}"));
            return errors;
        }
        let current = io.read_settings(4, field.offset as i32, field.data.len());
        if current.is_ok_and(|data| data == field.data) {
            continue;
        }
        record_error(
            &mut errors,
            &format!("保存字段 {}", field.offset),
            settings::write_verified(io, 4, std::slice::from_ref(field), None)
                .map_err(anyhow::Error::msg),
        );
    }
    if let Err(error) = check() {
        errors.push(format!("{error:#}"));
        return errors;
    }
    if let Some(offset) = offset
        && !io
            .read_fan_offset(reviewed_dsdt)
            .is_ok_and(|raw| raw == offset)
    {
        record_error(
            &mut errors,
            "即时偏移",
            io.set_fan_offset_verified(reviewed_dsdt, offset),
        );
    }
    errors
}

fn record_error(errors: &mut Vec<String>, label: &str, result: Result<()>) {
    if let Err(error) = result {
        errors.push(format!("{label}：{error:#}"));
    }
}

fn original_policy(hal: &Hal, mode: u8, fields: &[Patch]) -> (u8, bool) {
    let automatic = hal.reviewed_dsdt
        && matches!(mode, FAN_MODE_AUTO | super::FAN_MODE_FIRMWARE_SILENT)
        && fields
            .iter()
            .any(|field| field.offset == saved::MODE_OFFSET && field.data == [FAN_MODE_AUTO]);
    (if automatic { FAN_MODE_AUTO } else { mode }, automatic)
}

pub(super) fn restore_policy(hal: &Hal, io: &Dchu, mode: u8, fields: &[Patch]) -> Result<()> {
    let (target, automatic) = original_policy(hal, mode, fields);
    boost::ensure_fan_allowed_on(io, target)?;
    if automatic
        && (mode == super::FAN_MODE_FIRMWARE_SILENT
            || !io.read_fan_mode().is_ok_and(|mode| mode == FAN_MODE_AUTO))
    {
        io.restore_automatic_policy()
    } else {
        io.restore_fan_mode(target)
    }
}
