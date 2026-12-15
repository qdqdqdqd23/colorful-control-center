use super::*;
use std::cell::{Cell, RefCell};

fn curve(maximum_rpm: u16) -> RpmCurve {
    RpmCurve {
        maximum_rpm,
        points: std::array::from_fn(|index| {
            let rpm = if index == 9 { maximum_rpm } else { 1500 + index as u16 * 350 };
            rpm::RpmPoint {
                temp_c: 35 + index as u8 * 6,
                down_temp_c: if index == 0 { 0 } else { 30 + index as u8 * 6 },
                rpm,
                down_rpm: rpm,
            }
        }),
    }
}

struct Memory {
    pages: RefCell<[[u8; 256]; 8]>,
    info: [u8; 256],
    mode: Cell<Option<u8>>,
    pairs: RefCell<Vec<Pair>>,
    on_mode_command: RefCell<Option<Vec<Pair>>>,
    writes: RefCell<Vec<u8>>,
    modes: RefCell<Vec<u8>>,
    corrupt_once: Cell<bool>,
    fail_once: Cell<Option<u8>>,
    fail_after: Cell<usize>,
    fail_save: Cell<bool>,
}

impl Memory {
    fn new() -> Self {
        let mut pages = [[0; 256]; 8];
        pages[7][0] = 1;
        pages[7][20] = 0x10;
        pages[1][1] = 2;
        let mut info = [0; 256];
        info[12] = 4;
        info[14] = 2;
        info[50] = 15;
        let pairs = [40, 42]
            .into_iter()
            .map(|query| Pair {
                query,
                tables: std::array::from_fn(|slot| {
                    let mut raw = [0x32; 112];
                    let maximum = 5000u16 + (query as u16 - 40) * 500 + slot as u16 * 1000;
                    raw[10..12].copy_from_slice(&maximum.to_be_bytes());
                    rpm::encode_curve(&raw, usize::from(query - 40) + slot, 0, &curve(maximum)).unwrap()
                }),
            })
            .collect();
        Self {
            pages: RefCell::new(pages),
            info,
            mode: Cell::new(None),
            pairs: RefCell::new(pairs),
            on_mode_command: RefCell::new(None),
            writes: RefCell::new(vec![]),
            modes: RefCell::new(vec![]),
            corrupt_once: Cell::new(false),
            fail_once: Cell::new(None),
            fail_after: Cell::new(usize::MAX),
            fail_save: Cell::new(false),
        }
    }
}

impl SettingsAccess for Memory {
    fn read(&self, page: u8, offset: usize, length: usize) -> Result<Vec<u8>, String> {
        Ok(self.pages.borrow()[page as usize][offset..offset + length].to_vec())
    }
    fn write(&self, page: u8, offset: usize, data: &[u8]) -> Result<(), String> {
        if self.fail_save.replace(false) {
            return Err("模拟保存失败".into());
        }
        self.pages.borrow_mut()[page as usize][offset..offset + data.len()].copy_from_slice(data);
        Ok(())
    }
}

impl RpmIo for Memory {
    fn fan_info(&self) -> Result<[u8; 256]> {
        let mut info = self.info;
        if let Some(mode) = self.mode.get() {
            info[14] = ccc_core::fan::oem_fan_mode_bits(mode).unwrap();
        }
        Ok(info)
    }
    fn set_mode(&self, mode: u8) -> Result<()> {
        self.modes.borrow_mut().push(mode);
        self.mode.set(Some(mode));
        if let Some(pairs) = self.on_mode_command.borrow_mut().take() {
            *self.pairs.borrow_mut() = pairs;
        }
        Ok(())
    }
    fn restore_mode(&self, mode: u8) -> Result<()> {
        self.set_mode(mode)
    }
    fn exchange(&self, packet: &[u8; 256]) -> Result<[u8; 256]> {
        let write = [41, 43].contains(&packet[0]);
        let query = if write { packet[0] - 1 } else { packet[0] };
        let mut pairs = self.pairs.borrow_mut();
        let pair = pairs
            .iter_mut()
            .find(|pair| pair.query == query)
            .ok_or_else(|| anyhow!("未知表"))?;
        if write {
            self.writes.borrow_mut().push(packet[0]);
            if self.writes.borrow().len() > self.fail_after.get() {
                bail!("模拟恢复传输失败");
            }
            pair.tables[0].copy_from_slice(&packet[16..128]);
            pair.tables[1].copy_from_slice(&packet[128..240]);
            if self.corrupt_once.replace(false) {
                pair.tables[0][70] ^= 1;
            }
            if self.fail_once.get() == Some(packet[0]) {
                self.fail_once.set(None);
                bail!("模拟部分写入后失败");
            }
        }
        let mut response = [0; 256];
        response[..112].copy_from_slice(&pair.tables[0]);
        response[128..240].copy_from_slice(&pair.tables[1]);
        Ok(response)
    }
}

#[test]
fn capabilities_and_bad_tables_are_rejected_without_writes() {
    let io = Memory::new();
    io.pages.borrow_mut()[7][20] = 0;
    assert!(capture(&io).is_err());
    assert!(io.writes.borrow().is_empty());
    io.pages.borrow_mut()[7][20] = 0x10;
    io.pairs.borrow_mut()[0].tables[0][10..12].fill(0);
    assert!(capture(&io).is_err());
    assert!(io.writes.borrow().is_empty());
}

#[test]
fn rejects_missing_fan_and_invalid_curve_before_entering_custom_mode() {
    let mut io = Memory::new();
    io.info[50] = 3;
    io.info[12] = 2;
    let before = capture(&io).unwrap();
    for (id, target) in [("sys", curve(7000)), ("unknown", curve(5000)), ("cpu", curve(6000))] {
        assert!(transaction::apply(&io, &before, &BTreeMap::from([(id.into(), target)]), true).is_err());
    }
    assert!(io.modes.borrow().is_empty());
    assert!(io.writes.borrow().is_empty());
}

#[test]
fn factory_values_are_readable_but_cannot_bypass_the_write_gate() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let mut stopped = curve(5000);
    stopped.points[0].rpm = 0;
    stopped.points[0].down_rpm = 0;
    let mut cooling = curve(5000);
    cooling.points[2].down_temp_c -= 1;
    let mut lower = curve(5000);
    lower.points[2].down_rpm -= 1;
    for target in [stopped, cooling, lower] {
        assert!(target.validate().is_ok());
        let wanted = BTreeMap::from([("cpu".into(), target)]);
        assert!(prepare(&before, &wanted).is_err());
        assert!(transaction::apply(&io, &before, &wanted, true).is_err());
    }
    assert!(io.modes.borrow().is_empty());
    assert!(io.writes.borrow().is_empty());
    assert_eq!(*io.pairs.borrow(), before.pairs);
}

#[test]
fn changes_only_the_requested_fan_and_preserves_other_pair() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let wanted = BTreeMap::from([("cpu".into(), curve(5000))]);
    assert_eq!(prepare(&before, &wanted).unwrap().len(), 1);
    transaction::apply(&io, &before, &wanted, true).unwrap();
    assert_eq!(*io.writes.borrow(), [41]);
    assert_eq!(*io.modes.borrow(), [6]);
    assert_eq!(io.pairs.borrow()[0].tables[1], before.pairs[0].tables[1]);
    assert_eq!(io.pairs.borrow()[1], before.pairs[1]);
    assert_eq!(io.pages.borrow()[4][5], 6);
    assert_eq!(io.pairs.borrow()[0].tables[0][0], 0x82);
}

#[test]
fn silent_rejection_restores_exact_raw_bytes_and_mode() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let wanted = BTreeMap::from([("cpu".into(), curve(5000))]);
    io.corrupt_once.set(true);
    let error = transaction::apply(&io, &before, &wanted, true)
        .unwrap_err()
        .to_string();
    assert!(error.contains("回读不一致") && error.contains("已恢复"));
    assert_eq!(*io.pairs.borrow(), before.pairs);
    assert_eq!(*io.modes.borrow(), [6, 0]);
    assert_eq!(io.pages.borrow()[4][5], 0);
}

#[test]
fn second_pair_partial_failure_restores_both_pairs() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let wanted = BTreeMap::from([("cpu".into(), curve(5000)), ("sys".into(), curve(7000))]);
    io.fail_once.set(Some(43));
    assert!(transaction::apply(&io, &before, &wanted, true).is_err());
    assert_eq!(*io.pairs.borrow(), before.pairs);
    assert_eq!(*io.writes.borrow(), [41, 43, 41, 43]);
}

#[test]
fn settings_failure_restores_written_pair_and_reports_recovery_failure() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let wanted = BTreeMap::from([("cpu".into(), curve(5000))]);
    io.fail_save.set(true);
    assert!(
        transaction::apply(&io, &before, &wanted, true)
            .unwrap_err()
            .to_string()
            .contains("已恢复")
    );
    assert_eq!(*io.pairs.borrow(), before.pairs);
    io.corrupt_once.set(true);
    io.fail_after.set(io.writes.borrow().len() + 1);
    let error = transaction::apply(&io, &before, &wanted, true)
        .unwrap_err()
        .to_string();
    assert!(error.contains("恢复失败") && error.contains("模拟恢复传输失败"));
}

#[test]
fn curve_edit_requires_custom_mode_and_never_writes_mode_or_saved_slot() {
    let mut io = Memory::new();
    let before = capture(&io).unwrap();
    let wanted = BTreeMap::from([("cpu".into(), curve(5000))]);
    assert!(transaction::apply(&io, &before, &wanted, false).is_err());
    assert!(io.writes.borrow().is_empty());
    io.info[14] = ccc_core::fan::oem_fan_mode_bits(FAN_MODE_CUSTOM).unwrap();
    let before = capture(&io).unwrap();
    io.corrupt_once.set(true);
    assert!(transaction::apply(&io, &before, &wanted, false).is_err());
    assert_eq!(*io.pairs.borrow(), before.pairs);
    transaction::apply(&io, &before, &wanted, false).unwrap();
    assert_eq!(*io.writes.borrow(), [41, 41, 41]);
    assert!(io.modes.borrow().is_empty());
    assert_eq!(io.pages.borrow()[4][5], 0);
}

#[test]
fn entering_custom_merges_edited_points_into_the_post_command_tables() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let mut loaded = before.pairs.clone();
    loaded[0].tables[0][18] = 0x79;
    loaded[0].tables[1][82] = 0x63;
    loaded[1].tables[0][18] = 0x58;
    *io.on_mode_command.borrow_mut() = Some(loaded.clone());
    let wanted = BTreeMap::from([("cpu".into(), curve(5000))]);
    transaction::apply(&io, &before, &wanted, true).unwrap();
    let after = io.pairs.borrow();
    assert_eq!(after[0].tables[0][18], 0x79);
    assert_eq!(after[0].tables[1], loaded[0].tables[1]);
    assert_eq!(after[1], loaded[1]);
}

#[test]
fn maximum_change_after_switch_aborts_and_recovers_original_pair_and_slot() {
    let io = Memory::new();
    let before = capture(&io).unwrap();
    let wanted = BTreeMap::from([("cpu".into(), curve(5000))]);
    let mut loaded = before.pairs.clone();
    loaded[0].tables[0][10..12].copy_from_slice(&6000u16.to_be_bytes());
    loaded[0].tables[1][82] = 0x63;
    *io.on_mode_command.borrow_mut() = Some(loaded);
    let error = transaction::apply(&io, &before, &wanted, true).unwrap_err();
    assert!(error.to_string().contains("最大转速"));
    assert!(error.to_string().contains("已恢复"));
    assert_eq!(*io.pairs.borrow(), before.pairs);
    assert_eq!(io.mode.get(), Some(before.mode));
    assert_eq!((io.pages.borrow()[4][5], io.pages.borrow()[4][72]), (0, 0));
}
