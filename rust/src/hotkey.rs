//! Global Ctrl+Win push-to-talk via a low-level keyboard hook (WH_KEYBOARD_LL).
//! The hook only watches modifier keys and never blocks or logs what you type.

use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub enum Event {
    /// Combo went down; the window that had focus at that moment gets the text.
    /// (HWND carried as usize so it can cross threads.)
    Start {
        target: usize,
    },
    Stop,
    /// Shift pressed with Ctrl+Win: switch Fast/Accurate. That take isn't dictated.
    Toggle,
    /// Tray menu: pick Fast (true) or Accurate (false).
    SetFast(bool),
    /// Tray menu: Full accurate on/off.
    ToggleFullAccurate,
}

static TX: OnceLock<Sender<Event>> = OnceLock::new();

struct Keys {
    ctrl: bool,
    win: bool,
    shift: bool,
    active: bool,
    toggled: bool,
}
static mut KEYS: Keys = Keys { ctrl: false, win: false, shift: false, active: false, toggled: false };

pub fn emit(ev: Event) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(ev);
    }
}

/// Unassigned virtual key, sent before Win is released so Windows doesn't open the Start menu.
const VK_MASK: u16 = 0xE8;

fn send_mask() {
    let mk = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_MASK, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    let inputs = [mk(0), mk(KEYEVENTF_KEYUP)];
    unsafe { SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if kb.flags & LLKHF_INJECTED == 0 {
            let down = wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN;
            let vk = kb.vkCode as u16;
            let keys = &mut *std::ptr::addr_of_mut!(KEYS);
            match vk {
                VK_LCONTROL | VK_RCONTROL | VK_CONTROL => keys.ctrl = down,
                VK_LSHIFT | VK_RSHIFT | VK_SHIFT => keys.shift = down,
                VK_LWIN | VK_RWIN => {
                    if !down && keys.active {
                        send_mask();
                    }
                    keys.win = down;
                }
                _ => {}
            }
            let held = keys.ctrl && keys.win;
            if held != keys.active {
                keys.active = held;
                keys.toggled = false;
                emit(if held { Event::Start { target: GetForegroundWindow() as usize } } else { Event::Stop });
            }
            if keys.active && keys.shift && !keys.toggled {
                keys.toggled = true; // once per press
                emit(Event::Toggle);
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Installs the hook and runs the message loop on this thread (the hook needs one). Never returns.
pub fn run(events: Sender<Event>) -> ! {
    TX.set(events).ok();
    crate::ui::init();
    unsafe {
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), std::ptr::null_mut(), 0);
        assert!(!h.is_null(), "couldn't install keyboard hook");
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    std::process::exit(0)
}
