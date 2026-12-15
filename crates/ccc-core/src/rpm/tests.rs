use super::*;

fn curve() -> RpmCurve {
    let temperatures = [35, 40, 45, 50, 60, 65, 70, 80, 90, 100];
    RpmCurve {
        maximum_rpm: 5000,
        points: std::array::from_fn(|index| {
            let rpm = [1000, 1500, 2000, 2250, 2500, 3000, 3500, 4000, 4500, 5000][index];
            RpmPoint {
                temp_c: temperatures[index],
                down_temp_c: if index == 0 { 0 } else { temperatures[index - 1] + 1 },
                rpm,
                down_rpm: rpm,
            }
        }),
    }
}

fn table(maximum: u16) -> Table {
    let mut table = [0x5a; TABLE_SIZE];
    table[10..12].copy_from_slice(&maximum.to_be_bytes());
    table
}

fn raw_oem_table(maximum: u16, rpms: [u16; LEVELS]) -> Table {
    let temperatures = [35, 40, 45, 50, 60, 65, 70, 80, 90, 100];
    let rows: [(u8, u16, u8, u16); LEVELS] = std::array::from_fn(|index| {
        (
            temperatures[index],
            rpms[index],
            if index == 0 {
                0
            } else {
                temperatures[index - 1] + 1
            },
            rpms[index],
        )
    });
    let mut table = [0x5a; TABLE_SIZE];
    table[10..12].copy_from_slice(&maximum.to_be_bytes());
    for (index, &(temp_c, rpm, down_temp_c, down_rpm)) in rows.iter().enumerate() {
        table[32 + index] = temp_c;
        table[22 + index] = down_temp_c;
        table[62 + index * 2..64 + index * 2].copy_from_slice(&rpm.to_be_bytes());
        table[42 + index * 2..44 + index * 2].copy_from_slice(&down_rpm.to_be_bytes());
    }
    table
}

#[test]
fn read_and_write_have_different_first_table_offsets() {
    let mut packet = [0; 256];
    packet[..112].fill(0x31);
    packet[128..240].fill(0x72);
    let pair = Pair::read(40, &packet).unwrap();
    let write = pair.write_packet();
    assert_eq!(write[0], 41);
    assert!(write[1..16].iter().all(|b| *b == 0));
    assert_eq!(&write[16..128], &[0x31; 112]);
    assert_eq!(&write[128..240], &[0x72; 112]);
    let pair = Pair::read(42, &packet).unwrap();
    assert_eq!(pair.write_packet()[0], 43);
    assert_eq!(pair.fan_index(0), 2);
    assert_eq!(pair.fan_index(1), 3);
    assert!(Pair::read(41, &packet).is_err());
}

#[test]
fn encodes_fixed_oem_bytes_and_preserves_thermal_and_ramp_fields() {
    let before = table(5000);
    let encoded = encode_curve(&before, 1, 2, &curve()).unwrap();
    assert_eq!(encoded[0], 0x92);
    assert_eq!(&encoded[1..22], &before[1..22]);
    assert_eq!(&encoded[82..], &before[82..]);
    assert_eq!(&encoded[22..32], &[0, 36, 41, 46, 51, 61, 66, 71, 81, 91]);
    assert_eq!(&encoded[32..42], &[35, 40, 45, 50, 60, 65, 70, 80, 90, 100]);
    assert_eq!(&encoded[42..46], &[0x03, 0xe8, 0x05, 0xdc]);
    assert_eq!(&encoded[62..66], &[0x03, 0xe8, 0x05, 0xdc]);
    assert_eq!(&encoded[80..82], &[0x13, 0x88]);
    assert_eq!(decode_curve(&encoded).unwrap(), curve());
}

#[test]
fn decodes_fractional_targets_stop_and_distinct_thresholds_without_normalizing() {
    let mut raw = raw_oem_table(
        5000,
        [0, 1500, 2000, 2250, 2500, 3000, 3500, 4000, 4500, 5000],
    );
    raw[23] = 31;
    raw[44..46].copy_from_slice(&1091u16.to_be_bytes());
    raw[64..66].copy_from_slice(&1983u16.to_be_bytes());
    raw[66..68].copy_from_slice(&1612u16.to_be_bytes());
    let captured = decode_curve(&raw).unwrap();
    assert_eq!(captured.points[0].rpm, 0);
    assert_eq!(captured.points[1].down_temp_c, 31);
    assert_eq!(captured.points[1].rpm, 1983);
    assert_eq!(captured.points[1].down_rpm, 1091);
    assert_eq!(captured.points[2].rpm, 1612);
    assert!(captured.validate().is_ok());
    assert!(captured.validate_edit().is_err());
    assert!(encode_curve(&raw, 0, 0, &captured).is_err());
}

#[test]
fn rejects_bad_targets_before_any_encoding() {
    for (index, rpm) in [(0, 0), (0, 999), (4, 1200), (9, 4750)] {
        let mut target = curve();
        target.points[index].rpm = rpm;
        target.points[index].down_rpm = rpm;
        assert!(target.validate().is_ok());
        assert!(target.validate_edit().is_err());
        assert!(encode_curve(&table(5000), 0, 0, &target).is_err());
    }
    let mut target = curve();
    target.points[9].temp_c = 95;
    assert!(target.validate_edit().is_ok());
    target.points[1].temp_c = target.points[0].temp_c;
    assert!(target.validate().is_err());
    assert!(encode_curve(&table(6000), 0, 0, &curve()).is_err());
    assert!(encode_curve(&table(0), 0, 0, &curve()).is_err());
    assert!(encode_curve(&table(5000), 4, 0, &curve()).is_err());
    assert!(encode_curve(&table(5000), 0, 4, &curve()).is_err());
}

#[test]
fn reads_existing_zero_percent_without_fabricating_the_new_twenty_percent_floor() {
    let mut raw = raw_oem_table(
        5000,
        [0, 1500, 2000, 2250, 2500, 3000, 3500, 4000, 4500, 5000],
    );
    assert_eq!(decode_curve(&raw).unwrap().points[0].rpm, 0);
    raw[62..64].copy_from_slice(&6000u16.to_be_bytes());
    assert!(decode_curve(&raw).is_err());
}
