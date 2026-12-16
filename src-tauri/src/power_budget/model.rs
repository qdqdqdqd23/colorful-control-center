pub(crate) use crate::hal::{nvidia::GpuPowerLimit as Gpu, platform_power::Reading as Sample};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Limits {
    pub pl1_w: f64,
    pub pl2_w: f64,
}

impl Limits {
    pub(super) fn valid_baseline(self) -> bool {
        self.pl1_w > 0.0 && self.pl1_w <= self.pl2_w
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Cpu {
    pub raw: u64,
    pub unit: f64,
    pub limits: Limits,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hardware {
    pub ac_online: Option<bool>,
    pub mode: Option<u8>,
    pub cpu: Option<Cpu>,
    pub cpu_issue: Option<String>,
    pub cpu_access_denied: bool,
    pub gpu: Option<Gpu>,
    pub gpu_issue: Option<String>,
    pub gpu_access_denied: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    pub cpu: Option<Limits>,
    pub average_target_w: Option<f64>,
    pub gpu_limit_mw: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Stage {
    #[default]
    Idle,
    Running,
    Unreachable,
    Recovery,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    pub session_id: Option<u64>,
    pub active: Option<Request>,
    pub stage: Stage,
    pub detail: Option<String>,
    pub average_w: Option<f64>,
    pub applied_cpu: Option<Limits>,
    pub owns_pl1: bool,
    pub owns_pl2: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    pub token: u64,
    pub mode: u8,
    pub cpu_before: Option<Limits>,
    pub gpu_before_mw: Option<u32>,
    pub gpu_id: Option<String>,
    pub gpu_name: Option<String>,
    pub request: Request,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    pub ac_online: Option<bool>,
    pub mode: Option<u8>,
    pub cpu: Option<Limits>,
    pub cpu_issue: Option<String>,
    pub cpu_access_denied: bool,
    pub gpu: Option<Gpu>,
    pub gpu_issue: Option<String>,
    pub gpu_access_denied: bool,
    pub platform: Sample,
    pub status: Status,
}

impl View {
    pub(super) fn from_hardware(hardware: Hardware, platform: Sample, status: Status) -> Self {
        let gpu_issue = hardware.gpu_issue.or_else(|| {
            let gpu = hardware.gpu.as_ref()?;
            let range = gpu.min_mw?..=gpu.max_mw?;
            (!range.contains(&gpu.requested_mw?)).then(|| "独显当前请求值超出可恢复范围".into())
        });
        Self {
            ac_online: hardware.ac_online,
            mode: hardware.mode,
            cpu: hardware.cpu.map(|state| state.limits),
            cpu_issue: hardware.cpu_issue,
            cpu_access_denied: hardware.cpu_access_denied,
            gpu: hardware.gpu,
            gpu_issue,
            gpu_access_denied: hardware.gpu_access_denied,
            platform,
            status,
        }
    }
}
