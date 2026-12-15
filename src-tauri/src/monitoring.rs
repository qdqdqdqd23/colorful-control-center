mod history;

use crate::{
    hal::{DisplaySampling, DisplayScope, Hal, overview},
    shutdown, tray,
};
use history::History;
use std::{
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

const DISPLAY_INTERVAL: Duration = Duration::from_secs(1);
const TRAY_INTERVAL: Duration = Duration::from_secs(3);
const MEMORY_INTERVAL: Duration = Duration::from_secs(5);
const TOOLTIP_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Demand {
    active: bool,
    revision: u64,
    resume_revision: u64,
}

#[derive(Default)]
pub(crate) struct Controller {
    demand: Mutex<Demand>,
    changed: Condvar,
}

impl Controller {
    pub(crate) fn set_active(&self, active: bool) {
        self.change(|demand| {
            demand.active = active;
            demand.revision = demand.revision.wrapping_add(1);
        });
    }

    fn wake(&self) {
        self.change(|demand| demand.revision = demand.revision.wrapping_add(1));
    }

    fn resume(&self) {
        self.change(|demand| demand.resume_revision = demand.resume_revision.wrapping_add(1));
    }

    fn change(&self, change: impl FnOnce(&mut Demand)) {
        let mut demand = self
            .demand
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        change(&mut demand);
        self.changed.notify_one();
    }

    fn demand(&self) -> Demand {
        *self
            .demand
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn wait(&self, previous: Demand, until: Instant) {
        let demand = self
            .demand
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        drop(self.changed.wait_timeout_while(
            demand,
            until.saturating_duration_since(Instant::now()),
            |current| *current == previous,
        ));
    }
}

pub(crate) fn wake(app: &AppHandle) {
    if let Some(controller) = app.try_state::<Controller>() {
        controller.wake();
    }
}

pub(crate) fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || run(&app));
}

#[cfg(not(test))]
fn resume_events(app: &AppHandle) -> Option<crate::hal::power_events::Session> {
    use crate::hal::power_events::{DisplayPolicy, Event, Session};
    let app = app.clone();
    Session::start(
        DisplayPolicy::Unknown,
        move |event| {
            if app
                .state::<crate::power_budget::Controller>()
                .power_event(event)
            {
                wake(&app);
            }
            if event == Event::Resume {
                app.state::<Controller>().resume();
            }
            Ok(())
        },
        |error| log::warn!("[monitoring] 电源通知：{error}"),
    )
    .map_err(|error| log::warn!("[monitoring] 电源通知：{error:#}"))
    .ok()
}

fn run(app: &AppHandle) {
    let controller = app.state::<Controller>();
    let hal = app.state::<Hal>();
    let budget = app.state::<crate::power_budget::Controller>();
    let mut budget_deadline = None;
    #[cfg(not(test))]
    let _resume_events = resume_events(app);
    let mut previous = Demand::default();
    let mut previous_mode = Mode::Idle;
    let mut worker = Worker::new(Instant::now());

    while !shutdown::closing() {
        let demand = controller.demand();
        budget.service_deadline(&hal, &mut budget_deadline);
        let mode = window_mode(app, demand.active);
        let now = Instant::now();
        if demand.resume_revision != previous.resume_revision {
            worker.sampling = DisplaySampling::default();
            worker.last_hardware = None;
            worker.memory_at = now;
            hal.reset_monitoring_after_resume();
        }
        if demand != previous || mode != previous_mode {
            worker.hardware_at = now;
            worker.replay = true;
            if previous_mode == Mode::Idle {
                worker.memory_at = now;
            }
            previous = demand;
            previous_mode = mode;
        }
        let (hardware, memory) = worker.collect(&hal, mode, now);
        let current = controller.demand();
        if mode == Mode::Window
            && (hardware || memory)
            && current == demand
            && !shutdown::closing()
            && window_mode(app, true) == Mode::Window
        {
            worker.publish(app, hardware, memory);
        }
        if current.resume_revision != demand.resume_revision {
            continue;
        }
        if Instant::now() >= worker.tooltip_at {
            let fresh = worker
                .last_hardware
                .filter(|at| at.elapsed() <= mode.interval().unwrap_or(DISPLAY_INTERVAL))
                .and_then(|_| worker.history.latest_hardware());
            tray::sample_tooltip(app, &hal, fresh);
            worker.tooltip_at = Instant::now() + TOOLTIP_INTERVAL;
        }
        controller.wait(
            demand,
            worker.next_deadline(mode, demand.active, budget_deadline),
        );
    }
}

fn next_sample_deadline(scheduled: Instant, completed: Instant, interval: Duration) -> Instant {
    let elapsed = completed.saturating_duration_since(scheduled);
    let phase = (elapsed.as_nanos() % interval.as_nanos()) as u64;
    completed + (interval - Duration::from_nanos(phase))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Idle,
    Window,
    Tray,
}

impl Mode {
    fn interval(self) -> Option<Duration> {
        match self {
            Self::Window => Some(DISPLAY_INTERVAL),
            Self::Tray => Some(TRAY_INTERVAL),
            Self::Idle => None,
        }
    }
}

fn window_mode(app: &AppHandle, active: bool) -> Mode {
    let Some(window) = app.get_webview_window("main") else {
        return Mode::Idle;
    };
    match window.is_visible() {
        Ok(false) => Mode::Tray,
        Ok(true) if active && window.is_minimized().is_ok_and(|minimized| !minimized) => {
            Mode::Window
        }
        _ => Mode::Idle,
    }
}

struct Worker {
    history: History,
    sampling: DisplaySampling,
    hardware_at: Instant,
    memory_at: Instant,
    tooltip_at: Instant,
    last_hardware: Option<Instant>,
    replay: bool,
}

impl Worker {
    fn new(now: Instant) -> Self {
        Self {
            history: History::default(),
            sampling: DisplaySampling::default(),
            hardware_at: now,
            memory_at: now,
            tooltip_at: now + DISPLAY_INTERVAL,
            last_hardware: None,
            replay: true,
        }
    }

    fn collect(&mut self, hal: &Hal, mode: Mode, now: Instant) -> (bool, bool) {
        let Some(interval) = mode.interval() else {
            self.sampling.stop_power_sampling();
            return (false, false);
        };
        let hardware = now >= self.hardware_at;
        let memory = now >= self.memory_at;
        if !hardware && !memory {
            return (false, false);
        }
        let Some(_operation) = shutdown::enter() else {
            return (false, false);
        };
        if memory {
            self.history.record_memory(read_memory());
            self.memory_at = next_sample_deadline(self.memory_at, Instant::now(), MEMORY_INTERVAL);
        }
        if hardware {
            let scope = if mode == Mode::Tray {
                DisplayScope::Tray
            } else {
                DisplayScope::Window
            };
            let snapshot = hal.display_snapshot(&mut self.sampling, now, scope);
            self.history.record_hardware(snapshot);
            self.last_hardware = Some(now);
            self.hardware_at = next_sample_deadline(self.hardware_at, Instant::now(), interval);
        }
        (hardware, memory)
    }

    fn publish(&mut self, app: &AppHandle, hardware: bool, memory: bool) {
        let updates = if self.replay {
            [Some(self.history.initial()), None]
        } else {
            [
                self.history.hardware_update().filter(|_| hardware),
                memory.then(|| self.history.memory_update()),
            ]
        };
        let result = updates
            .into_iter()
            .flatten()
            .try_for_each(|update| app.emit_to("main", "hardware-monitoring", update));
        self.replay = result.is_err();
        if let Err(error) = result {
            log::error!("[monitoring] 发布采样：{error:#}");
        }
    }

    fn next_deadline(&self, mode: Mode, active: bool, budget: Option<Instant>) -> Instant {
        let monitor = if mode.interval().is_some() {
            self.tooltip_at.min(self.hardware_at).min(self.memory_at)
        } else if active {
            self.tooltip_at.min(Instant::now() + DISPLAY_INTERVAL)
        } else {
            self.tooltip_at
        };
        budget.map_or(monitor, |at| at.min(monitor))
    }
}

fn read_memory() -> Option<overview::Capacity> {
    match overview::read_memory() {
        Ok(capacity) => Some(capacity),
        Err(error) => {
            log::warn!("[monitoring] 读取内存容量：{error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn display_deadlines_keep_phase_without_catch_up() {
        let t = Instant::now();
        assert_eq!(
            next_sample_deadline(t, t + Duration::from_millis(200), DISPLAY_INTERVAL),
            t + DISPLAY_INTERVAL
        );
        assert_eq!(
            next_sample_deadline(t, t + Duration::from_millis(1000), DISPLAY_INTERVAL),
            t + DISPLAY_INTERVAL * 2
        );
        assert_eq!(
            next_sample_deadline(t, t + Duration::from_millis(2200), DISPLAY_INTERVAL),
            t + DISPLAY_INTERVAL * 3
        );
    }

    #[test]
    fn resume_changes_the_sampling_revision_without_activating_the_window() {
        let controller = Controller::default();
        let before = controller.demand();
        controller.resume();
        let after = controller.demand();
        assert!(!after.active);
        assert_ne!(before.resume_revision, after.resume_revision);
    }

    #[test]
    fn tray_sampling_has_deadlines_without_a_window_subscription() {
        let now = Instant::now();
        let mut worker = Worker::new(now);
        worker.hardware_at = now + TRAY_INTERVAL;
        worker.memory_at = now + MEMORY_INTERVAL;
        worker.tooltip_at = now + TOOLTIP_INTERVAL;
        assert_eq!(
            worker.next_deadline(Mode::Idle, false, None),
            worker.tooltip_at
        );
        assert_eq!(
            worker.next_deadline(Mode::Tray, false, None),
            worker.hardware_at
        );
        let budget = now + Duration::from_secs(1);
        for mode in [Mode::Idle, Mode::Tray] {
            assert_eq!(worker.next_deadline(mode, false, Some(budget)), budget);
        }
        assert_eq!(
            next_sample_deadline(now, now + Duration::from_secs(4), TRAY_INTERVAL),
            now + TRAY_INTERVAL * 2,
        );
    }

    #[test]
    fn new_demand_wakes_worker_without_waiting_for_tray_interval() {
        let controller = Controller::default();
        let idle = controller.demand();
        std::thread::scope(|scope| {
            let (ready, ready_rx) = mpsc::channel();
            let (done, done_rx) = mpsc::channel();
            let controller = &controller;
            scope.spawn(move || {
                ready.send(()).unwrap();
                controller.wait(idle, Instant::now() + TOOLTIP_INTERVAL);
                done.send(()).unwrap();
            });
            ready_rx.recv().unwrap();
            controller.set_active(true);
            done_rx.recv_timeout(DISPLAY_INTERVAL).unwrap();
        });
        let active = controller.demand();
        assert!(active.active);
        controller.set_active(true);
        assert_ne!(active.revision, controller.demand().revision);
        controller.set_active(false);
        assert!(!controller.demand().active);
    }
}
