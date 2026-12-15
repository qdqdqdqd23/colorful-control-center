use super::*;

pub(super) fn execute(
    hal: &Hal,
    devices: &mut Scopes<'_>,
    review: Option<&crate::graphics_mode::profile::Review>,
    steps: &mut Vec<ApplyStep>,
) -> Result<()> {
    let Some(review) = review else {
        return Ok(());
    };
    stage(
        steps,
        "显卡模式选择请求（重启后核对）",
        devices.graphics_mode.execute_profile(hal, review),
    )
}

pub(super) fn rollback(
    hal: &Hal,
    devices: &mut Scopes<'_>,
    steps: &mut Vec<ApplyStep>,
) {
    if !devices.graphics_mode.profile_dirty() {
        return;
    }
    let _ = stage(
        steps,
        "恢复本次显卡选择（重启后核对）",
        devices.graphics_mode.rollback_profile(hal),
    );
}
