use super::Controller;
use crate::hal::Hal;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
#[cfg(not(control_sim))]
use tauri::Manager;
#[cfg(test)]
#[path = "brightness/tests.rs"]
mod tests;

const BUDGET: Duration = Duration::from_secs(4);
const READING_BUDGET: Duration = Duration::from_millis(750);

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Snapshot {
    pub panel: String,
    pub current: u8,
    pub levels: Vec<u8>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Status {
    External,
    Unavailable,
    Ready { brightness: Snapshot },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    device: String,
    panel: String,
    expected_current: u8,
    target: u8,
}

#[derive(Default)]
pub(super) struct Jobs {
    read: AtomicBool,
    write: AtomicBool,
}

#[derive(Clone, Copy)]
enum Job {
    Read,
    Write,
}

struct Running<'a>(&'a AtomicBool);

impl Jobs {
    fn start(&self, job: Job) -> Result<Running<'_>> {
        let slot = match job {
            Job::Read => &self.read,
            Job::Write => &self.write,
        };
        slot.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .map_err(|_| anyhow!("Windows 正在处理上一笔亮度请求，请稍后重试"))?;
        Ok(Running(slot))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(crate) enum Completion {
    Applied,
    Rejected(anyhow::Error),
}

// Shown instead of the diagnostic chain, which the command layer writes to the log.
pub(crate) const READ_FAILED: &str = "无法读取内屏亮度";
pub(crate) const APPLY_FAILED: &str = "亮度没有调整成功";
pub(crate) const RESTORE_FAILED: &str = "亮度没有调整成功，恢复原亮度失败";

/// A rejected write whose previous brightness could not be put back.
#[derive(Debug)]
pub(crate) struct RestoreFailed(String);

impl std::fmt::Display for RestoreFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RestoreFailed {}

pub(crate) fn apply_failure(error: &anyhow::Error) -> &'static str {
    if error.downcast_ref::<RestoreFailed>().is_some() {
        RESTORE_FAILED
    } else {
        APPLY_FAILED
    }
}

pub(crate) trait Io {
    type Command;
    fn read(&self) -> Result<Snapshot>;
    fn prepare(&self, panel: &str, level: u8) -> Result<Self::Command>;
    fn submit(&self, command: Self::Command, deadline: Instant) -> Result<Completion>;
}

impl Controller {
    fn begin_brightness(&self) -> Result<BrightnessOutput<'_>> {
        let mut state = self.lock()?;
        self.ensure_output_idle(&state)?;
        state.brightness_pending = true;
        Ok(BrightnessOutput(self))
    }
}

struct BrightnessOutput<'a>(&'a Controller);

impl Drop for BrightnessOutput<'_> {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .brightness_pending = false;
    }
}

fn validate_device(device: &str) -> Result<()> {
    ensure!(
        !device.is_empty() && device.len() <= 512 && !device.contains('\0'),
        "显示器标识无效"
    );
    Ok(())
}

#[cfg(not(control_sim))]
pub(crate) async fn read(app: tauri::AppHandle, device: String) -> Result<Status> {
    validate_device(&device)?;
    run_job(
        app,
        Job::Read,
        "读取 Windows 内屏亮度超时",
        move |_, deadline| native_read(&device, deadline),
    )
    .await
}

#[cfg(not(control_sim))]
pub(crate) async fn apply(app: tauri::AppHandle, request: Request) -> Result<()> {
    validate_device(&request.device)?;
    run_job(
        app,
        Job::Write,
        "Windows 亮度操作超时，实际结果请重新读取",
        move |app, until| {
            native_apply(
                &app.state::<Controller>(),
                &app.state::<Hal>(),
                &request,
                until,
            )
        },
    )
    .await
}

#[cfg(not(control_sim))]
async fn run_job<T: Send + 'static>(
    app: tauri::AppHandle,
    job: Job,
    timeout: &'static str,
    run: impl FnOnce(&tauri::AppHandle, Instant) -> Result<T> + Send + 'static,
) -> Result<T> {
    let _operation = crate::shutdown::enter().context(crate::shutdown::CLOSING)?;
    let deadline = Instant::now() + BUDGET;
    let mut task = tauri::async_runtime::spawn_blocking(move || {
        let display = app.state::<Controller>();
        let _running = display.brightness_jobs.start(job)?;
        can_output(deadline)?;
        run(&app, deadline)
    });
    match tokio::time::timeout_at(deadline.into(), &mut task).await {
        Ok(result) => result?,
        Err(_) => {
            task.abort();
            bail!(timeout);
        }
    }
}

#[cfg(not(control_sim))]
fn native_read(device: &str, deadline: Instant) -> Result<Status> {
    #[cfg(test)]
    {
        let _ = (device, deadline);
        bail!("隔离测试未注入 Windows 内屏亮度通道");
    }
    #[cfg(not(test))]
    {
        use crate::hal::screen_brightness::manual::Panel;
        let Some(panel) = Panel::open(device, deadline)? else {
            return Ok(Status::External);
        };
        Ok(match panel.snapshot()? {
            Some(brightness)
                if brightness.levels.len() > 1 && panel.can_set(&brightness.panel)? =>
            {
                Status::Ready { brightness }
            }
            _ => Status::Unavailable,
        })
    }
}

#[cfg(not(control_sim))]
fn native_apply(
    display: &Controller,
    hal: &Hal,
    request: &Request,
    deadline: Instant,
) -> Result<()> {
    #[cfg(test)]
    {
        let _ = (display, hal, request, deadline);
        bail!("隔离测试未注入 Windows 内屏亮度通道");
    }
    #[cfg(not(test))]
    {
        use crate::hal::screen_brightness::manual::Panel;
        let panel =
            Panel::open(&request.device, deadline)?.context("所选显示器不是当前活动内屏")?;
        transact(&panel, request, deadline, || {
            // Publish display ownership in the same order as automatic refresh and profile trials.
            let _hardware = hal.begin_write()?;
            can_output(deadline)?;
            display.begin_brightness()
        })
    }
}

pub(crate) fn can_output(deadline: Instant) -> Result<()> {
    #[cfg(not(control_sim))]
    ensure!(!crate::shutdown::closing(), crate::shutdown::CLOSING);
    ensure!(Instant::now() < deadline, "Windows 亮度操作超时");
    Ok(())
}

fn transact<G>(
    io: &impl Io,
    request: &Request,
    deadline: Instant,
    permit: impl FnOnce() -> Result<G>,
) -> Result<()> {
    let before = io.read()?;
    ensure!(
        before.panel == request.panel && before.current == request.expected_current,
        "内屏或实际亮度已变化，请重新调节"
    );
    ensure!(
        before.levels.len() > 1 && before.levels.contains(&request.target),
        "Windows 未报告此亮度档位"
    );
    if request.target == before.current {
        return Ok(());
    }
    can_output(deadline)?;
    let command = io.prepare(&before.panel, request.target)?;
    let _output = permit()?;
    match send(io, command, &before, request.target, deadline)? {
        Completion::Applied => observe(io, &before.panel, request.target, deadline),
        Completion::Rejected(error) => compensate(io, &before, request.target, deadline, error),
    }
}

fn send<T: Io>(
    io: &T,
    command: T::Command,
    before: &Snapshot,
    target: u8,
    deadline: Instant,
) -> Result<Completion> {
    can_output(deadline)?;
    let actual = io.read()?;
    ensure!(
        actual.panel == before.panel && actual.current == before.current,
        "内屏或实际亮度已变化，请重新调节"
    );
    ensure!(actual.levels.contains(&target), "Windows 未报告此亮度档位");
    can_output(deadline)?;
    io.submit(command, deadline)
}

fn compensate(
    io: &impl Io,
    before: &Snapshot,
    target: u8,
    deadline: Instant,
    error: anyhow::Error,
) -> Result<()> {
    if let Err(expired) = can_output(deadline) {
        return Err(error.context(expired));
    }
    let actual = match io.read() {
        Ok(actual) if actual.panel == before.panel && actual.current == target => actual,
        Ok(_) => return Err(error),
        Err(read_error) => return Err(error.context(format!("无法确认原内屏亮度：{read_error:#}"))),
    };
    let recovery = (|| {
        can_output(deadline)?;
        let command = io.prepare(&before.panel, before.current)?;
        match send(io, command, &actual, before.current, deadline)? {
            Completion::Applied => observe(io, &before.panel, before.current, deadline),
            Completion::Rejected(error) => Err(error),
        }
    })();
    let restore_failed = recovery.is_err();
    let detail = ccc_core::msr::with_recovery(
        format!("{error:#}"),
        recovery
            .as_ref()
            .map(|_| ())
            .map_err(|error| format!("{error:#}")),
    );
    bail!(if restore_failed {
        anyhow::Error::new(RestoreFailed(detail))
    } else {
        anyhow!(detail)
    })
}

fn observe(io: &impl Io, panel: &str, target: u8, deadline: Instant) -> Result<()> {
    let until = deadline.min(Instant::now() + READING_BUDGET);
    loop {
        ensure!(
            Instant::now() < deadline,
            "Windows 亮度回读超时，请重新读取实际亮度"
        );
        let actual = io.read()?;
        ensure!(actual.panel == panel, "亮度写入后内屏已变化");
        if actual.current == target {
            return Ok(());
        }
        if Instant::now() >= until {
            bail!(
                "Windows 亮度回读未达到 {target}%，当前为 {}%",
                actual.current
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
