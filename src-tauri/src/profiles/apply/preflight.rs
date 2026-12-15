use super::*;
use ccc_core::fan::OemCurvePoints;

pub(super) fn points(settings: &ProfileSettings) -> [Option<OemCurvePoints>; 3] {
    ["cpu", "gpu1", "gpu2"].map(|id| {
        settings
            .fan_curves
            .as_ref()
            .and_then(|curves| curves.get(id))
            .copied()
            .map(Into::into)
    })
}

fn power_patches(hal: &Hal, settings: &ProfileSettings) -> Result<(Vec<Patch>, Vec<Patch>)> {
    let controls = powerctl::CpuControls {
        pl1_w: settings.pl1_w,
        pl2_w: settings.pl2_w,
        core_offset_mv: settings.core_offset_mv,
        gt_offset_mv: settings.gt_offset_mv,
    };
    if controls.is_empty() {
        return Ok((vec![], vec![]));
    }
    let patches = powerctl::saved_patches(hal, controls)?;
    let before = if patches.is_empty() {
        Vec::new()
    } else {
        powerctl::checkpoint_patches(hal, &patches)?
    };
    Ok((patches, before))
}

#[cfg(not(test))]
fn require_oem_control(settings: &ProfileSettings) -> Result<()> {
    if settings.oem_power_mode.is_some()
        || settings.performance_options.is_some()
        || settings.display.is_some()
        || settings.power_delivery.is_some()
    {
        crate::hal::oem_owner::ensure_owner_absent()?;
    }
    Ok(())
}

pub(super) fn preflight(
    hal: &Hal,
    gpu: &GpuController,
    settings: &ProfileSettings,
    devices: &mut Scopes<'_>,
    initial: Option<&Checkpoint>,
) -> Result<(Checkpoint, Vec<Patch>)> {
    #[cfg(not(test))]
    require_oem_control(settings)?;
    let mode = crate::profiles::preview::checkpoint_mode(
        &devices.mode.context,
        settings,
        initial.and_then(|p| p.mode.as_ref()),
    )?;
    let options = options_preflight(hal, settings, mode.as_ref().map(|p| &p.core))?;
    let offset = fan_offset::OffsetReview::prepare(hal, settings, mode.as_ref(), options.as_ref())?;
    let graphics = graphics::Plan::prepare(
        hal,
        gpu,
        devices,
        settings,
        mode.as_ref(),
        initial.map(|p| &p.graphics),
    )?;
    let mux = settings
        .graphics_mode
        .as_ref()
        .map(|target| devices.graphics_mode.preview_profile(hal, target))
        .transpose()?;
    let fan = fan_preflight(hal, settings)?;
    let (patches, power) = power_patches(hal, settings)?;
    let runtime = settings
        .runtime_cpu
        .map(|target| powerctl::runtime::Plan::prepare(hal, target))
        .transpose()?;
    let display = review::display(settings, devices)?;
    Ok((
        Checkpoint {
            display,
            platform: platform::Plan::prepare(
                hal,
                devices,
                settings,
                mode.as_ref().map(|p| &p.core),
            )?,
            mode,
            options,
            fan,
            offset,
            power,
            graphics,
            mux,
            runtime,
            keyboard: keyboard::Plan::prepare(hal, devices, settings)?,
            touchpad: settings
                .touchpad
                .as_ref()
                .map(|target| devices.touchpad.prepare(hal, target))
                .transpose()?,
            microphones: settings
                .microphones
                .as_ref()
                .map(|target| devices.microphones.prepare(hal, target))
                .transpose()?,
            light_bar: settings
                .light_bar
                .as_ref()
                .map(|value| devices.light_bar.prepare(hal, value))
                .transpose()?,
        },
        patches,
    ))
}

pub(in crate::profiles) fn options_preflight(
    hal: &Hal,
    settings: &ProfileSettings,
    mode: Option<&powerctl::mode::Plan>,
) -> Result<Option<powerctl::mode::boost::Plan>> {
    use powerctl::mode::boost;
    if mode.is_some() {
        return Ok(None);
    }
    let fan = super::super::model::fan_target(settings);
    if let Some(values) = &settings.performance_options {
        return boost::Plan::prepare(hal, values, fan).map(Some);
    } else if let Some(fan) = fan {
        boost::ensure_fan_allowed(hal, fan)?;
    }
    Ok(None)
}

fn fan_preflight(
    hal: &Hal,
    settings: &ProfileSettings,
) -> Result<Option<fanctl::FanCheckpoint>> {
    let include_curve = settings.fan_curves.is_some() || settings.fan_rpm_curves.is_some();
    if settings.fan_mode.is_none() && !include_curve {
        return Ok(None);
    }
    fanctl::ensure_manual_allowed(hal)?;
    let profile = fanctl::read_firmware_profile(hal)?;
    if settings
        .fan_mode
        .is_some_and(|mode| !profile.available_modes.contains(&mode))
    {
        bail!("固件未声明支持档案中的风扇模式");
    }
    if settings.fan_curves.is_some() {
        fanctl::validate_curve(hal, points(settings))?;
    } else if let Some(curves) = &settings.fan_rpm_curves {
        fanctl::rpm::validate(hal, curves)?;
    } else if settings.fan_mode == Some(6) {
        fanctl::validate_custom_table(hal, &profile)?;
    }
    Ok(Some(fanctl::checkpoint(
        hal,
        include_curve || settings.fan_mode == Some(6),
    )?))
}
