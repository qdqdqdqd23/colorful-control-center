use super::*;
use authorization::Authorized;
use std::sync::MutexGuard;
use worker::{Intent, Operation};

pub(crate) struct Plan {
    operation: Operation,
    plans: Vec<transaction::Plan>,
}
struct Prepared {
    fingerprint: String,
    session: Box<dyn Authorized>,
}
pub(crate) struct Scope<'a> {
    owner: &'a Controller,
    _lock: MutexGuard<'a, ()>,
    prepared: Option<Prepared>,
    authorization_checked: bool,
}
impl Controller {
    pub(crate) fn scope(&self) -> Result<Scope<'_>> {
        Ok(Scope {
            owner: self,
            _lock: self
                .mutation
                .lock()
                .map_err(|_| anyhow!("LAN控制状态异常"))?,
            prepared: None,
            authorization_checked: false,
        })
    }
}
impl Scope<'_> {
    fn environment(&self) -> Result<&dyn Environment> {
        self.owner.environment()
    }
    fn source(&self, hal: &Hal) -> Result<(Frame, Record, String)> {
        let environment = self.environment()?;
        let record = store::read(&self.owner.path)?;
        let frame = environment.frame(hal)?;
        frame.validate()?;
        let revision = model::revision(&frame, &record)?;
        Ok((frame, record, revision))
    }
    pub fn read(&self, hal: &Hal) -> Result<Profile> {
        let (frame, record, revision) = self.source(hal)?;
        Ok(Profile {
            revision,
            frame,
            initial: record.devices,
            last_error: record.last_error,
            blocked_reason: hal
                .ensure_mode_change_allowed()
                .err()
                .map(|error| format!("{error:#}")),
        })
    }
    pub fn capture(&self, hal: &Hal) -> Result<Option<Target>> {
        Target::capture(&self.source(hal)?.0)
    }
    pub fn preview(&self, hal: &Hal, request: &Request) -> Result<Vec<Change>> {
        let (frame, record, revision) = self.source(hal)?;
        if revision != request.expected_revision {
            bail!("LAN预览、驱动或初始记录已变化");
        }
        let operation = Operation {
            intent: Intent::Apply {
                request: request.clone(),
            },
            recovery_file: self.owner.path.clone(),
        };
        Ok(operation
            .plans(&frame, &record)?
            .into_iter()
            .flat_map(|plan| plan.changes)
            .collect())
    }
    pub fn prepare_request(
        &self,
        hal: &Hal,
        request: &Request,
        restoring: bool,
    ) -> Result<Option<Plan>> {
        hal.ensure_mode_change_allowed()?;
        let intent = if restoring {
            Intent::Restore {
                expected_revision: request.expected_revision.clone(),
                device_id: request.device_id.clone(),
            }
        } else {
            Intent::Apply {
                request: request.clone(),
            }
        };
        self.prepare(hal, intent)
    }
    pub fn prepare_profile(&self, hal: &Hal, target: &Target) -> Result<Option<Plan>> {
        hal.ensure_mode_change_allowed()?;
        let (_, _, expected_revision) = self.source(hal)?;
        self.prepare(
            hal,
            Intent::Profile {
                expected_revision,
                target: target.clone(),
            },
        )
    }
    fn prepare(&self, hal: &Hal, intent: Intent) -> Result<Option<Plan>> {
        let (frame, record, _) = self.source(hal)?;
        let operation = Operation {
            intent,
            recovery_file: self.owner.path.clone(),
        };
        let plans = operation.plans(&frame, &record)?;
        if self.authorization_checked && self.prepared.is_none() && !plans.is_empty() {
            bail!("LAN预检后新增变更，需要重新预览并准备授权");
        }
        let fingerprint = model::digest(&operation)?;
        if self
            .prepared
            .as_ref()
            .is_some_and(|prepared| prepared.fingerprint != fingerprint)
        {
            bail!("LAN授权期间预览、驱动或恢复记录已变化，未发送执行许可");
        }
        Ok((!plans.is_empty()).then_some(Plan { operation, plans }))
    }
    pub fn authorize(&mut self, plan: &Plan) -> Result<()> {
        if self.prepared.is_some() {
            bail!("LAN授权会话已准备");
        }
        let session = self.environment()?.authorize(plan.operation.clone())?;
        self.prepared = Some(Prepared {
            fingerprint: model::digest(&plan.operation)?,
            session,
        });
        self.authorization_checked = true;
        Ok(())
    }
    pub fn authorize_profile(&mut self, plan: Option<&Plan>) -> Result<()> {
        if let Some(plan) = plan {
            self.authorize(plan)?;
        }
        self.authorization_checked = true;
        Ok(())
    }
    fn session(&mut self, plan: &Plan) -> Result<&mut Box<dyn Authorized>> {
        let prepared = self.prepared.as_mut().context("LAN档案尚未准备系统授权")?;
        if prepared.fingerprint != model::digest(&plan.operation)? {
            bail!("LAN授权绑定已变化");
        }
        Ok(&mut prepared.session)
    }
    pub fn execute(
        &mut self,
        hal: &Hal,
        plan: &Plan,
        touched: &mut bool,
    ) -> Result<()> {
        let (frame, record, revision) = self.source(hal)?;
        if revision != plan.operation.revision() {
            bail!("LAN授权期间预览、驱动或恢复记录已变化，未发送执行许可");
        }
        plan.operation.plans(&frame, &record)?;
        hal.ensure_mode_change_allowed()?;
        let session = self.session(plan)?;
        let result = session.execute();
        *touched = session.dirty();
        result?;
        let (now, _, _) = self.source(hal)?;
        for target in &plan.plans {
            let device = now.device(&target.expected.identity.instance)?;
            if device.identity != target.expected.identity
                || target.changes.iter().any(|change| device.values[&change.field] != Some(change.target))
            {
                bail!("LAN授权后回读不一致，请恢复初始字段");
            }
        }
        Ok(())
    }
    pub fn rollback(
        &mut self,
        hal: &Hal,
        plan: &Plan,
        touched: &mut bool,
    ) -> Result<()> {
        if !*touched {
            return Ok(());
        }
        hal.ensure_mode_change_allowed()?;
        let session = self.session(plan)?;
        let result = session.rollback();
        *touched = session.dirty();
        result
    }
    pub fn finish(&mut self) -> Result<()> {
        self.prepared
            .take()
            .map(|prepared| prepared.session.finish())
            .unwrap_or(Ok(()))
    }
}
pub(super) fn combine(result: Result<()>, recovery: Result<()>, name: &str) -> Result<()> {
    match (result, recovery) {
        (Err(error), Err(recovery)) => bail!("{error:#}；{name}失败：{recovery:#}"),
        (Err(error), _) => Err(error),
        (_, result) => result,
    }
}
