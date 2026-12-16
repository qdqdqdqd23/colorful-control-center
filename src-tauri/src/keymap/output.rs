use anyhow::{Context, Result, bail};
use ccc_core::keymap::{Action, Click, Step, PAUSE_SCAN_CODE};
use std::{
    process::Command as ProcessCommand,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

enum Command {
    Run(Action),
    Stop,
}

pub struct Worker {
    sender: SyncSender<Command>,
    cancel: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct Queue(SyncSender<Command>);

impl Queue {
    pub fn send(&self, action: Action) -> bool {
        self.0.try_send(Command::Run(action)).is_ok()
    }
}

impl Worker {
    pub fn start() -> Result<Self> {
        let (sender, receiver) = mpsc::sync_channel(64);
        let cancel = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let thread_cancel = cancel.clone();
        let thread_error = error.clone();
        let thread = thread::Builder::new()
            .name("keymap-actions".into())
            .spawn(move || run(receiver, thread_cancel, thread_error))
            .context("无法启动映射动作线程")?;
        Ok(Self {
            sender,
            cancel,
            error,
            thread: Some(thread),
        })
    }

    pub fn queue(&self) -> Queue {
        Queue(self.sender.clone())
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|error| error.clone())
    }

    pub fn stop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        let _ = self.sender.try_send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Clone, Copy)]
enum Held {
    Key(u16),
    Mouse(u16),
}

fn wait(milliseconds: u32, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(u64::from(milliseconds));
    while !cancel.load(Ordering::SeqCst) {
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(5)));
    }
    false
}

fn press_key(held: &mut Vec<Held>, scan_code: u16) -> Result<()> {
    send_key(scan_code, false)?;
    if !held
        .iter()
        .any(|entry| matches!(entry, Held::Key(code) if *code == scan_code))
    {
        held.push(Held::Key(scan_code));
    }
    Ok(())
}

fn release_key(held: &mut Vec<Held>, scan_code: u16) -> Result<()> {
    send_key(scan_code, true)?;
    if let Some(index) = held
        .iter()
        .rposition(|entry| matches!(entry, Held::Key(code) if *code == scan_code))
    {
        held.remove(index);
    }
    Ok(())
}

fn press_mouse(held: &mut Vec<Held>, button: u16) -> Result<()> {
    send_mouse(button, false)?;
    held.push(Held::Mouse(button));
    Ok(())
}

fn release_mouse(held: &mut Vec<Held>, button: u16) -> Result<()> {
    send_mouse(button, true)?;
    if let Some(index) = held
        .iter()
        .rposition(|entry| matches!(entry, Held::Mouse(code) if *code == button))
    {
        held.remove(index);
    }
    Ok(())
}

fn release_held(held: &mut Vec<Held>) -> Result<()> {
    let mut first_error = None;
    while let Some(entry) = held.pop() {
        let result = match entry {
            Held::Key(code) => send_key(code, true),
            Held::Mouse(button) => send_mouse(button, true),
        };
        if let Err(error) = result {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn run_action(
    action: &Action,
    held: &mut Vec<Held>,
    cancel: &AtomicBool,
) -> Result<bool> {
    match action {
        Action::Disable => Ok(true),
        Action::Keys { steps } => {
            for step in steps {
                let completed = match *step {
                    Step::Key {
                        scan_code,
                        pressed,
                        delay_after_ms,
                    } => {
                        if pressed {
                            press_key(held, scan_code)?;
                        } else {
                            release_key(held, scan_code)?;
                        }
                        wait(delay_after_ms, cancel)
                    }
                    Step::MouseClick {
                        button,
                        make_delay_ms,
                        break_delay_ms,
                    } => {
                        press_mouse(held, button)?;
                        if !wait(make_delay_ms, cancel) {
                            false
                        } else {
                            release_mouse(held, button)?;
                            wait(break_delay_ms, cancel)
                        }
                    }
                };
                if !completed {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Action::Text {
            text,
            before,
            after,
        } => {
            for click in before {
                if !run_click(click, held, cancel)? {
                    return Ok(false);
                }
            }
            if !send_text(text, cancel)? {
                return Ok(false);
            }
            for click in after {
                if !run_click(click, held, cancel)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Action::Launch { path } => {
            ProcessCommand::new(path)
                .spawn()
                .with_context(|| format!("启动程序失败：{path}"))?;
            Ok(true)
        }
    }
}

fn run_click(click: &Click, held: &mut Vec<Held>, cancel: &AtomicBool) -> Result<bool> {
    press_key(held, click.scan_code)?;
    if !wait(click.make_delay_ms, cancel) {
        return Ok(false);
    }
    release_key(held, click.scan_code)?;
    Ok(wait(click.break_delay_ms, cancel))
}

fn run(
    receiver: Receiver<Command>,
    cancel: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
) {
    let mut held = Vec::new();
    while let Ok(command) = receiver.recv() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let Command::Run(action) = command else {
            break;
        };
        match run_action(&action, &mut held, &cancel) {
            Ok(true) => {
                if let Ok(mut value) = error.lock() {
                    *value = None;
                }
            }
            Ok(false) => break,
            Err(failure) => {
                if let Ok(mut value) = error.lock() {
                    *value = Some(format!("{failure:#}"));
                }
                if let Err(release) = release_held(&mut held) {
                    if let Ok(mut value) = error.lock() {
                        *value = Some(format!(
                            "{failure:#}；释放输入失败：{release:#}"
                        ));
                    }
                }
            }
        }
    }
    if let Err(failure) = release_held(&mut held) {
        if let Ok(mut value) = error.lock() {
            *value = Some(format!("停止映射时释放输入失败：{failure:#}"));
        }
    }
}

fn key_input(scan_code: u16, up: bool) -> INPUT {
    let (virtual_key, scan, flags) = if scan_code == PAUSE_SCAN_CODE {
        (VK_PAUSE, 0, if up { KEYEVENTF_KEYUP } else { 0 })
    } else {
        let flags =
            KEYEVENTF_SCANCODE | if scan_code & 0xe000 != 0 { KEYEVENTF_EXTENDEDKEY } else { 0 };
        (
            0,
            (scan_code & 0xff) as u16,
            flags | if up { KEYEVENTF_KEYUP } else { 0 },
        )
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(not(test))]
fn send_inputs(events: &[INPUT]) -> Result<()> {
    let expected = events.len() as u32;
    let sent = unsafe {
        SendInput(
            expected,
            events.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent != expected {
        if sent % 2 == 1 && events.len() > 1 {
            send_inputs(&events[sent as usize..=sent as usize])
                .context("文本输入中断，释放字符失败")?;
        }
        bail!("Windows 输入注入不完整：{sent}/{expected}");
    }
    Ok(())
}

fn send_key(scan_code: u16, up: bool) -> Result<()> {
    send_inputs(&[key_input(scan_code, up)])
}

fn mouse_input(button: u16, up: bool) -> Result<INPUT> {
    let (flag_down, flag_up, mouse_data) = match button {
        1 => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
        4 => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
        16 => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
        64 => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
        256 => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
        _ => bail!("未知鼠标按键"),
    };
    let event = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: mouse_data,
                dwFlags: if up { flag_up } else { flag_down },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    Ok(event)
}

fn send_mouse(button: u16, up: bool) -> Result<()> {
    send_inputs(&[mouse_input(button, up)?])
}

fn text_input(unit: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_text(text: &str, cancel: &AtomicBool) -> Result<bool> {
    for character in text.chars() {
        if cancel.load(Ordering::Acquire) {
            return Ok(false);
        }
        let mut buffer = [0u16; 2];
        let units = character.encode_utf16(&mut buffer).len();
        let events = [
            text_input(buffer[0], false), text_input(buffer[0], true),
            text_input(buffer[1], false), text_input(buffer[1], true),
        ];
        send_inputs(&events[..2 * units])?;
    }
    Ok(true)
}

#[cfg(test)]
use tests::send_inputs;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    thread_local! {
        static SENT: RefCell<Vec<INPUT>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn send_inputs(events: &[INPUT]) -> Result<()> {
        SENT.with_borrow_mut(|sent| sent.extend_from_slice(events));
        Ok(())
    }

    #[test]
    fn extended_pause_and_side_button_encodings_are_distinct() {
        let extended = unsafe { key_input(0xe01d, true).Anonymous.ki };
        assert_eq!(extended.wScan, 0x1d);
        assert_eq!(extended.dwFlags, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP);
        let pause = unsafe { key_input(PAUSE_SCAN_CODE, false).Anonymous.ki };
        assert_eq!((pause.wVk, pause.wScan, pause.dwFlags), (VK_PAUSE, 0, 0));
        for (button, data) in [(64, 1), (256, 2)] {
            let mouse = unsafe { mouse_input(button, true).unwrap().Anonymous.mi };
            assert_eq!((mouse.dwFlags, mouse.mouseData), (MOUSEEVENTF_XUP, data));
        }
    }

    #[test]
    fn unicode_pairs_are_ordered_and_cancellation_stops_text() {
        assert!(send_text("键😀", &AtomicBool::new(false)).unwrap());
        assert!(!send_text("跳过", &AtomicBool::new(true)).unwrap());
        let sent = SENT.take();
        assert_eq!(sent.len(), 6);
        for (pair, unit) in sent.chunks_exact(2).zip("键😀".encode_utf16()) {
            let [down, up] = unsafe { [pair[0].Anonymous.ki, pair[1].Anonymous.ki] };
            assert_eq!((down.wScan, up.wScan), (unit, unit));
            assert_eq!(down.dwFlags, KEYEVENTF_UNICODE);
            assert_eq!(up.dwFlags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
        }
    }

    #[test]
    fn cancellation_releases_held_inputs_once_in_reverse_order() {
        let mut held = Vec::new();
        press_key(&mut held, 30).unwrap();
        press_key(&mut held, 30).unwrap();
        press_mouse(&mut held, 1).unwrap();
        assert!(!wait(1000, &AtomicBool::new(true)));
        release_held(&mut held).unwrap();
        let sent = SENT.take();
        assert_eq!(sent.len(), 5);
        assert_eq!(unsafe { sent[3].Anonymous.mi.dwFlags }, MOUSEEVENTF_LEFTUP);
        assert_eq!(unsafe { sent[4].Anonymous.ki.dwFlags }, KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP);
        assert!(held.is_empty());
    }
}
