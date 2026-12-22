//! Win32 focus capture, clipboard access and synthetic input.
use std::ffi::c_void;
use std::mem::size_of;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, GlobalFree};
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
};
use windows::core::PWSTR;

use crate::insert::{
    Clipboard, Method, OverlayReason, Target, begin_paste, choose, finish_paste, utf16_units,
};

pub fn capture_target() -> Target {
    unsafe {
        let foreground = GetForegroundWindow();
        let mut pid = 0u32;
        let thread_id = GetWindowThreadProcessId(foreground, Some(&mut pid));
        let mut focus = foreground;
        if !foreground.0.is_null() {
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(thread_id, &mut info).is_ok() && !info.hwndFocus.0.is_null() {
                focus = info.hwndFocus;
            }
        }

        let mut process_name = String::new();
        let mut elevated = false;
        if !foreground.0.is_null() && pid != 0 {
            match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(process) => {
                    let mut buffer = vec![0u16; 32768];
                    let mut len = buffer.len() as u32;
                    if QueryFullProcessImageNameW(
                        process,
                        PROCESS_NAME_WIN32,
                        PWSTR(buffer.as_mut_ptr()),
                        &mut len,
                    )
                    .is_ok()
                    {
                        let full = String::from_utf16_lossy(&buffer[..len as usize]);
                        process_name = full
                            .rsplit('\\')
                            .next()
                            .unwrap_or_default()
                            .to_owned();
                    }

                    let mut token = HANDLE::default();
                    if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok() {
                        let mut elevation = TOKEN_ELEVATION::default();
                        let mut returned = 0u32;
                        if GetTokenInformation(
                            token,
                            TokenElevation,
                            Some(&mut elevation as *mut _ as *mut c_void),
                            size_of::<TOKEN_ELEVATION>() as u32,
                            &mut returned,
                        )
                        .is_ok()
                        {
                            elevated = elevation.TokenIsElevated != 0;
                        } else {
                            elevated = true;
                        }
                        let _ = CloseHandle(token);
                    } else {
                        elevated = true;
                    }
                    let _ = CloseHandle(process);
                }
                Err(_) => {
                    elevated = true;
                }
            }
        }

        Target {
            foreground: foreground.0 as isize,
            focus: focus.0 as isize,
            process_name,
            elevated,
            element: None,
        }
    }
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn open_clipboard() -> Result<ClipboardGuard, String> {
    for attempt in 0..10 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Ok(ClipboardGuard);
        }
        if attempt < 9 {
            thread::sleep(Duration::from_millis(20));
        }
    }
    Err("Saysee couldn't open the clipboard.".to_owned())
}

pub struct WinClipboard;

impl Clipboard for WinClipboard {
    fn get_text(&mut self) -> Option<String> {
        let _guard = open_clipboard().ok()?;
        unsafe {
            IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).ok()?;
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hglobal);
            Some(text)
        }
    }

    fn set_text(&mut self, s: &str) -> Result<(), String> {
        let _guard = open_clipboard()?;
        unsafe {
            EmptyClipboard()
                .map_err(|e| format!("Saysee couldn't clear the clipboard: {e}"))?;
            let units: Vec<u16> = s.encode_utf16().collect();
            let bytes = (units.len() + 1) * 2;
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes)
                .map_err(|e| format!("Saysee couldn't allocate clipboard memory: {e}"))?;
            let ptr = GlobalLock(hglobal) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return Err("Saysee couldn't lock clipboard memory.".to_owned());
            }
            for (i, &unit) in units.iter().enumerate() {
                *ptr.add(i) = unit;
            }
            *ptr.add(units.len()) = 0;
            let _ = GlobalUnlock(hglobal);
            if let Err(e) = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hglobal.0))) {
                let _ = GlobalFree(Some(hglobal));
                return Err(format!("Saysee couldn't set the clipboard: {e}"));
            }
            Ok(())
        }
    }

    fn clear(&mut self) -> Result<(), String> {
        let _guard = open_clipboard()?;
        unsafe { EmptyClipboard().map_err(|e| format!("Saysee couldn't clear the clipboard: {e}")) }
    }

    fn sequence(&self) -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }
}

fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(events: &[INPUT]) -> Result<(), String> {
    let inserted = unsafe { SendInput(events, size_of::<INPUT>() as i32) } as usize;
    if inserted != events.len() {
        return Err("Saysee couldn't send input.".to_owned());
    }
    Ok(())
}

fn send_ctrl_v() -> Result<(), String> {
    let events = [
        key_input(VK_CONTROL.0, 0, KEYBD_EVENT_FLAGS(0)),
        key_input(0x56, 0, KEYBD_EVENT_FLAGS(0)),
        key_input(0x56, 0, KEYEVENTF_KEYUP),
        key_input(VK_CONTROL.0, 0, KEYEVENTF_KEYUP),
    ];
    send(&events)
}

fn type_text(text: &str) -> Result<(), String> {
    let mut events = Vec::new();
    for unit in utf16_units(text) {
        if unit == b'\n' as u16 {
            events.push(key_input(VK_RETURN.0, 0, KEYBD_EVENT_FLAGS(0)));
            events.push(key_input(VK_RETURN.0, 0, KEYEVENTF_KEYUP));
        } else {
            events.push(key_input(0, unit, KEYEVENTF_UNICODE));
            events.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
    }
    for chunk in events.chunks(64) {
        send(chunk)?;
    }
    Ok(())
}

pub fn insert(text: &str, at_start: &Target, type_processes: &[String]) -> Method {
    let mut now = capture_target();
    if at_start.element.is_some() {
        now.element = crate::context::uia::focused_element(Duration::from_millis(100));
    }
    let method = choose(at_start, &now, type_processes);
    match method {
        Method::Paste => {
            let mut clipboard = WinClipboard;
            match begin_paste(&mut clipboard, text) {
                Ok(session) => {
                    if send_ctrl_v().is_err() {
                        finish_paste(&mut clipboard, session);
                        return Method::Overlay(OverlayReason::Failed);
                    }
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(300));
                        let mut clipboard = WinClipboard;
                        finish_paste(&mut clipboard, session);
                    });
                    Method::Paste
                }
                Err(_) => Method::Overlay(OverlayReason::Failed),
            }
        }
        Method::Type => match type_text(text) {
            Ok(()) => Method::Type,
            Err(_) => Method::Overlay(OverlayReason::Failed),
        },
        overlay => overlay,
    }
}

pub fn copy_text(text: &str) -> Result<(), String> {
    WinClipboard.set_text(text)
}
