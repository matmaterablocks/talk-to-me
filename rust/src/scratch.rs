//! The scratchpad: a small notepad window. Talk into it by adding Alt to the talk keys; text also lands here when the
//! window you started talking in has closed. Each dictation is also put on the clipboard.
//! Lives on the hook/UI thread like the pill; other threads only post to it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_APPEND: u32 = WM_APP + 10;
const WM_SHOW: u32 = WM_APP + 11;
const ID_EDIT: usize = 100;
const ID_STATUS: usize = 101;
const ID_COPY: usize = 102;
const ID_CLEAR: usize = 103;
const ID_ONTOP: usize = 104;
const BAR: i32 = 34;
// Edit/button control messages (in windows-sys' Controls module, which this crate doesn't pull in).
const EM_SETSEL: u32 = 0x00B1;
const EM_SCROLLCARET: u32 = 0x00B7;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_SETMARGINS: u32 = 0x00D3;
const EC_LEFTMARGIN: u32 = 1;
const EC_RIGHTMARGIN: u32 = 2;
const BST_CHECKED: u32 = 1;

static WIN: AtomicUsize = AtomicUsize::new(0);
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Adds a dictation to the scratchpad and shows it (without taking focus). Any thread.
pub fn append(text: &str) {
    PENDING.lock().unwrap().push(text.to_string());
    let h = WIN.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_APPEND, 0, 0) };
    }
}

/// Tray: open the scratchpad. Any thread.
pub fn show() {
    let h = WIN.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_SHOW, 0, 0) };
    }
}

unsafe fn child(hwnd: HWND, id: usize) -> HWND {
    GetDlgItem(hwnd, id as i32)
}

unsafe fn set_status(hwnd: HWND, text: &str) {
    let t = wide(text);
    SetWindowTextW(child(hwnd, ID_STATUS), t.as_ptr());
}

unsafe fn edit_text(edit: HWND) -> String {
    let n = GetWindowTextLengthW(edit);
    let mut buf = vec![0u16; n as usize + 1];
    let got = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..got.max(0) as usize])
}

unsafe fn do_append(hwnd: HWND) {
    let items: Vec<String> = std::mem::take(&mut *PENDING.lock().unwrap());
    if items.is_empty() {
        return;
    }
    let edit = child(hwnd, ID_EDIT);
    for text in items {
        let cur = edit_text(edit);
        let mut add = String::new();
        if !cur.is_empty() && !cur.ends_with('\n') {
            add.push('\n');
        }
        add.push_str(text.trim_end_matches(' '));
        if !text.ends_with('\n') {
            add.push('\n');
        }
        let add = wide(&add.replace("\r\n", "\n").replace('\n', "\r\n"));
        let end = GetWindowTextLengthW(edit) as usize;
        SendMessageW(edit, EM_SETSEL, end, end as isize);
        SendMessageW(edit, EM_REPLACESEL, 0, add.as_ptr() as isize);
        SendMessageW(edit, EM_SCROLLCARET, 0, 0);
    }
    if IsWindowVisible(hwnd) == 0 {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    set_status(hwnd, "Copied the last dictation.");
}

unsafe fn layout(hwnd: HWND) {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    let y = h - BAR + 5;
    MoveWindow(child(hwnd, ID_EDIT), 0, 0, w, h - BAR, 1);
    MoveWindow(child(hwnd, ID_STATUS), 8, y + 4, (w - 260).max(40), 20, 1);
    MoveWindow(child(hwnd, ID_ONTOP), w - 244, y, 70, 24, 1);
    MoveWindow(child(hwnd, ID_COPY), w - 168, y, 80, 24, 1);
    MoveWindow(child(hwnd, ID_CLEAR), w - 82, y, 74, 24, 1);
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APPEND => {
            do_append(hwnd);
            0
        }
        WM_SHOW => {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
            0
        }
        WM_SIZE => {
            layout(hwnd);
            0
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE); // closing only hides it; the text stays
            0
        }
        WM_COMMAND => {
            match wp & 0xffff {
                ID_COPY => {
                    let all = edit_text(child(hwnd, ID_EDIT)).replace("\r\n", "\n");
                    crate::paste::set_text(all.trim());
                    set_status(hwnd, "Copied everything.");
                }
                ID_CLEAR => {
                    let empty = wide("");
                    SetWindowTextW(child(hwnd, ID_EDIT), empty.as_ptr());
                    set_status(hwnd, "Each dictation is copied automatically.");
                }
                ID_ONTOP => {
                    let on = SendMessageW(child(hwnd, ID_ONTOP), BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                    let z = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
                    SetWindowPos(hwnd, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Creates the (hidden) scratchpad window. Call on the UI thread, from ui::init.
pub unsafe fn init(inst: HINSTANCE) {
    let class = wide("TalkToMeScratchpad");
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
    wc.hIcon = LoadIconW(inst, 1 as _);
    wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as HBRUSH;
    wc.lpfnWndProc = Some(proc_);
    wc.lpszClassName = class.as_ptr();
    RegisterClassW(&wc);

    // Bottom-right of the main screen's work area, like the Python app.
    let mut work: RECT = std::mem::zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as _, 0);
    let (w, h) = (440, 320);
    let title = wide("Talk To Me scratchpad");
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST,
        class.as_ptr(),
        title.as_ptr(),
        WS_OVERLAPPEDWINDOW,
        work.right - w - 30,
        work.bottom - h - 100,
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
    let mk = |class: &str, text: &str, style: u32, ex: u32, id: usize| {
        let c = wide(class);
        let t = wide(text);
        CreateWindowExW(
            ex,
            c.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            10,
            10,
            hwnd,
            id as HMENU,
            inst,
            std::ptr::null(),
        )
    };
    let edit =
        mk("EDIT", "", (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32 | WS_VSCROLL, WS_EX_CLIENTEDGE, ID_EDIT);
    let status = mk("STATIC", "Each dictation is copied automatically.", 0, 0, ID_STATUS);
    let ontop = mk("BUTTON", "On top", BS_AUTOCHECKBOX as u32, 0, ID_ONTOP);
    let copy = mk("BUTTON", "Copy all", BS_PUSHBUTTON as u32, 0, ID_COPY);
    let clear = mk("BUTTON", "Clear", BS_PUSHBUTTON as u32, 0, ID_CLEAR);
    SendMessageW(ontop, BM_SETCHECK, BST_CHECKED as usize, 0);

    let hdc = GetDC(hwnd);
    let px = |pt: i32| -(pt * GetDeviceCaps(hdc, LOGPIXELSY as i32) / 72);
    let face = wide("Segoe UI");
    let big = CreateFontW(px(11), 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, CLEARTYPE_QUALITY as u32, 0, face.as_ptr());
    let small = CreateFontW(px(9), 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, CLEARTYPE_QUALITY as u32, 0, face.as_ptr());
    ReleaseDC(hwnd, hdc);
    SendMessageW(edit, WM_SETFONT, big as usize, 0);
    SendMessageW(edit, EM_SETMARGINS, (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize, (8 | (8 << 16)) as isize);
    for c in [status, ontop, copy, clear] {
        SendMessageW(c, WM_SETFONT, small as usize, 0);
    }
    layout(hwnd);
    WIN.store(hwnd as usize, Ordering::Relaxed);
    if !PENDING.lock().unwrap().is_empty() {
        PostMessageW(hwnd, WM_APPEND, 0, 0);
    }
}
