use super::Dchu;
use anyhow::{Context, Result, anyhow, bail, ensure};
use ccc_core::{
    fan::{OemCurveTable, decode_oem_fan_mode, oem_fan_mode_bits},
    fan_sensors::fan_channels,
};
use std::fmt;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(super) const MODE_CONFIRM_TIMEOUT: Duration = Duration::from_millis(500);
const MODE_POLL_INTERVAL: Duration = Duration::from_millis(100);
const AUTO_FIRMWARE_BITS: u8 = 0x08;
const CURVE_WINDOW: u8 = 5;
const CURVE_ROW_OFFSET: usize = 12;
const CURVE_ROW_SIZE: usize = 14;

#[cfg(test)]
pub(super) fn decode_with_automatic_bitmap(
    bits: u8,
    automatic_bitmap: Option<u8>,
    power_mode: u8,
    saved_mode: u8,
) -> Result<u8, String> {
    decode_with_automatic_bitmaps(bits, automatic_bitmap, power_mode, saved_mode, None, false)
}

#[cfg(test)]
pub(super) fn decode_with_turbo_automatic_bitmap(
    bits: u8,
    automatic_bitmap: Option<u8>,
    turbo_active: bool,
) -> Result<u8, String> {
    decode_with_automatic_bitmaps(bits, None, u8::MAX, u8::MAX, automatic_bitmap, turbo_active)
}

fn decode_with_automatic_bitmaps(
    bits: u8,
    quiet_bitmap: Option<u8>,
    power_mode: u8,
    saved_mode: u8,
    turbo_bitmap: Option<u8>,
    turbo_active: bool,
) -> Result<u8, String> {
    if quiet_bitmap == Some(bits) && power_mode == 0 && saved_mode == 0
        || turbo_bitmap == Some(bits) && turbo_active
    {
        Ok(0)
    } else {
        decode_oem_fan_mode(bits)
    }
}

struct ModeReadback {
    started: Instant,
    samples: Vec<(Duration, u8)>,
}

impl ModeReadback {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            samples: Vec::new(),
        }
    }

    fn read(&mut self, io: &Dchu) -> Result<u8> {
        let bits = io.read_fan_mode_bits().with_context(|| self.to_string())?;
        self.samples.push((self.started.elapsed(), bits));
        Ok(bits)
    }

    fn poll_after_command(
        &mut self,
        io: &Dchu,
        expected: u8,
        verify_at_window_end: bool,
    ) -> Result<u8> {
        let window = Instant::now();
        let mut previous = None;
        loop {
            let bits = self.read(io)?;
            let remaining = MODE_CONFIRM_TIMEOUT.saturating_sub(window.elapsed());
            if bits == expected
                && previous == Some(expected)
                && (!verify_at_window_end || remaining.is_zero())
            {
                return Ok(bits);
            }
            let wait = if remaining.is_zero() {
                if previous.is_some() && bits != expected {
                    return Ok(bits);
                }
                // 首读可能已耗尽窗口，窗口末也可能才首次读到目标。两者都需独立复核。
                MODE_POLL_INTERVAL
            } else {
                remaining.min(MODE_POLL_INTERVAL)
            };
            previous = Some(bits);
            std::thread::sleep(wait);
        }
    }
}

impl fmt::Display for ModeReadback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} 次回读，历时 {} ms，cmd13[14] [",
            self.samples.len(),
            self.started.elapsed().as_millis()
        )?;
        for (index, (elapsed, bits)) in self.samples.iter().enumerate() {
            if index > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{}ms={bits:#04x}", elapsed.as_millis())?;
        }
        write!(f, "]")
    }
}

impl Dchu {
    pub fn read_fan_info(&self) -> Result<[u8; 256]> {
        let info = self.read_package(13)?;
        ensure!((1..=4).contains(&info[12]), "EC 风扇能力包未报告有效通道数");
        Ok(info)
    }

    fn read_fan_mode_bits(&self) -> Result<u8> {
        Ok(self.read_fan_info()?[14])
    }

    fn turbo_automatic_bitmap(&self) -> Option<u8> {
        #[cfg(test)]
        return self
            .test_turbo_automatic_bitmap
            .load(Ordering::Relaxed)
            .then_some(0x20);
        #[cfg(not(test))]
        super::super::firmware::turbo_automatic_fan_bitmap()
    }

    fn turbo_automatic_active(&self, power_mode: u8) -> Result<bool> {
        match power_mode {
            2 => Ok(self.read_settings(4, 8, 1)?.first() == Some(&1)),
            3 => {
                let command = self.acknowledged_mode.load(Ordering::Relaxed);
                Ok(command & 0x3f == 3 && command & 0x40 != 0)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn decode_fan_mode(&self, bits: u8) -> Result<u8> {
        let automatic_bitmap = super::super::firmware::quiet_automatic_fan_bitmap();
        let turbo_bitmap = self.turbo_automatic_bitmap();
        let (power_mode, saved_mode) =
            if automatic_bitmap == Some(bits) || turbo_bitmap == Some(bits) {
                let power = self.read_settings(1, 1, 1)?;
                let saved = self.read_settings(4, 5, 1)?;
                (
                    power.first().copied().context("电源预设字段为空")?,
                    saved.first().copied().context("保存风扇档位为空")?,
                )
            } else {
                (u8::MAX, u8::MAX)
            };
        let turbo_active = turbo_bitmap == Some(bits) && self.turbo_automatic_active(power_mode)?;
        decode_with_automatic_bitmaps(
            bits,
            automatic_bitmap,
            power_mode,
            saved_mode,
            turbo_bitmap,
            turbo_active,
        )
        .map_err(anyhow::Error::msg)
    }

    pub fn read_fan_mode(&self) -> Result<u8> {
        self.decode_fan_mode(self.read_fan_mode_bits()?)
    }

    fn matches_automatic_readback(&self, mode: u8, bits: u8) -> bool {
        mode == 0
            && (bits == AUTO_FIRMWARE_BITS
                || self
                    .decode_fan_mode(bits)
                    .is_ok_and(|actual| actual == mode))
    }

    pub(crate) fn observe_fan_policy(&self, mode: u8, flexible_auto: bool) -> Result<bool> {
        let expected = oem_fan_mode_bits(mode).context("风扇档位无效")?;
        let mut readback = ModeReadback::new();
        self.fan_mode_unconfirmed.store(true, Ordering::Relaxed);
        let last = readback.poll_after_command(self, expected, true)?;
        let stable = readback
            .samples
            .iter()
            .rev()
            .nth(1)
            .is_some_and(|(_, bits)| *bits == last)
            && (last == expected || flexible_auto && self.matches_automatic_readback(mode, last));
        self.fan_mode_unconfirmed.store(!stable, Ordering::Relaxed);
        Ok(stable)
    }

    pub(crate) fn wait_preset_fan_mode(&self) -> Result<()> {
        let mut readback = ModeReadback::new();
        loop {
            let bits = readback.read(self).inspect_err(|_| {
                self.fan_mode_unconfirmed.store(true, Ordering::Relaxed);
            })?;
            let reason = match self.decode_fan_mode(bits) {
                Ok(mode) => {
                    if readback.samples.len() > 1 {
                        log::info!("[fan-mode] 预设命令后的回读已确认档位 {mode}，{readback}");
                    }
                    return Ok(());
                }
                Err(reason) => reason,
            };
            let remaining = MODE_CONFIRM_TIMEOUT.saturating_sub(readback.started.elapsed());
            if remaining.is_zero() {
                self.fan_mode_unconfirmed.store(true, Ordering::Relaxed);
                bail!("{reason}（{readback}）");
            }
            std::thread::sleep(remaining.min(MODE_POLL_INTERVAL));
        }
    }

    pub fn set_fan_mode_verified(&self, mode: u8) -> Result<()> {
        self.confirm_fan_mode(mode, false, false)
    }

    pub(crate) fn set_fan_policy_verified(
        &self,
        mode: u8,
        reviewed_dsdt: bool,
        known_automatic: bool,
        automatic_handoff: bool,
    ) -> Result<()> {
        let flexible_auto = reviewed_dsdt
            && mode == 0
            && (self.read_fan_mode_bits()? != AUTO_FIRMWARE_BITS
                || automatic_handoff
                || known_automatic && !self.fan_mode_unconfirmed.load(Ordering::Relaxed));
        self.confirm_fan_mode(mode, false, flexible_auto)
    }

    pub(crate) fn force_restore_fan_mode(&self, mode: u8) -> Result<()> {
        self.confirm_fan_mode(mode, true, false)
    }

    pub(crate) fn restore_automatic_policy(&self) -> Result<()> {
        self.confirm_fan_mode(0, true, true)
    }

    fn confirm_fan_mode(&self, mode: u8, force_restore: bool, flexible_auto: bool) -> Result<()> {
        let expected = oem_fan_mode_bits(mode).ok_or_else(|| anyhow!("不支持此风扇档位 {mode}"))?;
        let was_unconfirmed = self.fan_mode_unconfirmed.swap(true, Ordering::Relaxed);
        let phase = if force_restore {
            "恢复命令后的回读"
        } else {
            "风扇命令后的回读"
        };
        self.send_fan_mode(
            mode,
            expected,
            force_restore || was_unconfirmed,
            phase,
            flexible_auto,
        )
        .inspect_err(|error| log::warn!("[fan-mode] {phase}未确认档位 {mode}：{error:#}"))
    }

    fn send_fan_mode(
        &self,
        mode: u8,
        expected: u8,
        verify_at_window_end: bool,
        phase: &str,
        flexible_auto: bool,
    ) -> Result<()> {
        let mut readback = ModeReadback::new();
        let mut writes = 1;
        loop {
            self.set_data_sub(121, 1, u32::from(mode))
                .with_context(|| format!("发送风扇档位 {mode} 第 {writes} 次失败（{readback}）"))?;
            let prior_reads = readback.samples.len();
            let bits = readback
                .poll_after_command(self, expected, verify_at_window_end)
                .with_context(|| format!("风扇档位 {mode} 第 {writes} 次发送后读取失败"))?;
            let samples = &readback.samples[prior_reads..];
            if flexible_auto
                && writes == 2
                && bits != expected
                && self.matches_automatic_readback(mode, bits)
                && prior_reads >= 2
                && samples.len() >= 2
                && readback.samples.iter().all(|(_, sample)| *sample == bits)
            {
                self.fan_mode_unconfirmed.store(false, Ordering::Relaxed);
                log::info!(
                    "[fan-mode] 自动策略已生效，EC 当前报告固件自动位图 {bits:#04x}，{readback}"
                );
                return Ok(());
            }
            if bits == expected {
                self.fan_mode_unconfirmed.store(false, Ordering::Relaxed);
                if writes > 1 || samples.iter().any(|(_, sample)| *sample != expected) {
                    log::info!("[fan-mode] {phase}经 {writes} 次发送确认档位 {mode}，{readback}");
                }
                return Ok(());
            }
            let actual = self.decode_fan_mode(bits);
            if writes == 1 && actual.is_ok() && samples.iter().all(|(_, sample)| *sample == bits) {
                writes += 1;
                continue;
            }
            let actual = actual
                .map(|mode| format!("EC 风扇档位回读为 {mode}"))
                .unwrap_or_else(|reason| reason.to_string());
            bail!("{actual}，目标为 {mode}（{writes} 次发送，预期 {expected:#04x}，{readback}）");
        }
    }

    pub(crate) fn restore_fan_mode(&self, mode: u8) -> Result<()> {
        if self.fan_mode_unconfirmed.load(Ordering::Relaxed) {
            return self.force_restore_fan_mode(mode);
        }
        match self.read_fan_mode() {
            Ok(current) if current == mode => Ok(()),
            Ok(_) => self.force_restore_fan_mode(mode),
            Err(error) => self
                .force_restore_fan_mode(mode)
                .with_context(|| format!("恢复前读取即时风扇档位失败，{error:#}")),
        }
    }

    pub fn read_fan_offset(&self, reviewed_dsdt: bool) -> Result<u8> {
        Ok(self.fan_window(3, reviewed_dsdt)?[0xe7])
    }

    pub fn set_fan_offset_verified(&self, reviewed_dsdt: bool, raw: u8) -> Result<()> {
        ensure!(reviewed_dsdt, "当前固件未确认 EC 风扇偏移回读通道");
        self.set_data_sub(121, 14, u32::from(raw))?;
        let actual = self.read_fan_offset(reviewed_dsdt)?;
        ensure!(actual == raw, "EC 风扇偏移回读为 {actual}，目标为 {raw}");
        Ok(())
    }

    pub(crate) fn read_fan_curve_table(&self, reviewed_dsdt: bool) -> Result<OemCurveTable> {
        let info = self.read_fan_info()?;
        let channels = fan_channels(&info)
            .filter(|bits| bits & 8 == 0)
            .ok_or_else(|| anyhow!("EC 固件曲线通道不明"))?;
        let window = self.fan_window(CURVE_WINDOW, reviewed_dsdt)?;
        curve_table(&window, &info, channels)
    }

    pub(crate) fn write_fan_curve_table(
        &self,
        reviewed_dsdt: bool,
        target: &OemCurveTable,
    ) -> Result<()> {
        let current = self.read_fan_curve_table(reviewed_dsdt)?;
        ensure!(
            current.each_ref().map(Option::is_some) == target.each_ref().map(Option::is_some),
            "EC 固件曲线通道已变化"
        );
        for (index, (old, row)) in current.iter().zip(target).enumerate() {
            if let Some(row) = row
                && Some(row) != old.as_ref()
            {
                let mut packet = [0; 256];
                packet[0] = CURVE_WINDOW;
                packet[9] = 1;
                packet[10] = (CURVE_ROW_OFFSET + CURVE_ROW_SIZE * index) as u8;
                packet[11] = CURVE_ROW_SIZE as u8;
                packet[12..12 + CURVE_ROW_SIZE].copy_from_slice(row);
                self.exchange_package(4, &packet)
                    .with_context(|| format!("写入风扇 {} 的固件曲线", index + 1))?;
            }
        }
        ensure!(
            self.read_fan_curve_table(reviewed_dsdt)? == *target,
            "EC 固件曲线回读与目标不一致"
        );
        Ok(())
    }

    fn fan_window(&self, selector: u8, reviewed_dsdt: bool) -> Result<[u8; 256]> {
        ensure!(reviewed_dsdt, "当前固件未确认 EC 风扇只读窗口");
        let mut request = [0; 256];
        request[0] = selector;
        let data = self.exchange_package(4, &request)?;
        if data.iter().all(|&b| b == 0) || data.iter().all(|&b| b == 0xff) {
            return Err(anyhow!("EC 风扇只读窗口返回空数据"));
        }
        Ok(data)
    }
}

fn curve_table(window: &[u8; 256], info: &[u8; 256], channels: u8) -> Result<OemCurveTable> {
    ensure!(window[0x0a] == info[12], "EC 曲线窗口的风扇数量不一致");
    let mut table = [None; 3];
    for (index, row) in table.iter_mut().enumerate() {
        if channels & (1 << index) == 0 {
            continue;
        }
        let ec = CURVE_ROW_OFFSET + index * CURVE_ROW_SIZE;
        let at = 16 + index * 8;
        ensure!(
            (0..4).all(|point| window[ec + point] == info[at + 2 * point]
                && window[ec + 4 + point] == info[at + 2 * point + 1]),
            "EC 风扇 {} 的曲线回读不一致",
            index + 1
        );
        *row = Some(window[ec..ec + CURVE_ROW_SIZE].try_into()?);
    }
    Ok(table)
}
