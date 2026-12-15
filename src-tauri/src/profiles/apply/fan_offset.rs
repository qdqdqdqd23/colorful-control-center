use super::*;
use anyhow::{Context, ensure};
use fanctl::{FAN_MODE_AUTO, FAN_MODE_NOISELESS, ModePolicy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OffsetReview {
    firmware_mode: u8,
    selected_mode: u8,
    #[serde(deserialize_with = "Option::deserialize")]
    slot: Option<usize>,
    raw: u8,
    pub(super) pct: u8,
    needs_save: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    target_slot: Option<usize>,
    #[serde(deserialize_with = "Option::deserialize")]
    target_mode: Option<u8>,
}

impl OffsetReview {
    pub(in crate::profiles) fn prepare(
        hal: &Hal,
        settings: &ProfileSettings,
        mode: Option<&powerctl::mode::links::Plan>,
        options: Option<&powerctl::mode::boost::Plan>,
    ) -> Result<Option<Self>> {
        if settings.fan_offset_pct.is_none() {
            return Ok(None);
        }
        fanctl::ensure_manual_allowed(hal)?;
        let fan = fanctl::read_firmware_profile(hal)?;
        if let Some(reason) = &fan.offset_blocked_reason {
            bail!("{reason}");
        }
        let options_mode = options.and_then(|plan| plan.target_fan_mode());
        let policy = mode.map(|plan| plan.target.fan);
        let target_mode = match (settings.fan_mode.or(options_mode), policy) {
            (Some(explicit), _) => Some(explicit),
            (None, Some(ModePolicy::Explicit { mode, .. })) => Some(mode),
            (
                None,
                Some(ModePolicy::Firmware {
                    saved_mode: FAN_MODE_AUTO,
                }),
            ) => None,
            (None, Some(ModePolicy::Firmware { saved_mode })) => Some(saved_mode),
            (None, None) => Some(fan.selected_mode),
        };
        let editable = |mode| {
            matches!(mode, FAN_MODE_AUTO | FAN_MODE_NOISELESS)
                && fan.available_modes.contains(&mode)
        };
        ensure!(
            target_mode.map_or_else(
                || fan.available_modes.iter().copied().any(editable),
                editable
            ),
            "档案生效的风扇策略不支持加速偏移，仅自动或寂静模式可调"
        );
        let target_slot = match (fan.offset_slot, settings.oem_power_mode) {
            (Some(_), Some(mode)) => Some(fanctl::saved::mode_slot(mode)?),
            (slot, _) => slot,
        };
        Ok(Some(Self {
            firmware_mode: fan.current_mode,
            selected_mode: fan.selected_mode,
            slot: fan.offset_slot,
            raw: fan.offset_raw.context("无法读取当前风扇加速偏移")?,
            pct: fan.offset_pct.context("无法读取当前风扇加速偏移")?,
            needs_save: fan.offset_needs_save,
            target_slot,
            target_mode,
        }))
    }

    pub(super) fn execute(
        &self,
        hal: &Hal,
        pct: u8,
        policy_applied: bool,
    ) -> Result<fanctl::OffsetCheckpoint> {
        let checkpoint = fanctl::OffsetCheckpoint::capture(hal)?;
        let source = checkpoint.source();
        ensure!(
            source.slot == self.target_slot,
            "档案风扇加速偏移记忆槽已变化"
        );
        ensure!(
            self.target_mode.is_none_or(|mode| source.mode == mode
                || mode == FAN_MODE_AUTO && source.mode == fanctl::FAN_MODE_FIRMWARE_SILENT),
            "档案风扇加速偏移目标档位尚未生效"
        );
        if !policy_applied {
            ensure!(
                source.mode == self.firmware_mode && checkpoint.raw() == self.raw,
                "档案风扇加速偏移前态已变化，请重新预览"
            );
        }
        checkpoint.apply(hal, pct)?;
        Ok(checkpoint)
    }
}
