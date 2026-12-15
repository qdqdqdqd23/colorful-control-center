//! 原厂固件风扇曲线的编解码与校验。

/// OEM cmd12 保存的是测速周期计数；与原厂界面的计算顺序及取整一致。
pub fn oem_tachometer_rpm(counter: u16) -> f64 {
    if counter == 0 {
        return 0.0;
    }
    (60.0 / (5.565217391304348E-05 * f64::from(counter)) * 2.0).round_ties_even()
}

pub const MIN_DUTY_PCT: f64 = 20.0;

/// 未指定的端点沿用设备即时曲线。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OemCurvePoints {
    pub t1: Option<f64>,
    pub d1: Option<f64>,
    pub t2: f64,
    pub d2: f64,
    pub t3: f64,
    pub d3: f64,
    pub t4: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct OemFanAnchors {
    pub t1: f64,
    pub d1: f64,
    pub t4: f64,
    pub d4: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct OemFanCurveInput {
    pub anchors: OemFanAnchors,
    pub points: OemCurvePoints,
}

pub type OemCurveRow = [u8; 14];
pub type OemCurveTable = [Option<OemCurveRow>; 3];

impl OemFanCurveInput {
    fn positions(&self) -> ([f64; 4], [f64; 4]) {
        let anchors = self.anchors;
        let p = self.points;
        (
            [
                p.t1.unwrap_or(anchors.t1),
                p.t2,
                p.t3,
                p.t4.unwrap_or(anchors.t4),
            ],
            [p.d1.unwrap_or(anchors.d1), p.d2, p.d3, anchors.d4],
        )
    }
}

/// OEM 的 Math.Round 使用中点取偶数；保留其除法/乘法顺序，避免浮点误差。
pub fn oem_duty_byte(pct: f64) -> u8 {
    (pct / 100.0 * 255.0).round_ties_even() as u8
}

pub fn oem_duty_percent(raw: u8) -> u8 {
    (f64::from(raw) / 255.0 * 100.0).round_ties_even() as u8
}

const OEM_FAN_MODES: [(u8, u8); 7] = [
    (0, 0x02),
    (1, 0x10),
    (2, 0x08),
    (5, 0x01),
    (6, 0x04),
    (7, 0x20),
    (8, 0x40),
];

pub fn decode_oem_fan_mode(bits: u8) -> Result<u8, String> {
    OEM_FAN_MODES
        .into_iter()
        .find_map(|(mode, reported)| (bits == reported).then_some(mode))
        .ok_or_else(|| format!("未知 EC 风扇档位位图 {bits:#04x}"))
}

pub fn oem_fan_mode_bits(mode: u8) -> Option<u8> {
    OEM_FAN_MODES
        .into_iter()
        .find_map(|(known, bits)| (mode == known).then_some(bits))
}

pub fn validate_oem_curve(input: &OemFanCurveInput) -> Result<(), String> {
    let (temps, duties) = input.positions();
    if temps.iter().chain(&duties).any(|v| !v.is_finite()) {
        return Err("曲线包含无效数值".into());
    }
    if temps.iter().any(|temp| temp.fract() != 0.0)
        || duties[1..3].iter().any(|duty| duty.fract() != 0.0)
        || input.points.d1.is_some_and(|duty| duty.fract() != 0.0)
    {
        return Err("目标温度和风扇强度必须是整数".into());
    }
    if temps[0] < 0.0 || temps[3] > 100.0 || duties[0] < 0.0 || duties[3] > 100.0 {
        return Err("温度和风扇强度须在 0–100 范围内".into());
    }
    if duties[1] < MIN_DUTY_PCT || input.points.d1.is_some_and(|d1| d1 < MIN_DUTY_PCT) {
        return Err("调整后的风扇强度最低为 20%".into());
    }
    if temps.windows(2).any(|pair| pair[0] >= pair[1])
        || duties
            .windows(2)
            .any(|pair| pair[0] >= pair[1] || oem_duty_byte(pair[0]) >= oem_duty_byte(pair[1]))
    {
        return Err("温度和风扇强度在固件整数精度下须逐点递增".into());
    }
    Ok(())
}

/// 固件表依次存放四个温度、四个强度和三个大端斜率。
pub fn oem_curve_row(input: &OemFanCurveInput) -> OemCurveRow {
    let (temps, duties) = input.positions();
    let strengths = duties.map(oem_duty_byte);
    let mut row = [0; 14];
    row[..4].copy_from_slice(&temps.map(|temp| temp as u8));
    row[4..8].copy_from_slice(&strengths);
    for segment in 0..3 {
        let slope = ((f64::from(strengths[segment + 1]) - f64::from(strengths[segment])) * 16.0
            / (temps[segment + 1] - temps[segment]))
            .round_ties_even() as u16;
        let start = 8 + segment * 2;
        row[start..start + 2].copy_from_slice(&slope.to_be_bytes());
    }
    row
}

/// 组装 page4 持久化扇区中某风扇（CPU/GPU1/GPU2）的可调点字段。
/// 返回 (duty 区间起点, temp 区间起点, slope 区间起点)，占位与 OEM SetFanInfo 一致：
/// CPU [16..33]、GPU1 [34..51]、GPU2 [52..69]。
pub fn oem_page4_offsets(fan_index: usize) -> (usize, usize, usize) {
    let base = 16 + fan_index * 18;
    (base, base + 6, base + 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oem_input(t1: f64, d1: f64, t2: f64, d2: f64, t3: f64, d3: f64) -> OemFanCurveInput {
        OemFanCurveInput {
            anchors: OemFanAnchors {
                t1,
                d1,
                t4: 100.0,
                d4: 100.0,
            },
            points: OemCurvePoints {
                t2,
                d2,
                t3,
                d3,
                ..Default::default()
            },
        }
    }

    #[test]
    fn validate_rejects_non_increasing() {
        let ok = oem_input(40.0, 20.0, 55.0, 40.0, 70.0, 60.0);
        assert!(validate_oem_curve(&ok).is_ok());
        // T2 ≤ T1 拒绝
        assert!(validate_oem_curve(&oem_input(40.0, 20.0, 40.0, 40.0, 70.0, 60.0)).is_err());
        // D3 ≥ 100 拒绝（D4 固定 100，需严格递增）
        assert!(validate_oem_curve(&oem_input(40.0, 20.0, 55.0, 40.0, 70.0, 100.0)).is_err());
    }

    #[test]
    fn rejects_fractional_edits_but_preserves_unedited_firmware_strength() {
        let mut input = oem_input(40.0, 58.0 * 100.0 / 255.0, 55.0, 40.0, 70.0, 60.0);
        assert!(validate_oem_curve(&input).is_ok());
        assert_eq!(oem_curve_row(&input)[4], 58);
        input.points.d1 = Some(22.7);
        assert!(validate_oem_curve(&input).is_err());
        input.points.d1 = None;
        input.points.t2 = 55.1;
        assert!(validate_oem_curve(&input).is_err());
        input.points.t2 = 55.0;
        input.points.d3 = 60.1;
        assert!(validate_oem_curve(&input).is_err());
    }

    #[test]
    fn complete_row_uses_adjusted_endpoints_with_firmware_slope_byte_order() {
        let mut input = oem_input(55.0, 28.0, 60.0, 35.0, 80.0, 45.0);
        input.anchors.t4 = 99.0;
        input.points.t1 = Some(54.0);
        input.points.d1 = Some(29.0);
        input.points.t4 = Some(98.0);
        assert!(validate_oem_curve(&input).is_ok());
        assert_eq!(
            &oem_curve_row(&input),
            &[54, 60, 80, 98, 74, 89, 115, 255, 0, 40, 0, 21, 0, 124]
        );
        input.points.t4 = Some(80.0);
        assert!(validate_oem_curve(&input).is_err());
    }

    #[test]
    fn page4_offsets_layout() {
        let (d, t, s) = oem_page4_offsets(0);
        assert_eq!((d, t, s), (16, 22, 28));
        let (d, t, s) = oem_page4_offsets(1);
        assert_eq!((d, t, s), (34, 40, 46));
        let (d, t, s) = oem_page4_offsets(2);
        assert_eq!((d, t, s), (52, 58, 64));
    }

    #[test]
    fn duty_midpoints_match_dotnet_rounding() {
        assert_eq!(oem_duty_byte(30.0), 76);
        assert_eq!(oem_duty_byte(50.0), 128);
        assert_eq!(oem_duty_byte(70.0), 178);
    }
    #[test]
    fn tachometer_matches_oem_display_instead_of_raw_counter() {
        assert_eq!(oem_tachometer_rpm(0), 0.0);
        assert_eq!(oem_tachometer_rpm(474), 4549.0);
        assert_eq!(oem_tachometer_rpm(473), 4559.0);
        assert_eq!(oem_tachometer_rpm(480), 4492.0);
    }
}
