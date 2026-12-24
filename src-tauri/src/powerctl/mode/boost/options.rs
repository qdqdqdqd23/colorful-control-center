use super::super::workflow::{Snapshot, validate_fan_policy};
use super::*;

pub(crate) struct Plan {
    revision: String,
    before: Snapshot,
    target: CoreSnapshot,
    fan: Option<fanctl::ModePolicy>,
}
#[derive(Default)]
pub(crate) struct Change {
    saved: bool,
    command: bool,
    fan: bool,
}
impl Change {
    pub fn dirty(&self) -> bool {
        self.saved || self.command || self.fan
    }
}
impl Plan {
    pub fn prepare(hal: &Hal, values: &Values, profile_fan: Option<u8>) -> Result<Self> {
        values.validate()?;
        hal.with_dchu(|io| super::super::support::ensure(io))?;
        let driver = active_driver(hal)?;
        let current = hal.with_dchu(|io| preview(io, driver))?;
        let preferences = values.preferences(current.core.preferences, current.caps)?;
        let command = option_command(current.core.mode, preferences, current.runtime_options);
        let fan = current.fan_target(command, None)?;
        if command & 0x40 != 0 && (profile_fan.is_some() || command != current.core.command) {
            let fan = match profile_fan {
                Some(fan) => fan,
                None if current.fan == Some(FAN_MODE_NOISELESS) && fan == Some(FAN_MODE_AUTO) => {
                    FAN_MODE_AUTO
                }
                None => current.fan.ok_or_else(|| anyhow!("无法确认开启风扇加速前的风扇档位"))?,
            };
            validate_active_fan(true, fan)?;
        }
        let target = CoreSnapshot {
            preferences,
            command,
            ..current.core
        };
        Self::from_preview(hal, current, target, fan, false)
    }
    pub(super) fn from_preview(
        hal: &Hal,
        current: Preview,
        target: CoreSnapshot,
        fan: Option<u8>,
        remember_quiet: bool,
    ) -> Result<Self> {
        let send = target.command != current.core.command;
        if send && target.command & 0x80 != 0 && current.driver != Some(true) {
            bail!("未确认动态调校驱动，不能激活动态调校");
        }
        let fan = fan.map(|mode| {
            let saved = if target.mode == 3 && mode == FAN_MODE_NOISELESS {
                FAN_MODE_AUTO
            } else {
                mode
            };
            fanctl::ModePolicy::explicit(mode, saved, None)
        });
        if let Some(fan) = fan {
            validate_fan_policy(hal, fan, target.command & 0x40 != 0)?;
        }
        let checkpoint = (send || fan.is_some())
            .then(|| {
                fan_checkpoint(
                    hal,
                    target.mode,
                    fan.is_some(),
                    remember_quiet && fan.is_some(),
                )
            })
            .transpose()?;
        if send && fan.is_none() && target.command & 0x40 != 0 {
            if let Some(source) = &checkpoint {
                validate_active_fan(true, source.mode())?;
            }
        }
        review_revision(hal, &current.revision, checkpoint.is_some())?;
        Ok(Self {
            revision: current.revision,
            before: Snapshot::options(current.core, checkpoint),
            target,
            fan,
        })
    }
    pub fn changes_runtime(&self) -> bool {
        self.target.command != self.before.core.command
    }
    pub(crate) fn target_fan_mode(&self) -> Option<u8> {
        self.fan.and_then(|fan| fan.mode())
    }
    pub fn execute(&self, hal: &Hal, change: &mut Change) -> Result<()> {
        review_revision(hal, &self.revision, self.before.fan.is_some())?;
        if self.target == self.before.core && self.fan.is_none() {
            return Ok(());
        }
        if let Some(fan) = &self.before.fan {
            if fan_checkpoint(
                hal,
                self.target.mode,
                self.fan.is_some(),
                fan.entertainment_quiet().is_some(),
            )? != *fan
            {
                bail!("模式恢复所需的风扇状态已变化，请重新预览");
            }
        }
        let previous_baseline = self.before.remember(hal)?;
        if let Err(error) = self.apply(hal, change) {
            if !change.dirty() {
                hal.recovery()?.oem_mode = previous_baseline;
                return Err(error);
            }
            let recovery = self.rollback(hal, change, true);
            bail!(ccc_core::msr::with_recovery(
                format!("性能选项设置失败：{error:#}"),
                recovery.map_err(|error| format!("{error:#}"))
            ));
        }
        Ok(())
    }
    fn apply(&self, hal: &Hal, change: &mut Change) -> Result<()> {
        let send = self.target.command != self.before.core.command;
        let source = self.before.fan.as_ref();
        let handoff = send
            && self.fan.is_some()
            && self.target.command & 0x40 != 0
            && fanctl::handoff_for_turbo(hal, &mut change.fan)?;
        hal.with_dchu(|io| write_target(io, self.before.core, self.target, change))?;
        if let Some(fan) = self.fan {
            change.fan = true;
            let automatic_handoff = handoff
                || send
                    && (self.target.command ^ self.before.core.command) & 0x40 != 0
                    && fan.mode() == Some(FAN_MODE_AUTO);
            fanctl::apply_preset_policy(hal, self.target.mode, fan, automatic_handoff)?;
            let source = source.ok_or_else(|| anyhow!("缺少选项联动风扇的写入前快照"))?;
            fanctl::preserve_option_values(hal, self.target.mode, source)?;
            if source.entertainment_quiet().is_some() {
                let quiet = Patch::new(
                    fanctl::saved::ENTERTAINMENT_QUIET_OFFSET,
                    [u8::from(fan.mode() == Some(FAN_MODE_NOISELESS))],
                );
                hal.with_dchu(|io| {
                    check_recover_mode(io, self.target)?;
                    settings::write_verified(io, 4, &[quiet], None).map_err(anyhow::Error::msg)
                })?;
            }
        } else if let Some(source) = source {
            fanctl::preserve_after_mode_command(hal, self.target.mode, source)?;
        }
        if self.before.fan.is_some() {
            hal.with_dchu(|io| {
                if capture(io, false)? != self.target {
                    bail!("风扇确认完成时性能选项或模式已变化");
                }
                if let Some(expected) = self.target_fan_mode() {
                    let selected =
                        fanctl::selected_firmware_mode(io, io.read_fan_mode()?, hal.reviewed_dsdt);
                    if selected != expected {
                        bail!("复核曲线及偏移后风扇档位为 {selected}，目标为 {expected}");
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    pub fn rollback(&self, hal: &Hal, change: &mut Change, restore_fan: bool) -> Result<()> {
        if !change.dirty() {
            return Ok(());
        }
        if change.command || change.fan {
            fanctl::ensure_manual_allowed(hal)?;
        }
        let before = self.before.core;
        hal.with_dchu(|io| check_recover_mode(io, before))?;
        let mut errors = Vec::new();
        if change.saved || change.command {
            let result = (|| {
                if change.command {
                    change.fan = true;
                    prepare_recovery(hal, before, &mut change.fan)?;
                }
                hal.with_dchu(|io| recover_options(io, before, change.command))
            })();
            match result {
                Ok(()) => {
                    change.saved = false;
                    change.command = false;
                }
                Err(error) => errors.push(format!("性能选项：{error:#}")),
            }
        }
        if change.fan && restore_fan {
            if let Some(fan) = &self.before.fan {
                match fanctl::preserve_after_mode_command(hal, before.mode, fan) {
                    Ok(()) => change.fan = false,
                    Err(error) => errors.push(format!("关联风扇：{error:#}")),
                }
            }
        }
        if !errors.is_empty() {
            bail!(errors.join("；"));
        }
        Ok(())
    }
}

fn fan_checkpoint(
    hal: &Hal,
    power_mode: u8,
    changes_fan: bool,
    remember_quiet: bool,
) -> Result<fanctl::FanCheckpoint> {
    fanctl::ensure_manual_allowed(hal)?;
    let mut checkpoint = fanctl::checkpoint_for_options(hal, power_mode, changes_fan)?;
    if remember_quiet {
        checkpoint.remember_entertainment_quiet(
            hal.with_dchu(|io| fanctl::saved::entertainment_quiet(io))?,
        );
    }
    Ok(checkpoint)
}

fn check_recover_mode(io: &impl ModeIo, before: CoreSnapshot) -> Result<()> {
    if current_mode(io)? != before.mode {
        bail!("当前模式已变化，拒绝旧选项恢复");
    }
    Ok(())
}

pub(super) fn write_target(
    io: &impl ModeIo,
    before: CoreSnapshot,
    target: CoreSnapshot,
    change: &mut Change,
) -> Result<()> {
    if capture(io, false)? != before {
        bail!("写入前性能选项或当前模式已变化，请重新预览");
    }
    if before.preferences != target.preferences {
        change.saved = true;
        write_saved(io, target.preferences)?;
    }
    if before.command != target.command {
        check_recover_mode(io, target)?;
        validate_entertainment_command(io, target.command)?;
        change.command = true;
        change.fan = true;
        io.send_mode(target.command)?;
    }
    if capture(io, false)? != target {
        bail!("性能选项命令或保存值回读不一致");
    }
    Ok(())
}

fn recover_options(io: &impl ModeIo, before: CoreSnapshot, send: bool) -> Result<()> {
    check_recover_mode(io, before)?;
    let mut errors = Vec::new();
    for (page, offset, value) in [
        (4, 8, before.preferences[0]),
        (1, 32, before.preferences[1]),
    ] {
        if byte(io, page, offset).is_ok_and(|current| current == value) {
            continue;
        }
        if let Err(error) = settings::write_verified(io, page, &[Patch::new(offset, [value])], None)
        {
            errors.push(error);
        }
    }
    if send {
        if let Err(error) = validate_entertainment_command(io, before.command)
            .and_then(|_| io.send_mode(before.command))
        {
            errors.push(format!("{error:#}"));
        }
    }
    match capture(io, false) {
        Ok(current) if current == before => (),
        Ok(_) => errors.push("性能选项恢复回读不一致".into()),
        Err(error) => errors.push(format!("恢复回读：{error:#}")),
    }
    if !errors.is_empty() {
        bail!(errors.join("；"));
    }
    Ok(())
}

pub(in crate::powerctl::mode) fn restore_options_snapshot(
    hal: &Hal,
    before: &Snapshot,
) -> Result<()> {
    let current = hal.with_dchu(|io| capture(io, false))?;
    if current.mode != before.core.mode {
        bail!("当前模式已变化，拒绝旧选项恢复");
    }
    let send = before.fan.is_some() && current.command != before.core.command;
    if before.fan.is_some() {
        fanctl::ensure_manual_allowed(hal)?;
    }
    if send {
        prepare_recovery(hal, before.core, &mut false)?;
    }
    let options = hal.with_dchu(|io| recover_options(io, before.core, send));
    let fan = before
        .fan
        .as_ref()
        .map(|source| fanctl::preserve_after_mode_command(hal, before.core.mode, source))
        .transpose();
    match (options, fan) {
        (Err(error), Err(fan)) => bail!("性能选项：{error:#}；关联风扇：{fan:#}"),
        (Err(error), _) | (_, Err(error)) => Err(error),
        _ => Ok(()),
    }
}

pub(crate) fn ensure_fan_allowed(hal: &Hal, fan: u8) -> Result<()> {
    hal.with_dchu(|io| ensure_fan_allowed_on(io, fan))
}

pub(crate) fn ensure_fan_allowed_on(io: &impl ModeIo, fan: u8) -> Result<()> {
    if matches!(fan, FAN_MODE_CUSTOM | FAN_MODE_NOISELESS) {
        validate_active_fan(turbo_enabled(io, current_mode(io)?)?, fan)?;
    }
    Ok(())
}

pub(crate) fn validate_active_fan(turbo: bool, fan: u8) -> Result<()> {
    if turbo && fan == FAN_MODE_NOISELESS {
        bail!("风扇加速与{NOISELESS_FAN_LABEL}不能同时开启");
    }
    if turbo && fan == FAN_MODE_CUSTOM {
        bail!("风扇加速不能与自定义固件风扇曲线同时启用");
    }
    Ok(())
}
