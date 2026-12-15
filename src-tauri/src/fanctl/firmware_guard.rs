use crate::hal::oem_dchu::Dchu;
use anyhow::{Result, bail};

pub(super) fn ensure_idle(io: &Dchu) -> Result<()> {
    match io.firmware_fan_cycle_running()? {
        Some(true) => bail!("固件正在除尘，请等待结束后再调整风扇或电源模式"),
        Some(false) | None => Ok(()),
    }
}
