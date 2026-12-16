use super::{
    Controller, Engine,
    model::{self, Profile, Request, Runtime, Target},
    store::{FileStore, Loaded},
};
use anyhow::{Result, anyhow, bail};
use ccc_core::keymap::Configuration;
use sha2::{Digest, Sha256};
use std::sync::MutexGuard;

pub(crate) struct Plan {
    pub(super) before: Loaded,
    pub(super) target: Configuration,
}

pub(crate) struct Scope<'a> {
    pub(super) controller: &'a Controller,
    _guard: MutexGuard<'a, ()>,
}

impl Controller {
    pub(crate) fn scope(&self) -> Result<Scope<'_>> {
        Ok(Scope {
            controller: self,
            _guard: self
                .mutation
                .lock()
                .map_err(|_| anyhow!("按键映射状态异常"))?,
        })
    }
}

impl Scope<'_> {
    pub(super) fn store(&self) -> FileStore {
        FileStore(self.controller.path.clone())
    }

    fn engine(&self) -> Result<MutexGuard<'_, Engine>> {
        self.controller
            .engine
            .lock()
            .map_err(|_| anyhow!("按键映射运行状态异常"))
    }

    pub(super) fn resume(&self) -> Result<()> {
        let loaded = self.store().load()?;
        self.engine()?.ensure(loaded.configuration.as_ref())
    }

    pub fn read(&self) -> Result<Profile> {
        let loaded = self.store().load()?;
        let mut engine = self.engine()?;
        let runtime = if self.controller.recording.active()? {
            engine.runtime()
        } else if let Err(error) = engine.ensure(loaded.configuration.as_ref()) {
            engine.stop();
            Runtime { running: false, error: Some(format!("{error:#}")) }
        } else {
            engine.runtime()
        };
        Ok(Profile {
            revision: loaded.revision.clone(),
            configuration: loaded.configuration(),
            runtime,
        })
    }

    pub fn apply(&self, request: &Request) -> Result<()> {
        self.check_recording()?;
        let loaded = self.store().load()?;
        if loaded.revision != request.expected_revision {
            bail!("按键映射配置已变化，请重新读取并确认");
        }
        self.replace_stored(&loaded, &request.configuration)
    }

    pub(super) fn replace_stored(
        &self,
        previous: &Loaded,
        configuration: &Configuration,
    ) -> Result<()> {
        let candidate = Engine::prepare(Some(configuration))?;
        let mut engine = self.engine()?;
        self.store().save(&previous.revision, configuration)?;
        engine.install(candidate);
        Ok(())
    }

    pub(crate) fn capture(&self) -> Result<Target> {
        let loaded = self.store().load()?;
        Ok(Target {
            configuration: loaded.configuration(),
        })
    }

    pub(crate) fn prepare(&self, target: &Target) -> Result<Plan> {
        self.check_recording()?;
        target.validate()?;
        let before = self.store().load()?;
        Ok(Plan {
            before,
            target: target.configuration.clone(),
        })
    }

    pub(crate) fn commit(&self, plan: &Plan) -> Result<()> {
        self.replace_stored(&plan.before, &plan.target)
    }

    pub(crate) fn hotkey_identity(&self) -> Result<String> {
        let configuration = model::disabled_content(&self.store().load()?.configuration())?;
        Ok(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&configuration)?)
        ))
    }

    pub(crate) fn toggle_owned(&self, expected: &str) -> Result<bool> {
        self.check_recording()?;
        let loaded = self.store().load()?;
        let mut configuration = loaded.configuration();
        let content = model::disabled_content(&configuration)?;
        let identity = format!("{:x}", Sha256::digest(serde_json::to_vec(&content)?));
        if identity != expected {
            bail!("映射内容已变化，请重新确认热键范围");
        }
        let enabled = !configuration.devices.iter().any(|device| device.enabled);
        for device in &mut configuration.devices {
            device.enabled = enabled;
        }
        self.replace_stored(&loaded, &configuration)?;
        Ok(enabled)
    }

    pub(super) fn check_recording(&self) -> Result<()> {
        if self.controller.recording.active()? {
            bail!("请先结束宏录制，再应用映射");
        }
        Ok(())
    }
}
