//! Puts the text into the window where talking started: clipboard + Ctrl+V, then restores
//! whatever text was on the clipboard before.

use windows_sys::Win32::Foundation::{HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CF_UNICODETEXT: u32 = 13;

fn open_clipboard() -> bool {
    for _ in 0..10 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

fn get_text() -> Option<String> {
    if !open_clipboard() {
        return None;
    }
    let out = unsafe {
        let h = GetClipboardData(CF_UNICODETEXT);
        if h.is_null() {
            None
        } else {
            let p = GlobalLock(h as _) as *const u16;
            if p.is_null() {
                None
            } else {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                GlobalUnlock(h as _);
                Some(s)
            }
        }
    };
    unsafe { CloseClipboard() };
    out
}

fn set_text(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    if !open_clipboard() {
        return false;
    }
    unsafe {
        EmptyClipboard();
        let bytes = wide.len() * 2;
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        let ok = !mem.is_null() && {
            let p = GlobalLock(mem) as *mut u16;
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            GlobalUnlock(mem);
            !SetClipboardData(CF_UNICODETEXT, mem as HANDLE).is_null()
        };
        CloseClipboard();
        ok
    }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Brings `target` back to the front if focus moved while you were talking.
fn refocus(target: HWND) {
    unsafe {
        if target.is_null() || GetForegroundWindow() == target || IsWindow(target) == 0 {
            return;
        }
        // A synthetic Alt tap lets this process take the foreground (Windows' focus-stealing rule).
        let alt = [key(VK_MENU, false), key(VK_MENU, true)];
        SendInput(2, alt.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        SetForegroundWindow(target);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

pub fn paste_into(target: HWND, text: &str) {
    if text.is_empty() {
        return;
    }
    refocus(target);
    let old = get_text();
    if !set_text(text) {
        eprintln!("clipboard busy; text not pasted: {text}");
        return;
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    let ctrl_v = [key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)];
    unsafe { SendInput(4, ctrl_v.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    std::thread::sleep(std::time::Duration::from_millis(250)); // let the app read it before we restore
    match old {
        Some(prev) => {
            set_text(&prev);
        }
        None => {
            if open_clipboard() {
                unsafe {
                    EmptyClipboard();
                    CloseClipboard();
                }
            }
        }
    }
}
