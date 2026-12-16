//! 自研用户态键鼠映射：配置、输入钩子、动作执行与持久化由本模块拥有。
#[path = "keymap/engine.rs"]
mod engine;
#[path = "keymap/file.rs"]
pub mod file;
#[path = "keymap/mapping.rs"]
mod mapping;
#[path = "keymap/model.rs"]
mod model;
#[path = "keymap/output.rs"]
mod output;
#[path = "keymap/recording.rs"]
pub mod recording;
#[path = "keymap/scope.rs"]
mod scope;
#[path = "keymap/store.rs"]
mod store;
#[cfg(test)]
#[path = "keymap/tests.rs"]
mod tests;

pub(crate) use self::scope::{Plan, Scope};
pub use self::model::{Profile, Request, Target};
use self::engine::Engine;
use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub struct Controller {
    path: PathBuf,
    mutation: Mutex<()>,
    recording: Arc<recording::Controller>,
    engine: Mutex<Engine>,
}

impl Controller {
    pub fn new(path: PathBuf) -> Self {
        let controller = Self {
            path,
            mutation: Mutex::new(()),
            recording: Arc::new(recording::Controller::default()),
            engine: Mutex::new(Engine::default()),
        };
        if let Err(error) = controller.scope().and_then(|scope| scope.resume()) {
            log::error!("[keymap] 启动失败：{error:#}");
        }
        controller
    }

    pub fn read(&self) -> Result<Profile> {
        self.scope()?.read()
    }

    pub fn apply(&self, request: &Request) -> Result<()> {
        self.scope()?.apply(request)
    }

    pub fn start_recording(&self) -> Result<recording::Snapshot> {
        let scope = self.scope()?;
        scope.check_recording()?;
        self.engine
            .lock()
            .map_err(|_| anyhow::anyhow!("按键映射运行状态异常"))?
            .stop();
        let result = self.recording.start();
        if !result.as_ref().is_ok_and(recording::Snapshot::active) {
            scope.resume()?;
        }
        result
    }

    pub fn read_recording(&self) -> Result<Option<recording::Snapshot>> {
        let scope = self.scope()?;
        let result = self.recording.read()?;
        if result.as_ref().is_some_and(|value| !value.active()) {
            scope.resume()?;
        }
        Ok(result)
    }

    pub fn stop_recording(&self) -> Result<Option<recording::Snapshot>> {
        let scope = self.scope()?;
        let result = self.recording.stop()?;
        if result.is_some() {
            scope.resume()?;
        }
        Ok(result)
    }

    pub fn recording_active(&self) -> Result<bool> {
        self.recording.active()
    }

    pub fn shutdown(&self) -> Result<()> {
        let _scope = self.scope()?;
        let _ = self.recording.stop();
        self.engine
            .lock()
            .map_err(|_| anyhow::anyhow!("按键映射运行状态异常"))?
            .stop();
        Ok(())
    }

    pub(crate) fn hotkey_identity(&self) -> Result<String> {
        self.scope()?.hotkey_identity()
    }

    pub(crate) fn toggle_owned(&self, expected: &str) -> Result<bool> {
        self.scope()?.toggle_owned(expected)
    }
}
