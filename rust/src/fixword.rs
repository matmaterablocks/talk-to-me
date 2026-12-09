//! Tray > Fix a word...: teach Talk To Me a word it keeps getting wrong ("heard -> right" in fixes.txt,
//! optionally also added to words.txt). Same dialog as the Python app's. Lives on the UI thread.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_SHOW: u32 = WM_APP + 20;
const ID_SAVE: usize = 1; // IDOK: Enter
const ID_CLOSE: usize = 2; // IDCANCEL: Esc
const ID_LAST: usize = 100;
const ID_HEARD: usize = 101;
const ID_RIGHT: usize = 102;
const ID_ADD: usize = 103;
const ID_STATUS: usize = 104;
const ID_EDIT_FIXES: usize = 105;
const ID_EDIT_WORDS: usize = 106;
const TIMER_SEL: usize = 1;
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const BST_CHECKED: u32 = 1;

static WIN: AtomicUsize = AtomicUsize::new(0);
/// The last dictation, shown in the dialog.
pub static LAST_TEXT: Mutex<String> = Mutex::new(String::new());
static LAST_SEL: Mutex<(usize, usize)> = Mutex::new((0, 0));

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Tray: open the dialog. Any thread.
pub fn show() {
    let h = WIN.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_SHOW, 0, 0) };
    }
}

/// For the message loop: lets Tab, Enter (Save) and Esc (Close) work in the dialog.
pub fn dialog_message(msg: &MSG) -> bool {
    let h = WIN.load(Ordering::Relaxed) as HWND;
    !h.is_null() && unsafe { IsWindowVisible(h) != 0 && IsDialogMessageW(h, msg) != 0 }
}

unsafe fn item(hwnd: HWND, id: usize) -> HWND {
    GetDlgItem(hwnd, id as i32)
}

unsafe fn get(hwnd: HWND, id: usize) -> String {
    let c = item(hwnd, id);
    let n = GetWindowTextLengthW(c);
    let mut buf = vec![0u16; n as usize + 1];
    let got = GetWindowTextW(c, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..got.max(0) as usize])
}

unsafe fn set(hwnd: HWND, id: usize, text: &str) {
    let t = wide(text);
    SetWindowTextW(item(hwnd, id), t.as_ptr());
}

fn open_file(path: &std::path::Path) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let p = wide(&path.to_string_lossy());
    let open = wide("open");
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            open.as_ptr(),
            p.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
}

/// Selecting a word in the last dictation fills it in (polled: a plain edit box doesn't report selections).
unsafe fn use_selection(hwnd: HWND) {
    let last = item(hwnd, ID_LAST);
    let (mut a, mut b) = (0u32, 0u32);
    SendMessageW(last, EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
    let sel = (a as usize, b as usize);
    {
        let mut prev = LAST_SEL.lock().unwrap();
        if *prev == sel || a == b {
            *prev = sel;
            return;
        }
        *prev = sel;
    }
    let text: Vec<u16> = get(hwnd, ID_LAST).encode_utf16().collect();
    let (a, b) = (sel.0.min(text.len()), sel.1.min(text.len()));
    let picked = String::from_utf16_lossy(&text[a..b]);
    let picked = picked.trim_matches(|c: char| " ,.;:!?\"'\r\n".contains(c));
    if picked.is_empty() {
        return;
    }
    set(hwnd, ID_HEARD, picked);
    if get(hwnd, ID_RIGHT).is_empty() {
        set(hwnd, ID_RIGHT, picked);
    }
    let right = item(hwnd, ID_RIGHT);
    SetFocus(right);
    SendMessageW(right, EM_SETSEL, 0, -1);
}

unsafe fn save(hwnd: HWND) {
    let (heard, right) = (get(hwnd, ID_HEARD), get(hwnd, ID_RIGHT));
    let (heard, right) = (heard.trim(), right.trim());
    if heard.is_empty() || right.is_empty() {
        set(hwnd, ID_STATUS, "Fill in both boxes.");
        return;
    }
    let add = SendMessageW(item(hwnd, ID_ADD), BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
    if let Some(l) = crate::text::LISTS.get() {
        l.add_fix(heard, right, add);
    }
    set(hwnd, ID_STATUS, &format!("Saved. \u{201c}{heard}\u{201d} will now be typed as \u{201c}{right}\u{201d}."));
    set(hwnd, ID_HEARD, "");
    set(hwnd, ID_RIGHT, "");
    SetFocus(item(hwnd, ID_HEARD));
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SHOW => {
            let last = LAST_TEXT.lock().unwrap().trim().replace('\n', "\r\n");
            set(hwnd, ID_LAST, if last.is_empty() { "(nothing dictated yet)" } else { &last });
            *LAST_SEL.lock().unwrap() = (0, 0);
            for id in [ID_HEARD, ID_RIGHT, ID_STATUS] {
                set(hwnd, id, "");
            }
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
            SetFocus(item(hwnd, ID_HEARD));
            SetTimer(hwnd, TIMER_SEL, 200, None);
            0
        }
        WM_TIMER if wp == TIMER_SEL => {
            use_selection(hwnd);
            0
        }
        WM_CLOSE => {
            KillTimer(hwnd, TIMER_SEL);
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_COMMAND => {
            match wp & 0xffff {
                ID_SAVE => save(hwnd),
                ID_CLOSE => {
                    KillTimer(hwnd, TIMER_SEL);
                    ShowWindow(hwnd, SW_HIDE);
                }
                ID_EDIT_FIXES => {
                    if let Some(l) = crate::text::LISTS.get() {
                        open_file(&l.fixes_path);
                    }
                }
                ID_EDIT_WORDS => {
                    if let Some(l) = crate::text::LISTS.get() {
                        open_file(&l.words_path);
                    }
                }
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Creates the (hidden) dialog. Call on the UI thread, from ui::init.
pub unsafe fn init(inst: HINSTANCE) {
    let class = wide("TalkToMeFixWord");
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
    wc.hIcon = LoadIconW(inst, 1 as _);
    wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as HBRUSH;
    wc.lpfnWndProc = Some(proc_);
    wc.lpszClassName = class.as_ptr();
    RegisterClassW(&wc);

    let (w, h) = (500, 330);
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let title = wide("Talk To Me: fix a word");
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
    let mk = |class: &str, text: &str, style: u32, ex: u32, id: usize, x: i32, y: i32, cw: i32, ch: i32| {
        let c = wide(class);
        let t = wide(text);
        CreateWindowExW(
            ex,
            c.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            cw,
            ch,
            hwnd,
            id as HMENU,
            inst,
            std::ptr::null(),
        )
    };
    let es_multi = (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32 | WS_VSCROLL;
    let mut ctrls = vec![
        mk("STATIC", "Your last dictation (select the wrong word to fill it in):", 0, 0, 0, 14, 10, 460, 18),
        mk("EDIT", "", es_multi | WS_TABSTOP, WS_EX_CLIENTEDGE, ID_LAST, 14, 30, 456, 72),
        mk("STATIC", "Whisper wrote:", 0, 0, 0, 14, 116, 110, 18),
        mk("EDIT", "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, WS_EX_CLIENTEDGE, ID_HEARD, 130, 112, 340, 24),
        mk("STATIC", "It should be:", 0, 0, 0, 14, 148, 110, 18),
        mk("EDIT", "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, WS_EX_CLIENTEDGE, ID_RIGHT, 130, 144, 340, 24),
        mk(
            "BUTTON",
            "Also add it to my word list (helps Whisper hear it right)",
            BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
            0,
            ID_ADD,
            14,
            178,
            456,
            22,
        ),
        mk("STATIC", "", 0, 0, ID_STATUS, 14, 206, 456, 18),
        mk("BUTTON", "Edit fixes", BS_PUSHBUTTON as u32 | WS_TABSTOP, 0, ID_EDIT_FIXES, 14, 240, 80, 28),
        mk("BUTTON", "Edit word list", BS_PUSHBUTTON as u32 | WS_TABSTOP, 0, ID_EDIT_WORDS, 100, 240, 100, 28),
        mk("BUTTON", "Close", BS_PUSHBUTTON as u32 | WS_TABSTOP, 0, ID_CLOSE, 300, 240, 80, 28),
        mk("BUTTON", "Save", BS_DEFPUSHBUTTON as u32 | WS_TABSTOP, 0, ID_SAVE, 390, 240, 80, 28),
    ];
    ctrls.retain(|c| !c.is_null());
    SendMessageW(item(hwnd, ID_ADD), BM_SETCHECK, BST_CHECKED as usize, 0);
    let hdc = GetDC(hwnd);
    let size = -(9 * GetDeviceCaps(hdc, LOGPIXELSY as i32) / 72);
    ReleaseDC(hwnd, hdc);
    let face = wide("Segoe UI");
    let font = CreateFontW(size, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, CLEARTYPE_QUALITY as u32, 0, face.as_ptr());
    for c in ctrls {
        SendMessageW(c, WM_SETFONT, font as usize, 0);
    }
    WIN.store(hwnd as usize, Ordering::Relaxed);
}
