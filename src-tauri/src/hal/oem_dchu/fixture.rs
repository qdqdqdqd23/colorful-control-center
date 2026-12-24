use super::*;

type GetInt = unsafe extern "system" fn(i32, *mut i32) -> i32;
type GetBuf = unsafe extern "system" fn(i32, *mut u8) -> i32;
type ReadSettings = unsafe extern "system" fn(i32, i32, i32, *mut u8) -> i32;
type SetData = unsafe extern "system" fn(i32, *const u8, i32) -> i32;
pub(super) type SetDataEx = unsafe extern "system" fn(i32, *const u8, i32, *mut u8) -> i32;
type WriteSettings = unsafe extern "system" fn(i32, i32, i32, *const u8) -> i32;

pub(super) struct Fixture {
    get_int: GetInt,
    get_buf: GetBuf,
    read_settings: ReadSettings,
    set_data: SetData,
    set_data_ex: SetDataEx,
    write_settings: WriteSettings,
}

impl Dchu {
    pub fn load() -> Result<Self> {
        Err(anyhow!(ComponentUnavailable(
            "测试禁止连接真实 DCHU".into()
        )))
    }

    pub(crate) fn test_io(
        get_buf: GetBuf,
        read_settings: ReadSettings,
        set_data: SetData,
        write_settings: WriteSettings,
    ) -> Self {
        unsafe extern "system" fn no_integer(_: i32, _: *mut i32) -> i32 {
            0
        }
        unsafe extern "system" fn no_exchange(_: i32, _: *const u8, _: i32, _: *mut u8) -> i32 {
            0
        }
        Self {
            device: Fixture {
                get_int: no_integer,
                get_buf,
                read_settings,
                set_data,
                set_data_ex: no_exchange,
                write_settings,
            },
            acknowledged_mode: AtomicU32::new(0),
            fan_mode_unconfirmed: AtomicBool::new(false),
            test_entertainment_options: AtomicBool::new(false),
            test_turbo_automatic_bitmap: AtomicBool::new(false),
        }
    }

    pub(crate) fn with_test_exchange(mut self, exchange: SetDataEx) -> Self {
        self.device.set_data_ex = exchange;
        self
    }

    pub(crate) fn with_test_integer(mut self, integer: GetInt) -> Self {
        self.device.get_int = integer;
        self
    }
}

pub(super) fn check_status(status: i32, expected: i32, operation: &str) -> Result<()> {
    ensure!(
        expected > 0 && status == expected,
        "{operation} 失败：期望 {expected:#x}，status={status:#x}"
    );
    Ok(())
}

impl Fixture {
    pub(super) fn integer(&self, command: i32) -> Result<i32> {
        let mut value = i32::MIN;
        let status = unsafe { (self.get_int)(command, &mut value) };
        ensure!(status == value, "整数回执无效");
        Ok(value)
    }

    pub(super) fn packet(&self, command: i32, input: Option<&[u8; 256]>) -> Result<[u8; 256]> {
        let mut output = [0xa5; 1025];
        output[256] = 0x5a;
        let status = unsafe {
            match input {
                Some(bytes) => {
                    (self.set_data_ex)(command, bytes.as_ptr(), 256, output.as_mut_ptr())
                }
                None => (self.get_buf)(command, output.as_mut_ptr()),
            }
        };
        check_status(status, command, "DCHU")?;
        ensure!(output[256] == output[0], "未返回完整的 256 字节包");
        Ok(output[..256].try_into().unwrap())
    }

    pub(super) fn set(&self, command: i32, value: u32) -> Result<()> {
        let bytes = value.to_le_bytes();
        let status = unsafe { (self.set_data)(command, bytes.as_ptr(), 4) };
        check_status(status, command, "DCHU")
    }

    pub(super) fn read(&self, page: i32, offset: i32, length: usize) -> Result<Vec<u8>> {
        let mut buffer = vec![0; length];
        let status =
            unsafe { (self.read_settings)(page, offset, length as i32, buffer.as_mut_ptr()) };
        check_status(status, 4096, "ReadAppSettings")?;
        Ok(buffer)
    }

    pub(super) fn write(&self, page: i32, offset: i32, data: &[u8]) -> Result<()> {
        let status =
            unsafe { (self.write_settings)(page, offset, data.len() as i32, data.as_ptr()) };
        check_status(status, 1, "WriteAppSettings")
    }
}
