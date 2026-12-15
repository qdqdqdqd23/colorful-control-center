//! 只读核对固件报告的风扇档位、保存字段与加速偏移。
use anyhow::{Context, Result};
use ccc_core::fan::{decode_oem_fan_mode, oem_duty_percent};

use crate::dchu::Dchu;

fn mode_name(mode: u8) -> &'static str {
    match mode {
        0 => "自动",
        1 => "全速",
        2 => "静音",
        5 => "能效优先",
        6 => "自定义",
        7 => "档位 7",
        8 => "寂静模式",
        _ => "未知档位",
    }
}

pub fn inspect() -> Result<()> {
    let dchu = Dchu::load().context("加载 InsydeDCHU 失败（CCDCHUService 驱动包未安装）")?;
    let caps = dchu.bios_capabilities()?;
    let page4 = dchu.read_settings(4, 0, 256)?;
    let power_mode = dchu.read_settings(1, 1, 1)?[0];
    let info = dchu.read_package(13)?;
    let bits = info[14];
    let mode = decode_oem_fan_mode(bits).map_err(anyhow::Error::msg);
    println!(
        "== 风扇状态（只读）==\n即时档位 {bits:#04x}（{}），保存档位 {}，保存偏移 {}%，电源模式 {power_mode}",
        mode.as_ref().map_or("未知档位", |&mode| mode_name(mode)),
        page4[5],
        page4[7],
    );
    match dchu.fan_offset_raw() {
        Ok(raw) => println!("即时偏移 {}%（EC {raw:#04x}）", oem_duty_percent(raw)),
        Err(error) => println!("即时偏移读取失败：{error:#}"),
    }
    let flags = if caps[0] == 1 {
        i32::from(u16::from_le_bytes([caps[10], caps[11]]))
    } else {
        let (valid, flags) = dchu.read_int(96);
        if valid { flags } else { 0 }
    };
    println!("BIOS 能力版本 {}.{}", caps[0], caps[1]);
    println!("RPM 十级表机型：{}", caps[20] & 0x10 != 0);
    println!("固件禁用加速偏移（WMI96 bit10）：{}", flags & (1 << 10) != 0);
    Ok(())
}
