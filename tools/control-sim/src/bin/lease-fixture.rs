#[allow(dead_code)]
#[path = "../../../../src-tauri/src/controller_lease.rs"]
mod controller_lease;
use anyhow::{Context, Result, bail};
use controller_lease::ControllerLease;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

struct Config {
    root: PathBuf,
    scenario: String,
    name: String,
    label: String,
}

impl Config {
    fn write(&self, suffix: &str, value: impl AsRef<[u8]>) -> Result<()> {
        fs::write(self.root.join(format!("{}.{suffix}", self.label)), value)?;
        Ok(())
    }
    fn wait(&self, flag: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(6);
        while !self.root.join(flag).exists() {
            if Instant::now() >= deadline {
                bail!("等待隔离标记 {flag} 超时");
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let config = Config {
        root: PathBuf::from(args.get(1).context("缺少隔离目录")?),
        scenario: args.get(2).context("缺少场景")?.clone(),
        name: args.get(3).context("缺少隔离对象名")?.clone(),
        label: args.get(4).context("缺少日志标签")?.clone(),
    };
    if config.scenario == "worker" {
        let _lease = ControllerLease::retain(&config.name).inspect_err(|error| {
            let _ = config.write("result", format!("{error:#}"));
        })?;
        config.write("result", "RETAINED")?;
        return config.wait("release-worker");
    }
    if !["owner", "probe"].contains(&config.scenario.as_str()) {
        bail!("未知隔离场景");
    }
    let lease = ControllerLease::try_acquire(&config.name)?;
    config.write("result", if lease.is_some() { "ACQUIRED" } else { "BUSY" })?;
    if lease.is_none() || config.scenario == "probe" {
        return Ok(());
    }
    let _lease = lease;
    config.wait("release-parent")
}
