//! 只读识别已审查的 DSDT；各领域仍须分别核对该固件的对应方法体。
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

const X15_LENGTH: usize = 551584;
const X15_TARGET: [u8; 32] = [
    0xd5, 0x16, 0x2a, 0x4a, 0x00, 0x25, 0x76, 0xad, 0x9d, 0xcc, 0x77, 0x11, 0x50, 0x01, 0xfb, 0xc6,
    0x68, 0x01, 0x92, 0x7d, 0x78, 0x90, 0xc1, 0x31, 0x6b, 0x98, 0x39, 0xa3, 0xc1, 0x4b, 0x52, 0x03,
];
const P15_LENGTH: usize = 541082;
const P15_TARGETS: [[u8; 32]; 2] = [
    [
        0x23, 0x70, 0x94, 0x6c, 0x8d, 0xa9, 0xa8, 0xc4, 0x42, 0x53, 0x3b, 0x32, 0xd4, 0x16, 0x0e,
        0x7e, 0x94, 0x0d, 0x93, 0x51, 0x49, 0x5f, 0x40, 0xcf, 0x07, 0x33, 0x12, 0x2d, 0xc6, 0x19,
        0xca, 0x92,
    ],
    [
        0x23, 0x70, 0x94, 0x6c, 0xb5, 0x28, 0xc3, 0x60, 0xd8, 0x79, 0x33, 0xa6, 0xb5, 0xc6, 0xbb,
        0xca, 0xd9, 0xe2, 0xcb, 0x9e, 0x2c, 0xf6, 0x3a, 0xce, 0xa4, 0x22, 0xb6, 0x14, 0x68, 0xc3,
        0xca, 0x92,
    ],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReviewedDsdt {
    pub fan_power: bool,
    pub hotkey_events: bool,
    pub quiet_automatic_bitmap: Option<u8>,
    pub turbo_automatic_bitmap: Option<u8>,
}

fn classify(length: usize, digest: &[u8]) -> ReviewedDsdt {
    let x15 = length == X15_LENGTH && digest == X15_TARGET.as_slice();
    let p15 = length == P15_LENGTH && P15_TARGETS.iter().any(|target| digest == target.as_slice());
    ReviewedDsdt {
        fan_power: x15 || p15,
        // P15 的热键系统事件尚未按各自方法体完成审查，不能随风扇/功耗一并放开。
        hotkey_events: x15,
        quiet_automatic_bitmap: p15.then_some(0x80),
        turbo_automatic_bitmap: p15.then_some(0x20),
    }
}

pub fn dsdt_fingerprint() -> Option<(usize, [u8; 32])> {
    static FINGERPRINT: OnceLock<Option<(usize, [u8; 32])>> = OnceLock::new();
    *FINGERPRINT.get_or_init(|| {
        let size =
            unsafe { GetSystemFirmwareTable(0x41435049, 0x54445344, std::ptr::null_mut(), 0) };
        if size == 0 {
            return None;
        }
        let mut table = vec![0u8; size as usize];
        let read = unsafe {
            GetSystemFirmwareTable(
                0x41435049,
                0x54445344,
                table.as_mut_ptr(),
                table.len() as u32,
            )
        };
        if read != size {
            return None;
        }
        Some((table.len(), Sha256::digest(&table).into()))
    })
}

fn review() -> ReviewedDsdt {
    static REVIEW: OnceLock<ReviewedDsdt> = OnceLock::new();
    *REVIEW.get_or_init(|| {
        dsdt_fingerprint()
            .map(|(length, digest)| classify(length, &digest))
            .unwrap_or_default()
    })
}

pub fn reviewed_hotkey_dsdt() -> bool {
    review().hotkey_events
}

pub fn reviewed_fan_power_dsdt() -> bool {
    review().fan_power
}

pub fn quiet_automatic_fan_bitmap() -> Option<u8> {
    review().quiet_automatic_bitmap
}

pub fn turbo_automatic_fan_bitmap() -> Option<u8> {
    review().turbo_automatic_bitmap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p15_only_opens_the_reviewed_fan_power_scope() {
        for target in P15_TARGETS {
            let review = classify(P15_LENGTH, &target);
            assert!(review.fan_power);
            assert!(!review.hotkey_events);
            assert_eq!(review.quiet_automatic_bitmap, Some(0x80));
            assert_eq!(review.turbo_automatic_bitmap, Some(0x20));
        }
    }

    #[test]
    fn x15_keeps_the_existing_reviewed_scopes() {
        let review = classify(X15_LENGTH, &X15_TARGET);
        assert!(review.fan_power);
        assert!(review.hotkey_events);
        assert_eq!(review.quiet_automatic_bitmap, None);
        assert_eq!(review.turbo_automatic_bitmap, None);
    }

    #[test]
    fn unknown_or_changed_firmware_stays_closed() {
        assert_eq!(classify(P15_LENGTH, &[0; 32]), ReviewedDsdt::default());
        assert_eq!(
            classify(P15_LENGTH + 1, &P15_TARGETS[0]),
            ReviewedDsdt::default()
        );
    }
}
