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

/// Puts raw bytes on the open clipboard under `fmt`.
unsafe fn put(fmt: u32, bytes: &[u8]) -> bool {
    let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
    if mem.is_null() {
        return false;
    }
    let p = GlobalLock(mem) as *mut u8;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    GlobalUnlock(mem);
    !SetClipboardData(fmt, mem as HANDLE).is_null()
}

fn format_id(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { RegisterClipboardFormatW(w.as_ptr()) }
}

/// The CF_HTML wrapper ("HTML Format"), same as the Python app's _cf_html.
fn cf_html(fragment: &str) -> Vec<u8> {
    let (pre, post) = ("<html><body><!--StartFragment-->", "<!--EndFragment--></body></html>");
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n"
        )
    };
    let hlen = head(0, 0, 0, 0).len();
    let start_frag = hlen + pre.len();
    let end_frag = start_frag + fragment.len();
    let end_html = end_frag + post.len();
    let mut out = (head(hlen, end_html, start_frag, end_frag) + pre).into_bytes();
    out.extend_from_slice(fragment.as_bytes());
    out.extend_from_slice(post.as_bytes());
    out.push(0);
    out
}

/// Plain text (what you had copied, put back as it was).
pub fn set_text(text: &str) -> bool {
    set_clipboard(text, None, false)
}

/// Text, an optional HTML version for rich-text apps (lists, bold), and with `private` the marks password
/// managers use: Windows clipboard history (Win+V) and cloud clipboard skip it, and clipboard-monitoring apps
/// are asked to ignore it. Dictation only passes through the clipboard to be pasted.
pub fn set_clipboard(text: &str, html: Option<&str>, private: bool) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    if !open_clipboard() {
        return false;
    }
    unsafe {
        EmptyClipboard();
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let ok = put(CF_UNICODETEXT, bytes);
        if let Some(h) = html {
            put(format_id("HTML Format"), &cf_html(h));
        }
        if private {
            put(format_id("ExcludeClipboardContentFromMonitorProcessing"), &[0; 4]);
            put(format_id("CanIncludeInClipboardHistory"), &[0; 4]); // DWORD 0: not in Win+V history
            put(format_id("CanUploadToCloudClipboard"), &[0; 4]); // DWORD 0: not synced to other devices
        }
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

/// The control with the keyboard focus inside a window (a text box, say). A few microseconds.
pub fn focus_of(hwnd: HWND) -> HWND {
    if hwnd.is_null() {
        return std::ptr::null_mut();
    }
    unsafe {
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, std::ptr::null_mut()), &mut info) != 0 {
            info.hwndFocus
        } else {
            std::ptr::null_mut()
        }
    }
}

fn until_foreground(hwnd: HWND, ms: u64) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while unsafe { GetForegroundWindow() } != hwnd {
        if std::time::Instant::now() > end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

/// Brings a window back to the front, with the text box you were typing in focused again.
/// Only used when you've moved to another window since you started talking. Same steps as the Python app.
fn activate(hwnd: HWND, focus: HWND) -> bool {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    unsafe {
        if hwnd.is_null() || IsWindow(hwnd) == 0 {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        // Windows lets only the app that got the last key press switch windows: this makes it us.
        let mask = [key(0xE8, false), key(0xE8, true)];
        SendInput(2, mask.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        SetForegroundWindow(hwnd);
        if !until_foreground(hwnd, 150) {
            // Second try: borrow the front window's input queue for a moment.
            let me = GetCurrentThreadId();
            let front = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
            let attached = front != 0 && front != me && AttachThreadInput(me, front, 1) != 0;
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            if attached {
                AttachThreadInput(me, front, 0);
            }
            if !until_foreground(hwnd, 300) {
                return false;
            }
        }
        if !focus.is_null() && focus != hwnd && IsWindow(focus) != 0 && focus_of(hwnd) != focus {
            // Classic Windows text boxes are their own little windows: put the cursor back in the one you used.
            let me = GetCurrentThreadId();
            let target = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
            if target != 0 && AttachThreadInput(me, target, 1) != 0 {
                SetFocus(focus);
                AttachThreadInput(me, target, 0);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(30)); // let the app settle before the paste lands
        true
    }
}

/// Waits (up to 1 s) until no modifier key is down, so Ctrl+V isn't read as Ctrl+Shift+V or Win+V.
fn wait_for_modifiers_up() {
    for _ in 0..100 {
        let held = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
            .iter()
            .any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0);
        if !held {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Where the text went.
pub enum Pasted {
    /// Into the window you started in (it was still in front).
    Here,
    /// You'd moved on: switched back to paste, then returned you to where you were.
    WentBack,
    /// The window you started in is gone: the text is on the clipboard only.
    WindowGone,
}

/// Returns where the text went and when Ctrl+V was sent (None if it wasn't).
pub fn paste_into(target: HWND, focus: HWND, text: &str, html: Option<&str>) -> (Pasted, Option<std::time::Instant>) {
    if text.is_empty() {
        return (Pasted::Here, None);
    }
    wait_for_modifiers_up();
    let mut back: HWND = std::ptr::null_mut();
    let now = unsafe { GetForegroundWindow() };
    if !target.is_null() && now != target {
        if !activate(target, focus) {
            set_clipboard(text.trim(), html, true);
            return (Pasted::WindowGone, None);
        }
        back = now;
    }
    let old = get_text();
    if !set_clipboard(text, html, true) {
        crate::log::note("clipboard busy; text not pasted");
        return (Pasted::Here, None);
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    let ctrl_v = [key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)];
    unsafe { SendInput(4, ctrl_v.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    let sent = Some(std::time::Instant::now());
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
    if !back.is_null() && unsafe { IsWindow(back) } != 0 {
        activate(back, std::ptr::null_mut()); // and back to what you were doing
        return (Pasted::WentBack, sent);
    }
    (Pasted::Here, sent)
}
