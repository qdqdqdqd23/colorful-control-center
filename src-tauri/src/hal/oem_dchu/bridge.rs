use anyhow::{Context, Result, bail, ensure};

const COMMAND: u32 = 0x322400;
const SETTINGS: u32 = 0x32240c;
const DSM: [u8; 16] = 0xadafc0bd71dbd6ad4bbffbdc93f224e4_u128.to_le_bytes();

pub(super) struct Device {
    #[cfg(not(test))]
    path: std::ffi::OsString,
    #[cfg(test)]
    transfer: fn(u32, &[u8], &mut [u8]) -> Result<usize>,
}

#[cfg(not(test))]
mod windows {
    use super::super::ComponentUnavailable;
    use super::*;
    use std::ffi::OsString;
    use std::fs::OpenOptions;
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_SUCCESS,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::core::GUID;

    const INTERFACE: GUID = GUID::from_u128(0x86994c74_ad43_4812_b7e7_0c420b5c5fd7);

    fn interface() -> Result<OsString> {
        let mut size = 0;
        let status =
            unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, &INTERFACE, null(), 0) };
        ensure!(status == CR_SUCCESS, "查询接口长度失败：CM {status:#x}");
        let mut list = vec![0u16; size as usize];
        ensure!(size > 1, "未检测到设备接口");
        let status = unsafe {
            CM_Get_Device_Interface_ListW(&INTERFACE, null(), list.as_mut_ptr(), size, 0)
        };
        ensure!(status == CR_SUCCESS, "枚举接口失败：CM {status:#x}");
        Ok(OsString::from_wide(single_path(&list)?))
    }

    impl Device {
        pub(in super::super) fn connect() -> Result<Self> {
            let path = interface().map_err(|error| {
                ComponentUnavailable(format!("AcpiBridge 驱动不可用：{error:#}"))
            })?;
            Ok(Self { path })
        }

        pub(super) fn transfer(&self, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize> {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&self.path)
                .map_err(|error| ComponentUnavailable(format!("打开 AcpiBridge 失败：{error}")))?;
            let mut returned = 0;
            let success = unsafe {
                DeviceIoControl(
                    file.as_raw_handle(),
                    code,
                    input.as_ptr().cast(),
                    input.len() as u32,
                    if output.is_empty() {
                        null_mut()
                    } else {
                        output.as_mut_ptr().cast()
                    },
                    output.len() as u32,
                    &mut returned,
                    null_mut(),
                )
            };
            if success == 0 {
                return Err(std::io::Error::last_os_error())
                    .with_context(|| format!("AcpiBridge 请求 {code:#x} 失败"));
            }
            Ok(returned as usize)
        }
    }
}

fn single_path(list: &[u16]) -> Result<&[u16]> {
    let mut paths = list
        .split(|unit| *unit == 0)
        .filter(|path| !path.is_empty());
    let path = paths.next().context("未检测到 AcpiBridge 接口")?;
    ensure!(paths.next().is_none(), "多个 AcpiBridge 接口，无法确定目标");
    ensure!(list.ends_with(&[0, 0]), "AcpiBridge 接口列表不完整");
    Ok(path)
}

enum Reply {
    Integer(i32),
    Packet([u8; 256]),
}

fn decode(bytes: &[u8]) -> Result<Reply> {
    ensure!(
        bytes.len() >= 20 && &bytes[..4] == b"AeoB",
        "ACPI 回包头无效"
    );
    let length = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    ensure!(
        (20..=bytes.len()).contains(&length),
        "ACPI 回包长度无效：{length}"
    );
    ensure!(bytes[8..12] == 1u32.to_le_bytes(), "ACPI 返回参数数量异常");
    let kind = u16::from_le_bytes([bytes[12], bytes[13]]);
    let size = u16::from_le_bytes([bytes[14], bytes[15]]) as usize;
    ensure!(16 + size <= length, "ACPI 参数不完整：{size}");
    match (kind, size) {
        (0, 4) => Ok(Reply::Integer(i32::from_le_bytes(
            bytes[16..20].try_into().unwrap(),
        ))),
        (2, 256) => Ok(Reply::Packet(bytes[16..272].try_into().unwrap())),
        _ => bail!("ACPI 参数类型或长度异常：{kind}/{size}"),
    }
}

impl Device {
    #[cfg(test)]
    fn transfer(&self, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize> {
        (self.transfer)(code, input, output)
    }

    fn command(&self, command: i32, payload: &[u8]) -> Result<Reply> {
        ensure!(
            command > 0 && matches!(payload.len(), 4 | 256),
            "DCHU 请求无效"
        );
        let mut request = [0u8; 0x420];
        request[..16].copy_from_slice(&DSM);
        request[20..24].copy_from_slice(b"_DSM");
        request[24..28].copy_from_slice(&command.to_le_bytes());
        request[28..34].copy_from_slice(&[4, 1, 2, 0, 0, 1]);
        request[34..34 + payload.len()].copy_from_slice(payload);
        let mut output = [0u8; 0x40c];
        let count = self
            .transfer(COMMAND, &request, &mut output)
            .with_context(|| format!("DCHU 命令 {command} 传输失败"))?;
        decode(output.get(..count).context("ACPI 回包超长")?)
            .with_context(|| format!("DCHU 命令 {command} 回包无效"))
    }

    pub(super) fn packet(&self, command: i32, payload: Option<&[u8; 256]>) -> Result<[u8; 256]> {
        match self.command(command, payload.unwrap_or(&[0; 256]))? {
            Reply::Packet(bytes) => Ok(bytes),
            Reply::Integer(value) => bail!("DCHU 命令 {command} 未返回完整数据包：{value:#x}"),
        }
    }

    pub(super) fn integer(&self, command: i32) -> Result<i32> {
        match self.command(command, &[0; 256])? {
            Reply::Integer(value) => Ok(value),
            Reply::Packet(_) => bail!("DCHU 命令 {command} 未返回整数"),
        }
    }

    pub(super) fn set(&self, command: i32, value: u32) -> Result<()> {
        if let Reply::Integer(status) = self.command(command, &value.to_le_bytes())? {
            ensure!(status == command, "DCHU 命令 {command} 未确认：{status:#x}");
        }
        Ok(())
    }

    pub(super) fn read(&self, page: i32, offset: i32, length: usize) -> Result<Vec<u8>> {
        let offset = (page * 256 + offset) as usize;
        let mut store = [0; 4096];
        let mut request = [0; 12];
        request[6..8].copy_from_slice(&4096u16.to_le_bytes());
        let count = self.transfer(SETTINGS, &request, &mut store)?;
        ensure!(count == store.len(), "AppSettings 读取不完整：{count}/4096");
        Ok(store[offset..offset + length].to_vec())
    }

    pub(super) fn write(&self, page: i32, offset: i32, data: &[u8]) -> Result<()> {
        let offset = (page * 256 + offset) as u16;
        let mut request = [0; 4104];
        request[0] = 1;
        request[4..6].copy_from_slice(&offset.to_le_bytes());
        request[6..8].copy_from_slice(&(data.len() as u16).to_le_bytes());
        request[8..8 + data.len()].copy_from_slice(data);
        self.transfer(SETTINGS, &request, &mut [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(output: &mut [u8], kind: u16, data: &[u8]) -> usize {
        let length = 16 + data.len();
        output[..4].copy_from_slice(b"AeoB");
        output[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        output[8] = 1;
        output[12..14].copy_from_slice(&kind.to_le_bytes());
        output[14..16].copy_from_slice(&(data.len() as u16).to_le_bytes());
        output[16..length].copy_from_slice(data);
        length
    }

    #[test]
    fn interface_must_be_unique_and_complete() {
        assert_eq!(single_path(&[42, 0, 0]).unwrap(), &[42]);
        for list in [&[0, 0][..], &[42, 0], &[42, 0, 43, 0, 0]] {
            assert!(single_path(list).is_err());
        }
    }

    #[test]
    fn capability_exchange_and_monitor_read_use_one_transfer_each() {
        let device = Device {
            transfer: |code, input, output| {
                assert_eq!(code, 0x322400);
                assert_eq!((input.len(), output.len()), (0x420, 0x40c));
                assert_eq!(
                    &input[..16],
                    b"\xe4\x24\xf2\x93\xdc\xfb\xbf\x4b\xad\xd6\xdb\x71\xbd\xc0\xaf\xad"
                );
                assert_eq!(&input[16..24], b"\0\0\0\0_DSM");
                assert_eq!(&input[28..34], &[4, 1, 2, 0, 0, 1]);
                match input[24] {
                    4 => assert_eq!(input[34], 8),
                    12 => assert_eq!(input[34], 0),
                    _ => panic!("unexpected command"),
                }
                assert!(input[35..].iter().all(|byte| *byte == 0));
                Ok(reply(output, 2, &[73; 256]))
            },
        };
        let mut request = [0; 256];
        request[0] = 8;
        assert_eq!(device.packet(4, Some(&request)).unwrap(), [73; 256]);
        assert_eq!(device.packet(12, None).unwrap(), [73; 256]);
    }

    #[test]
    fn malformed_or_missing_output_is_not_a_packet() {
        let mut bytes = [0; 272];
        reply(&mut bytes, 2, &[0; 256]);
        for size in 0..272 {
            assert!(decode(&bytes[..size]).is_err());
        }
        for index in [0, 5, 8, 12, 15] {
            let mut invalid = bytes;
            invalid[index] = 9;
            assert!(decode(&invalid).is_err());
        }
        let device = Device {
            transfer: |_, _, output| Ok(reply(output, 0, &4i32.to_le_bytes())),
        };
        assert!(device.packet(4, Some(&[0; 256])).is_err());
        assert_eq!(device.integer(3).unwrap(), 4);
        assert!(device.set(121, 0).is_err());
    }

    #[test]
    fn mode_write_checks_the_firmware_acknowledgement() {
        let device = Device {
            transfer: |_, input, output| {
                assert_eq!(&input[34..38], &[3, 0, 0, 25]);
                assert!(input[38..].iter().all(|byte| *byte == 0));
                Ok(reply(output, 0, &121i32.to_le_bytes()))
            },
        };
        device.set(121, 0x19000003).unwrap();
    }

    #[test]
    fn settings_read_full_store_and_write_only_selected_bytes() {
        let device = Device {
            transfer: |code, input, output| {
                assert_eq!(code, 0x32240c);
                if output.is_empty() {
                    assert_eq!(input.len(), 4104);
                    assert_eq!(&input[..9], &[1, 0, 0, 0, 255, 15, 1, 0, 77]);
                    assert!(input[9..].iter().all(|byte| *byte == 0));
                } else {
                    assert_eq!(input, &[0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0]);
                    output[4095] = 77;
                }
                Ok(output.len())
            },
        };
        assert_eq!(device.read(15, 255, 1).unwrap(), [77]);
        device.write(15, 255, &[77]).unwrap();
        let short = Device {
            transfer: |_, _, _| Ok(4095),
        };
        assert!(short.read(0, 0, 1).is_err());
    }
}
