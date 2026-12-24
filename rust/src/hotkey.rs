//! Global Ctrl+Win push-to-talk via a low-level keyboard hook (WH_KEYBOARD_LL).
//! The hook never logs what you type. It only keeps a key from the app in two cases: the key that
//! stops a hands-free take, and the Space of Ctrl+Win+Space.

use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub enum Event {
    /// Combo went down; the window that had focus at that moment gets the text.
    /// (HWND carried as usize so it can cross threads.)
    Start {
        target: usize,
        /// The text box inside it that had the keyboard focus.
        focus: usize,
    },
    /// Keys let go: finish the take (with the release tail).
    Stop,
    /// Throw the take away: a lone quick tap, or Esc during hands-free.
    Cancel,
    /// Double tap (or Ctrl+Win+Space): keep listening with the keys up.
    HandsFree,
    /// Hands-free ended by a key, a click, or the talk keys again: finish without a tail
    /// (you already stopped talking before you reached for the key).
    StopHandsFree,
    /// Shift pressed with Ctrl+Win: switch Fast/Accurate. That take isn't dictated.
    Toggle,
    /// Tray menu: pick Fast (true) or Accurate (false).
    SetFast(bool),
    /// Tray menu: Light (PCs without a graphics card).
    SetLight,
    /// Light (true) or Fast (false) finished downloading (or failed to) after you switched to it.
    SmallReady(bool),
    /// Tray menu: flip a setting on or off.
    Flip(crate::ui::Setting),
    /// Alt with Ctrl+Win: this take goes to the scratchpad.
    ToScratch,
    /// Tray: Check for updates.
    CheckUpdates,
    /// The Accurate model finished downloading: load it (after the take, if one is going).
    AccurateReady,
}

static TX: OnceLock<Sender<Event>> = OnceLock::new();

/// Set by the worker when it ends a hands-free take itself (a click, or the time limit): the hook goes back to idle.
pub static FORCE_IDLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn check_force_idle(keys: &mut Keys) {
    if FORCE_IDLE.swap(false, std::sync::atomic::Ordering::Relaxed) && keys.mode == Mode::HandsFree {
        keys.mode = Mode::Idle;
        keys.lone_mod = 0;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Idle,
    /// Talk keys held.
    Held,
    /// A quick tap just ended; a second tap within DOUBLE_TAP_MS turns on hands-free.
    Armed,
    /// Listening with the keys up until any key or click.
    HandsFree,
    /// A talk key just went up: confirmed RELEASE_CONFIRM_MS later (still listening meanwhile). Windows (or a
    /// keyboard utility) now and then reports a key-up for a key that's still held; that used to end the take
    /// while you were still talking, so only the first part was typed. Port of the Python app's
    /// _confirm_release.
    Releasing,
}

struct Keys {
    ctrl: bool,
    win: bool,
    shift: bool,
    alt: bool,
    mode: Mode,
    toggled: bool,
    started: u32, // event time (ms) at combo down
    /// Hands-free: a modifier pressed on its own; its key-up stops the take.
    lone_mod: u16,
    /// The key that stopped hands-free: its key-up is kept from the app too.
    swallowed: u16,
    timer: usize,
    /// Event time (ms) of the key-up being confirmed (Mode::Releasing).
    released_at: u32,
    /// Hands-free: the talk keys have been let go since it started (so pressing them again stops it).
    combo_released: bool,
    /// Talk keys still down after they stopped a hands-free take: no new take until they're let go.
    wait_release: bool,
    /// Win has been part of a take since it went down.
    win_used: bool,
    /// This take goes to the scratchpad (Alt joined Ctrl+Win).
    scratch: bool,
    /// When each modifier went down (event time, ms): only keys held a while are checked for a missed key-up.
    ctrl_at: u32,
    win_at: u32,
    shift_at: u32,
    alt_at: u32,
    /// Tray > Paused: the talk keys do nothing.
    paused: bool,
    /// Settings, copied in at start (the hook can't wait on locks).
    double_tap: bool,
}
static mut KEYS: Keys = Keys {
    ctrl: false,
    win: false,
    shift: false,
    alt: false,
    mode: Mode::Idle,
    toggled: false,
    started: 0,
    lone_mod: 0,
    swallowed: 0,
    timer: 0,
    released_at: 0,
    combo_released: false,
    wait_release: false,
    win_used: false,
    scratch: false,
    ctrl_at: 0,
    win_at: 0,
    shift_at: 0,
    alt_at: 0,
    paused: false,
    double_tap: true,
};

/// A press shorter than this can start a double tap. Takes this short are dropped anyway, so waiting
/// for a second tap never holds back a take that would have pasted.
const TAP_MS: u32 = 250;
const DOUBLE_TAP_MS: u32 = 500;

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

fn is_modifier(vk: u16) -> bool {
    matches!(
        vk,
        VK_LCONTROL
            | VK_RCONTROL
            | VK_CONTROL
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_SHIFT
            | VK_LMENU
            | VK_RMENU
            | VK_MENU
            | VK_LWIN
            | VK_RWIN
    )
}

unsafe extern "system" fn armed_expired(_: HWND, _: u32, id: usize, _: u32) {
    KillTimer(std::ptr::null_mut(), id);
    let keys = &mut *std::ptr::addr_of_mut!(KEYS);
    if keys.timer == id {
        keys.timer = 0;
        if keys.mode == Mode::Armed {
            keys.mode = Mode::Idle;
            emit(Event::Cancel); // just a quick tap
        }
    }
}

const RELEASE_CONFIRM_MS: u32 = 50;
/// Milliseconds between the talk keys going up and the Stop event (the worker counts its tail from the key-up).
pub static STOP_DELAY_MS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "system" fn confirm_release(_: HWND, _: u32, id: usize, _: u32) {
    KillTimer(std::ptr::null_mut(), id);
    let keys = &mut *std::ptr::addr_of_mut!(KEYS);
    if keys.timer != id {
        return;
    }
    keys.timer = 0;
    if keys.mode != Mode::Releasing {
        return;
    }
    // Outside the hook, GetAsyncKeyState is reliable: both keys really still down means the key-up was false.
    if physically_down(&[VK_LCONTROL, VK_RCONTROL]) && physically_down(&[VK_LWIN, VK_RWIN]) {
        keys.ctrl = true;
        keys.win = true;
        keys.mode = Mode::Held;
        crate::log::note("ignored a false key-up (talk keys still held)");
        return;
    }
    keys.mode = Mode::Idle;
    STOP_DELAY_MS.store(GetTickCount().wrapping_sub(keys.released_at), std::sync::atomic::Ordering::Relaxed);
    emit(Event::Stop);
}

unsafe fn end_hands_free(keys: &mut Keys, ev: Event) {
    keys.mode = Mode::Idle;
    keys.lone_mod = 0;
    emit(ev);
}

/// Is this key physically down? Only trustworthy for keys pressed a while ago: inside the hook,
/// Windows still reports a key pressed moments ago as up.
unsafe fn physically_down(vks: &[u16]) -> bool {
    vks.iter().any(|&vk| GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0)
}

/// A missed key-up (lock screen, a UAC prompt) can leave a key marked as held, so the next lone Win press
/// would start a take, or a stale Shift would flip the speed. Clears any key that was pressed over 0.5 s ago
/// but isn't actually down. Returns whether Ctrl+Win are still both held.
unsafe fn drop_stale_keys(keys: &mut Keys, now: u32) -> bool {
    let old = |at: u32| now.wrapping_sub(at) > 500;
    if keys.ctrl && old(keys.ctrl_at) && !physically_down(&[VK_LCONTROL, VK_RCONTROL]) {
        keys.ctrl = false;
    }
    if keys.win && old(keys.win_at) && !physically_down(&[VK_LWIN, VK_RWIN]) {
        keys.win = false;
    }
    if keys.shift && old(keys.shift_at) && !physically_down(&[VK_LSHIFT, VK_RSHIFT]) {
        keys.shift = false;
    }
    if keys.alt && old(keys.alt_at) && !physically_down(&[VK_LMENU, VK_RMENU]) {
        keys.alt = false;
    }
    keys.ctrl && keys.win
}

/// Returns true to keep the key from the app you're in.
/// `time` is the event's own timestamp in ms (same clock as GetTickCount).
unsafe fn on_key(vk: u16, down: bool, time: u32) -> bool {
    let keys = &mut *std::ptr::addr_of_mut!(KEYS);
    check_force_idle(keys);
    if !down && vk != 0 && vk == keys.swallowed {
        keys.swallowed = 0;
        return true;
    }
    // Holding a key repeats its key-down: only the first one counts as a press.
    let was_down = match vk {
        VK_LCONTROL | VK_RCONTROL | VK_CONTROL => std::mem::replace(&mut keys.ctrl, down),
        VK_LSHIFT | VK_RSHIFT | VK_SHIFT => std::mem::replace(&mut keys.shift, down),
        VK_LMENU | VK_RMENU | VK_MENU => std::mem::replace(&mut keys.alt, down),
        VK_LWIN | VK_RWIN => {
            // Win was part of a take: its key-up must not open the Start menu.
            if !down && (keys.mode != Mode::Idle || keys.win_used) {
                send_mask();
                keys.win_used = false;
            }
            std::mem::replace(&mut keys.win, down)
        }
        _ => false,
    };
    let repeat = down && was_down;
    if down && !was_down {
        match vk {
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => keys.ctrl_at = time,
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => keys.shift_at = time,
            VK_LMENU | VK_RMENU | VK_MENU => keys.alt_at = time,
            VK_LWIN | VK_RWIN => keys.win_at = time,
            _ => {}
        }
    }
    let combo = keys.ctrl && keys.win;
    if keys.paused && keys.mode == Mode::Idle {
        return false;
    }
    if keys.wait_release {
        if combo {
            return false;
        }
        keys.wait_release = false;
    }
    match keys.mode {
        Mode::Idle => {
            if combo && !repeat && drop_stale_keys(keys, time) {
                keys.mode = Mode::Held;
                keys.scratch = false;
                keys.win_used = true;
                keys.toggled = false;
                keys.started = time;
                let target = GetForegroundWindow();
                emit(Event::Start { target: target as usize, focus: crate::paste::focus_of(target) as usize });
                // Shift or Alt already down when the talk keys went down count too.
                if keys.shift {
                    keys.toggled = true;
                    emit(Event::Toggle);
                } else if keys.alt {
                    keys.scratch = true;
                    send_mask();
                    emit(Event::ToScratch);
                }
            }
        }
        Mode::Held => {
            if down && vk == VK_SPACE && keys.double_tap && !keys.toggled {
                // Ctrl+Win+Space (as in Wispr Flow): straight into hands-free; the Space isn't typed.
                keys.mode = Mode::HandsFree;
                keys.combo_released = false;
                keys.lone_mod = 0;
                keys.swallowed = VK_SPACE;
                emit(Event::HandsFree);
                return true;
            }
            if down && !is_modifier(vk) && combo && !keys.toggled {
                // Another key joined in (Ctrl+Win+Left, say): it's a shortcut, not dictation.
                keys.toggled = true;
                emit(Event::Cancel);
                return false;
            }
            if !combo {
                let quick = time.wrapping_sub(keys.started) < TAP_MS;
                if quick && keys.double_tap && !keys.toggled {
                    keys.mode = Mode::Armed;
                    keys.timer = SetTimer(std::ptr::null_mut(), 0, DOUBLE_TAP_MS, Some(armed_expired));
                } else {
                    keys.mode = Mode::Releasing;
                    keys.released_at = time;
                    keys.timer = SetTimer(std::ptr::null_mut(), 0, RELEASE_CONFIRM_MS, Some(confirm_release));
                    if keys.timer == 0 {
                        keys.mode = Mode::Idle;
                        STOP_DELAY_MS.store(0, std::sync::atomic::Ordering::Relaxed);
                        emit(Event::Stop);
                    }
                }
            } else if keys.shift && !keys.toggled {
                keys.toggled = true; // once per press
                emit(Event::Toggle);
            } else if keys.alt && !keys.scratch && !keys.toggled {
                keys.scratch = true;
                send_mask(); // keep Alt from opening the focused app's menu bar
                emit(Event::ToScratch);
            }
        }
        Mode::Releasing => {
            if combo {
                // The key came straight back (its auto-repeat): the key-up was false. Keep listening.
                if keys.timer != 0 {
                    KillTimer(std::ptr::null_mut(), keys.timer);
                    keys.timer = 0;
                }
                keys.mode = Mode::Held;
                crate::log::note("ignored a false key-up (key came straight back)");
            }
        }
        Mode::Armed => {
            if combo {
                // Second quick tap: hands-free.
                if keys.timer != 0 {
                    KillTimer(std::ptr::null_mut(), keys.timer);
                    keys.timer = 0;
                }
                keys.mode = Mode::HandsFree;
                keys.win_used = true;
                keys.lone_mod = 0;
                keys.combo_released = false;
                emit(Event::HandsFree);
            } else if down && !is_modifier(vk) {
                // Typing right after a quick tap: that tap was nothing.
                if keys.timer != 0 {
                    KillTimer(std::ptr::null_mut(), keys.timer);
                    keys.timer = 0;
                }
                keys.mode = Mode::Idle;
                emit(Event::Cancel);
            }
        }
        Mode::HandsFree => {
            if !combo {
                keys.combo_released = true;
            }
            if repeat {
                return false;
            }
            if down {
                if combo {
                    // The talk keys again (after the double tap has been let go): done talking.
                    keys.lone_mod = 0;
                    if keys.combo_released {
                        keys.wait_release = true;
                        keys.win_used = true;
                        end_hands_free(keys, Event::StopHandsFree);
                    }
                    return false;
                }
                if is_modifier(vk) {
                    // A modifier on its own (Win, Ctrl, Shift, Alt) stops it on its key-up; followed by
                    // another key it's a shortcut and keeps listening.
                    if matches!(vk, VK_LWIN | VK_RWIN) {
                        send_mask(); // this Win press must not open the Start menu
                    }
                    keys.lone_mod = vk;
                    return false;
                }
                keys.lone_mod = 0;
                if keys.ctrl || keys.alt || keys.win {
                    return false; // a shortcut (Alt+Tab, Ctrl+C, Win+D): let it work and keep listening
                }
                // Any ordinary key stops it, and is kept from the app you're in (no stray letter).
                keys.swallowed = vk;
                end_hands_free(keys, if vk == VK_ESCAPE { Event::Cancel } else { Event::StopHandsFree });
                return true;
            } else if vk == keys.lone_mod {
                end_hands_free(keys, Event::StopHandsFree);
            }
        }
    }
    false
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if kb.flags & LLKHF_INJECTED == 0 {
            let down = wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN;
            if on_key(kb.vkCode as u16, down, kb.time) {
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Tray > Paused. Call on the hook's thread (the tray's thread).
pub fn set_paused(on: bool) {
    unsafe { (*std::ptr::addr_of_mut!(KEYS)).paused = on };
}

/// Tray menu: turn double-tap hands-free on or off. Call on the hook's thread (the tray's thread).
pub fn set_double_tap(on: bool) {
    unsafe { (*std::ptr::addr_of_mut!(KEYS)).double_tap = on };
}

/// The installed hook (HHOOK as usize).
static HOOK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Wall-clock seconds at the last refresh tick (to notice the PC slept in between).
static LAST_TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const REFRESH_MS: u32 = 60_000;

fn wall_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Windows quietly drops a keyboard hook that was slow to answer (it happens when the whole PC stalls, often
/// right after waking from sleep), and nothing tells the app: the talk keys just stop working until it's
/// restarted. So once a minute, when no keys are down, the hook is put in again (new one first, then the old
/// one taken out; both on this thread, so no key is seen twice or missed). Takes microseconds.
unsafe extern "system" fn refresh_hook(_: HWND, _: u32, _: usize, _: u32) {
    use std::sync::atomic::Ordering;
    let now = wall_secs();
    let slept = now.saturating_sub(LAST_TICK.swap(now, Ordering::Relaxed)) > (REFRESH_MS / 1000 * 3) as u64;
    let keys = &*std::ptr::addr_of!(KEYS);
    let any_down =
        physically_down(&[VK_LCONTROL, VK_RCONTROL, VK_LWIN, VK_RWIN, VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_RMENU]);
    if keys.mode != Mode::Idle || any_down {
        return; // next minute
    }
    let new = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), std::ptr::null_mut(), 0);
    if new.is_null() {
        crate::log::note("keyboard hook: couldn't refresh it (kept the old one)");
        return;
    }
    let old = HOOK.swap(new as usize, Ordering::Relaxed);
    if old != 0 {
        UnhookWindowsHookEx(old as HHOOK);
    }
    if slept {
        crate::log::note("woke from sleep: keyboard hook refreshed");
    }
}

/// Installs the hook and runs the message loop on this thread (the hook needs one). Never returns.
pub fn run(events: Sender<Event>, double_tap: bool) -> ! {
    TX.set(events).ok();
    unsafe { (*std::ptr::addr_of_mut!(KEYS)).double_tap = double_tap };
    crate::ui::init();
    unsafe {
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), std::ptr::null_mut(), 0);
        assert!(!h.is_null(), "couldn't install keyboard hook");
        HOOK.store(h as usize, std::sync::atomic::Ordering::Relaxed);
        LAST_TICK.store(wall_secs(), std::sync::atomic::Ordering::Relaxed);
        SetTimer(std::ptr::null_mut(), 0, REFRESH_MS, Some(refresh_hook));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if crate::fixword::dialog_message(&msg) {
                continue; // Tab / Enter / Esc in the Fix a word dialog
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    crate::crashlog::exit(0)
}
