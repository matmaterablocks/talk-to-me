//! Tray > More settings > Choose talk keys...: hold the keys you want, let go, click Use these keys.
//! Lives on the UI thread, which is also the keyboard hook's thread. While this window is in front, the hook
//! hands it every key and keeps them from Windows and other apps, so trying Win + H doesn't open anything.

use crate::hotkey::{emit, Event};
use crate::keys::{Recorder, TalkKeys};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::SystemServices::{SS_CENTER, SS_CENTERIMAGE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ID_USE: usize = 1; // IDOK: Enter
const ID_CANCEL: usize = 2; // IDCANCEL: Esc
const ID_KEYS: usize = 100;
const ID_NOTE: usize = 101;
const ID_DEFAULT: usize = 102;
/// Posted by the hook: something was pressed or let go, show it.
const WM_KEYS: u32 = WM_APP + 21;

static WIN: AtomicUsize = AtomicUsize::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);

struct State {
    recorder: Recorder,
    /// What was held, once it's all let go.
    picked: Option<Result<TalkKeys, String>>,
}
static STATE: Mutex<State> = Mutex::new(State { recorder: Recorder::new(), picked: None });

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// From the keyboard hook, for every key: true if this window took it. Costs one flag check while it's closed.
pub fn on_key(vk: u16, down: bool, time: u32) -> bool {
    if !OPEN.load(Ordering::Relaxed) {
        return false;
    }
    let hwnd = WIN.load(Ordering::Relaxed) as HWND;
    let mut st = STATE.lock().unwrap();
    if down {
        if unsafe { GetForegroundWindow() } != hwnd {
            return false;
        }
        // Tab, Enter, Space and Esc by themselves work the buttons (none of them can be talk keys alone).
        if st.recorder.is_empty() && matches!(vk, VK_TAB | VK_RETURN | VK_SPACE | VK_ESCAPE) {
            return false;
        }
        st.recorder.press(vk, time);
    } else {
        // Only the key-ups of presses taken here: Windows has to see the end of every press it saw begin.
        if !st.recorder.is_down(vk) {
            return false;
        }
        if let Some(held) = st.recorder.release(vk) {
            st.picked = Some(TalkKeys::from_held(&held));
        }
    }
    unsafe { PostMessageW(hwnd, WM_KEYS, 0, 0) };
    true
}

/// Tray: open the window. Call on the UI thread.
pub fn show() {
    let hwnd = WIN.load(Ordering::Relaxed) as HWND;
    if hwnd.is_null() {
        return;
    }
    {
        let mut st = STATE.lock().unwrap();
        st.recorder.reset();
        st.picked = None;
    }
    OPEN.store(true, Ordering::Relaxed);
    unsafe {
        refresh(hwnd);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
}

/// For the message loop: lets Tab, Enter and Esc work the buttons.
pub fn dialog_message(msg: &MSG) -> bool {
    OPEN.load(Ordering::Relaxed) && unsafe { IsDialogMessageW(WIN.load(Ordering::Relaxed) as HWND, msg) != 0 }
}

unsafe fn close(hwnd: HWND) {
    OPEN.store(false, Ordering::Relaxed);
    ShowWindow(hwnd, SW_HIDE);
}

/// Whether another program has asked Windows for exactly these keys. (Windows only says so by turning down a
/// second request.) Programs that watch the keyboard themselves can't be seen this way.
unsafe fn in_use(k: &TalkKeys) -> bool {
    let Some(main) = k.main else { return false };
    let mut mods = MOD_NOREPEAT;
    for (on, m) in [(k.ctrl, MOD_CONTROL), (k.win, MOD_WIN), (k.alt, MOD_ALT), (k.shift, MOD_SHIFT)] {
        if on {
            mods |= m;
        }
    }
    const ID: i32 = 0x54; // any number: nothing else here registers one
    if RegisterHotKey(std::ptr::null_mut(), ID, mods, main as u32) != 0 {
        UnregisterHotKey(std::ptr::null_mut(), ID);
        return false;
    }
    GetLastError() == ERROR_HOTKEY_ALREADY_REGISTERED
}

fn describe(k: &TalkKeys, in_use: bool) -> String {
    let taken = match k.normally() {
        Some(what) => format!("These keys normally mean {what}. Talk To Me takes them over while it's running.\r\n"),
        None if in_use => {
            "Another program uses these keys. Talk To Me takes them over while it's running.\r\n".to_string()
        }
        None => String::new(),
    };
    let extras = match (k.shift_is_extra(), k.alt_is_extra()) {
        (true, true) => "While holding them, add Shift to switch Fast / Accurate, or Alt for the scratchpad.",
        (true, false) => "While holding them, add Shift to switch Fast / Accurate. The scratchpad is in the tray menu.",
        (false, true) => "While holding them, add Alt for the scratchpad. Fast / Accurate is in the tray menu.",
        (false, false) => "Fast / Accurate and the scratchpad are in the tray menu.",
    };
    taken + extras
}

unsafe fn refresh(hwnd: HWND) {
    let (keys, note, ok) = {
        let st = STATE.lock().unwrap();
        if !st.recorder.is_empty() {
            (st.recorder.label(), String::new(), false)
        } else {
            match &st.picked {
                None => (
                    crate::hotkey::talk_keys().label(),
                    "These are your talk keys now. Hold the new ones to change them.".into(),
                    false,
                ),
                Some(Ok(k)) => (k.label(), describe(k, in_use(k)), true),
                Some(Err(why)) => ("\u{2014}".into(), why.clone(), false),
            }
        }
    };
    let set = |id: usize, text: &str| {
        // "&" would underline the next letter instead of showing.
        let t = wide(&text.replace('&', "&&"));
        SetWindowTextW(GetDlgItem(hwnd, id as i32), t.as_ptr());
    };
    set(ID_KEYS, &keys);
    set(ID_NOTE, &note);
    EnableWindow(GetDlgItem(hwnd, ID_USE as i32), ok as i32);
}

unsafe fn use_keys(hwnd: HWND, k: TalkKeys) {
    close(hwnd);
    crate::hotkey::set_talk_keys(k);
    emit(Event::TalkKeys(k.stored()));
    crate::ui::flash(&format!("Hold {} to talk", k.label()), crate::ui::CORAL, 2500);
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_KEYS => {
            refresh(hwnd);
            0
        }
        WM_ACTIVATE => {
            // Switched away or back (also after Ctrl+Alt+Del): forget keys whose key-up went elsewhere.
            STATE.lock().unwrap().recorder.reset();
            if OPEN.load(Ordering::Relaxed) {
                refresh(hwnd);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_CLOSE => {
            close(hwnd);
            0
        }
        WM_COMMAND => {
            match wp & 0xffff {
                ID_USE => {
                    let picked = STATE.lock().unwrap().picked.clone();
                    if let Some(Ok(k)) = picked {
                        use_keys(hwnd, k);
                    }
                }
                ID_DEFAULT => use_keys(hwnd, TalkKeys::DEFAULT),
                ID_CANCEL => close(hwnd),
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Creates the (hidden) window. Call on the UI thread, from ui::init.
pub unsafe fn init(inst: HINSTANCE) {
    let class = wide("TalkToMeTalkKeys");
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
    wc.hIcon = LoadIconW(inst, 1 as _);
    wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as HBRUSH;
    wc.lpfnWndProc = Some(proc_);
    wc.lpszClassName = class.as_ptr();
    RegisterClassW(&wc);

    let (w, h) = (480, 290);
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let title = wide("Talk To Me: choose talk keys");
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_CONTROLPARENT,
        class.as_ptr(),
        title.as_ptr(),
        WS_CAPTION | WS_SYSMENU,
        (sw - w) / 2,
        (sh - h) / 3,
        w,
        h,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        inst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        return;
    }
    let hdc = GetDC(hwnd);
    let dpi = GetDeviceCaps(hdc, LOGPIXELSY as i32);
    ReleaseDC(hwnd, hdc);
    let face = wide("Segoe UI");
    let font = |points: i32, weight: i32| {
        CreateFontW(-(points * dpi / 72), 0, 0, 0, weight, 0, 0, 0, 0, 0, 0, CLEARTYPE_QUALITY as u32, 0, face.as_ptr())
    };
    let (small, big) = (font(9, 400), font(18, 600));
    let mk = |class: &str, text: &str, style: u32, id: usize, x: i32, y: i32, cw: i32, ch: i32, font: HFONT| {
        let c = CreateWindowExW(
            if id == ID_KEYS { WS_EX_CLIENTEDGE } else { 0 },
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            cw,
            ch,
            hwnd,
            id as HMENU,
            inst,
            std::ptr::null(),
        );
        SendMessageW(c, WM_SETFONT, font as usize, 0);
    };
    let how = "Hold down the keys you want to talk with, then let go.\r\n\
               Any of Ctrl, Win, Alt and Shift, plus one other key if you like. Or just an F-key.";
    let button = BS_PUSHBUTTON as u32 | WS_TABSTOP;
    mk("STATIC", how, 0, 0, 14, 10, 440, 36, small);
    mk("STATIC", "", SS_CENTER as u32 | SS_CENTERIMAGE as u32, ID_KEYS, 14, 54, 440, 60, big);
    mk("STATIC", "", 0, ID_NOTE, 14, 124, 440, 70, small);
    mk("BUTTON", "Back to Ctrl + Win", button, ID_DEFAULT, 14, 208, 130, 28, small);
    mk("BUTTON", "Cancel", button, ID_CANCEL, 236, 208, 80, 28, small);
    mk("BUTTON", "Use these keys", BS_DEFPUSHBUTTON as u32 | WS_TABSTOP, ID_USE, 324, 208, 130, 28, small);
    WIN.store(hwnd as usize, Ordering::Relaxed);
}

#[cfg(test)]
pub fn in_front() -> bool {
    unsafe { GetForegroundWindow() as usize == WIN.load(Ordering::Relaxed) }
}

/// What the window says: the keys, and the note under them.
#[cfg(test)]
pub fn shown() -> (String, String) {
    let get = |id: usize| unsafe {
        let mut buf = [0u16; 400];
        let c = GetDlgItem(WIN.load(Ordering::Relaxed) as HWND, id as i32);
        let n = GetWindowTextW(c, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n as usize])
    };
    (get(ID_KEYS), get(ID_NOTE))
}

#[cfg(test)]
pub fn press_use() {
    unsafe { SendMessageW(WIN.load(Ordering::Relaxed) as HWND, WM_COMMAND, ID_USE, 0) };
}
