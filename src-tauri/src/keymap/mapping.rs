use super::model::validate_configuration;
use crate::hal::key_events::{InputEvent, InputFilter, KeyEvent, MouseEvent};
use anyhow::Result;
use ccc_core::keymap::{Action, Configuration, Device};
use std::{collections::{HashMap, HashSet}, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Trigger {
    Keyboard(u16),
    Mouse(u16),
}

#[derive(Debug)]
pub enum Transition {
    Pass,
    Consume,
    Run(Action),
}

pub struct Compiled {
    keyboard: HashMap<u16, Action>,
    mouse: HashMap<u16, Action>,
    filter: InputFilter,
}

impl Compiled {
    pub fn new(configuration: &Configuration) -> Result<Option<Self>> {
        validate_configuration(configuration)?;
        let mut keyboard = HashMap::new();
        let mut mouse = HashMap::new();
        let mut keyboard_enabled = false;
        let mut mouse_enabled = false;
        for group in &configuration.devices {
            if !group.enabled || group.bindings.is_empty() {
                continue;
            }
            match group.device {
                Device::Keyboard => {
                    keyboard_enabled = true;
                    keyboard.extend(
                        group
                            .bindings
                            .iter()
                            .map(|binding| (binding.trigger, binding.action.clone())),
                    );
                }
                Device::Mouse => {
                    mouse_enabled = true;
                    mouse.extend(
                        group
                            .bindings
                            .iter()
                            .map(|binding| (binding.trigger, binding.action.clone())),
                    );
                }
            }
        }
        if keyboard.is_empty() && mouse.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            keyboard,
            mouse,
            filter: InputFilter {
                keyboard: keyboard_enabled,
                mouse: mouse_enabled,
            },
        }))
    }

    pub fn filter(&self) -> InputFilter {
        self.filter
    }

    fn action(&self, trigger: Trigger) -> Option<&Action> {
        match trigger {
            Trigger::Keyboard(code) => self.keyboard.get(&code),
            Trigger::Mouse(button) => self.mouse.get(&button),
        }
    }
}

pub struct State {
    compiled: Arc<Compiled>,
    active: HashSet<Trigger>,
}

impl State {
    pub fn new(compiled: Arc<Compiled>) -> Self {
        Self {
            compiled,
            active: HashSet::new(),
        }
    }

    pub fn handle(&mut self, event: InputEvent) -> Transition {
        let (trigger, down, injected) = match event {
            InputEvent::Key(KeyEvent {
                scan,
                down,
                injected,
                ..
            }) => (Trigger::Keyboard(scan), down, injected),
            InputEvent::Mouse(MouseEvent {
                button,
                down,
                injected,
                ..
            }) => (Trigger::Mouse(button), down, injected),
        };
        if injected {
            return Transition::Pass;
        }
        let Some(action) = self.compiled.action(trigger) else {
            return Transition::Pass;
        };
        if down {
            if !self.active.insert(trigger) || matches!(action, Action::Disable) {
                return Transition::Consume;
            }
            return Transition::Run(action.clone());
        }
        if self.active.remove(&trigger) {
            Transition::Consume
        } else {
            Transition::Pass
        }
    }

    pub fn release(&mut self, event: InputEvent) {
        self.active.remove(&match event {
            InputEvent::Key(key) => Trigger::Keyboard(key.scan),
            InputEvent::Mouse(mouse) => Trigger::Mouse(mouse.button),
        });
    }
}
