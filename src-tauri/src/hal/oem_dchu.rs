use anyhow::{Result, anyhow, ensure};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[path = "oem_dchu/bridge.rs"]
mod bridge;
#[path = "oem_dchu/capabilities.rs"]
mod capabilities;
#[path = "oem_dchu/fan.rs"]
mod fan;
#[cfg(test)]
#[path = "oem_dchu/fixture.rs"]
mod fixture;
#[cfg(not(test))]
use bridge::Device;
#[cfg(test)]
use fixture::{Fixture as Device, SetDataEx, check_status};

#[derive(Debug)]
pub(crate) struct ComponentUnavailable(pub String);

impl std::fmt::Display for ComponentUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ComponentUnavailable {}

pub struct Dchu {
    device: Device,
    pub(crate) acknowledged_mode: AtomicU32,
    fan_mode_unconfirmed: AtomicBool,
    #[cfg(test)]
    pub(crate) test_entertainment_options: AtomicBool,
    #[cfg(test)]
    pub(crate) test_turbo_automatic_bitmap: AtomicBool,
}

impl Dchu {
    #[cfg(not(test))]
    pub fn load() -> Result<Self> {
        Ok(Self {
            device: bridge::Device::connect()?,
            acknowledged_mode: AtomicU32::new(0),
            fan_mode_unconfirmed: AtomicBool::new(false),
        })
    }

    pub fn read_int(&self, command: i32) -> (bool, i32) {
        match self.device.integer(command) {
            Ok(value) => (value != command && value != i32::MIN, value),
            Err(error) => {
                log::warn!("DCHU 整数读取失败 cmd={command}: {error:#}");
                (false, i32::MIN)
            }
        }
    }

    pub fn read_package(&self, command: i32) -> Result<[u8; 256]> {
        self.device.packet(command, None)
    }

    pub fn exchange_package(&self, command: i32, package: &[u8; 256]) -> Result<[u8; 256]> {
        self.device.packet(command, Some(package))
    }

    pub fn read_settings(&self, page: i32, offset: i32, length: usize) -> Result<Vec<u8>> {
        validate_settings_range(page, offset, length)?;
        ensure!(page != 7, "BIOS能力应通过实时查询读取，不读取page7缓存");
        self.device.read(page, offset, length)
    }

    pub(crate) fn send_power_preset(&self, command: u32) -> Result<()> {
        self.fan_mode_unconfirmed.store(true, Ordering::Relaxed);
        self.set_data_sub(121, 25, command)?;
        self.acknowledged_mode.store(command, Ordering::Relaxed);
        Ok(())
    }

    pub fn set_data_sub(&self, command: i32, sub: u8, value: u32) -> Result<()> {
        let mut bytes = value.to_le_bytes();
        bytes[3] = sub;
        self.device
            .set(command, u32::from_le_bytes(bytes))
            .map_err(|error| anyhow!("SetDCHU(cmd={command}, sub={sub}) 失败：{error:#}"))
    }

    pub fn set_u32(&self, command: i32, value: u32) -> Result<()> {
        self.device.set(command, value)
    }

    pub fn write_settings(&self, page: i32, offset: i32, data: &[u8]) -> Result<()> {
        validate_settings_range(page, offset, data.len())?;
        self.device.write(page, offset, data).map_err(|error| {
            anyhow!("WriteAppSettings(page={page}, offset={offset}) 失败：{error:#}")
        })
    }
}

fn validate_settings_range(page: i32, offset: i32, length: usize) -> Result<()> {
    if !(0..=15).contains(&page)
        || offset < 0
        || length == 0
        || (offset as usize)
            .checked_add(length)
            .is_none_or(|end| end > 256)
    {
        return Err(anyhow!("AppSettings 页或范围无效"));
    }
    Ok(())
}

impl ccc_core::settings::SettingsAccess for Dchu {
    fn read(&self, page: u8, offset: usize, length: usize) -> std::result::Result<Vec<u8>, String> {
        let offset = i32::try_from(offset).map_err(|_| "AppSettings 偏移无效")?;
        let result = if page == 7 {
            self.read_bios_capabilities(offset as usize, length)
        } else {
            self.read_settings(page as i32, offset, length)
        };
        result.map_err(|error| format!("{error:#}"))
    }

    fn write(&self, page: u8, offset: usize, data: &[u8]) -> std::result::Result<(), String> {
        let offset = i32::try_from(offset).map_err(|_| "AppSettings 偏移无效")?;
        self.write_settings(page as i32, offset, data)
            .map_err(|error| format!("{error:#}"))
    }
}

#[cfg(test)]
#[path = "oem_dchu/tests.rs"]
mod tests;
