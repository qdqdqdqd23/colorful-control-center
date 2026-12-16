use super::{mapping::Compiled, model::Runtime, output::Worker};
use crate::hal::key_events::Session;
use anyhow::Result;
use ccc_core::keymap::Configuration;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

#[derive(Default)]
pub struct Engine {
    session: Option<Session>,
    worker: Option<Worker>,
    active: Arc<AtomicBool>,
    installed: Option<Configuration>,
}

impl Engine {
    pub fn prepare(configuration: Option<&Configuration>) -> Result<Self> {
        let candidate = Self {
            installed: configuration.cloned(),
            ..Self::default()
        };
        match configuration.map(Compiled::new).transpose()?.flatten() {
            Some(compiled) => candidate.connect(compiled),
            None => Ok(candidate),
        }
    }

    #[cfg(test)]
    fn connect(self, _: Compiled) -> Result<Self> {
        Ok(self)
    }

    #[cfg(not(test))]
    fn connect(mut self, compiled: Compiled) -> Result<Self> {
        use super::mapping::{State, Transition};
        use std::sync::Mutex;
        let worker = Worker::start()?;
        let queue = worker.queue();
        let filter = compiled.filter();
        let state = Mutex::new(State::new(Arc::new(compiled)));
        let active = self.active.clone();
        self.session = Some(Session::mapping(
            filter,
            move |event| {
                if !active.load(Ordering::Acquire) {
                    return false;
                }
                let Ok(mut state) = state.lock() else {
                    return false;
                };
                match state.handle(event) {
                    Transition::Pass => false,
                    Transition::Consume => true,
                    Transition::Run(action) => {
                        if queue.send(action) {
                            true
                        } else {
                            state.release(event);
                            false
                        }
                    }
                }
            },
            |error| log::error!("[keymap] 输入钩子停止：{error}"),
        )?);
        self.worker = Some(worker);
        Ok(self)
    }

    pub fn install(&mut self, candidate: Self) {
        self.stop();
        *self = candidate;
        self.active.store(true, Ordering::Release);
    }

    pub fn stop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.session.take();
        if let Some(mut worker) = self.worker.take() {
            worker.stop();
            if let Some(error) = worker.error() {
                log::error!("[keymap] 动作队列停止：{error}");
            }
        }
        self.installed = None;
    }

    pub fn runtime(&self) -> Runtime {
        let failure = self.session.as_ref().and_then(Session::error);
        Runtime {
            running: self.session.is_some() && failure.is_none(),
            error: failure.or_else(|| self.worker.as_ref().and_then(Worker::error)),
        }
    }

    pub fn ensure(&mut self, configuration: Option<&Configuration>) -> Result<()> {
        if self.installed.as_ref() != configuration || self.session.as_ref().and_then(Session::error).is_some() {
            self.install(Self::prepare(configuration)?);
        }
        Ok(())
    }
}
