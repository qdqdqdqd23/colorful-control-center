use anyhow::{Result, anyhow, bail};
use ccc_core::{
    fan::{
        OemCurvePoints, OemCurveTable, OemFanAnchors, OemFanCurveInput, decode_oem_fan_mode,
        oem_curve_row, oem_duty_percent, oem_page4_offsets, validate_oem_curve,
    },
    settings::Patch,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CurvePoints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t1: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub d1_pct: Option<f64>,
    pub t2: f64,
    pub d2_pct: f64,
    pub t3: f64,
    pub d3_pct: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t4: Option<f64>,
}

impl From<CurvePoints> for OemCurvePoints {
    fn from(points: CurvePoints) -> Self {
        Self {
            t1: points.t1,
            d1: points.d1_pct,
            t2: points.t2,
            d2: points.d2_pct,
            t3: points.t3,
            d3: points.d3_pct,
            t4: points.t4,
        }
    }
}

impl From<OemCurvePoints> for CurvePoints {
    fn from(points: OemCurvePoints) -> Self {
        Self {
            t1: points.t1,
            d1_pct: points.d1,
            t2: points.t2,
            d2_pct: points.d2,
            t3: points.t3,
            d3_pct: points.d3,
            t4: points.t4,
        }
    }
}

impl From<&FanPointSet> for CurvePoints {
    fn from(fan: &FanPointSet) -> Self {
        Self {
            t1: Some(fan.t1),
            d1_pct: (fan.d1_pct >= ccc_core::fan::MIN_DUTY_PCT).then_some(fan.d1_pct),
            t2: fan.t2,
            d2_pct: fan.d2_pct,
            t3: fan.t3,
            d3_pct: fan.d3_pct,
            t4: Some(fan.t4),
        }
    }
}

impl CurvePoints {
    pub(super) fn differs_from(&self, fan: &FanPointSet) -> bool {
        self.t1.is_some_and(|value| value != fan.t1)
            || self.d1_pct.is_some_and(|value| value != fan.d1_pct)
            || self.t2 != fan.t2
            || self.d2_pct != fan.d2_pct
            || self.t3 != fan.t3
            || self.d3_pct != fan.d3_pct
            || self.t4.is_some_and(|value| value != fan.t4)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanPointSet {
    pub id: String,
    pub present: bool,
    pub t1: f64,
    pub d1_pct: f64,
    pub t2: f64,
    pub d2_pct: f64,
    pub t3: f64,
    pub d3_pct: f64,
    pub t4: f64,
    pub d4_pct: f64,
    #[serde(skip)]
    pub(super) d1_raw: u8,
    #[serde(skip)]
    pub(super) d4_raw: u8,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanProfile {
    pub curve_kind: CurveKind,
    pub rpm_fans: Vec<super::rpm::RpmFan>,
    pub available_modes: Vec<u8>,
    pub fan_count: u8,
    pub custom_supported: bool,
    pub custom_blocked_reason: Option<String>,
    pub curve_read_error: Option<String>,
    #[serde(skip)]
    pub(crate) offset_raw: Option<u8>,
    pub current_mode: u8,
    pub selected_mode: u8,
    pub offset_pct: Option<u8>,
    pub offset_needs_save: bool,
    pub offset_slot: Option<usize>,
    pub offset_blocked_reason: Option<String>,
    pub fans: Vec<FanPointSet>,
    pub warnings: Vec<String>,
    pub blocked_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OffsetSource {
    pub mode: u8,
    #[serde(deserialize_with = "Option::deserialize")]
    pub slot: Option<usize>,
    pub offset_pct: u8,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CurveKind {
    TwoPoint,
    RpmTable,
}

#[cfg(test)]
pub fn decode(package: &[u8; 256], capabilities: &[u8]) -> Result<FanProfile> {
    decode_inner(package, capabilities, None)
}

pub(crate) fn decode_with_mode(
    package: &[u8; 256],
    capabilities: &[u8],
    current_mode: u8,
) -> Result<FanProfile> {
    decode_inner(package, capabilities, Some(current_mode))
}

fn decode_inner(
    package: &[u8; 256],
    capabilities: &[u8],
    reported_mode: Option<u8>,
) -> Result<FanProfile> {
    let count = package[12];
    let rpm_layout = super::rpm::supported(capabilities);
    if !(1..=if rpm_layout { 4 } else { 3 }).contains(&count) || capabilities.len() != 256 {
        bail!("风扇能力数据布局未确认");
    }
    let channels = ccc_core::fan_sensors::fan_channels(package)
        .ok_or_else(|| anyhow!("风扇通道布局未确认"))?;
    let fans = if rpm_layout {
        Vec::new()
    } else {
        decode_points(package, channels)
    };
    let known_layout = capabilities[0..2] == [0, 0] || capabilities[0..2] == [1, 0];
    let supported = known_layout
        && package[43] & 2 == 0
        && if rpm_layout {
            package[50] & 15 != 0
        } else {
            count > 1
                && channels & 8 == 0
                && fans
                    .iter()
                    .filter(|f| f.present)
                    .all(|f| (0.0..98.0).contains(&f.t1) && (0.0..99.0).contains(&f.d1_pct))
        };
    let current_mode = match reported_mode {
        Some(mode) => mode,
        None => decode_oem_fan_mode(package[14]).map_err(anyhow::Error::msg)?,
    };
    Ok(FanProfile {
        curve_kind: if rpm_layout {
            CurveKind::RpmTable
        } else {
            CurveKind::TwoPoint
        },
        rpm_fans: Vec::new(),
        available_modes: available_modes(package, capabilities, supported),
        fan_count: count,
        custom_supported: supported,
        custom_blocked_reason: None,
        curve_read_error: None,
        current_mode,
        selected_mode: current_mode,
        offset_raw: None,
        offset_pct: None,
        offset_needs_save: false,
        offset_slot: None,
        offset_blocked_reason: None,
        fans,
        warnings: if supported {
            vec![]
        } else {
            vec![
                if rpm_layout {
                    "固件未开放十级 RPM 自定义曲线"
                } else {
                    "曲线布局待校准"
                }
                .into(),
            ]
        },
        blocked_reason: None,
    })
}

fn decode_points(package: &[u8; 256], bitmap: u8) -> Vec<FanPointSet> {
    let mut fans = Vec::new();
    for (index, id) in ["cpu", "gpu1", "gpu2"].into_iter().enumerate() {
        let at = 16 + index * 8;
        fans.push(FanPointSet {
            id: id.into(),
            present: bitmap & (1 << index) != 0,
            t1: package[at] as f64,
            d1_pct: f64::from(oem_duty_percent(package[at + 1])),
            t2: f64::from(package[at + 2]),
            d2_pct: f64::from(oem_duty_percent(package[at + 3])),
            t3: f64::from(package[at + 4]),
            d3_pct: f64::from(oem_duty_percent(package[at + 5])),
            t4: f64::from(package[at + 6]),
            d4_pct: f64::from(oem_duty_percent(package[at + 7])),
            d1_raw: package[at + 1],
            d4_raw: package[at + 7],
        });
    }
    fans
}

fn available_modes(package: &[u8; 256], capabilities: &[u8], custom: bool) -> Vec<u8> {
    let mut modes = vec![super::FAN_MODE_AUTO, super::FAN_MODE_FULL_SPEED];
    if package[14] == 0x01 {
        modes.push(5);
    }
    if custom {
        modes.push(6);
    }
    if supports_noiseless(capabilities) {
        modes.push(super::FAN_MODE_NOISELESS);
    }
    modes
}

pub(crate) fn supports_noiseless(capabilities: &[u8]) -> bool {
    capabilities.len() > 20 && capabilities[..2] == [1, 0] && capabilities[20] & 1 != 0
}

pub fn prepare(
    profile: &FanProfile,
    wanted: [Option<OemCurvePoints>; 3],
) -> Result<[Option<OemFanCurveInput>; 3]> {
    if !profile.custom_supported || profile.curve_kind != CurveKind::TwoPoint {
        bail!("固件曲线能力或布局未确认");
    }
    let mut inputs = [None; 3];
    for (index, set) in profile.fans.iter().enumerate() {
        let Some(points) = wanted[index] else {
            continue;
        };
        if !set.present {
            bail!("{} 风扇不存在", set.id);
        }
        let input = OemFanCurveInput {
            anchors: OemFanAnchors {
                t1: set.t1,
                d1: f64::from(set.d1_raw) * 100.0 / 255.0,
                t4: set.t4,
                d4: f64::from(set.d4_raw) * 100.0 / 255.0,
            },
            points,
        };
        validate_oem_curve(&input).map_err(|e| anyhow!("{}：{e}", set.id))?;
        inputs[index] = Some(input);
    }
    Ok(inputs)
}

pub(super) fn edit_table(
    mut live: OemCurveTable,
    updates: &[Option<OemFanCurveInput>; 3],
) -> OemCurveTable {
    for (row, update) in live.iter_mut().zip(updates) {
        if let Some(update) = update {
            *row = Some(oem_curve_row(update));
        }
    }
    live
}

pub fn page_patches(inputs: &[Option<OemFanCurveInput>; 3]) -> Vec<Patch> {
    let mut patches = Vec::new();
    for (index, input) in inputs.iter().enumerate() {
        let Some(input) = input else { continue };
        let (d, t, s) = oem_page4_offsets(index);
        let row = oem_curve_row(input);
        patches.push(Patch::new(
            d,
            row[4..8]
                .iter()
                .copied()
                .map(oem_duty_percent)
                .collect::<Vec<_>>(),
        ));
        patches.push(Patch::new(t, row[..4].to_vec()));
        let slopes = row[8..]
            .chunks_exact(2)
            .flat_map(|bytes| [bytes[1], bytes[0]])
            .collect::<Vec<_>>();
        patches.push(Patch::new(s, slopes));
    }
    patches
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_two_fan_packet_does_not_hide_all_fans_on_zero_bitmap() {
        let mut packet = [0u8; 256];
        packet[12] = 2;
        packet[14] = 2;
        packet[16..32].copy_from_slice(&[
            51, 58, 60, 82, 80, 84, 100, 255, 55, 71, 60, 74, 80, 94, 99, 255,
        ]);
        let profile = decode(&packet, &[0; 256]).unwrap();
        assert_eq!(profile.fans.iter().filter(|f| f.present).count(), 2);
        assert_eq!(profile.fans[1].t4, 99.0);
        let wanted = OemCurvePoints {
            t2: 61.0,
            d2: 32.0,
            t3: 79.0,
            d3: 33.0,
            ..Default::default()
        };
        let inputs = prepare(&profile, [Some(wanted), None, None]).unwrap();
        assert!(inputs[0].is_some());
        assert!(inputs[1].is_none());
        assert!(inputs[2].is_none());
        assert!(!page_patches(&inputs).iter().any(|p| p.offset >= 52));
    }

    #[test]
    fn page4_slopes_use_little_endian_unlike_ec_table() {
        let input = OemFanCurveInput {
            anchors: OemFanAnchors {
                t1: 40.0,
                d1: 20.0,
                t4: 100.0,
                d4: 100.0,
            },
            points: OemCurvePoints {
                t2: 55.0,
                d2: 40.0,
                t3: 70.0,
                d3: 60.0,
                ..Default::default()
            },
        };
        let patches = page_patches(&[Some(input), None, None]);
        assert_eq!(
            patches.iter().find(|p| p.offset == 28).unwrap().data,
            [54, 0, 54, 0, 54, 0]
        );
    }

    #[test]
    fn only_declared_modes_and_curve_layout_are_exposed() {
        let mut packet = [0; 256];
        packet[12] = 2;
        packet[14] = 2;
        let mut capabilities = [0; 256];
        capabilities[0] = 1;
        capabilities[20] = 0x11;
        let profile = decode(&packet, &capabilities).unwrap();
        assert_eq!(profile.available_modes, [0, 1, 8]);
        assert!(!profile.custom_supported);
        assert!(prepare(&profile, [None; 3]).is_err());
    }
}
