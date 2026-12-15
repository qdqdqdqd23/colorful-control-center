use super::{hal, wire};
use crate::fanctl::{self, FAN_MODE_AUTO, FAN_MODE_NOISELESS, OffsetSource};
use fanctl::set_manual_offset as adjust;

fn source(mode: u8, slot: Option<usize>, offset_pct: u8) -> OffsetSource {
    OffsetSource {
        mode,
        slot,
        offset_pct,
    }
}

fn performance_quiet() {
    wire(|w| {
        w.pages[7][20] = 1;
        w.pages[7][21] = 1;
        w.pages[1][1] = 2;
        w.pages[4][5] = FAN_MODE_NOISELESS;
        w.pages[4][7] = 20;
        w.pages[4][72] = FAN_MODE_NOISELESS;
        w.pages[4][76] = 20;
        w.fan_mode_bits = 0x40;
        w.offset_raw = 51;
    });
}

#[test]
fn fan_offset_capability_respects_both_layout_and_wmi96() {
    let hal = hal();
    for (layout, flags, expected) in [(0, 0, true), (0, 4, false), (0x10, 0, false)] {
        wire(|w| {
            w.pages[7][11] = flags;
            w.pages[7][20] = layout;
        });
        let profile = crate::fanctl::read_firmware_profile(&hal).unwrap();
        assert_eq!(profile.offset_blocked_reason.is_none(), expected);
    }
    wire(|w| {
        w.pages[7][10] = 0;
        w.pages[7][11] = 0;
        w.pages[7][20] = 0;
    });
    assert!(
        crate::fanctl::read_firmware_profile(&hal)
            .unwrap()
            .offset_blocked_reason
            .unwrap()
            .contains("能力未知")
    );
    wire(|w| assert!(w.writes.is_empty()));
}

#[test]
fn noiseless_fan_offset_only_updates_the_offset_and_its_slot() {
    let hal = hal();
    let mut expected = wire(|w| {
        w.pages[7][20] = 1;
        w.pages[7][21] = 1;
        w.pages[1][1] = 3;
        w.pages[4][5] = FAN_MODE_NOISELESS;
        w.fan_mode_bits = 0x40;
        w.pages[4][7] = 20;
        w.pages[4][9] = 1;
        w.pages[4][73] = FAN_MODE_NOISELESS;
        w.pages[4][77] = 20;
        w.offset_raw = 51;
        w.pages[4]
    });
    expected[7] = 50;
    expected[77] = 50;

    let _gate = hal.begin_write().unwrap();
    adjust(&hal, source(FAN_MODE_NOISELESS, Some(3), 20), 50).unwrap();
    let profile = fanctl::read_profile(&hal).unwrap();
    assert_eq!(
        (profile.current_mode, profile.offset_pct),
        (FAN_MODE_NOISELESS, Some(50))
    );
    wire(|w| {
        assert_eq!(w.writes, [(121, vec![128, 0, 0, 14])]);
        assert_eq!(w.pages[4], expected);
    });
}

#[test]
fn manual_offset_rechecks_mode_and_capability_before_any_write() {
    let hal = hal();
    let _gate = hal.begin_write().unwrap();
    let expected = wire(|w| {
        w.pages[7][20] = 1;
        w.pages[4][5] = FAN_MODE_NOISELESS;
        w.fan_mode_bits = 0x40;
        w.pages[4]
    });
    assert!(
        adjust(&hal, source(FAN_MODE_AUTO, None, 0), 50)
            .unwrap_err()
            .to_string()
            .contains("档位已变化")
    );
    wire(|w| w.fan_mode_bits = 0x10);
    assert!(
        adjust(&hal, source(FAN_MODE_AUTO, None, 0), 50)
            .unwrap_err()
            .to_string()
            .contains("仅自动或寂静")
    );
    wire(|w| {
        w.fan_mode_bits = 0x40;
        w.pages[7][11] = 4;
    });
    assert!(
        adjust(&hal, source(FAN_MODE_NOISELESS, None, 0), 50)
            .unwrap_err()
            .to_string()
            .contains("机型不支持")
    );
    wire(|w| {
        assert!(w.writes.is_empty());
        assert_eq!(w.pages[4], expected);
    });
}

#[test]
fn entertainment_quiet_uses_the_ec_mode_and_rejects_stale_auto() {
    let hal = hal();
    let _gate = hal.begin_write().unwrap();
    wire(|w| {
        w.pages[7][20] = 1;
        w.pages[1][1] = 3;
        w.pages[4][7] = 20;
        w.offset_raw = 51;
    });
    let auto = fanctl::read_profile(&hal).unwrap();
    assert_eq!((auto.current_mode, auto.offset_slot), (FAN_MODE_AUTO, None));

    wire(|w| w.pages[4][9] = 1);
    assert_eq!(
        fanctl::read_profile(&hal).unwrap().current_mode,
        FAN_MODE_AUTO
    );
    wire(|w| w.fan_mode_bits = 0x40);
    let quiet = fanctl::read_profile(&hal).unwrap();
    assert_eq!(quiet.current_mode, FAN_MODE_NOISELESS);
    assert!(quiet.offset_blocked_reason.is_none());
    assert_eq!(
        fanctl::checkpoint(&hal, false).unwrap().mode(),
        FAN_MODE_NOISELESS
    );
    let stale = source(auto.current_mode, auto.offset_slot, 20);
    let error = adjust(&hal, stale, 50).unwrap_err();
    assert!(error.to_string().contains("档位已变化"));
    wire(|w| assert!(w.writes.is_empty()));

    adjust(&hal, source(FAN_MODE_NOISELESS, None, 20), 50).unwrap();
    wire(|w| {
        assert_eq!(w.writes, [(121, vec![128, 0, 0, 14])]);
        assert_eq!((w.pages[4][5], w.pages[4][7], w.pages[4][9]), (0, 50, 1));
    });
    assert_eq!(
        fanctl::read_profile(&hal).unwrap().current_mode,
        FAN_MODE_NOISELESS
    );
}

#[test]
fn stale_offset_slot_is_rejected_even_when_mode_and_offset_match() {
    let hal = hal();
    let _gate = hal.begin_write().unwrap();
    wire(|w| {
        w.pages[7][21] = 1;
        w.pages[1][1] = 2;
        w.pages[4][7] = 20;
        w.pages[4][76..78].copy_from_slice(&[20, 20]);
        w.offset_raw = 51;
    });
    let performance = fanctl::read_profile(&hal).unwrap();
    assert_eq!(performance.offset_slot, Some(2));
    wire(|w| w.pages[1][1] = 3);
    let entertainment = fanctl::read_profile(&hal).unwrap();
    assert_eq!(entertainment.offset_slot, Some(3));
    assert_eq!(performance.current_mode, entertainment.current_mode);
    assert_eq!(performance.offset_pct, entertainment.offset_pct);
    let error = adjust(&hal, source(FAN_MODE_AUTO, Some(2), 20), 50).unwrap_err();
    assert!(error.to_string().contains("记忆槽已变化"));
    wire(|w| {
        assert!(w.writes.is_empty());
        assert_eq!(w.pages[4][7], 20);
        assert_eq!(&w.pages[4][76..78], &[20, 20]);
    });
    adjust(&hal, source(FAN_MODE_AUTO, Some(3), 20), 50).unwrap();
    wire(|w| assert_eq!(&w.pages[4][76..78], &[20, 50]));
}

#[test]
fn partial_slot_save_failure_reissues_the_previous_offset() {
    let hal = hal();
    let _gate = hal.begin_write().unwrap();
    wire(|w| {
        w.pages[7][20] = 1;
        w.pages[7][21] = 1;
        w.pages[1][1] = 2;
        w.pages[4][5] = FAN_MODE_NOISELESS;
        w.fan_mode_bits = 0x40;
        w.offset_raw = 77;
        w.pages[4][7] = 20;
        w.pages[4][76] = 20;
    });
    adjust(&hal, source(FAN_MODE_NOISELESS, Some(2), 30), 40).unwrap();
    wire(|w| {
        w.writes.clear();
        w.offset_save_failure = Some(76);
    });
    let error = adjust(&hal, source(FAN_MODE_NOISELESS, Some(2), 40), 50).unwrap_err();
    assert!(error.to_string().contains("已恢复"));
    wire(|w| {
        assert_eq!((w.pages[4][5], w.pages[4][7], w.pages[4][76]), (8, 40, 40));
        assert_eq!(
            w.writes,
            [(121, vec![128, 0, 0, 14]), (121, vec![102, 0, 0, 14])]
        );
    });
}

#[test]
fn offset_compensation_failure_is_reported_alongside_the_save_error() {
    let hal = hal();
    let _gate = hal.begin_write().unwrap();
    wire(|w| {
        w.pages[4][7] = 20;
        w.offset_raw = 77;
        w.offset_save_failure = Some(7);
        w.offset_command_failure = Some(77);
    });
    let error = adjust(&hal, source(FAN_MODE_AUTO, None, 30), 50).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("offset=7"), "{message}");
    assert!(
        message.contains("即时偏移") && message.contains("恢复失败"),
        "{message}"
    );
    wire(|w| assert_eq!(w.pages[4][7], 20));
}

#[test]
fn entertainment_turbo_restores_auto_without_erasing_quiet_preference() {
    use std::sync::atomic::Ordering;

    let hal = hal();
    let _gate = hal.begin_write().unwrap();
    wire(|w| {
        w.pages[7][10] |= 4;
        w.pages[7][20] = 1;
        w.pages[1][1] = 3;
        w.pages[4][7..10].copy_from_slice(&[20, 1, 1]);
        w.offset_raw = 51;
    });
    hal.with_dchu(|d| {
        d.test_entertainment_options.store(true, Ordering::Relaxed);
        d.acknowledged_mode.store(0x43, Ordering::Relaxed);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        fanctl::read_profile(&hal).unwrap().current_mode,
        FAN_MODE_AUTO
    );
    let before = fanctl::checkpoint(&hal, false).unwrap();
    assert_eq!(before.mode(), FAN_MODE_AUTO);
    adjust(&hal, source(FAN_MODE_AUTO, None, 20), 50).unwrap();
    wire(|w| w.writes.clear());
    fanctl::restore_checkpoint(&hal, &before).unwrap();
    wire(|w| {
        assert_eq!(w.writes, [(121, vec![51, 0, 0, 14])]);
        assert_eq!(&w.pages[4][7..10], &[20, 1, 1]);
    });
}

#[test]
fn offset_source_requires_a_slot_and_the_observed_offset() {
    let shared =
        serde_json::from_str::<OffsetSource>(r#"{"mode":0,"slot":null,"offsetPct":20}"#).unwrap();
    assert_eq!(
        (shared.mode, shared.slot, shared.offset_pct),
        (FAN_MODE_AUTO, None, 20)
    );
    for obsolete in [
        r#"{"mode":0,"offsetPct":20}"#,
        r#"{"mode":0,"slot":null}"#,
        r#"{"expectedMode":0,"slot":null,"offsetPct":20}"#,
    ] {
        assert!(serde_json::from_str::<OffsetSource>(obsolete).is_err());
    }
}

#[test]
fn quiet_offset_rejects_a_stale_value_before_touching_firmware() {
    let hal = hal();
    performance_quiet();
    let _gate = hal.begin_write().unwrap();
    let error = adjust(&hal, source(FAN_MODE_NOISELESS, Some(2), 10), 50).unwrap_err();
    assert!(error.to_string().contains("偏移已变化"));
    wire(|w| assert!(w.writes.is_empty()));
}

#[test]
fn both_adjustable_modes_commit_increases_and_decreases_without_tach_or_mode_commands() {
    use ccc_core::fan::{oem_duty_byte, oem_fan_mode_bits};

    for mode in [FAN_MODE_AUTO, FAN_MODE_NOISELESS] {
        let bits = oem_fan_mode_bits(mode).unwrap();
        for (from, saved, to) in [(0u8, 0, 30u8), (20, 20, 40), (37, 25, 61), (99, 99, 100), (100, 90, 0)] {
            let hal = hal();
            performance_quiet();
            let raw = oem_duty_byte(f64::from(from));
            let target = oem_duty_byte(f64::from(to));
            wire(|w| {
                w.fan_mode_bits = bits;
                w.pages[4][5] = mode;
                w.pages[4][72] = mode;
                w.offset_raw = raw;
                w.pages[4][7] = saved;
                w.pages[4][76] = saved;
            });
            let _gate = hal.begin_write().unwrap();
            adjust(&hal, source(mode, Some(2), from), u32::from(to)).unwrap();
            wire(|w| {
                assert_eq!((w.fan_mode_bits, w.offset_raw), (bits, target));
                assert_eq!((w.pages[4][7], w.pages[4][76]), (to, to));
                assert_eq!(w.sensor_reads, 0);
                assert_eq!(w.writes, [(121, vec![target, 0, 0, 14])]);
            });
        }
    }
}

#[test]
fn same_percentage_repairs_only_saved_values_and_preserves_exact_ec_byte() {
    let hal = hal();
    performance_quiet();
    wire(|w| {
        w.offset_raw = 77;
        w.pages[4][7] = 60;
        w.pages[4][76] = 60;
    });
    let _gate = hal.begin_write().unwrap();
    assert!(fanctl::read_profile(&hal).unwrap().offset_needs_save);
    adjust(&hal, source(FAN_MODE_NOISELESS, Some(2), 30), 30).unwrap();
    assert!(!fanctl::read_profile(&hal).unwrap().offset_needs_save);
    wire(|w| {
        assert_eq!((w.offset_raw, w.pages[4][7], w.pages[4][76]), (77, 30, 30));
        assert!(w.writes.is_empty());
    });
}
