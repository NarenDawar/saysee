//! Windows low-level keyboard hook thread for the hotkey.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::{Action, KeyEvent, Machine, Mode, Trigger};

const FAILED: &str = "Saysee couldn't watch the hotkey.";

struct HookState {
    trigger_vk: u32,
    machine: Machine,
    on_action: Box<dyn Fn(Action) + Send + Sync>,
}

static HOOK: OnceLock<Mutex<HookState>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);
static START_LOCK: Mutex<()> = Mutex::new(());

pub fn start(
    trigger: Trigger,
    mode: Mode,
    on_action: Box<dyn Fn(Action) + Send + Sync>,
) -> Result<(), String> {
    let _guard = START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if RUNNING.load(Ordering::Acquire) {
        return Ok(());
    }

    match HOOK.get() {
        Some(state) => {
            let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
            state.trigger_vk = trigger.vk();
            state.machine = Machine::new(mode);
            state.on_action = on_action;
        }
        None => {
            let state = Mutex::new(HookState {
                trigger_vk: trigger.vk(),
                machine: Machine::new(mode),
                on_action,
            });
            let _ = HOOK.set(state);
        }
    }

    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("saysee-hotkey".to_string())
        .spawn(move || run_hook_thread(tx))
        .map_err(|e| {
            crate::log_error!("hotkey thread failed to start: {e}");
            FAILED.to_string()
        })?;

    match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(true) => {
            RUNNING.store(true, Ordering::Release);
            Ok(())
        }
        _ => Err(FAILED.to_string()),
    }
}

pub fn configure(trigger: Trigger, mode: Mode) {
    if !RUNNING.load(Ordering::Acquire) {
        return;
    }
    if let Some(state) = HOOK.get() {
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        state.trigger_vk = trigger.vk();
        state.machine.set_mode(mode);
    }
}

pub fn reset() {
    if !RUNNING.load(Ordering::Acquire) {
        return;
    }
    if let Some(state) = HOOK.get() {
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        state.machine.reset();
    }
}

fn run_hook_thread(tx: mpsc::Sender<bool>) {
    let hmod = match unsafe { GetModuleHandleW(None) } {
        Ok(hmod) => hmod,
        Err(e) => {
            crate::log_error!("hotkey module handle failed: {e}");
            let _ = tx.send(false);
            return;
        }
    };
    let hinstance = HINSTANCE(hmod.0);
    let hook = match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), Some(hinstance), 0) } {
        Ok(hook) => hook,
        Err(e) => {
            crate::log_error!("hotkey hook install failed: {e}");
            let _ = tx.send(false);
            return;
        }
    };
    let _ = tx.send(true);

    let mut msg = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if result.0 == 0 || result.0 == -1 {
            break;
        }
    }

    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
}

unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        unsafe {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if kb.flags.0 & LLKHF_INJECTED.0 == 0 {
                let message = wparam.0 as u32;
                let key_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
                let key_up = message == WM_KEYUP || message == WM_SYSKEYUP;
                let time = u64::from(kb.time);

                if let Some(state) = HOOK.get() {
                    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                    let event = if kb.vkCode == state.trigger_vk {
                        if key_down {
                            Some(KeyEvent::TriggerDown(time))
                        } else if key_up {
                            Some(KeyEvent::TriggerUp(time))
                        } else {
                            None
                        }
                    } else if key_down {
                        Some(KeyEvent::OtherDown(time))
                    } else {
                        None
                    };
                    if let Some(event) = event
                        && let Some(action) = state.machine.on_event(event)
                    {
                        (state.on_action)(action);
                    }
                }
            }
        }
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
