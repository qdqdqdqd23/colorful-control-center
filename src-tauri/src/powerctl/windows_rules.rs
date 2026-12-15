//! Windows 电源计划自动切换。调度由共享电源通知线程推进。
use crate::{
    hal::{Hal, power_events::Source, power_plan::SchemeId},
    powerctl::windows_plan,
};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

mod rules;
#[cfg(test)]
mod tests;
pub(crate) use rules::Rules;
use rules::Schedule;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Lease {
    original: SchemeId,
    target: SchemeId,
    pending_from: Option<SchemeId>,
}

impl Lease {
    fn owns(self, active: SchemeId) -> bool {
        self.target == active || self.pending_from == Some(active) && active != self.original
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    rules: Rules,
    lease: Option<Lease>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    revision: String,
    plans: windows_plan::Profile,
    rules: Rules,
    issue: Option<String>,
    scheduled: bool,
    conflict: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    expected_revision: String,
    rules: Rules,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Trigger {
    rules: Rules,
    source: Option<Source>,
    resume: u64,
    scheduled: Option<SchemeId>,
}

#[derive(Default)]
struct Runtime {
    observed: Option<Trigger>,
    issue: Option<String>,
    listener_issue: Option<String>,
    next_sample: Option<Instant>,
    record: Option<Record>,
}

pub(crate) struct Controller {
    path: PathBuf,
    profile_path: PathBuf,
    runtime: Mutex<Runtime>,
}

impl Controller {
    pub(crate) fn new(path: PathBuf, profile_path: PathBuf) -> Self {
        Self {
            path,
            profile_path,
            runtime: Mutex::default(),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Runtime>> {
        self.runtime
            .lock()
            .map_err(|_| anyhow!("Windows 自动电源规则状态异常"))
    }

    pub(crate) fn listener_failed(&self, error: String) {
        if let Ok(mut runtime) = self.lock() {
            runtime.listener_issue = Some(format!("Windows 电源通知停止：{error}"));
        }
    }

    fn compatible(&self, hal: &Hal) -> Result<()> {
        hal.ensure_oem_supply_inactive()?;
        #[cfg(not(control_sim))]
        return crate::profiles::policy::ensure_inactive(&self.profile_path)
            .context("供电与唤醒自动档案占用 Windows 电源计划");
        #[cfg(control_sim)]
        Ok(())
    }

    pub(crate) fn read(&self, hal: &Hal) -> Result<View> {
        let runtime = self.lock()?;
        let record = read(&self.path)?;
        let plans = windows_plan::read(hal)?;
        let revision = revision(&record.rules, &plans)?;
        let scheduled = runtime
            .observed
            .as_ref()
            .filter(|state| state.rules == record.rules)
            .and_then(|state| state.scheduled)
            == Some(plans.active_id)
            && runtime.issue.is_none()
            && runtime.listener_issue.is_none();
        Ok(View {
            revision,
            plans,
            rules: record.rules,
            issue: runtime
                .listener_issue
                .clone()
                .or_else(|| runtime.issue.clone()),
            scheduled,
            conflict: self.compatible(hal).err().map(|error| format!("{error:#}")),
        })
    }

    pub(crate) fn apply(&self, hal: &Hal, request: &Request) -> Result<()> {
        let mut runtime = self.lock()?;
        let _gate = hal.begin_write()?;
        let mut record = read(&self.path)?;
        let plans = windows_plan::capture(hal)?;
        ensure!(
            revision(&record.rules, &plans)? == request.expected_revision,
            "计划或规则已变化，请重新读取"
        );
        request.rules.validate()?;
        if request.rules.introduces_action(&record.rules) {
            self.compatible(hal)?;
            if let Some(reason) = &plans.blocked_reason {
                return Err(anyhow!("{reason}"));
            }
            request.rules.check_targets(|id| plans.contains(id))?;
        }
        if record.rules != request.rules {
            let previous = record.clone();
            record.rules = request.rules.clone();
            save(&self.path, &previous, &record)?;
        }
        runtime.record = Some(record);
        runtime.issue = None;
        runtime.next_sample = None;
        Ok(())
    }

    pub(crate) fn tick(
        &self,
        hal: &Hal,
        source: Option<Source>,
        resume: u64,
        sleeping: bool,
    ) -> Result<()> {
        if sleeping {
            return Ok(());
        }
        let mut runtime = self.lock()?;
        let now = Instant::now();
        if runtime.next_sample.is_some_and(|next| next > now) {
            return Ok(());
        }
        runtime.next_sample = Some(now + Duration::from_secs(1));
        let mut record = runtime.record.take().map_or_else(|| read(&self.path), Ok)?;
        let result = self.evaluate(hal, &mut runtime, &mut record, source, resume);
        runtime.record = Some(record);
        if let Err(error) = result {
            runtime.next_sample = Some(now + Duration::from_secs(10));
            let issue = format!("{error:#}");
            if runtime.issue.as_deref() != Some(&issue) {
                log::warn!("[windows-power-rules] {issue}");
            }
            runtime.issue = Some(issue);
        } else {
            runtime.issue = None;
        }
        Ok(())
    }

    pub(crate) fn release(&self, hal: &Hal) -> Result<()> {
        let _runtime = self.lock()?;
        let _gate = hal.begin_write()?;
        let mut record = read(&self.path)?;
        if record.lease.is_some() {
            let power = hal.system_power.as_ref();
            hal.ensure_mode_change_allowed()?;
            self.run_source(power, &mut record, SchemeId(power.active()?), None, false)?;
        }
        Ok(())
    }

    fn evaluate(
        &self,
        hal: &Hal,
        runtime: &mut Runtime,
        record: &mut Record,
        source: Option<Source>,
        resume: u64,
    ) -> Result<()> {
        let scheduled = record
            .rules
            .schedule
            .as_ref()
            .and_then(|schedule| matching(schedule, source));
        let trigger = Trigger {
            rules: record.rules.clone(),
            source,
            resume,
            scheduled,
        };
        if runtime.observed.as_ref() == Some(&trigger) {
            return Ok(());
        }
        if record.rules.is_empty() && record.lease.is_none() {
            runtime.observed = Some(trigger);
            return Ok(());
        }
        let _gate = hal.begin_write()?;
        hal.ensure_mode_change_allowed()?;
        self.compatible(hal)?;
        ensure!(
            read(&self.path)? == *record,
            "Windows 自动电源规则文件已被其他程序修改"
        );
        let power = hal.system_power.as_ref();
        let active = SchemeId(power.active()?);
        let previous = runtime.observed.as_ref();
        let resumed = previous.map_or(resume != 0, |state| state.resume != resume);
        let source_changed = previous.is_none_or(|state| {
            state.source != source
                || state.rules.source_target(source) != record.rules.source_target(source)
        });
        if let Some(target) = scheduled {
            self.run_schedule(power, record, active, target)?;
        } else {
            let automatic = if resumed {
                record
                    .rules
                    .resume
                    .or_else(|| record.rules.source_target(source))
            } else if source_changed || record.lease.is_some() {
                record.rules.source_target(source)
            } else {
                None
            };
            self.run_source(power, record, active, automatic, resumed || source_changed)?;
        }
        runtime.observed = Some(trigger);
        Ok(())
    }

    fn run_schedule(
        &self,
        power: &dyn crate::hal::power_plan::PowerAccess,
        record: &mut Record,
        active: SchemeId,
        target: SchemeId,
    ) -> Result<()> {
        let original = match record.lease {
            Some(lease) if !lease.owns(active) && lease.pending_from != Some(active) => {
                return Ok(());
            }
            Some(lease) => lease.original,
            None if active == target => return Ok(()),
            None => active,
        };
        if active != target {
            self.set_lease(
                record,
                Some(Lease {
                    original,
                    target,
                    pending_from: Some(active),
                }),
            )?;
            windows_plan::switch(power, active, target)?;
        }
        self.set_lease(
            record,
            Some(Lease {
                original,
                target,
                pending_from: None,
            }),
        )
    }

    fn set_lease(&self, record: &mut Record, lease: Option<Lease>) -> Result<()> {
        if record.lease == lease {
            return Ok(());
        }
        let next = Record {
            rules: record.rules.clone(),
            lease,
        };
        save(&self.path, record, &next)?;
        *record = next;
        Ok(())
    }

    fn run_source(
        &self,
        power: &dyn crate::hal::power_plan::PowerAccess,
        record: &mut Record,
        active: SchemeId,
        automatic: Option<SchemeId>,
        source_event: bool,
    ) -> Result<()> {
        let destination = match record.lease {
            Some(lease) if lease.owns(active) => automatic.or(Some(lease.original)),
            Some(_) if !source_event => None,
            _ => automatic,
        };
        if let Some(target) = destination {
            windows_plan::switch(power, active, target)?;
        }
        self.set_lease(record, None)
    }
}

fn revision(rules: &Rules, plans: &windows_plan::Profile) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(rules, &plans.revision))?)
    ))
}

pub(crate) fn ensure_inactive(path: &Path) -> Result<()> {
    let record = read(path)?;
    ensure!(
        record.rules.is_empty() && record.lease.is_none(),
        "请先停用 Windows 自动电源规则"
    );
    Ok(())
}

fn read(path: &Path) -> Result<Record> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Record::default()),
        Err(error) => return Err(error).context("读取 Windows 自动电源规则"),
    };
    let record: Record = serde_json::from_slice(&bytes).context("Windows 自动电源规则文件无效")?;
    record.rules.validate()?;
    Ok(record)
}

fn save(path: &Path, previous: &Record, next: &Record) -> Result<()> {
    ensure!(
        read(path)? == *previous,
        "Windows 自动电源规则文件已被其他程序修改"
    );
    crate::storage::write(path, &serde_json::to_vec_pretty(next)?)
        .context("保存 Windows 自动电源规则")
}

fn matching(schedule: &Schedule, source: Option<Source>) -> Option<SchemeId> {
    use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};
    let mut now = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut now) };
    let battery = if schedule.battery_at_most.is_some() && source == Some(Source::Battery) {
        crate::battery::system_power()
            .ok()
            .filter(|power| power.ac_online == Some(false))
            .and_then(|power| power.percent)
    } else {
        None
    };
    schedule
        .matches(now.wDayOfWeek as u8, now.wHour * 60 + now.wMinute, battery)
        .then_some(schedule.plan)
}
