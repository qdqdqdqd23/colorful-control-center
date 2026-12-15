//! 档案数据与校验的唯一契约；运行时执行与磁盘入口复用。
#[path = "groups.rs"]
mod groups;
use crate::{fanctl, powerctl};
use anyhow::{Result, anyhow, bail};
use ccc_core::fan::{OemFanAnchors, OemFanCurveInput, validate_oem_curve};
pub use groups::ProfileGroup;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ProfileSettings {
    pub oem_power_mode: Option<u8>,
    pub performance_options: Option<powerctl::mode::boost::Values>,
    pub fan_mode: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fan_offset_pct: Option<u8>,
    pub fan_rpm_curves: Option<fanctl::rpm::Curves>,
    pub fan_curves: Option<BTreeMap<String, fanctl::CurvePoints>>,
    pub runtime_cpu: Option<powerctl::runtime::Settings>,
    pub pl1_w: Option<f64>,
    pub pl2_w: Option<f64>,
    pub core_offset_mv: Option<i32>,
    pub gt_offset_mv: Option<i32>,
    pub gpu: Option<crate::gpuctl::GpuClockSettings>,
    pub light_bar: Option<crate::lighting::lightbar::Values>,
    pub keyboard: Option<crate::keyboard::Values>,
    pub microphones: Option<crate::microphone::Target>,
    pub touchpad: Option<crate::touchpad::Target>,
    pub keyboard_lighting: Option<crate::lighting::Target>,
    pub multi_zone_lighting: Option<crate::lighting::multizone::Target>,
    pub lighting_options: Option<crate::lighting::options::Target>,
    pub perkey_lighting: Option<crate::lighting::perkey::Target>,
    pub keymap: Option<crate::keymap::Target>,
    pub power_delivery: Option<crate::platform::Target>,
    pub usb_policy: Option<crate::platform::usb::Target>,
    pub battery_charge: Option<crate::battery::ChargeTarget>,
    pub battery_energy: Option<crate::battery::energy::Target>,
    pub lan_policy: Option<crate::platform::lan::Target>,
    pub display: Option<crate::display::profile::Target>,
    pub gpu_power: Option<crate::gpu_power::profile::Target>,
    pub graphics_mode: Option<crate::graphics_mode::profile::Target>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileFile<S = ProfileSettings> {
    pub version: u32,
    pub name: String,
    pub saved_at_ms: u64,
    pub settings: S,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileMeta {
    pub name: String,
    pub groups: Vec<ProfileGroup>,
    pub revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_binding_digest: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyStep {
    pub step: String,
    pub ok: bool,
    pub message: String,
}

pub fn validate(settings: &ProfileSettings) -> Result<()> {
    validate_devices(settings)?;
    if let Some(target) = &settings.light_bar {
        target.validate()?;
    }
    if let Some(target) = &settings.runtime_cpu {
        powerctl::runtime::validate(target)?;
    }
    if settings
        .oem_power_mode
        .is_some_and(|mode| !ccc_core::oem_events::is_power_mode(mode))
    {
        bail!("OEM 电源模式须在 0–3 范围");
    }
    if let Some(mode) = settings.fan_mode {
        fanctl::validate_mode(mode)?;
    }
    if settings.pl1_w.is_some() || settings.pl2_w.is_some() {
        powerctl::validate_pl(settings.pl1_w, settings.pl2_w)?;
    }
    if settings.core_offset_mv.is_some() || settings.gt_offset_mv.is_some() {
        powerctl::validate_voltage(settings.core_offset_mv, settings.gt_offset_mv)?;
    }
    validate_curves(settings)?;
    if let Some(gpu) = settings.gpu {
        if gpu
            .core_offset_mhz
            .is_some_and(|v| !(-300..=300).contains(&v))
            || gpu
                .mem_offset_mhz
                .is_some_and(|v| !(-1000..=1000).contains(&v))
        {
            bail!("GPU 偏移超出允许范围");
        }
        if gpu.core_offset_mhz.is_none() && gpu.mem_offset_mhz.is_none() {
            bail!("GPU 设置为空");
        }
    }
    if !ProfileGroup::ALL
        .into_iter()
        .any(|group| group.includes(settings))
    {
        bail!("档案没有设置");
    }
    Ok(())
}

fn validate_devices(settings: &ProfileSettings) -> Result<()> {
    if let Some(target) = &settings.touchpad {
        target.validate()?;
    }
    validate_multi_zone(settings)?;
    if let Some(target) = &settings.microphones {
        target.validate()?;
    }
    if let Some(target) = &settings.graphics_mode {
        target.validate()?;
    }

    if let Some(target) = &settings.gpu_power {
        target.validate()?;
        if !target.values.enabled && settings.gpu.is_some() {
            bail!("独显关闭目标不能同时配置GPU偏移");
        }
    }
    if let Some(target) = &settings.display {
        target.validate()?;
    }
    if let Some(target) = &settings.lan_policy {
        target.validate()?;
    }
    if let Some(values) = &settings.performance_options {
        values.validate()?;
        if let (Some(2), Some(fan)) = (settings.oem_power_mode, fan_target(settings)) {
            powerctl::mode::boost::validate_active_fan(values.turbo_fan == Some(true), fan)?;
        }
    }
    crate::battery::validate_targets(
        settings.battery_charge.as_ref(),
        settings.battery_energy.as_ref(),
    )?;
    if let Some(target) = &settings.power_delivery {
        target.validate()?;
    }
    if let Some(target) = &settings.usb_policy {
        target.validate()?;
    }
    if let Some(target) = &settings.keymap {
        target.validate()?;
    }
    if let Some(target) = &settings.perkey_lighting {
        target.validate()?;
        if settings.keyboard_lighting.is_some() {
            bail!("档案不能同时包含普通键盘灯与逐键灯效");
        }
        if settings
            .lighting_options
            .as_ref()
            .is_some_and(|options| options.keyboard_type != target.keyboard_type)
        {
            bail!("逐键灯效与灯光策略的键盘型号不一致");
        }
    }
    if settings
        .keyboard
        .as_ref()
        .is_some_and(|values| values.is_empty())
    {
        bail!("档案中的键盘设置为空");
    }
    if let Some(target) = &settings.keyboard_lighting {
        target.validate()?;
    }
    if let Some(target) = &settings.lighting_options {
        target.validate()?;
    }
    if let (Some(lighting), Some(options)) =
        (&settings.keyboard_lighting, &settings.lighting_options)
    {
        if lighting.keyboard_type != options.keyboard_type {
            bail!("档案的键盘灯与灯光策略型号不一致");
        }
    }
    Ok(())
}

pub(super) fn fan_target(settings: &ProfileSettings) -> Option<u8> {
    if settings.fan_curves.is_some() || settings.fan_rpm_curves.is_some() {
        Some(fanctl::FAN_MODE_CUSTOM)
    } else {
        settings.fan_mode
    }
}

fn validate_curves(settings: &ProfileSettings) -> Result<()> {
    if let Some(pct) = settings.fan_offset_pct {
        if pct > 100 {
            bail!("风扇加速偏移范围为 0–100%");
        }
        if settings.fan_mode.or_else(|| fan_target(settings)).is_some_and(|mode| {
                !matches!(mode, fanctl::FAN_MODE_AUTO | fanctl::FAN_MODE_NOISELESS)
            })
        {
            bail!("风扇加速偏移只能与自动或寂静风扇模式组合");
        }
    }
    if settings.fan_curves.is_some() && settings.fan_rpm_curves.is_some() {
        bail!("档案不能同时包含两点曲线和十级 RPM 表");
    }
    if let Some(curves) = &settings.fan_curves {
        if curves.is_empty() {
            bail!("风扇曲线为空");
        }
        for (id, curve) in curves {
            if !["cpu", "gpu1", "gpu2"].contains(&id.as_str()) {
                bail!("未知风扇 {id}");
            }
            validate_oem_curve(&OemFanCurveInput {
                anchors: OemFanAnchors {
                    t1: 0.0,
                    d1: 0.0,
                    t4: 100.0,
                    d4: 100.0,
                },
                points: (*curve).into(),
            })
            .map_err(|error| anyhow!("{id}：{error}"))?;
        }
    }
    if let Some(curves) = &settings.fan_rpm_curves {
        if curves.is_empty() {
            bail!("RPM 曲线为空");
        }
        for (id, points) in curves {
            if !ccc_core::rpm::FAN_IDS.contains(&id.as_str()) {
                bail!("未知 RPM 风扇 {id}");
            }
            points.validate().map_err(|error| anyhow!("{id}：{error}"))?;
        }
    }
    Ok(())
}

pub fn capture_fan(
    fan: &fanctl::FanProfile,
    settings: &mut ProfileSettings,
    for_comparison: bool,
) -> Result<()> {
    settings.fan_mode = None;
    settings.fan_offset_pct = None;
    settings.fan_curves = None;
    settings.fan_rpm_curves = None;
    if !for_comparison
        && fan.selected_mode == fanctl::FAN_MODE_CUSTOM
        && let Some(reason) = &fan.curve_read_error
    {
        bail!("{reason}");
    }
    let writable = fan.available_modes.contains(&fan.selected_mode)
        && (fan.current_mode != fanctl::FAN_MODE_CUSTOM || fan.custom_blocked_reason.is_none());
    if !for_comparison && !writable {
        return Ok(());
    }
    settings.fan_mode = Some(fan.selected_mode);
    if fan.offset_blocked_reason.is_none() {
        settings.fan_offset_pct = fan.offset_pct;
    }
    if !fan.custom_supported
        || fan.curve_read_error.is_some()
        || !for_comparison
            && (fan.selected_mode != fanctl::FAN_MODE_CUSTOM || fan.custom_blocked_reason.is_some())
    {
        return Ok(());
    }
    if fan.curve_kind == fanctl::CurveKind::TwoPoint {
        settings.fan_curves = Some(
            fan.fans
                .iter()
                .filter(|f| f.present)
                .map(|f| (f.id.clone(), fanctl::CurvePoints::from(f)))
                .collect(),
        );
    } else {
        settings.fan_rpm_curves = Some(fan
            .rpm_fans
            .iter()
            .map(|fan| (fan.id.clone(), fan.curve))
            .collect());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_settings_reject_an_oem_mode_outside_the_four_presets() {
        let mut settings = ProfileSettings {
            oem_power_mode: Some(0),
            ..Default::default()
        };
        assert!(validate(&settings).is_ok());
        settings.oem_power_mode = Some(4);
        assert!(validate(&settings).is_err());
    }
    fn points() -> ccc_core::rpm::RpmCurve {
        ccc_core::rpm::RpmCurve {
            maximum_rpm: 5000,
            points: std::array::from_fn(|index| ccc_core::rpm::RpmPoint {
                temp_c: 30 + index as u8 * 7,
                down_temp_c: 25 + index as u8 * 7,
                rpm: 1003 + index as u16 * 400,
                down_rpm: 800 + index as u16 * 400,
            }),
        }
    }
    #[test]
    fn rpm_profiles_require_known_channels_and_valid_firmware_values() {
        let mut s = ProfileSettings {
            fan_rpm_curves: Some(BTreeMap::from([("sys".into(), points())])),
            ..Default::default()
        };
        assert!(validate(&s).is_ok());
        s.fan_rpm_curves.as_mut().unwrap().get_mut("sys").unwrap().points[0].rpm = 5001;
        assert!(validate(&s).is_err());
        s.fan_rpm_curves = Some(BTreeMap::from([("cpu".into(), points())]));
        s.fan_curves = Some(BTreeMap::new());
        assert!(validate(&s).is_err());
        s.fan_curves = None;
        s.fan_rpm_curves = Some(BTreeMap::from([("unknown".into(), points())]));
        assert!(validate(&s).is_err());
        s.fan_rpm_curves = Some(BTreeMap::new());
        assert!(validate(&s).is_err());
    }
    #[test]
    fn malformed_rpm_json_and_unknown_fields_are_rejected() {
        for json in [r#"{"fanRpmCurves":{"cpu":[]}}"#, r#"{"fanSoftwareCurves":null}"#, r#"{"obsolete":true}"#] {
            assert!(serde_json::from_str::<ProfileSettings>(json).is_err());
        }
        assert!(validate(&ProfileSettings::default()).is_err());
    }
    #[test]
    fn capture_does_not_turn_factory_stop_values_into_manual_targets() {
        let mut f = fanctl::FanProfile {
            curve_kind: fanctl::CurveKind::RpmTable,
            custom_supported: true,
            rpm_fans: vec![fanctl::rpm::RpmFan {
                id: "cpu".into(),
                curve: points(),
            }],
            available_modes: vec![0, 1, 6],
            fan_count: 1,
            custom_blocked_reason: None,
            curve_read_error: None,
            offset_needs_save: false,
            offset_raw: None,
            current_mode: 0,
            selected_mode: 0,
            offset_pct: None,
            offset_slot: None,
            offset_blocked_reason: Some("此机型不支持风扇加速偏移。".into()),
            fans: vec![],
            warnings: vec![],
            blocked_reason: None,
        };
        f.rpm_fans[0].curve.points[0].rpm = 0;
        let mut s = ProfileSettings::default();
        capture_fan(&f, &mut s, false).unwrap();
        assert_eq!(s.fan_mode, Some(0));
        assert!(s.fan_rpm_curves.is_none());
        assert!(validate(&s).is_ok());
        f.current_mode = 6;
        f.selected_mode = 6;
        capture_fan(&f, &mut s, false).unwrap();
        let decoded: ProfileSettings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(
            decoded.fan_rpm_curves.as_ref().unwrap()["cpu"],
            f.rpm_fans[0].curve
        );
        assert!(validate(&s).is_ok());
    }
}
fn validate_multi_zone(settings: &ProfileSettings) -> Result<()> {
    if let Some(target) = &settings.multi_zone_lighting {
        target.validate()?;
        if settings.keyboard_lighting.is_some() || settings.perkey_lighting.is_some() {
            bail!("多区键盘不能与普通或逐键键盘灯目标同时配置");
        }
        if settings
            .lighting_options
            .as_ref()
            .is_some_and(|options| options.keyboard_type != 23)
        {
            bail!("多区键盘与灯光策略的键盘型号不一致");
        }
    }
    Ok(())
}
