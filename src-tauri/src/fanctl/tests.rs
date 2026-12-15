use super::ensure_manual_allowed;
use crate::hal::{Hal, oem_dchu::Dchu};
use std::cell::RefCell;

const LIVE_CURVE: [u8; 14] = [50, 60, 80, 100, 58, 82, 85, 255, 38, 0, 2, 0, 136, 0];
struct Wire {
    pages: [[u8; 256]; 8],
    running: u8,
    cycle_reply_tag: u8,
    wmi96: Option<i32>,
    packets: Vec<Vec<u8>>,
    writes: Vec<(i32, Vec<u8>)>,
    settings_writes: usize,
    fan_mode_bits: u8,
    offset_raw: u8,
    sensor_reads: usize,
    offset_save_failure: Option<i32>,
    offset_command_failure: Option<u8>,
}
impl Default for Wire {
    fn default() -> Self {
        let mut pages = [[0; 256]; 8];
        pages[7][0] = 1;
        pages[7][10] = 128;
        Self {
            pages,
            running: 0,
            cycle_reply_tag: 0xB8,
            wmi96: None,
            packets: vec![],
            writes: vec![],
            settings_writes: 0,
            fan_mode_bits: 0x02,
            offset_raw: 0,
            sensor_reads: 0,
            offset_save_failure: None,
            offset_command_failure: None,
        }
    }
}
thread_local! { static WIRE: RefCell<Wire> = RefCell::new(Wire::default()); }
fn wire<T>(f: impl FnOnce(&mut Wire) -> T) -> T {
    WIRE.with(|state| f(&mut state.borrow_mut()))
}
unsafe extern "system" fn buffer(command: i32, output: *mut u8) -> i32 {
    unsafe {
        std::ptr::write_bytes(output, 0, 257);
    }
    if command == 12 {
        wire(|state| state.sensor_reads += 1);
        return 0;
    }
    if command == 13 {
        unsafe {
            *output.add(12) = 2;
            *output.add(14) = wire(|w| w.fan_mode_bits);
            *output.add(50) = 3;
            for base in [16, 24] {
                let points = [50, 58, 60, 82, 80, 85, 100, 255];
                std::ptr::copy_nonoverlapping(points.as_ptr(), output.add(base), 8);
            }
        }
    }
    command
}
unsafe extern "system" fn settings(page: i32, offset: i32, length: i32, output: *mut u8) -> i32 {
    wire(|w| unsafe {
        std::ptr::copy_nonoverlapping(
            w.pages[page as usize][offset as usize..].as_ptr(),
            output,
            length as usize,
        );
        4096
    })
}
unsafe extern "system" fn send(command: i32, input: *const u8, length: i32) -> i32 {
    let payload = unsafe { std::slice::from_raw_parts(input, length as usize) };
    wire(|w| {
        w.writes.push((command, payload.to_vec()));
        match (command, payload) {
            (121, [value, 0, 0, 14]) => {
                if w.offset_command_failure == Some(*value) {
                    w.offset_command_failure = None;
                    return 0;
                }
                w.offset_raw = *value;
            }
            (121, [mode, 0, 0, 1]) => {
                w.fan_mode_bits = match mode {
                    0 => 0x02,
                    1 => 0x10,
                    2 => 0x08,
                    5 => 0x01,
                    6 => 0x04,
                    7 => 0x20,
                    8 => 0x40,
                    _ => return 0,
                };
            }
            _ => {}
        }
        command
    })
}
unsafe extern "system" fn save(page: i32, offset: i32, length: i32, input: *const u8) -> i32 {
    wire(|w| {
        w.settings_writes += 1;
        w.pages[page as usize][offset as usize..offset as usize + length as usize]
            .copy_from_slice(unsafe { std::slice::from_raw_parts(input, length as usize) });
        if page == 4 && w.offset_save_failure == Some(offset) {
            w.offset_save_failure = None;
            return 0;
        }
        1
    })
}
unsafe extern "system" fn exchange(
    command: i32,
    input: *const u8,
    length: i32,
    output: *mut u8,
) -> i32 {
    unsafe {
        std::ptr::write_bytes(output, 0, 257);
    }
    wire(|w| unsafe {
        match *input {
            8 => {
                std::ptr::copy_nonoverlapping(w.pages[7].as_ptr(), output, 256);
                *output.add(256) = w.pages[7][0];
            }
            1 => {
                w.packets
                    .push(std::slice::from_raw_parts(input, length as usize).to_vec());
                *output = w.cycle_reply_tag;
                *output.add(1) = w.running;
                *output.add(256) = w.cycle_reply_tag;
            }
            3 => {
                *output.add(0xD7) = w.fan_mode_bits;
                *output.add(0xE7) = w.offset_raw;
            }
            5 => {
                *output.add(0x0A) = 2;
                for base in [0x0C, 0x1A] {
                    std::ptr::copy_nonoverlapping(
                        LIVE_CURVE.as_ptr(),
                        output.add(base),
                        LIVE_CURVE.len(),
                    );
                }
            }
            _ => return 0,
        }
        command
    })
}
unsafe extern "system" fn integer(command: i32, out: *mut i32) -> i32 {
    if command != 96 {
        return 0;
    }
    wire(|w| match w.wmi96 {
        Some(flags) => {
            unsafe { *out = flags };
            flags
        }
        None => 0,
    })
}
fn hal() -> Hal {
    wire(|w| *w = Wire::default());
    Hal::test_instance(
        Dchu::test_io(buffer, settings, send, save)
            .with_test_exchange(exchange)
            .with_test_integer(integer),
    )
}
#[test]
fn firmware_fan_guard_reads_the_original_status_packet_without_writes() {
    let hal = hal();
    ensure_manual_allowed(&hal).unwrap();
    wire(|w| {
        assert_eq!(w.packets.len(), 1);
        assert_eq!(&w.packets[0][..7], &[1, 163, 0, 0, 0, 0, 184]);
        assert_eq!(w.packets[0].len(), 256);
    });
    for tag in [0xB8, 0] {
        wire(|w| {
            w.running = 1;
            w.cycle_reply_tag = tag;
        });
        let err = ensure_manual_allowed(&hal).unwrap_err();
        assert!(err.to_string().contains("固件正在除尘"));
    }
    assert_no_writes();
}

#[test]
fn empty_capabilities_and_invalid_status_never_authorize_fan_writes() {
    let hal = hal();
    for (version, tag, state) in [
        (0, 0xB8, 0),
        (1, 0, 0),
        (1, 0xB7, 0),
        (1, 0xB8, 2),
        (1, 0xB8, 0xA3),
        (1, 1, 0xA3),
    ] {
        wire(|w| {
            w.pages[7] = [0; 256];
            w.pages[7][0] = version;
            w.pages[7][10] = if version == 1 { 128 } else { 0 };
            w.wmi96 = Some(0);
            w.cycle_reply_tag = tag;
            w.running = state;
        });
        assert!(ensure_manual_allowed(&hal).is_err());
        assert!(crate::fanctl::set_mode(&hal, 0).is_err());
    }
    assert_no_writes();
}

#[test]
fn version_zero_obeys_confirmed_wmi96_bit_seven() {
    let hal = hal();
    wire(|w| {
        w.pages[7] = [0; 256];
        w.pages[7][17] = 15;
        w.running = 1;
    });
    for flags in [None, Some(96), Some(-1)] {
        wire(|w| w.wmi96 = flags);
        assert!(ensure_manual_allowed(&hal).is_err());
    }
    wire(|w| {
        assert!(w.packets.is_empty());
        w.wmi96 = Some(0x80);
    });
    let err = ensure_manual_allowed(&hal).unwrap_err();
    assert!(err.to_string().contains("固件正在除尘"));
    wire(|w| w.packets.clear());
    for flags in [0, 0x20] {
        wire(|w| w.wmi96 = Some(flags));
        ensure_manual_allowed(&hal).unwrap();
    }
    wire(|w| assert!(w.packets.is_empty()));
    assert_no_writes();
}

fn assert_no_writes() {
    wire(|w| {
        assert!(w.writes.is_empty());
        assert_eq!(w.settings_writes, 0);
    });
}

mod offset;

#[test]
fn production_entrypoints_refuse_running_firmware_before_every_fan_or_mode_write() {
    let hal = hal();
    wire(|w| w.running = 1);
    let profile = crate::fanctl::read_profile(&hal).unwrap();
    assert!(profile.blocked_reason.unwrap().contains("除尘"));
    for result in [
        crate::fanctl::set_mode(&hal, 0).map(|_| ()),
        crate::fanctl::set_manual_offset(
            &hal,
            crate::fanctl::OffsetSource {
                mode: 0,
                slot: None,
                offset_pct: 0,
            },
            0,
        ),
        crate::fanctl::apply_curve(&hal, None, None, None),
        crate::fanctl::rpm::apply(&hal, &Default::default()),
        crate::powerctl::mode::checkpoint(&hal, 2).map(|_| ()),
    ] {
        assert!(result.unwrap_err().to_string().contains("除尘"));
    }
    assert_no_writes();
}
