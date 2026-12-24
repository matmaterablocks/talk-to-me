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
    /// Showing the live preview: a click opens the panel with everything heard so far.
    clickable: bool,
}
static STATE: Mutex<PillState> =
    Mutex::new(PillState { text: Vec::new(), color: CORAL, visible: false, hide_after_ms: 0, clickable: false });

const WM_PANEL: u32 = WM_APP + 3;
static PANEL: AtomicUsize = AtomicUsize::new(0);
/// The live preview panel: the whole take so far, word-wrapped, scrolled with the mouse wheel.
struct PanelState {
    text: Vec<u16>,
    open: bool,
    /// Pixels scrolled from the top, the text's full height, and the visible height.
    scroll: i32,
    content: i32,
    view: i32,
    line: i32,
}
static PANEL_STATE: Mutex<PanelState> =
    Mutex::new(PanelState { text: Vec::new(), open: false, scroll: 0, content: 0, view: 0, line: 20 });

/// What the tray menu shows as checked; the worker thread keeps it current.
#[derive(Clone, Copy)]
pub struct Status {
    pub fast: bool,
    /// The small model in use is Light, not Fast.
    pub light: bool,
    /// No graphics card in use: Fast or Light only.
    pub cpu_only: bool,
    pub full_accurate: bool,
    pub has_accurate: bool,
    pub double_tap: bool,
    pub same_window: bool,
    pub live_preview: bool,
    pub voice_formatting: bool,
    pub voice_punctuation: bool,
    pub auto_lists: bool,
    pub paused: bool,
    pub auto_update: bool,
}
impl Status {
    /// The tray icon's hover text.
    pub fn tip(&self) -> &'static str {
        match (self.paused, self.fast, self.light) {
            (true, ..) => "Talk To Me \u{2014} paused",
            (_, true, true) => "Talk To Me \u{2014} Light",
            (_, true, _) => "Talk To Me \u{2014} Fast",
            _ => "Talk To Me \u{2014} Accurate",
        }
    }
}
pub static STATUS: Mutex<Status> = Mutex::new(Status {
    fast: false,
    light: false,
    cpu_only: false,
    full_accurate: false,
    has_accurate: false,
    double_tap: true,
    same_window: true,
    live_preview: true,
    voice_formatting: true,
    voice_punctuation: true,
    auto_lists: true,
    paused: false,
    auto_update: false,
});
/// Why Accurate isn't there yet ("downloading 42%", "needs a graphics card"); empty once it is.
pub static ACCURATE_NOTE: Mutex<String> = Mutex::new(String::new());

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
    AutoUpdate,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// 0xRRGGBB -> COLORREF (0x00BBGGRR)
fn rgb(c: u32) -> COLORREF {
    ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff)
}

fn post(show: bool, text: &str, color: u32, hide_after_ms: u32) {
    post_pill(show, text, color, hide_after_ms, false);
}

fn post_pill(show: bool, text: &str, color: u32, hide_after_ms: u32, clickable: bool) {
    {
        let mut s = STATE.lock().unwrap();
        s.text = text.encode_utf16().collect();
        s.color = color;
        s.visible = show;
        s.hide_after_ms = hide_after_ms;
        s.clickable = clickable;
    }
    let h = PILL.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_PILL, 0, 0) };
    }
}

/// Live preview: `line` in the pill (the last few words), `full` in the panel a click on the pill opens.
pub fn show_preview(line: &str, full: &str) {
    PANEL_STATE.lock().unwrap().text = full.encode_utf16().collect();
    post_pill(true, line, WHITE, 0, true);
    let h = PANEL.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_PANEL, 0, 0) };
    }
}

/// True when the mouse is over the pill or the preview panel (a click there isn't a "stop" click).
pub fn mouse_on_overlay() -> bool {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) == 0 {
            return false;
        }
        let w = GetAncestor(WindowFromPoint(pt), GA_ROOT) as usize;
        w != 0 && (w == PILL.load(Ordering::Relaxed) || w == PANEL.load(Ordering::Relaxed))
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

/// DrawTextW that never hands Windows a dangling pointer: an empty Rust Vec's pointer isn't a real
/// address, and user32 reads it even when the count is 0 (that crashed the app at start, 12/8).
unsafe fn draw_text(hdc: HDC, text: &[u16], rc: &mut RECT, flags: u32) -> i32 {
    let mut buf: Vec<u16> = Vec::with_capacity(text.len() + 1);
    buf.extend_from_slice(text);
    buf.push(0);
    DrawTextW(hdc, buf.as_mut_ptr(), text.len() as i32, rc, flags)
}

unsafe fn place(hwnd: HWND) {
    let (text, hide_ms, clickable) = {
        let s = STATE.lock().unwrap();
        (s.text.clone(), s.hide_after_ms, s.visible && s.clickable)
    };
    // Click-through, except while it shows the live preview.
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let want = if clickable { ex & !(WS_EX_TRANSPARENT as isize) } else { ex | WS_EX_TRANSPARENT as isize };
    if want != ex {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
    }
    if !clickable {
        let was_open = std::mem::replace(&mut PANEL_STATE.lock().unwrap().open, false);
        if was_open {
            ShowWindow(PANEL.load(Ordering::Relaxed) as HWND, SW_HIDE);
        }
    }
    if !STATE.lock().unwrap().visible {
        KillTimer(hwnd, TIMER_HIDE);
        ShowWindow(hwnd, SW_HIDE);
        return;
    }
    let hdc = GetDC(hwnd);
    let f = font(hdc);
    let old = SelectObject(hdc, f as _);
    let mut size = SIZE { cx: 0, cy: 0 };
    let mut z = text.clone();
    z.push(0); // a real pointer even when the text is empty
    GetTextExtentPoint32W(hdc, z.as_ptr(), text.len() as i32, &mut size);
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
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT, // clicks never take focus from your app
        WM_SETCURSOR if STATE.lock().unwrap().clickable => {
            SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_HAND));
            1
        }
        WM_LBUTTONUP if STATE.lock().unwrap().clickable => {
            let open = {
                let mut p = PANEL_STATE.lock().unwrap();
                p.open = !p.open;
                p.scroll = i32::MAX; // open at the newest words
                p.open
            };
            let panel = PANEL.load(Ordering::Relaxed) as HWND;
            if open {
                layout_panel(panel);
            } else {
                ShowWindow(panel, SW_HIDE);
            }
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
            let (text, color) = {
                let s = STATE.lock().unwrap();
                (s.text.clone(), s.color)
            };
            let f = font(hdc);
            let old = SelectObject(hdc, f as _);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, rgb(color));
            draw_text(hdc, &text, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SelectObject(hdc, old);
            DeleteObject(f as _);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn dpi_scale(hdc: HDC) -> f32 {
    unsafe { GetDeviceCaps(hdc, LOGPIXELSY as i32) as f32 / 96.0 }
}

/// Sizes the panel to its text (up to half the screen's height) just above the pill, keeping your scroll
/// position unless you were at the bottom, where it follows the newest words.
unsafe fn layout_panel(hwnd: HWND) {
    if hwnd.is_null() || !PANEL_STATE.lock().unwrap().open {
        return;
    }
    let pill = PILL.load(Ordering::Relaxed) as HWND;
    let mut pr: RECT = std::mem::zeroed();
    GetWindowRect(pill, &mut pr);
    let mon = MonitorFromWindow(pill, MONITOR_DEFAULTTOPRIMARY);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(mon, &mut mi);
    let work = mi.rcWork;
    let hdc = GetDC(hwnd);
    let scale = dpi_scale(hdc);
    let pad = (14.0 * scale) as i32;
    let w = ((640.0 * scale) as i32).min(work.right - work.left - 40);
    let text = PANEL_STATE.lock().unwrap().text.clone();
    let f = font(hdc);
    let old = SelectObject(hdc, f as _);
    let mut rc = RECT { left: 0, top: 0, right: w - 2 * pad - (6.0 * scale) as i32, bottom: 0 };
    draw_text(hdc, &text, &mut rc, DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
    SelectObject(hdc, old);
    DeleteObject(f as _);
    ReleaseDC(hwnd, hdc);
    let content = rc.bottom - rc.top;
    let max_h = (pr.top - work.top) / 2;
    let h = (content + 2 * pad).min(max_h).max(2 * pad + 10);
    {
        let mut p = PANEL_STATE.lock().unwrap();
        let view = h - 2 * pad;
        let at_bottom = p.scroll >= p.content - p.view - 4;
        p.content = content;
        p.view = view;
        p.line = (20.0 * scale) as i32;
        let max_scroll = (content - view).max(0);
        p.scroll = if at_bottom { max_scroll } else { p.scroll.clamp(0, max_scroll) };
    }
    let x = (pr.left + pr.right - w) / 2;
    let y = pr.top - h - (8.0 * scale) as i32;
    let r = (16.0 * scale) as i32;
    SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r), 0);
    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PANEL => {
            layout_panel(hwnd);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xffff) as u16 as i16 as i32;
            {
                let mut p = PANEL_STATE.lock().unwrap();
                let max_scroll = (p.content - p.view).max(0);
                p.scroll = (p.scroll - delta * p.line * 3 / 120).clamp(0, max_scroll);
                // 3 lines a notch
            }
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONUP => {
            // Click the panel to close it again.
            PANEL_STATE.lock().unwrap().open = false;
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            // Draw off-screen first so scrolling doesn't flicker.
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
            let old_bmp = SelectObject(mem, bmp as _);
            let bg = CreateSolidBrush(rgb(BG));
            FillRect(mem, &rc, bg);
            DeleteObject(bg as _);
            let scale = dpi_scale(hdc);
            let pad = (14.0 * scale) as i32;
            let (text, scroll, content, view) = {
                let p = PANEL_STATE.lock().unwrap();
                (p.text.clone(), p.scroll, p.content, p.view)
            };
            let f = font(mem);
            let old = SelectObject(mem, f as _);
            SetBkMode(mem, TRANSPARENT as i32);
            SetTextColor(mem, rgb(0xececf0));
            let clip = CreateRectRgn(pad, pad, rc.right - pad, rc.bottom - pad);
            SelectClipRgn(mem, clip);
            let mut tr = RECT {
                left: pad,
                top: pad - scroll,
                right: rc.right - pad - (6.0 * scale) as i32,
                bottom: pad - scroll + content + 4,
            };
            draw_text(mem, &text, &mut tr, DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
            SelectClipRgn(mem, std::ptr::null_mut());
            DeleteObject(clip as _);
            if content > view && view > 0 {
                // A thin scroll indicator on the right (scroll with the mouse wheel).
                let track = rc.bottom - 2 * pad;
                let bar_h = (track * view / content).max((20.0 * scale) as i32);
                let top = pad + (track - bar_h) * scroll / (content - view).max(1);
                let x = rc.right - (8.0 * scale) as i32;
                let thumb = CreateSolidBrush(rgb(0x6b6b70));
                let br = RECT { left: x, top, right: x + (3.0 * scale).max(2.0) as i32, bottom: top + bar_h };
                FillRect(mem, &br, thumb);
                DeleteObject(thumb as _);
            }
            SelectObject(mem, old);
            DeleteObject(f as _);
            BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old_bmp);
            DeleteObject(bmp as _);
            DeleteDC(mem);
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
const CMD_CHECK_UPDATES: usize = 19;
const CMD_INSTALL_UPDATE: usize = 20;
const CMD_AUTO_UPDATE: usize = 21;
const CMD_LOG: usize = 17;
const CMD_SAVE_TAKE: usize = 22;
const CMD_RESTART: usize = 23;
const CMD_LIGHT: usize = 24;
const CMD_TALK_KEYS: usize = 25;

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
        light: false,
        cpu_only: false,
        full_accurate: false,
        has_accurate: false,
        double_tap: true,
        same_window: true,
        live_preview: true,
        voice_formatting: true,
        voice_punctuation: true,
        auto_lists: true,
        paused: false,
        auto_update: false,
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
    let talk = crate::hotkey::talk_keys(); // this is the hook's own thread
    let keys = talk.label();
    // "Speed (Ctrl+Win+Shift)": only when Shift / Alt aren't talk keys themselves.
    let plus = |name: &str, extra: &str, free: bool| match free {
        true => format!("{name} ({}+{extra})", keys.replace(" + ", "+")),
        false => name.to_string(),
    };
    item(m, 0, &format!("Hold {keys} to talk"), false, false);
    if st.double_tap {
        item(m, 0, &format!("Double-tap {keys}: hands-free (any key pastes)"), false, false);
    }
    let note = ACCURATE_NOTE.lock().map(|n| n.clone()).unwrap_or_default();
    let accurate_label = if st.has_accurate || note.is_empty() {
        "Accurate (short phrases go through Fast)".to_string()
    } else {
        format!("Accurate ({note})")
    };
    item(speed, CMD_ACCURATE, &accurate_label, !st.fast, st.has_accurate);
    if st.cpu_only {
        item(speed, CMD_FAST, "Fast (fewer mistakes)", !st.light, true);
        item(speed, CMD_LIGHT, "Light (quickest, for tablets and slower PCs)", st.light, true);
    } else {
        item(speed, CMD_FAST, "Fast", st.fast, true);
    }
    submenu(&plus("Speed", "Shift", talk.shift_is_extra()), speed);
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
    item(m, CMD_SCRATCH, &plus("Scratchpad", "Alt", talk.alt_is_extra()), false, true);
    separator(m);
    item(more, CMD_TALK_KEYS, &format!("Choose talk keys ({keys})..."), false, true);
    separator(more);
    item(more, CMD_FULL, "Full accurate (Accurate for short phrases too)", st.full_accurate, st.has_accurate);
    item(more, CMD_DOUBLE_TAP, &format!("Double-tap {keys} for hands-free"), st.double_tap, true);
    item(more, CMD_SAME_WINDOW, "Paste back where I started talking", st.same_window, true);
    item(more, CMD_LIVE_PREVIEW, "Show words as I talk (takes over 20 s)", st.live_preview, true);
    separator(more);
    let updates = crate::update::mode();
    if updates > 0 {
        item(more, CMD_CHECK_UPDATES, "Check for updates", false, true);
    }
    if updates > 1 {
        item(more, CMD_AUTO_UPDATE, "Install updates automatically", st.auto_update, true);
    }
    separator(more);
    item(more, CMD_SETTINGS, "Edit settings file (restart to apply)", false, true);
    item(more, CMD_LOG, "Open log", false, true);
    item(more, CMD_SAVE_TAKE, "Save my last recording (to send for help)", false, true);
    submenu("More settings", more);
    separator(m);
    let ready = crate::update::READY.lock().ok().and_then(|r| r.clone());
    if let Some(v) = &ready {
        item(m, CMD_INSTALL_UPDATE, &format!("Install update {v} (restarts Talk To Me)"), false, true);
    }
    item(m, 0, &format!("Talk To Me {}", crate::update::VERSION), false, false);
    item(m, CMD_RESTART, "Restart Talk To Me", false, true);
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
        CMD_LIGHT => emit(Event::SetLight),
        CMD_FULL => emit(Event::Flip(Setting::FullAccurate)),
        CMD_DOUBLE_TAP => {
            crate::hotkey::set_double_tap(!st.double_tap); // this is the hook's own thread
            emit(Event::Flip(Setting::DoubleTap));
        }
        CMD_SAME_WINDOW => emit(Event::Flip(Setting::SameWindow)),
        CMD_LIVE_PREVIEW => emit(Event::Flip(Setting::LivePreview)),
        CMD_AUTO_UPDATE => emit(Event::Flip(Setting::AutoUpdate)),
        CMD_CHECK_UPDATES => emit(Event::CheckUpdates),
        CMD_INSTALL_UPDATE => crate::update::install(),
        CMD_FORMATTING => emit(Event::Flip(Setting::VoiceFormatting)),
        CMD_PUNCTUATION => emit(Event::Flip(Setting::VoicePunctuation)),
        CMD_AUTO_LISTS => emit(Event::Flip(Setting::AutoLists)),
        CMD_PAUSED => {
            crate::hotkey::set_paused(!st.paused);
            if let Ok(mut s) = STATUS.lock() {
                s.paused = !st.paused;
            }
            set_tray_tip(Status { paused: !st.paused, ..st }.tip());
        }
        CMD_TALK_KEYS => crate::keypick::show(),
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
        CMD_SETTINGS => open_path(&crate::config::path()),
        CMD_LOG => open_path(&crate::config::app_dir().join("talktome-rs.log")),
        CMD_SAVE_TAKE => {
            // Only now, because you asked: the last take's audio is otherwise kept in memory only.
            let path = crate::config::app_dir().join("last-recording.wav");
            match crate::audio::save_last_take(&path) {
                Ok(true) => {
                    let args = wide(&format!("/select,\"{}\"", path.display()));
                    let exe = wide("explorer.exe");
                    ShellExecuteW(
                        std::ptr::null_mut(),
                        std::ptr::null(),
                        exe.as_ptr(),
                        args.as_ptr(),
                        std::ptr::null(),
                        SW_SHOWNORMAL,
                    );
                }
                Ok(false) => flash("Nothing recorded yet", AMBER, 2500),
                Err(e) => {
                    crate::log::note(&format!("couldn't save the last recording: {e}"));
                    flash("Couldn't save the recording (see the log)", AMBER, 3000);
                }
            }
        }
        CMD_RESTART => {
            crate::log::note("restart from the tray");
            crate::crashlog::restart(false); // the new copy closes this one
        }
        CMD_QUIT => {
            remove_tray();
            crate::crashlog::exit(0);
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

/// Same names as the Python app, so a new install or update closes whichever one is running (the
/// installer signals the event and waits for the mutex), and the two never run side by side.
const MUTEX_NAME: &str = "Global\\TalkToMe_single_instance";
const QUIT_EVENT_NAME: &str = "Global\\TalkToMe_quit";

/// Removes the tray icon and ends the app.
pub fn quit() -> ! {
    remove_tray();
    crate::crashlog::exit(0)
}

/// One copy at a time: if one is running (this app or the Python one), it's asked to close and this one
/// takes over, like opening the app twice restarts it. Then waits (in a sleeping thread) for the next copy,
/// or the installer, to ask this one to close. False if the old copy didn't close within 8 s.
pub fn take_over_from_running_copy() -> bool {
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, ResetEvent, SetEvent, WaitForSingleObject,
    };
    unsafe {
        let event = CreateEventW(std::ptr::null(), 0, 0, wide(QUIT_EVENT_NAME).as_ptr());
        let try_lock = || {
            let m = CreateMutexW(std::ptr::null(), 0, wide(MUTEX_NAME).as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(m);
                return false;
            }
            !m.is_null() // kept open for the life of the process
        };
        if !try_lock() {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
            let mut got = false;
            while !got && std::time::Instant::now() < until {
                SetEvent(event); // again and again: a copy that is still starting can miss the first one
                for _ in 0..10 {
                    if try_lock() {
                        got = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            if !got {
                return false;
            }
        }
        if event.is_null() {
            return true;
        }
        ResetEvent(event); // our own signal, if the old copy never picked it up
        let event = event as usize;
        std::thread::spawn(move || {
            // Sleeps inside Windows until asked; costs nothing while you dictate.
            if WaitForSingleObject(event as _, u32::MAX) == 0 {
                crate::log::note("asked to close (the app was opened again, or an update is installing)");
                quit();
            }
        });
        true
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

        let panel_class = wide("TalkToMePreview");
        wc.lpfnWndProc = Some(panel_proc);
        wc.lpszClassName = panel_class.as_ptr();
        RegisterClassW(&wc);
        let panel = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            panel_class.as_ptr(),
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
        SetLayeredWindowAttributes(panel, 0, 240, LWA_ALPHA);
        PANEL.store(panel as usize, Ordering::Relaxed);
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
        crate::keypick::init(inst);
    }
}
