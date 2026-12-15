//! 原厂十级 RPM 表协议；读首表偏移 0，写首表偏移 16，RPM 均为大端。
use serde::{Deserialize, Serialize};

pub const FAN_IDS: [&str; 4] = ["cpu", "gpu1", "gpu2", "sys"];
pub const LEVELS: usize = 10;
pub const TABLE_SIZE: usize = 112;
pub type Table = [u8; TABLE_SIZE];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RpmPoint {
    pub temp_c: u8,
    pub rpm: u16,
    pub down_temp_c: u8,
    pub down_rpm: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RpmCurve {
    pub maximum_rpm: u16,
    pub points: [RpmPoint; LEVELS],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub query: u8,
    pub tables: [Table; 2],
}

impl Pair {
    pub fn read(query: u8, packet: &[u8; 256]) -> Result<Self, String> {
        if ![40, 42].contains(&query) {
            return Err("未知 RPM 表读取命令".into());
        }
        Ok(Self {
            query,
            tables: [
                packet[..112].try_into().unwrap(),
                packet[128..240].try_into().unwrap(),
            ],
        })
    }

    pub fn write_packet(&self) -> [u8; 256] {
        let mut packet = [0; 256];
        packet[0] = self.query + 1;
        packet[16..128].copy_from_slice(&self.tables[0]);
        packet[128..240].copy_from_slice(&self.tables[1]);
        packet
    }

    pub fn fan_index(&self, slot: usize) -> usize {
        usize::from(self.query - 40) + slot
    }
}

impl RpmCurve {
    pub fn validate(&self) -> Result<(), String> {
        if self.maximum_rpm == 0 {
            return Err("固件未报告最大转速".into());
        }
        if self.points.iter().any(|point| point.temp_c > 100 || point.down_temp_c > 100)
            || self.points.windows(2).any(|pair| pair[0].temp_c >= pair[1].temp_c)
        {
            return Err("十级温度须在 0–100°C，升温阈值须严格递增".into());
        }
        if self.points.iter().any(|point| point.rpm > self.maximum_rpm || point.down_rpm > self.maximum_rpm) {
            return Err("目标 RPM 超过该通道最大转速".into());
        }
        Ok(())
    }

    pub fn validate_edit(&self) -> Result<(), String> {
        self.validate()?;
        let minimum = (f64::from(self.maximum_rpm) / 5.0).round_ties_even() as u16;
        let mut previous_rpm = minimum;
        let mut down_temp = 0;
        for point in &self.points {
            if point.rpm < previous_rpm {
                return Err("新曲线转速须在 20–100% 单调不降".into());
            }
            if point.down_temp_c != down_temp || point.down_rpm != point.rpm {
                return Err("新曲线的回降温度或转速不符合固件编辑规则".into());
            }
            previous_rpm = point.rpm;
            down_temp = point.temp_c + 1;
        }
        if previous_rpm != self.maximum_rpm {
            return Err("新曲线末级须为 100%".into());
        }
        Ok(())
    }
}

fn read_rpm(table: &Table, at: usize) -> u16 {
    u16::from_be_bytes([table[at], table[at + 1]])
}

pub fn decode_curve(table: &Table) -> Result<RpmCurve, String> {
    let curve = RpmCurve {
        maximum_rpm: read_rpm(table, 10),
        points: std::array::from_fn(|index| RpmPoint {
            temp_c: table[32 + index],
            rpm: read_rpm(table, 62 + index * 2),
            down_temp_c: table[22 + index],
            down_rpm: read_rpm(table, 42 + index * 2),
        }),
    };
    curve.validate()?;
    Ok(curve)
}

pub fn encode_curve(
    before: &Table,
    fan_index: usize,
    power_mode: u8,
    curve: &RpmCurve,
) -> Result<Table, String> {
    curve.validate_edit()?;
    if fan_index >= FAN_IDS.len() || !crate::oem_events::is_power_mode(power_mode) {
        return Err("未知风扇或电源模式".into());
    }
    if read_rpm(before, 10) != curve.maximum_rpm {
        return Err("风扇最大转速与目标不一致，请重新读取".into());
    }
    let mut table = *before;
    table[0] = 128 + fan_index as u8 * 16 + power_mode;
    for (index, point) in curve.points.iter().enumerate() {
        table[22 + index] = point.down_temp_c;
        table[32 + index] = point.temp_c;
        for (base, rpm) in [(42, point.down_rpm), (62, point.rpm)] {
            let at = base + index * 2;
            table[at..at + 2].copy_from_slice(&rpm.to_be_bytes());
        }
    }
    Ok(table)
}

#[cfg(test)]
mod tests;
