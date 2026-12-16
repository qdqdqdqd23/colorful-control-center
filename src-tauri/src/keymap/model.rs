use anyhow::{Result, anyhow, bail};
use ccc_core::keymap::{self, Configuration, Device, DeviceSettings};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub configuration: Configuration,
}

impl Target {
    pub fn validate(&self) -> Result<()> {
        validate_configuration(&self.configuration)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Runtime {
    pub running: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub revision: String,
    pub configuration: Configuration,
    pub runtime: Runtime,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub expected_revision: String,
    pub configuration: Configuration,
}

pub fn empty_configuration() -> Configuration {
    Configuration {
        devices: vec![
            DeviceSettings {
                device: Device::Keyboard,
                enabled: false,
                bindings: Vec::new(),
            },
            DeviceSettings {
                device: Device::Mouse,
                enabled: false,
                bindings: Vec::new(),
            },
        ],
    }
}

pub fn validate_configuration(configuration: &Configuration) -> Result<()> {
    keymap::validate(configuration).map_err(|error| anyhow!(error))?;
    if configuration.devices.len() != 2 {
        bail!("映射配置须同时包含键盘与鼠标");
    }
    for device in [Device::Keyboard, Device::Mouse] {
        if configuration
            .devices
            .iter()
            .filter(|settings| settings.device == device)
            .count()
            != 1
        {
            bail!("映射配置须各包含一组键盘与鼠标设置");
        }
    }
    Ok(())
}

pub fn disabled_content(configuration: &Configuration) -> Result<Configuration> {
    validate_configuration(configuration)?;
    let mut configuration = configuration.clone();
    for device in &mut configuration.devices {
        device.enabled = false;
    }
    Ok(configuration)
}
