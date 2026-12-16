//! GPU 传感器与当前 NVML 设备的查询能力。
use anyhow::{Result, anyhow};
use nvml_wrapper::{
    Device, Nvml,
    enum_wrappers::device::{Clock, TemperatureSensor},
    enums::device::SampleValue,
    error::NvmlError,
    structs::device::FieldId,
    sys_exports::field_id::NVML_FI_DEV_POWER_CURRENT_LIMIT,
};
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(not(test))]
use std::time::{Duration, Instant};

use super::NvidiaSnapshot;
mod details;
mod power_limit;
pub(crate) use details::GpuDetails;
pub(crate) use power_limit::GpuPowerLimit;

static CONNECTION_ID: AtomicU32 = AtomicU32::new(1);

pub struct Nvidia {
    nvml: Nvml,
    device: Connection,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct DeviceIdentity {
    pci: [u32; 3],
    uuid: String,
}

fn select_device(
    candidates: impl IntoIterator<Item = Result<DeviceIdentity, NvmlError>>,
    open: impl Fn(&str) -> Result<(), NvmlError>,
) -> Result<String> {
    let mut devices = Vec::new();
    let mut denied = false;
    for candidate in candidates {
        match candidate {
            Ok(device) if !device.uuid.is_empty() => devices.push(device),
            Ok(_) => {}
            Err(NvmlError::NoPermission) => denied = true,
            Err(NvmlError::Uninitialized) => return Err(NvmlError::Uninitialized.into()),
            Err(error) => log::debug!("[nvml] 跳过不可访问的显卡：{error}"),
        }
    }
    devices.sort_unstable();
    for device in devices {
        match open(&device.uuid) {
            Ok(()) => return Ok(device.uuid),
            Err(NvmlError::NoPermission) => denied = true,
            Err(NvmlError::Uninitialized) => return Err(NvmlError::Uninitialized.into()),
            Err(error) => log::debug!("[nvml] 按 UUID 读取显卡失败：{error}"),
        }
    }
    if denied {
        return Err(NvmlError::NoPermission.into());
    }
    Err(anyhow!("没有可读取的 NVIDIA 显卡"))
}

#[cfg(not(test))]
enum ConnectionFailure {
    NoPermission,
    Other(String),
}

#[derive(Default)]
pub(super) struct Provider {
    current: Option<Nvidia>,
    #[cfg(not(test))]
    retry: Option<(Instant, ConnectionFailure)>,
}

impl Provider {
    pub(super) fn query<T>(
        &mut self,
        #[cfg_attr(test, allow(unused_variables))] initialize: bool,
        sample: impl FnOnce(&mut Nvidia) -> Result<T>,
    ) -> Result<Option<T>> {
        #[cfg(not(test))]
        if initialize && self.current.is_none() {
            self.connect()?;
        }
        let result = self.current.as_mut().map(sample).transpose();
        if result.is_err() {
            self.current = None;
        }
        result
    }

    #[cfg(not(test))]
    fn connect(&mut self) -> Result<()> {
        if let Some((retry_at, error)) = &self.retry
            && Instant::now() < *retry_at
        {
            return Err(match error {
                ConnectionFailure::NoPermission => NvmlError::NoPermission.into(),
                ConnectionFailure::Other(message) => anyhow!("{message}"),
            });
        }
        self.retry = None;
        match Nvidia::init() {
            Ok(nvidia) => {
                self.current = Some(nvidia);
                Ok(())
            }
            Err(error) => {
                let failure = match error.downcast_ref::<NvmlError>() {
                    Some(NvmlError::NoPermission) => ConnectionFailure::NoPermission,
                    _ => ConnectionFailure::Other(format!("{error:#}")),
                };
                self.retry = Some((Instant::now() + Duration::from_secs(5), failure));
                Err(error)
            }
        }
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.current.is_none()
    }
}

#[derive(Clone, Copy, Debug)]
enum Query {
    Name,
    Temperature,
    Utilization,
    Memory,
    GraphicsClock,
    MemoryClock,
    PowerDraw,
    PowerLimit,
    PowerLimitField,
    CudaCores,
    BusWidth,
    Encoder,
    Decoder,
    Performance,
    PcieGen,
    PcieWidth,
    PcieMaxGen,
    PcieMaxWidth,
    ClockLimits,
    MemoryTemperature,
    FanTargetRpm,
}

#[derive(Default)]
struct QuerySupport(u32);

impl QuerySupport {
    fn read<T>(
        &mut self,
        field: Query,
        query: impl FnOnce() -> Result<T, NvmlError>,
    ) -> Result<Option<T>, NvmlError> {
        let mask = 1 << field as u32;
        if self.0 & mask != 0 {
            return Ok(None);
        }
        match query() {
            Ok(value) => Ok(Some(value)),
            Err(
                NvmlError::NotSupported
                | NvmlError::FunctionNotFound
                | NvmlError::FailedToLoadSymbol(_),
            ) => {
                self.0 |= mask;
                Ok(None)
            }
            Err(error @ (NvmlError::GpuLost | NvmlError::Uninitialized)) => Err(error),
            Err(error) => {
                log::debug!("[nvml] {field:?} 读取失败：{error}");
                Ok(None)
            }
        }
    }

    fn static_value<T: Clone>(
        &mut self,
        slot: &mut Option<T>,
        field: Query,
        query: impl FnOnce() -> Result<T, NvmlError>,
    ) -> Result<Option<T>, NvmlError> {
        if slot.is_none() {
            *slot = self.read(field, query)?;
        }
        Ok(slot.clone())
    }

    fn enforced_power_limit_mw(
        &mut self,
        direct: impl FnOnce() -> Result<u32, NvmlError>,
        field: impl FnOnce() -> Result<Option<u32>, NvmlError>,
    ) -> Result<Option<u32>, NvmlError> {
        let mut milliwatts = self
            .read(Query::PowerLimit, direct)?
            .and_then(valid_limit_mw);
        if milliwatts.is_none() {
            milliwatts = self
                .read(Query::PowerLimitField, field)?
                .flatten()
                .and_then(valid_limit_mw);
        }
        Ok(milliwatts)
    }
}

pub(crate) fn valid_limit_mw(value: u32) -> Option<u32> {
    (value > 0 && value != u32::MAX).then_some(value)
}

fn power_field(device: &Device<'_>, id: u32) -> Result<Option<u32>, NvmlError> {
    let samples = device.field_values_for(&[FieldId(id)])?;
    let Some(sample) = samples.into_iter().next() else {
        return Ok(None);
    };
    Ok(limit_mw(sample?.value?))
}

fn limit_mw(value: SampleValue) -> Option<u32> {
    match value {
        SampleValue::U32(value) => Some(value),
        SampleValue::U64(value) => u32::try_from(value).ok(),
        SampleValue::I64(value) => u32::try_from(value).ok(),
        SampleValue::F64(_) => None,
    }
}

#[derive(Default)]
struct Connection {
    uuid: String,
    id: u32,
    support: QuerySupport,
    power_limit_write_unsupported: bool,
    name: Option<String>,
    cuda_cores: Option<u32>,
    memory_bus_width: Option<u32>,
    max_link_gen: Option<u32>,
    max_link_width: Option<u32>,
}

impl Connection {
    fn new(uuid: String) -> Self {
        Self {
            uuid,
            id: CONNECTION_ID.fetch_add(1, Ordering::Relaxed),
            ..Default::default()
        }
    }

    fn temperature(&mut self, device: &Device<'_>) -> Result<Option<f64>, NvmlError> {
        self.support
            .read(Query::Temperature, || {
                device.temperature(TemperatureSensor::Gpu)
            })
            .map(|value| value.map(f64::from))
    }

    fn graphics_clock(&mut self, device: &Device<'_>) -> Result<Option<u32>, NvmlError> {
        self.support
            .read(Query::GraphicsClock, || device.clock_info(Clock::Graphics))
    }

    fn snapshot(&mut self, device: &Device<'_>) -> Result<NvidiaSnapshot> {
        let temp_c = self.temperature(device)?;
        let graphics_clock_mhz = self.graphics_clock(device)?;
        let support = &mut self.support;
        let name = support.static_value(&mut self.name, Query::Name, || device.name())?;
        let cuda_cores = support.static_value(&mut self.cuda_cores, Query::CudaCores, || {
            device.num_cores()
        })?;
        let memory_bus_width_bits =
            support.static_value(&mut self.memory_bus_width, Query::BusWidth, || {
                device.memory_bus_width()
            })?;
        let memory = support.read(Query::Memory, || device.memory_info())?;
        let usage = support.read(Query::Utilization, || device.utilization_rates())?;
        const MIB: f64 = 1024.0 * 1024.0;
        Ok(NvidiaSnapshot {
            connection_id: self.id,
            device_uuid: self.uuid.clone(),
            name: name.unwrap_or_default(),
            temp_c,
            utilization_pct: usage.map(|value| f64::from(value.gpu)),
            memory_used_pct: memory
                .as_ref()
                .filter(|value| value.total > 0 && value.used <= value.total)
                .map(|value| value.used as f64 * 100.0 / value.total as f64),
            mem_total_mb: memory
                .as_ref()
                .filter(|value| value.total > 0)
                .map(|value| value.total as f64 / MIB),
            graphics_clock_mhz,
            memory_clock_mhz: support
                .read(Query::MemoryClock, || device.clock_info(Clock::Memory))?,
            power_draw_w: support
                .read(Query::PowerDraw, || device.power_usage())?
                .map(|value| f64::from(value) / 1000.0),
            power_limit_w: support
                .enforced_power_limit_mw(
                    || device.enforced_power_limit(),
                    || power_field(device, NVML_FI_DEV_POWER_CURRENT_LIMIT),
                )?
                .map(|mw| f64::from(mw) / 1000.0),
            cuda_cores: cuda_cores.filter(|value| *value > 0),
            memory_bus_width_bits: memory_bus_width_bits.filter(|value| *value > 0),
        })
    }
}

impl Nvidia {
    pub fn init() -> Result<Self> {
        let nvml = Nvml::init()?;
        let candidates = (0..nvml.device_count()?).map(|index| {
            let device = nvml.device_by_index(index)?;
            let uuid = device.uuid()?;
            let pci = device
                .pci_info()
                .ok()
                .map_or([u32::MAX; 3], |info| [info.domain, info.bus, info.device]);
            Ok(DeviceIdentity { pci, uuid })
        });
        let uuid = select_device(candidates, |uuid| nvml.device_by_uuid(uuid).map(|_| ()))?;
        Ok(Self {
            nvml,
            device: Connection::new(uuid),
        })
    }

    fn query<T>(
        &mut self,
        sample: impl FnOnce(&mut Connection, &Device<'_>) -> Result<T>,
    ) -> Result<T> {
        let device = self.nvml.device_by_uuid(self.device.uuid.as_str())?;
        sample(&mut self.device, &device)
    }

    pub(super) fn sample(&mut self) -> Result<NvidiaSnapshot> {
        self.query(Connection::snapshot)
    }

    pub(super) fn sample_trend(&mut self) -> Result<NvidiaSnapshot> {
        self.query(|connection, device| {
            Ok(NvidiaSnapshot {
                connection_id: connection.id,
                device_uuid: connection.uuid.clone(),
                temp_c: connection.temperature(device)?,
                graphics_clock_mhz: connection.graphics_clock(device)?,
                ..Default::default()
            })
        })
    }

    pub(crate) fn sample_temperature(&mut self) -> Result<Option<f64>> {
        self.query(|connection, device| Ok(connection.temperature(device)?))
    }

    pub(super) fn sample_details(&mut self, expected_id: u32) -> Result<Option<GpuDetails>> {
        if self.device.id != expected_id {
            return Ok(None);
        }
        self.query(|connection, device| connection.details(device).map(Some))
    }
}

#[cfg(test)]
mod tests;
