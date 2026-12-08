//! The Listening pill (bottom-centre of the screen you're working on, never takes focus) and the tray icon.
//! Both live on the hook thread, whose message loop drives them. Other threads only post messages,
//! so showing the pill never makes the keyboard hook or transcription wait.

use crate::hotkey::{emit, Event};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CORAL: u32 = 0xff6a3d;
pub const BLUE: u32 = 0x3b82f6;
pub const AMBER: u32 = 0xf5a524;
pub const GREEN: u32 = 0x22c55e;
pub const WHITE: u32 = 0xffffff;

const WM_PILL: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TIMER_HIDE: usize = 1;
const BG: u32 = 0x1f1f1f;

static PILL: AtomicUsize = AtomicUsize::new(0);
static TRAY: AtomicUsize = AtomicUsize::new(0);

struct PillState {
    text: Vec<u16>,
    color: u32,
    visible: bool,
    hide_after_ms: u32,
}
static STATE: Mutex<PillState> =
    Mutex::new(PillState { text: Vec::new(), color: CORAL, visible: false, hide_after_ms: 0 });

/// What the tray menu shows as checked; the worker thread keeps it current.
#[derive(Clone, Copy)]
pub struct Status {
    pub fast: bool,
    pub full_accurate: bool,
    pub has_accurate: bool,
    pub double_tap: bool,
    pub same_window: bool,
    pub live_preview: bool,
    pub voice_formatting: bool,
    pub voice_punctuation: bool,
    pub auto_lists: bool,
    pub paused: bool,
}
pub static STATUS: Mutex<Status> = Mutex::new(Status {
    fast: false,
    full_accurate: false,
    has_accurate: false,
    double_tap: true,
    same_window: true,
    live_preview: true,
    voice_formatting: true,
    voice_punctuation: true,
    auto_lists: true,
    paused: false,
});

/// Settings the tray flips on and off.
#[derive(Clone, Copy, Debug)]
pub enum Setting {
    FullAccurate,
    DoubleTap,
    SameWindow,
    LivePreview,
    VoiceFormatting,
    VoicePunctuation,
    AutoLists,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// 0xRRGGBB -> COLORREF (0x00BBGGRR)
fn rgb(c: u32) -> COLORREF {
    ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff)
}

fn post(show: bool, text: &str, color: u32, hide_after_ms: u32) {
    {
        let mut s = STATE.lock().unwrap();
        s.text = text.encode_utf16().collect();
        s.color = color;
        s.visible = show;
        s.hide_after_ms = hide_after_ms;
    }
    let h = PILL.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_PILL, 0, 0) };
    }
}

pub fn show(text: &str, color: u32) {
    post(true, text, color, 0);
}
/// Shows the pill for a moment, then hides it.
pub fn flash(text: &str, color: u32, ms: u32) {
    post(true, text, color, ms);
}
pub fn hide() {
    post(false, "", CORAL, 0);
}

unsafe fn font(hdc: HDC) -> HFONT {
    let size = -(11 * GetDeviceCaps(hdc, LOGPIXELSY as i32) / 72);
    let face = wide("Segoe UI");
    CreateFontW(size, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, CLEARTYPE_QUALITY as u32, 0, face.as_ptr())
}

unsafe fn place(hwnd: HWND) {
    let (text, hide_ms) = {
        let s = STATE.lock().unwrap();
        if !s.visible {
            KillTimer(hwnd, TIMER_HIDE);
            ShowWindow(hwnd, SW_HIDE);
            return;
        }
        (s.text.clone(), s.hide_after_ms)
    };
    let hdc = GetDC(hwnd);
    let f = font(hdc);
    let old = SelectObject(hdc, f as _);
    let mut size = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(hdc, text.as_ptr(), text.len() as i32, &mut size);
    SelectObject(hdc, old);
    DeleteObject(f as _);
    ReleaseDC(hwnd, hdc);
    let (w, h) = (size.cx + 28, size.cy + 12);
    // The monitor you're working on, just above its taskbar.
    let mon = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(mon, &mut mi);
    let r = mi.rcWork;
    let (x, y) = ((r.left + r.right - w) / 2, r.bottom - h - 32);
    SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, h, h), 0);
    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(hwnd, std::ptr::null(), 1);
    KillTimer(hwnd, TIMER_HIDE);
    if hide_ms > 0 {
        SetTimer(hwnd, TIMER_HIDE, hide_ms, None);
    }
}

unsafe extern "system" fn pill_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PILL => {
            place(hwnd);
            0
        }
        WM_TIMER if wp == TIMER_HIDE => {
            KillTimer(hwnd, TIMER_HIDE);
            STATE.lock().unwrap().visible = false;
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let bg = CreateSolidBrush(rgb(BG));
            FillRect(hdc, &rc, bg);
            DeleteObject(bg as _);
            let (mut text, color) = {
                let s = STATE.lock().unwrap();
                (s.text.clone(), s.color)
            };
            let f = font(hdc);
            let old = SelectObject(hdc, f as _);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, rgb(color));
            DrawTextW(hdc, text.as_mut_ptr(), text.len() as i32, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SelectObject(hdc, old);
            DeleteObject(f as _);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// Tray menu command ids
const CMD_ACCURATE: usize = 1;
const CMD_FAST: usize = 2;
const CMD_FULL: usize = 3;
const CMD_SETTINGS: usize = 4;
const CMD_DOUBLE_TAP: usize = 5;
const CMD_SCRATCH: usize = 6;
const CMD_SAME_WINDOW: usize = 7;
const CMD_QUIT: usize = 9;
const CMD_FORMATTING: usize = 10;
const CMD_PUNCTUATION: usize = 11;
const CMD_AUTO_LISTS: usize = 12;
const CMD_FIX_WORD: usize = 13;
const CMD_EDIT_WORDS: usize = 14;
const CMD_EDIT_FIXES: usize = 15;
const CMD_PAUSED: usize = 16;
const CMD_LIVE_PREVIEW: usize = 18;
const CMD_LOG: usize = 17;

/// What you can say (same list as the Python app's tray).
const VOICE_HINTS: [(&str, &str); 11] = [
    ("\"new line\" / \"new paragraph\"", "Line breaks"),
    ("\"bullet list\" ... \"end list\"", "Bulleted list"),
    ("\"bullet\" before each item", "One bullet per item"),
    ("\"numbered list\" ... \"end list\"", "1. 2. 3. list"),
    ("\"first\" ... \"second\" ... \"third\"", "1. 2. 3. list"),
    ("\"bold\" ... \"end bold\"", "Bold text"),
    ("\"open paren\" ... \"close paren\"", "( )"),
    ("\"open quote\" ... \"close quote\"", "\" \""),
    ("\"semicolon\" / \"colon\"", "; :"),
    ("\"dash\" / \"hyphen\"", "\u{2014} -"),
    ("\"question mark\" / \"comma\" / \"period\"", "? , ."),
];

unsafe fn open_path(path: &std::path::Path) {
    let p = wide(&path.to_string_lossy());
    let open = wide("open");
    ShellExecuteW(std::ptr::null_mut(), open.as_ptr(), p.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
}

unsafe fn tray_menu(hwnd: HWND) {
    let st = STATUS.lock().map(|s| *s).unwrap_or(Status {
        fast: false,
        full_accurate: false,
        has_accurate: false,
        double_tap: true,
        same_window: true,
        live_preview: true,
        voice_formatting: true,
        voice_punctuation: true,
        auto_lists: true,
        paused: false,
    });
    // Same layout as the Python app: everyday items on top, tuning knobs under More settings.
    let m = CreatePopupMenu();
    let speed = CreatePopupMenu();
    let voice = CreatePopupMenu();
    let words = CreatePopupMenu();
    let more = CreatePopupMenu();
    let item = |menu: HMENU, id: usize, label: &str, checked: bool, enabled: bool| {
        let mut flags = MF_STRING;
        if checked {
            flags |= MF_CHECKED;
        }
        if !enabled {
            flags |= MF_GRAYED;
        }
        let l = wide(label);
        AppendMenuW(menu, flags, id, l.as_ptr());
    };
    let submenu = |label: &str, sub: HMENU| {
        let l = wide(label);
        AppendMenuW(m, MF_POPUP, sub as usize, l.as_ptr());
    };
    let separator = |menu: HMENU| {
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    };
    item(m, 0, "Hold Ctrl + Win to talk", false, false);
    if st.double_tap {
        item(m, 0, "Double-tap Ctrl + Win: hands-free (any key pastes)", false, false);
    }
    item(speed, CMD_ACCURATE, "Accurate (short phrases go through Fast)", !st.fast, st.has_accurate);
    item(speed, CMD_FAST, "Fast", st.fast, true);
    submenu("Speed (Ctrl+Win+Shift)", speed);
    item(m, CMD_PAUSED, "Paused", st.paused, true);
    separator(m);
    item(voice, CMD_FORMATTING, "Voice formatting (bullets, bold)", st.voice_formatting, true);
    item(voice, CMD_PUNCTUATION, "Spoken punctuation (semicolon, parentheses)", st.voice_punctuation, true);
    item(voice, CMD_AUTO_LISTS, "Auto lists from first, second, third", st.auto_lists, true);
    separator(voice);
    item(voice, 0, "What you can say:", false, false);
    for (say, does) in VOICE_HINTS {
        item(voice, 0, &format!("{say}  \u{2192}  {does}"), false, false);
    }
    submenu("Voice commands", voice);
    item(m, CMD_FIX_WORD, "Fix a word...", false, true);
    item(words, CMD_EDIT_WORDS, "Edit word list (names, jargon)", false, true);
    item(words, CMD_EDIT_FIXES, "Edit auto-fixes", false, true);
    submenu("My words", words);
    item(m, CMD_SCRATCH, "Scratchpad (hold Ctrl+Win+Alt)", false, true);
    separator(m);
    item(more, CMD_FULL, "Full accurate (Accurate for short phrases too)", st.full_accurate, st.has_accurate);
    item(more, CMD_DOUBLE_TAP, "Double-tap Ctrl + Win for hands-free", st.double_tap, true);
    item(more, CMD_SAME_WINDOW, "Paste back where I started talking", st.same_window, true);
    item(more, CMD_LIVE_PREVIEW, "Show words as I talk (takes over 20 s)", st.live_preview, true);
    separator(more);
    item(more, CMD_SETTINGS, "Edit settings file (restart to apply)", false, true);
    item(more, CMD_LOG, "Open log", false, true);
    submenu("More settings", more);
    separator(m);
    item(m, CMD_QUIT, "Quit Talk To Me", false, true);
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd); // so the menu closes when you click elsewhere
    let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null()) as usize;
    DestroyMenu(m); // also destroys the submenus
    let lists = crate::text::LISTS.get();
    match cmd {
        CMD_ACCURATE => emit(Event::SetFast(false)),
        CMD_FAST => emit(Event::SetFast(true)),
        CMD_FULL => emit(Event::Flip(Setting::FullAccurate)),
        CMD_DOUBLE_TAP => {
            crate::hotkey::set_double_tap(!st.double_tap); // this is the hook's own thread
            emit(Event::Flip(Setting::DoubleTap));
        }
        CMD_SAME_WINDOW => emit(Event::Flip(Setting::SameWindow)),
        CMD_LIVE_PREVIEW => emit(Event::Flip(Setting::LivePreview)),
        CMD_FORMATTING => emit(Event::Flip(Setting::VoiceFormatting)),
        CMD_PUNCTUATION => emit(Event::Flip(Setting::VoicePunctuation)),
        CMD_AUTO_LISTS => emit(Event::Flip(Setting::AutoLists)),
        CMD_PAUSED => {
            crate::hotkey::set_paused(!st.paused);
            if let Ok(mut s) = STATUS.lock() {
                s.paused = !st.paused;
            }
            set_tray_tip(if !st.paused {
                "Talk To Me \u{2014} paused"
            } else if st.fast {
                "Talk To Me \u{2014} Fast"
            } else {
                "Talk To Me \u{2014} Accurate"
            });
        }
        CMD_FIX_WORD => crate::fixword::show(),
        CMD_EDIT_WORDS => {
            if let Some(l) = lists {
                open_path(&l.words_path);
            }
        }
        CMD_EDIT_FIXES => {
            if let Some(l) = lists {
                open_path(&l.fixes_path);
            }
        }
        CMD_SCRATCH => crate::scratch::show(),
        CMD_SETTINGS => open_path(&crate::config::app_dir().join("config.json")),
        CMD_LOG => open_path(&crate::config::app_dir().join("talktome-rs.log")),
        CMD_QUIT => {
            remove_tray();
            std::process::exit(0);
        }
        _ => {}
    }
}

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

pub fn set_tray_tip(tip: &str) {
    let h = TRAY.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    unsafe {
        let mut nid = tray_data(h as HWND);
        nid.uFlags = NIF_TIP;
        for (d, c) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *d = c;
        }
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn remove_tray() {
    let h = TRAY.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let nid = tray_data(h as HWND);
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TRAY {
        let ev = (lp & 0xffff) as u32;
        if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
            tray_menu(hwnd);
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Creates the pill and tray icon. Call on the thread that runs the message loop.
pub fn init() {
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let pill_class = wide("TalkToMePill");
        let tray_class = wide("TalkToMeTray");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.hInstance = inst;
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.lpfnWndProc = Some(pill_proc);
        wc.lpszClassName = pill_class.as_ptr();
        RegisterClassW(&wc);
        wc.lpfnWndProc = Some(tray_proc);
        wc.lpszClassName = tray_class.as_ptr();
        RegisterClassW(&wc);

        let title = wide("Talk To Me");
        let pill = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            pill_class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            10,
            10,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        SetLayeredWindowAttributes(pill, 0, 235, LWA_ALPHA); // ~0.92 like the Python pill
        PILL.store(pill as usize, Ordering::Relaxed);
        PostMessageW(pill, WM_PILL, 0, 0); // anything shown before the window existed

        let tray = CreateWindowExW(
            0,
            tray_class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        TRAY.store(tray as usize, Ordering::Relaxed);
        let mut nid = tray_data(tray);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = LoadIconW(inst, 1 as _); // embedded talktome.ico (build.rs)
        if nid.hIcon.is_null() {
            nid.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        }
        for (d, c) in nid.szTip.iter_mut().zip("Talk To Me".encode_utf16()) {
            *d = c;
        }
        Shell_NotifyIconW(NIM_ADD, &nid);
        crate::scratch::init(inst);
        crate::fixword::init(inst);
    }
}
