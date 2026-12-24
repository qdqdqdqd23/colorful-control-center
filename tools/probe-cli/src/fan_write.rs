//! 风扇曲线与即时偏移真机验收。默认只读；显式 `--execute` 才做最小写入并恢复。
#[allow(dead_code, unused_imports)]
#[path = "../../../src-tauri/src/hal/oem_owner.rs"]
mod oem_owner;

use crate::dchu::Dchu;
use anyhow::{Context, Result, bail, ensure};
use ccc_core::fan::OemCurveTable;
use clap::Args;
use serde::Serialize;
use std::fs::OpenOptions;
use std::io::Write;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

#[derive(Args)]
pub struct FanWriteArgs {
    /// 实际写入最小测试值，回读后恢复原值并复核
    #[arg(long)]
    execute: bool,
    /// 结果文件（JSON，不覆盖已有文件）
    #[arg(long, default_value = "fan-write-acceptance.json")]
    out: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Snapshot {
    mode: u8,
    offset_raw: u8,
    curve: OemCurveTable,
}

#[derive(Serialize)]
struct Step {
    name: &'static str,
    ok: bool,
    detail: String,
}

#[derive(Serialize)]
struct Report {
    generated_at: String,
    mode: &'static str,
    before: Option<Snapshot>,
    target_cpu_row: Option<[u8; 14]>,
    target_offset_raw: Option<u8>,
    steps: Vec<Step>,
    passed: bool,
}

struct Restore<'a> {
    dchu: &'a Dchu,
    original: Snapshot,
    armed: bool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.armed {
            match restore(self.dchu, &self.original) {
                Ok(()) => println!("出错后已恢复曲线、偏移并复核原模式。"),
                Err(error) => println!(
                    "恢复失败：{error:#}。原值保存在验收 JSON 中，请立即停止其他风扇控制并再次执行恢复。"
                ),
            }
        }
    }
}

fn row_hex(row: &[u8; 14]) -> String {
    row.iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn ensure_idle(dchu: &Dchu) -> Result<()> {
    oem_owner::ensure_owner_absent()?;
    ensure!(
        dchu.firmware_fan_cycle_running()? != Some(true),
        "固件正在除尘，未执行写入"
    );
    Ok(())
}

fn read_hardware(dchu: &Dchu) -> Result<Snapshot> {
    Ok(Snapshot {
        mode: dchu.read_fan_mode()?,
        offset_raw: dchu.fan_offset_raw()?,
        curve: dchu.fan_curve_table()?,
    })
}

fn capture(dchu: &Dchu) -> Result<Snapshot> {
    ensure_idle(dchu)?;
    read_hardware(dchu)
}

fn verify_snapshot(dchu: &Dchu, expected: &Snapshot) -> Result<()> {
    ensure_idle(dchu)?;
    let actual = read_hardware(dchu)?;
    ensure!(
        actual == *expected,
        "风扇模式、曲线或偏移已变化：实际 {actual:?}，期望 {expected:?}"
    );
    Ok(())
}

fn verify_mode_offset(dchu: &Dchu, expected: &Snapshot) -> Result<()> {
    ensure_idle(dchu)?;
    ensure!(
        dchu.read_fan_mode()? == expected.mode,
        "风扇模式已变化，未写入偏移"
    );
    ensure!(
        dchu.fan_offset_raw()? == expected.offset_raw,
        "即时偏移已变化，未写入测试值"
    );
    Ok(())
}

fn targets(before: &Snapshot) -> Result<(OemCurveTable, u8)> {
    let mut curve = before.curve;
    let row = curve[0].as_mut().context("缺少 CPU 风扇曲线")?;
    ensure!(
        row[5] < row[6] && row[5] < u8::MAX,
        "CPU 第二 duty 不能安全上调一个单位"
    );
    row[5] += 1;
    let offset = before
        .offset_raw
        .checked_add(1)
        .context("即时偏移不能继续上调")?;
    Ok((curve, offset))
}

fn restore(dchu: &Dchu, original: &Snapshot) -> Result<()> {
    let mut failures = Vec::new();
    for attempt in 0..3 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(200));
        }
        failures.clear();
        if let Err(error) = dchu.write_fan_curve_table(&original.curve).and_then(|()| {
            let actual = dchu.fan_curve_table()?;
            ensure!(actual == original.curve, "曲线恢复回读不一致");
            Ok(())
        }) {
            failures.push(format!("曲线：{error:#}"));
        }
        if let Err(error) = dchu.set_fan_offset_raw(original.offset_raw).and_then(|()| {
            let actual = dchu.fan_offset_raw()?;
            ensure!(actual == original.offset_raw, "偏移恢复回读不一致");
            Ok(())
        }) {
            failures.push(format!("偏移：{error:#}"));
        }
        match dchu.read_fan_mode() {
            Ok(mode) if mode == original.mode => {}
            Ok(mode) => failures.push(format!("模式：实际 {mode}，原值 {}", original.mode)),
            Err(error) => failures.push(format!("模式读取：{error:#}")),
        }
        if failures.is_empty() {
            return Ok(());
        }
    }
    bail!(failures.join("；"))
}

/// 写入与恢复之间只有毫秒级窗口；期间忽略 Ctrl+C，保证恢复能走完。
fn hold_interrupts() -> Result<()> {
    unsafe extern "system" fn hold(kind: u32) -> i32 {
        i32::from(matches!(kind, CTRL_C_EVENT | CTRL_BREAK_EVENT))
    }
    if unsafe { SetConsoleCtrlHandler(Some(hold), 1) } == 0 {
        bail!("安装 Ctrl+C 处理失败");
    }
    Ok(())
}

fn step<T>(
    report: &mut Report,
    name: &'static str,
    action: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let result = action();
    let (ok, detail) = match &result {
        Ok(_) => (true, String::new()),
        Err(error) => (false, format!("{error:#}")),
    };
    report.steps.push(Step { name, ok, detail });
    result
}

fn accept(dchu: &Dchu, args: &FanWriteArgs, report: &mut Report) -> Result<()> {
    let before = step(report, "读取原值并确认通道空闲", || {
        capture(dchu)
    })?;
    let (target_curve, target_offset) =
        step(report, "生成最小测试目标", || targets(&before))?;
    report.before = Some(before.clone());
    report.target_cpu_row = Some(target_curve[0].context("目标缺少 CPU 曲线")?);
    report.target_offset_raw = Some(target_offset);
    println!("原模式：{}", before.mode);
    println!(
        "原 CPU 曲线：{}",
        row_hex(&before.curve[0].context("缺少 CPU 曲线")?)
    );
    println!(
        "测试 CPU 曲线：{}",
        row_hex(&target_curve[0].context("缺少目标曲线")?)
    );
    println!(
        "即时偏移：{:#04x} -> {target_offset:#04x}",
        before.offset_raw
    );
    println!("不修改温度点、GPU 曲线、AppSettings 或风扇模式。");
    if !args.execute {
        println!("只读预览：加 --execute 才会写入测试值，并在结束后恢复。");
        return Ok(());
    }

    hold_interrupts()?;
    let mut guard = Restore {
        dchu,
        original: before.clone(),
        armed: true,
    };
    step(report, "复核原值后写入 CPU 曲线并回读", || {
        verify_snapshot(dchu, &before)?;
        dchu.write_fan_curve_table(&target_curve)?;
        let actual = dchu.fan_curve_table()?;
        ensure!(actual == target_curve, "CPU 曲线目标回读不一致");
        println!(
            "曲线目标回读一致：{}",
            row_hex(&actual[0].context("缺少 CPU 回读")?)
        );
        Ok(())
    })?;
    step(report, "写入即时偏移并回读", || {
        verify_mode_offset(dchu, &before)?;
        dchu.set_fan_offset_raw(target_offset)?;
        let actual = dchu.fan_offset_raw()?;
        ensure!(actual == target_offset, "偏移目标回读不一致");
        println!("偏移目标回读一致：{actual:#04x}");
        Ok(())
    })?;
    step(report, "恢复曲线与偏移并复核模式", || {
        restore(dchu, &before)
    })?;
    guard.armed = false;
    thread::sleep(Duration::from_secs(2));
    step(report, "两秒后复核全部原值", || {
        verify_snapshot(dchu, &before)
    })
}

fn local_time() -> String {
    let mut now = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

pub fn run(args: &FanWriteArgs) -> Result<()> {
    let mode = if args.execute {
        "执行"
    } else {
        "只读预览"
    };
    println!("== 风扇曲线与即时偏移验收（{mode}）==");
    let dchu = Dchu::load().context("连接 AcpiBridge 驱动失败")?;
    let mut report = Report {
        generated_at: local_time(),
        mode: if args.execute { "execute" } else { "read-only" },
        before: None,
        target_cpu_row: None,
        target_offset_raw: None,
        steps: Vec::new(),
        passed: false,
    };
    let result = accept(&dchu, args, &mut report);
    report.passed = result.is_ok();
    for step in &report.steps {
        println!(
            "  [{}] {}",
            if step.ok { "通过" } else { "失败" },
            step.name
        );
        if !step.detail.is_empty() {
            println!("        {}", step.detail);
        }
    }
    println!("结果：{}", if report.passed { "通过" } else { "未通过" });
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args.out)
        .with_context(|| format!("创建结果文件 {} 失败（已存在时不会覆盖）", args.out))?;
    serde_json::to_writer_pretty(&mut file, &report).context("写入结果文件失败")?;
    writeln!(file).context("写入结果文件失败")?;
    println!("结果已写入 {}", args.out);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            mode: 0,
            offset_raw: 0,
            curve: [
                Some([40, 60, 80, 100, 63, 91, 135, 255, 0, 22, 0, 31, 0, 128]),
                Some([40, 60, 80, 99, 63, 91, 135, 255, 0, 22, 0, 33, 0, 125]),
                None,
            ],
        }
    }

    #[test]
    fn target_only_raises_cpu_duty_and_offset_by_one_raw_unit() {
        let before = snapshot();
        let (curve, offset) = targets(&before).unwrap();
        assert_eq!(offset, 1);
        assert_eq!(curve[0].unwrap()[5], 92);
        assert_eq!(curve[0].unwrap()[..5], before.curve[0].unwrap()[..5]);
        assert_eq!(curve[0].unwrap()[6..], before.curve[0].unwrap()[6..]);
        assert_eq!(curve[1], before.curve[1]);
        assert_eq!(curve[2], before.curve[2]);
    }

    #[test]
    fn target_rejects_values_that_cannot_be_raised_safely() {
        let mut before = snapshot();
        before.offset_raw = u8::MAX;
        assert!(targets(&before).is_err());
        let mut before = snapshot();
        before.curve[0].as_mut().unwrap()[5] = before.curve[0].unwrap()[6];
        assert!(targets(&before).is_err());
    }
}
