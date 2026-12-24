//! Global push-to-talk via a low-level keyboard hook (WH_KEYBOARD_LL). The talk keys are Ctrl+Win unless you
//! choose others (keys.rs, keypick.rs).
//! The hook never logs what you type. It only keeps a key from other apps in these cases: the key that stops a
//! hands-free take, the Space of Ctrl+Win+Space, the main key of talk keys like Ctrl+Space or F9 (that's how they
//! win over a shortcut another program has on them: the hook sees a key before Windows looks for shortcuts), and
//! everything you press in the Choose talk keys window.

use crate::keys::{self, is_modifier, Mods, TalkKeys};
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
    /// Double tap (or the talk keys + Space): keep listening with the keys up.
    HandsFree,
    /// Hands-free ended by a key, a click, or the talk keys again: finish without a tail
    /// (you already stopped talking before you reached for the key).
    StopHandsFree,
    /// Shift pressed with the talk keys: switch Fast/Accurate. That take isn't dictated.
    Toggle,
    /// Tray menu: pick Fast (true) or Accurate (false).
    SetFast(bool),
    /// Tray menu: Light (PCs without a graphics card).
    SetLight,
    /// Light (true) or Fast (false) finished downloading (or failed to) after you switched to it.
    SmallReady(bool),
    /// Tray menu: flip a setting on or off.
    Flip(crate::ui::Setting),
    /// Alt with the talk keys: this take goes to the scratchpad.
    ToScratch,
    /// New talk keys were chosen: save them (as written in the settings file).
    TalkKeys(String),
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
    /// The keys to hold.
    talk: TalkKeys,
    mods: Mods,
    /// The talk keys' main key (the Space of Ctrl+Space) is down and kept from other apps.
    main_down: bool,
    /// When it last went down or repeated (event time, ms).
    main_at: u32,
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
    /// This take goes to the scratchpad (Alt joined the talk keys).
    scratch: bool,
    /// When each modifier went down (event time, ms): only keys held a while are checked for a missed key-up.
    mod_at: [u32; 8],
    /// Runs while the talk keys are held (see check_locked).
    lock_timer: usize,
    /// Tray > Paused: the talk keys do nothing.
    paused: bool,
    /// Settings, copied in at start (the hook can't wait on locks).
    double_tap: bool,
}
static mut KEYS: Keys = Keys {
    talk: TalkKeys::DEFAULT,
    mods: Mods::NONE,
    main_down: false,
    main_at: 0,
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
    mod_at: [0; 8],
    lock_timer: 0,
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

impl Keys {
    /// The talk keys are all held.
    fn combo(&self) -> bool {
        self.talk.mods_held(self.mods) && (self.talk.main.is_none() || self.main_down)
    }

    /// The talk keys were just used: a Win press must not open the Start menu afterwards, and Alt or Shift must
    /// not open a menu bar or switch the keyboard language.
    fn mark_used(&mut self) {
        self.win_used = self.mods.win();
        if self.talk.needs_mask() {
            send_mask();
        }
    }

    unsafe fn stop_timer(&mut self) {
        if self.timer != 0 {
            KillTimer(std::ptr::null_mut(), self.timer);
            self.timer = 0;
        }
    }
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

/// Ctrl+Alt+Del, locking the PC or a UAC prompt switches to a screen where the hook sees nothing, so the talk
/// keys' key-ups never arrive and the take would go on listening. Then it's finished right away (if its window
/// can't be reached, the text waits in the scratchpad).
unsafe fn locked_away() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_READOBJECTS};
    let desk = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
    if desk.is_null() {
        return true;
    }
    CloseDesktop(desk);
    false
}

unsafe fn watch_for_lock(keys: &mut Keys) {
    // If Windows won't say even now, when you're clearly at the keyboard, don't go by it.
    if keys.lock_timer == 0 && !locked_away() {
        keys.lock_timer = SetTimer(std::ptr::null_mut(), 0, 500, Some(check_locked));
    }
}

unsafe extern "system" fn check_locked(_: HWND, _: u32, id: usize, _: u32) {
    let keys = &mut *std::ptr::addr_of_mut!(KEYS);
    if keys.mode == Mode::Held && !locked_away() {
        return;
    }
    KillTimer(std::ptr::null_mut(), id);
    keys.lock_timer = 0;
    if keys.mode == Mode::Held {
        keys.mode = Mode::Idle;
        keys.mods = Mods::NONE;
        keys.main_down = false;
        keys.win_used = false;
        crate::log::note("the screen was locked while you were talking: finished that take");
        emit(Event::Stop);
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
    // Outside the hook, GetAsyncKeyState is reliable: the keys really still down means the key-up was false.
    // (Not for a main key: Windows never saw it go down. Its auto-repeat brings a false key-up back instead.)
    let mut really = keys.mods;
    for vk in MOD_KEYS {
        really.set(vk, physically_down(vk));
    }
    if keys.talk.mods_held(really) && (keys.talk.main.is_none() || keys.main_down) {
        keys.mods = really;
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

const MOD_KEYS: [u16; 8] = [VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT, VK_LWIN, VK_RWIN];

/// Is this key physically down? Only trustworthy for keys pressed a while ago: inside the hook,
/// Windows still reports a key pressed moments ago as up.
unsafe fn physically_down(vk: u16) -> bool {
    GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0
}

/// A missed key-up (lock screen, a UAC prompt) can leave a key marked as held, so the next lone Win press
/// would start a take, or a stale Shift would flip the speed. Clears any modifier that was pressed over 0.5 s
/// ago but isn't actually down. Returns whether the talk keys are still held.
unsafe fn drop_stale_keys(keys: &mut Keys, now: u32) -> bool {
    for (vk, at) in MOD_KEYS.into_iter().zip(keys.mod_at) {
        if keys.mods.has(vk) && now.wrapping_sub(at) > 500 && !physically_down(vk) {
            keys.mods.set(vk, false);
        }
    }
    keys.combo()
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
    let mut was_down = false;
    // The talk keys' main key, while it's kept from other apps.
    let mut own = false;
    if is_modifier(vk) {
        if !down {
            let using = matches!(keys.mode, Mode::Held | Mode::Armed | Mode::Releasing) || keys.wait_release;
            // Win was part of a take: its key-up must not open the Start menu.
            if matches!(vk, VK_LWIN | VK_RWIN) && (keys.mode != Mode::Idle || keys.win_used) {
                send_mask();
                keys.win_used = false;
            } else if using && keys.talk.needs_mask() {
                send_mask();
            }
        }
        was_down = keys.mods.set(vk, down);
        if down && !was_down {
            if let Some(i) = MOD_KEYS.iter().position(|&m| m == vk) {
                keys.mod_at[i] = time;
            }
        }
    } else if keys.talk.main == Some(vk) {
        if !down {
            own = std::mem::replace(&mut keys.main_down, false);
        } else {
            was_down = keys.main_down && time.wrapping_sub(keys.main_at) <= keys::REPEAT_GAP_MS;
            if !was_down {
                drop_stale_keys(keys, time);
                // A new press. With other modifiers than the talk keys' it's some other shortcut: not ours.
                keys.main_down = match keys.mode {
                    Mode::Idle => !keys.paused && keys.talk.mods_exact(keys.mods),
                    Mode::Held | Mode::Releasing => keys.talk.mods_held(keys.mods),
                    Mode::Armed | Mode::HandsFree => keys.talk.mods_exact(keys.mods),
                };
            }
            keys.main_at = time;
            own = keys.main_down;
        }
    }
    step(keys, vk, down, was_down, own, time) || own
}

/// What a key press or release means for the take. True to keep the key from other apps.
unsafe fn step(keys: &mut Keys, vk: u16, down: bool, was_down: bool, own: bool, time: u32) -> bool {
    let repeat = down && was_down;
    let combo = keys.combo();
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
                keys.mark_used();
                keys.toggled = false;
                keys.started = time;
                let target = GetForegroundWindow();
                emit(Event::Start { target: target as usize, focus: crate::paste::focus_of(target) as usize });
                watch_for_lock(keys);
                // Shift or Alt already down when the talk keys went down count too.
                if keys.mods.shift() && keys.talk.shift_is_extra() {
                    keys.toggled = true;
                    emit(Event::Toggle);
                } else if keys.mods.alt() && keys.talk.alt_is_extra() {
                    keys.scratch = true;
                    send_mask();
                    emit(Event::ToScratch);
                }
            }
        }
        Mode::Held => {
            if down && vk == VK_SPACE && !own && combo && keys.double_tap && !keys.toggled {
                // Ctrl+Win+Space (as in Wispr Flow): straight into hands-free; the Space isn't typed.
                keys.mode = Mode::HandsFree;
                keys.combo_released = false;
                keys.lone_mod = 0;
                keys.swallowed = VK_SPACE;
                emit(Event::HandsFree);
                return true;
            }
            if down && !is_modifier(vk) && !own && combo && !keys.toggled {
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
            } else if keys.mods.shift() && keys.talk.shift_is_extra() && !keys.toggled {
                keys.toggled = true; // once per press
                emit(Event::Toggle);
            } else if keys.mods.alt() && keys.talk.alt_is_extra() && !keys.scratch && !keys.toggled {
                keys.scratch = true;
                send_mask(); // keep Alt from opening the focused app's menu bar
                emit(Event::ToScratch);
            }
        }
        Mode::Releasing => {
            if combo {
                // The key came straight back (its auto-repeat): the key-up was false. Keep listening.
                keys.stop_timer();
                keys.mode = Mode::Held;
                crate::log::note("ignored a false key-up (key came straight back)");
            }
        }
        Mode::Armed => {
            if combo {
                // Second quick tap: hands-free.
                keys.stop_timer();
                keys.mode = Mode::HandsFree;
                keys.mark_used();
                keys.lone_mod = 0;
                keys.combo_released = false;
                emit(Event::HandsFree);
            } else if down && !is_modifier(vk) && !own {
                // Typing right after a quick tap: that tap was nothing.
                keys.stop_timer();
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
                        keys.mark_used();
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
                if keys.mods.ctrl() || keys.mods.alt() || keys.mods.win() {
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

/// AltGr on many keyboards is Right Alt with a Left Ctrl that Windows makes up; it has this scan code.
const ALTGR_FAKE_CTRL: u32 = 0x21D;

/// A key somebody pressed, not one a program typed (this app's own Ctrl+V, for one) or that Windows made up.
fn real_key(kb: &KBDLLHOOKSTRUCT) -> bool {
    #[cfg(test)]
    let injected = kb.dwExtraInfo != tests::TYPED; // tests can only type with SendInput
    #[cfg(not(test))]
    let injected = kb.flags & LLKHF_INJECTED != 0;
    !injected && !(kb.vkCode as u16 == VK_LCONTROL && kb.scanCode == ALTGR_FAKE_CTRL)
}

/// The hook normally says which side a modifier is on; if it doesn't, call it the left one.
fn sided(kb: &KBDLLHOOKSTRUCT) -> u16 {
    match kb.vkCode as u16 {
        VK_CONTROL => VK_LCONTROL,
        VK_MENU => VK_LMENU,
        VK_SHIFT => VK_LSHIFT,
        vk => vk,
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if real_key(kb) {
            let down = wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN;
            let vk = sided(kb);
            if crate::keypick::on_key(vk, down, kb.time) || on_key(vk, down, kb.time) {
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

/// The keys to hold. Call on the hook's thread (tray and dialogs).
pub fn talk_keys() -> TalkKeys {
    unsafe { (*std::ptr::addr_of!(KEYS)).talk }
}

/// Uses other talk keys from now on. Call on the hook's thread (the dialog's thread).
pub fn set_talk_keys(talk: TalkKeys) {
    unsafe {
        let keys = &mut *std::ptr::addr_of_mut!(KEYS);
        keys.stop_timer();
        if keys.mode != Mode::Idle {
            keys.mode = Mode::Idle;
            emit(Event::Cancel);
        }
        keys.talk = talk;
        keys.main_down = false;
        keys.wait_release = false;
        keys.lone_mod = 0;
        // Back to the front of the line: a program that put in its own hook since then would get the keys first.
        if HOOK.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            install_hook();
        }
    }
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

/// Puts the hook in, first in line, then takes out the one it replaces. False if Windows refused (the old one
/// stays). Call on the hook's thread.
unsafe fn install_hook() -> bool {
    let new = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), std::ptr::null_mut(), 0);
    if new.is_null() {
        return false;
    }
    let old = HOOK.swap(new as usize, std::sync::atomic::Ordering::Relaxed);
    if old != 0 {
        UnhookWindowsHookEx(old as HHOOK);
    }
    true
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
    if keys.mode != Mode::Idle || keys.main_down || MOD_KEYS.iter().any(|&vk| physically_down(vk)) {
        return; // next minute
    }
    if !install_hook() {
        crate::log::note("keyboard hook: couldn't refresh it (kept the old one)");
        return;
    }
    if slept {
        crate::log::note("woke from sleep: keyboard hook refreshed");
    }
}

/// Installs the hook and runs the message loop on this thread (the hook needs one). Never returns.
pub fn run(events: Sender<Event>, double_tap: bool, talk: TalkKeys) -> ! {
    TX.set(events).ok();
    set_double_tap(double_tap);
    set_talk_keys(talk);
    crate::ui::init();
    unsafe {
        assert!(install_hook(), "couldn't install keyboard hook");
        LAST_TICK.store(wall_secs(), std::sync::atomic::Ordering::Relaxed);
        SetTimer(std::ptr::null_mut(), 0, REFRESH_MS, Some(refresh_hook));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if crate::fixword::dialog_message(&msg) || crate::keypick::dialog_message(&msg) {
                continue; // Tab / Enter / Esc in the dialogs
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    crate::crashlog::exit(0)
}

/// Types on the real keyboard queue with the real hook installed (a Windows desktop session, or Wine).
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    /// Marks this test's own typing, which the hook treats as a person's.
    pub const TYPED: usize = 0x5454_4d21;

    const K: u16 = 0x4B;
    const CTRL: u16 = VK_LCONTROL;
    const ALT: u16 = VK_LMENU;
    const SHIFT: u16 = VK_LSHIFT;
    const WIN: u16 = VK_LWIN;

    enum Do {
        Down(u16),
        Up(u16),
        Wait(u64),
    }
    use Do::*;

    fn key(vk: u16, up: bool) {
        let flags = if up { KEYEVENTF_KEYUP } else { 0 };
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: TYPED } },
        };
        let sent = unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
        assert_eq!(sent, 1, "this session can't type");
    }

    /// Runs this thread's messages (the hook and its timers need that) while another thread types.
    fn typed(rx: &Receiver<Event>, script: Vec<Do>) -> Vec<&'static str> {
        let typist = std::thread::spawn(move || {
            for d in script {
                match d {
                    Down(vk) => key(vk, false),
                    Up(vk) => key(vk, true),
                    Wait(ms) => std::thread::sleep(Duration::from_millis(ms)),
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let mut done: Option<Instant> = None;
        // A tap is settled 500 ms after it (no second tap), a release after 50 ms.
        while done.is_none_or(|t| t.elapsed() < Duration::from_millis(650)) {
            if done.is_none() && typist.is_finished() {
                done = Some(Instant::now());
            }
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        typist.join().unwrap();
        rx.try_iter()
            .map(|e| match e {
                Event::Start { .. } => "start",
                Event::Stop => "stop",
                Event::Cancel => "cancel",
                Event::HandsFree => "hands-free",
                Event::StopHandsFree => "stop hands-free",
                Event::Toggle => "toggle",
                Event::ToScratch => "scratch",
                _ => "other",
            })
            .collect()
    }

    /// Another program with Ctrl+Alt+K as its shortcut; counts how often Windows tells it.
    fn other_program() -> &'static AtomicU32 {
        static HITS: AtomicU32 = AtomicU32::new(0);
        let (tx, rx) = channel();
        std::thread::spawn(move || unsafe {
            let ok = RegisterHotKey(std::ptr::null_mut(), 1, MOD_CONTROL | MOD_ALT, K as u32) != 0;
            tx.send(ok).unwrap();
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    HITS.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        assert!(rx.recv().unwrap(), "Ctrl+Alt+K was already taken");
        &HITS
    }

    // One test: there's one keyboard and one hook.
    #[test]
    fn talk_keys_on_a_real_keyboard_queue() {
        let (tx, rx) = channel();
        TX.set(tx).ok();
        let shortcut = other_program();
        unsafe { assert!(install_hook()) };
        let use_keys = |s: &str| set_talk_keys(TalkKeys::parse(s).unwrap());
        let ctrl_alt_k = || vec![Down(CTRL), Down(ALT), Down(K), Wait(350), Up(K), Up(ALT), Up(CTRL)];

        // Ctrl + Win, as it always was.
        let hold = |extra: Vec<Do>| {
            let mut v = vec![Down(CTRL), Down(WIN), Wait(350)];
            v.extend(extra);
            v.extend([Up(WIN), Up(CTRL)]);
            v
        };
        assert_eq!(typed(&rx, hold(vec![])), ["start", "stop"]);
        assert_eq!(typed(&rx, hold(vec![Down(SHIFT), Up(SHIFT)])), ["start", "toggle", "stop"]);
        assert_eq!(typed(&rx, hold(vec![Down(ALT), Up(ALT)])), ["start", "scratch", "stop"]);
        assert_eq!(typed(&rx, hold(vec![Down(VK_LEFT), Up(VK_LEFT)])), ["start", "cancel", "stop"]);
        let tap = || vec![Down(CTRL), Down(WIN), Up(WIN), Up(CTRL)];
        assert_eq!(typed(&rx, tap()), ["start", "cancel"]);
        let mut twice = tap();
        twice.extend(tap());
        twice.extend([Wait(300), Down(K), Up(K)]);
        assert_eq!(typed(&rx, twice), ["start", "hands-free", "stop hands-free"]);
        assert_eq!(
            typed(
                &rx,
                vec![
                    Down(CTRL),
                    Down(WIN),
                    Down(VK_SPACE),
                    Up(VK_SPACE),
                    Up(WIN),
                    Up(CTRL),
                    Wait(200),
                    Down(VK_ESCAPE),
                    Up(VK_ESCAPE)
                ]
            ),
            ["start", "hands-free", "cancel"]
        );

        // Until they're the talk keys, the other program gets its shortcut.
        assert!(typed(&rx, ctrl_alt_k()).is_empty());
        assert_eq!(shortcut.load(Ordering::Relaxed), 1);

        // As the talk keys they win over it, auto-repeat included.
        use_keys("ctrl+alt+k");
        assert_eq!(typed(&rx, ctrl_alt_k()), ["start", "stop"]);
        let repeats = vec![
            Down(CTRL),
            Down(ALT),
            Down(K),
            Wait(300),
            Down(K),
            Down(K),
            Up(ALT),
            Down(K),
            Up(CTRL),
            Down(K),
            Up(K),
        ];
        assert_eq!(typed(&rx, repeats), ["start", "stop"]);
        assert_eq!(shortcut.load(Ordering::Relaxed), 1, "the other program still got the shortcut");
        // Shift added afterwards switches speed; held first, it's somebody else's shortcut.
        assert_eq!(
            typed(
                &rx,
                vec![Down(CTRL), Down(ALT), Down(K), Down(SHIFT), Wait(300), Up(SHIFT), Up(K), Up(ALT), Up(CTRL)]
            ),
            ["start", "toggle", "stop"]
        );
        assert!(typed(&rx, vec![Down(CTRL), Down(ALT), Down(SHIFT), Down(K), Up(K), Up(SHIFT), Up(ALT), Up(CTRL)])
            .is_empty());
        // Double tap: K twice with Ctrl + Alt kept down. The talk keys again end it.
        assert_eq!(
            typed(
                &rx,
                vec![
                    Down(CTRL),
                    Down(ALT),
                    Down(K),
                    Up(K),
                    Down(K),
                    Up(K),
                    Up(ALT),
                    Up(CTRL),
                    Wait(300),
                    Down(CTRL),
                    Down(ALT),
                    Down(K),
                    Up(K),
                    Up(ALT),
                    Up(CTRL)
                ]
            ),
            ["start", "hands-free", "stop hands-free"]
        );
        assert_eq!(shortcut.load(Ordering::Relaxed), 1);

        // Paused, or with other talk keys, it gets the shortcut back.
        set_paused(true);
        assert!(typed(&rx, ctrl_alt_k()).is_empty());
        assert_eq!(shortcut.load(Ordering::Relaxed), 2);
        set_paused(false);

        use_keys("right ctrl");
        assert!(typed(&rx, vec![Down(CTRL), Wait(350), Up(CTRL)]).is_empty(), "the left Ctrl isn't the talk key");
        assert_eq!(typed(&rx, vec![Down(VK_RCONTROL), Wait(350), Up(VK_RCONTROL)]), ["start", "stop"]);

        // Caps Lock as the talk key doesn't switch capitals on.
        use_keys("caps lock");
        let caps = || unsafe { GetKeyState(VK_CAPITAL as i32) } & 1;
        let before = caps();
        assert_eq!(typed(&rx, vec![Down(VK_CAPITAL), Wait(350), Up(VK_CAPITAL)]), ["start", "stop"]);
        assert_eq!(caps(), before);

        use_keys("f9");
        assert_eq!(typed(&rx, vec![Down(VK_F9), Wait(350), Up(VK_F9)]), ["start", "stop"]);
        assert!(typed(&rx, ctrl_alt_k()).is_empty());
        assert_eq!(shortcut.load(Ordering::Relaxed), 3);

        choosing_keys(&rx, shortcut);
    }

    /// The Choose talk keys window, by keyboard only.
    fn choosing_keys(rx: &Receiver<Event>, shortcut: &AtomicU32) {
        unsafe {
            crate::keypick::init(windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()));
        }
        crate::keypick::show();
        typed(rx, vec![]);
        if !crate::keypick::in_front() {
            eprintln!("no window can come to the front in this session: skipped the window's part");
            return;
        }
        let hits = shortcut.load(Ordering::Relaxed);
        assert!(typed(rx, vec![Down(CTRL), Down(VK_C), Up(VK_C), Up(CTRL)]).is_empty());
        assert!(crate::keypick::shown().1.contains("Copy"), "{:?}", crate::keypick::shown());
        // F9 is still the talk key, and Ctrl + Alt + K the other program's: neither reacts while choosing.
        assert!(typed(rx, vec![Down(VK_F9), Up(VK_F9)]).is_empty());
        assert!(typed(rx, vec![Down(CTRL), Down(ALT), Down(K), Up(K), Up(ALT), Up(CTRL)]).is_empty());
        assert_eq!(shortcut.load(Ordering::Relaxed), hits);
        let (keys, note) = crate::keypick::shown();
        assert_eq!(keys, "Ctrl + Alt + K");
        assert!(note.contains("Another program uses these keys"), "{note}");
        assert_eq!(talk_keys().stored(), "f9", "nothing changes until Use these keys");
        crate::keypick::press_use();
        assert_eq!(talk_keys().stored(), "ctrl+alt+k");
        assert!(matches!(rx.try_recv(), Ok(Event::TalkKeys(k)) if k == "ctrl+alt+k"));
    }
}
