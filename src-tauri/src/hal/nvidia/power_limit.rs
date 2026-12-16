use super::{
    Connection, Device, NVML_FI_DEV_POWER_CURRENT_LIMIT, NvmlError, Query, power_field,
    valid_limit_mw,
};
use crate::hal::Hal;
use anyhow::{Context, Result, anyhow, bail, ensure};
use nvml_wrapper::sys_exports::field_id::{
    NVML_FI_DEV_POWER_MAX_LIMIT, NVML_FI_DEV_POWER_MIN_LIMIT, NVML_FI_DEV_POWER_REQUESTED_LIMIT,
};
use serde::{Deserialize, Serialize};

const WRITE_UNSUPPORTED: &str = "独显驱动不支持设置功耗上限";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GpuPowerLimit {
    pub id: String,
    pub name: String,
    pub requested_mw: Option<u32>,
    pub min_mw: Option<u32>,
    pub max_mw: Option<u32>,
    pub enforced_mw: Option<u32>,
}

pub(crate) struct PowerLimitRead {
    pub(crate) gpu: GpuPowerLimit,
    pub(crate) issue: Option<String>,
    pub(crate) access_denied: bool,
}

trait LimitIo {
    fn requested(&self) -> Result<Option<u32>, NvmlError>;
    fn range(&self) -> Result<Option<(u32, u32)>, NvmlError>;
    fn set(&mut self, target_mw: u32) -> Result<(), NvmlError>;
}

fn unsupported(error: &NvmlError) -> bool {
    matches!(
        error,
        NvmlError::NotSupported | NvmlError::FunctionNotFound | NvmlError::FailedToLoadSymbol(_)
    )
}

fn disconnected(error: &NvmlError) -> bool {
    matches!(
        error,
        NvmlError::GpuLost
            | NvmlError::Uninitialized
            | NvmlError::DriverNotLoaded
            | NvmlError::ResetRequired
    )
}

fn value_or_field<T>(
    direct: Result<Option<T>, NvmlError>,
    field: impl FnOnce() -> Result<Option<T>, NvmlError>,
) -> Result<Option<T>, NvmlError> {
    match direct {
        Ok(None) => field(),
        Err(error) if unsupported(&error) => field(),
        result => result,
    }
}

fn valid_range(min: u32, max: u32) -> Option<(u32, u32)> {
    valid_limit_mw(min)
        .zip(valid_limit_mw(max))
        .filter(|(min, max)| min <= max)
}

impl LimitIo for Device<'_> {
    fn requested(&self) -> Result<Option<u32>, NvmlError> {
        value_or_field(self.power_management_limit().map(valid_limit_mw), || {
            Ok(power_field(self, NVML_FI_DEV_POWER_REQUESTED_LIMIT)?.and_then(valid_limit_mw))
        })
    }

    fn range(&self) -> Result<Option<(u32, u32)>, NvmlError> {
        let limits = self
            .power_management_limit_constraints()
            .map(|limits| valid_range(limits.min_limit, limits.max_limit));
        value_or_field(limits, || {
            let min = power_field(self, NVML_FI_DEV_POWER_MIN_LIMIT)?;
            let max = power_field(self, NVML_FI_DEV_POWER_MAX_LIMIT)?;
            Ok(min.zip(max).and_then(|(min, max)| valid_range(min, max)))
        })
    }

    fn set(&mut self, target_mw: u32) -> Result<(), NvmlError> {
        self.set_power_management_limit(target_mw)
    }
}

fn observed<T>(
    label: &str,
    unsupported_reason: &str,
    result: Result<Option<T>, NvmlError>,
    issues: &mut Vec<String>,
    access_denied: &mut bool,
) -> Result<Option<T>, NvmlError> {
    match result {
        Ok(Some(value)) => return Ok(Some(value)),
        Err(error) if disconnected(&error) => return Err(error),
        Err(NvmlError::NoPermission) => {
            *access_denied = true;
            issues.push(format!("没有权限读取 {label}"));
        }
        Err(error) if unsupported(&error) => issues.push(unsupported_reason.into()),
        Err(error) => issues.push(format!("{label}读取失败：{error}")),
        Ok(None) => issues.push(format!("{label}读数无效")),
    }
    Ok(None)
}

struct Control {
    requested: Option<u32>,
    range: Option<(u32, u32)>,
    issue: Option<String>,
    access_denied: bool,
}

impl Connection {
    fn power_control(&self, io: &impl LimitIo) -> Result<Control> {
        let mut issues = Vec::new();
        let mut access_denied = false;
        let range = observed(
            "GPU 可调范围",
            "驱动未提供 GPU 功耗上限的可调范围",
            io.range(),
            &mut issues,
            &mut access_denied,
        )?;
        let requested = observed(
            "GPU 当前设定上限",
            "驱动未提供当前设定值，GPU 上限暂不可调",
            io.requested(),
            &mut issues,
            &mut access_denied,
        )?;
        if range.is_some_and(|(min, max)| min == max) {
            issues.push("独显功耗上限已固定".into());
        }
        if self.power_limit_write_unsupported {
            issues.push(WRITE_UNSUPPORTED.into());
        }
        let issue = (!issues.is_empty()).then(|| issues.join("。"));
        Ok(Control {
            requested,
            range,
            issue,
            access_denied,
        })
    }

    fn set_and_readback(
        &mut self,
        io: &mut impl LimitIo,
        expected: u32,
        target: u32,
        begin: &mut dyn FnMut() -> Result<()>,
    ) -> Result<u32> {
        let current = self.power_control(io)?;
        if let Some(reason) = current.issue {
            bail!("{reason}");
        }
        ensure!(
            current.requested == Some(expected),
            "独显功耗请求值已被外部更改"
        );
        let (min, max) = current.range.context("独显功耗可设范围无效")?;
        ensure!(
            (min..=max).contains(&target),
            "独显功耗请求超出驱动允许的范围"
        );
        if expected == target {
            return Ok(expected);
        }
        begin()?;
        match io.set(target) {
            Err(NvmlError::NoPermission) => bail!("独显驱动拒绝写入，调整功耗上限需要管理员权限"),
            Err(error) if unsupported(&error) => {
                self.power_limit_write_unsupported = true;
                return Err(anyhow::Error::new(error).context(WRITE_UNSUPPORTED));
            }
            result => result.context("写入独显功耗请求失败")?,
        }
        io.requested()
            .context("独显功耗请求回读失败")?
            .context("独显功耗请求回读无效")
    }

    fn budget_gpu(&mut self, device: &Device<'_>) -> Result<PowerLimitRead> {
        let control = self.power_control(device)?;
        let name = self
            .support
            .static_value(&mut self.name, Query::Name, || device.name())?;
        let enforced_mw = self.support.enforced_power_limit_mw(
            || device.enforced_power_limit(),
            || power_field(device, NVML_FI_DEV_POWER_CURRENT_LIMIT),
        )?;
        Ok(self.limit_read(control, name, enforced_mw))
    }

    fn limit_read(
        &self,
        control: Control,
        name: Option<String>,
        enforced_mw: Option<u32>,
    ) -> PowerLimitRead {
        let (min_mw, max_mw) = control.range.unzip();
        let gpu = GpuPowerLimit {
            id: self.uuid.clone(),
            name: name.unwrap_or_default(),
            requested_mw: control.requested,
            min_mw,
            max_mw,
            enforced_mw,
        };
        PowerLimitRead {
            gpu,
            issue: control.issue,
            access_denied: control.access_denied,
        }
    }
}

impl Hal {
    pub(crate) fn budget_gpu(&self) -> Result<Option<PowerLimitRead>> {
        self.sample_nvidia(true, |nv| nv.query(Connection::budget_gpu))
    }

    pub(crate) fn set_budget_gpu(
        &self,
        id: &str,
        expected: u32,
        target: u32,
        begin: &mut dyn FnMut() -> Result<()>,
    ) -> Result<u32> {
        self.sample_nvidia(true, |nv| {
            if nv.device.uuid != id {
                return Ok(Err(anyhow!("当前独显与预览的设备不一致")));
            }
            let mut device = nv.nvml.device_by_uuid(id)?;
            match nv
                .device
                .set_and_readback(&mut device, expected, target, begin)
            {
                Err(error) if error.downcast_ref().is_some_and(disconnected) => Err(error),
                other => Ok(other),
            }
        })?
        .context("独显已暂停或连接不可用")?
    }
}

#[cfg(test)]
mod tests;
