use super::model::{empty_configuration, validate_configuration};
use anyhow::{Context, Result, bail};
use ccc_core::keymap::Configuration;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Read, path::PathBuf};

#[derive(Clone)]
pub struct Loaded {
    pub configuration: Option<Configuration>,
    pub revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Envelope {
    version: u8,
    configuration: Configuration,
}

pub struct FileStore(pub PathBuf);

impl Loaded {
    pub fn configuration(&self) -> Configuration {
        self.configuration.clone().unwrap_or_else(empty_configuration)
    }
}

fn revision(configuration: &Configuration) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(configuration)?)
    ))
}

impl FileStore {
    pub fn load(&self) -> Result<Loaded> {
        let file = match std::fs::File::open(&self.0) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Loaded {
                    configuration: None,
                    revision: "empty".into(),
                });
            }
            Err(error) => return Err(error).context("无法读取按键映射配置"),
        };
        let mut bytes = Vec::new();
        file.take(4_194_305).read_to_end(&mut bytes)?;
        if bytes.len() > 4_194_304 {
            bail!("按键映射配置过大");
        }
        let envelope: Envelope =
            serde_json::from_slice(&bytes).context("按键映射配置格式无效")?;
        if envelope.version != 1 {
            bail!("未知按键映射配置版本");
        }
        validate_configuration(&envelope.configuration)?;
        Ok(Loaded {
            revision: revision(&envelope.configuration)?,
            configuration: Some(envelope.configuration),
        })
    }

    pub fn save(&self, expected: &str, configuration: &Configuration) -> Result<()> {
        validate_configuration(configuration)?;
        let current = self.load()?;
        if current.revision != expected {
            bail!("按键映射配置已变化，请重新读取并确认");
        }
        let envelope = Envelope {
            version: 1,
            configuration: configuration.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&envelope)?;
        if bytes.len() > 4_194_304 {
            bail!("按键映射配置超过保存限制");
        }
        crate::storage::write(&self.0, &bytes).context("保存按键映射配置失败")
    }
}
