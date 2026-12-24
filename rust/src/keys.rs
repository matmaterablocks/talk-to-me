//! The talk keys as plain data: which keys you can choose, what they're called, how they're saved.
//! No Windows calls, so all of it is tested on any machine. hotkey.rs watches the keyboard for them and
//! keypick.rs is the window where you choose them.
//!
//! Two kinds of talk keys:
//! - modifiers only (Ctrl + Win, or Right Ctrl by itself): shared with other apps, because holding Ctrl has to
//!   keep working everywhere. A shortcut that starts with them (Ctrl + Win + Left) drops the take.
//! - modifiers plus one other key (Ctrl + Space), or a key that types nothing (F9): that key is kept from every
//!   other app, so whatever it did before doesn't happen while Talk To Me runs.

// Windows virtual-key codes (the same numbers as windows-sys' VK_*).
pub const LSHIFT: u16 = 0xA0;
pub const RSHIFT: u16 = 0xA1;
pub const LCTRL: u16 = 0xA2;
pub const RCTRL: u16 = 0xA3;
pub const LALT: u16 = 0xA4;
pub const RALT: u16 = 0xA5;
pub const LWIN: u16 = 0x5B;
pub const RWIN: u16 = 0x5C;
pub const SPACE: u16 = 0x20;
pub const ESC: u16 = 0x1B;
const TAB: u16 = 0x09;
const ENTER: u16 = 0x0D;
const CAPS_LOCK: u16 = 0x14;
const PRINT_SCREEN: u16 = 0x2C;
const DELETE: u16 = 0x2E;
const F1: u16 = 0x70;
const F4: u16 = 0x73;
const F23: u16 = 0x86;
const F24: u16 = 0x87;

const MODIFIERS: [u16; 8] = [LCTRL, RCTRL, LALT, RALT, LSHIFT, RSHIFT, LWIN, RWIN];

/// Every key that isn't a letter, digit, F-key or numpad digit: code, name shown, name in the settings file.
const NAMED: [(u16, &str, &str); 45] = [
    (SPACE, "Space", "space"),
    (TAB, "Tab", "tab"),
    (ENTER, "Enter", "enter"),
    (0x08, "Backspace", "backspace"),
    (ESC, "Esc", "esc"),
    (CAPS_LOCK, "Caps Lock", "caps lock"),
    (0x90, "Num Lock", "num lock"),
    (0x91, "Scroll Lock", "scroll lock"),
    (0x13, "Pause", "pause"),
    (PRINT_SCREEN, "Print Screen", "print screen"),
    (0x2D, "Insert", "insert"),
    (DELETE, "Delete", "delete"),
    (0x24, "Home", "home"),
    (0x23, "End", "end"),
    (0x21, "Page Up", "page up"),
    (0x22, "Page Down", "page down"),
    (0x25, "Left", "left"),
    (0x26, "Up", "up"),
    (0x27, "Right", "right"),
    (0x28, "Down", "down"),
    (0x5D, "Menu", "menu"),
    (0xBA, ";", "semicolon"),
    (0xBB, "=", "equals"),
    (0xBC, ",", "comma"),
    (0xBD, "-", "minus"),
    (0xBE, ".", "period"),
    (0xBF, "/", "slash"),
    (0xC0, "`", "backtick"),
    (0xDB, "[", "left bracket"),
    (0xDC, "\\", "backslash"),
    (0xDD, "]", "right bracket"),
    (0xDE, "'", "quote"),
    (0x6A, "Num *", "num multiply"),
    (0x6B, "Num +", "num add"),
    (0x6D, "Num -", "num subtract"),
    (0x6E, "Num .", "num decimal"),
    (0x6F, "Num /", "num divide"),
    (0xAD, "Mute", "volume mute"),
    (0xAE, "Volume Down", "volume down"),
    (0xAF, "Volume Up", "volume up"),
    (0xB0, "Next Track", "next track"),
    (0xB1, "Previous Track", "previous track"),
    (0xB2, "Stop Media", "stop media"),
    (0xB3, "Play/Pause", "play pause"),
    (0xB7, "Calculator", "calculator"),
];

pub fn is_modifier(vk: u16) -> bool {
    MODIFIERS.contains(&vk)
}

/// Keys you can use with nothing else held, because they don't type or move the cursor.
fn fine_alone(vk: u16) -> bool {
    matches!(vk, F1..=F24 | CAPS_LOCK | 0x91 | 0x13 | PRINT_SCREEN | 0x2D | 0x5D | 0xA6..=0xB7)
}

fn key_name(vk: u16) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        F1..=F24 => format!("F{}", vk - F1 + 1),
        _ => match NAMED.iter().find(|n| n.0 == vk) {
            Some(n) => n.1.into(),
            None => format!("Key {vk}"),
        },
    }
}

fn key_stored(vk: u16) -> String {
    match NAMED.iter().find(|n| n.0 == vk) {
        Some(n) => n.2.into(),
        None => key_name(vk).to_lowercase(), // "a", "7", "num 7", "f9", "key 226"
    }
}

fn key_from_stored(s: &str) -> Option<u16> {
    if let Some(n) = NAMED.iter().find(|n| n.2 == s) {
        return Some(n.0);
    }
    let number = |prefix: &str| s.strip_prefix(prefix).and_then(|n| n.parse::<u16>().ok());
    if let [c @ (b'a'..=b'z' | b'0'..=b'9')] = s.as_bytes() {
        return Some(c.to_ascii_uppercase() as u16);
    }
    if let Some(n @ 1..=24) = number("f") {
        return Some(F1 + n - 1);
    }
    if let Some(n @ 0..=9) = number("num ") {
        return Some(0x60 + n);
    }
    // Any other key on an unusual keyboard, by its code. Mouse buttons (1-6) never reach the keyboard hook.
    number("key ").filter(|n| (7..=0xFE).contains(n) && !is_modifier(*n) && !(0x10..=0x12).contains(n))
}

/// Which modifier keys are down, left and right apart.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Mods(u8);

impl Mods {
    pub const NONE: Mods = Mods(0);

    fn bit(vk: u16) -> u8 {
        MODIFIERS.iter().position(|&m| m == vk).map_or(0, |i| 1 << i)
    }
    /// Marks a modifier as down or up; returns whether it was down before.
    pub fn set(&mut self, vk: u16, down: bool) -> bool {
        let bit = Self::bit(vk);
        let was = self.0 & bit != 0;
        if down {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
        was
    }
    pub fn has(&self, vk: u16) -> bool {
        self.0 & Self::bit(vk) != 0
    }
    pub fn ctrl(&self) -> bool {
        self.has(LCTRL) || self.has(RCTRL)
    }
    pub fn alt(&self) -> bool {
        self.has(LALT) || self.has(RALT)
    }
    pub fn shift(&self) -> bool {
        self.has(LSHIFT) || self.has(RSHIFT)
    }
    pub fn win(&self) -> bool {
        self.has(LWIN) || self.has(RWIN)
    }
    pub fn down(self) -> impl Iterator<Item = u16> {
        MODIFIERS.into_iter().filter(move |&m| self.has(m))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TalkKeys {
    pub ctrl: bool,
    pub win: bool,
    pub alt: bool,
    pub shift: bool,
    /// Right Ctrl or Right Alt used by itself (the left one keeps working as usual).
    pub lone: Option<u16>,
    /// The one key that isn't a modifier.
    pub main: Option<u16>,
}

impl TalkKeys {
    pub const DEFAULT: TalkKeys = TalkKeys { ctrl: true, win: true, alt: false, shift: false, lone: None, main: None };

    /// All the modifiers it needs are held (others may be too).
    pub fn mods_held(&self, m: Mods) -> bool {
        (!self.ctrl || m.ctrl())
            && (!self.win || m.win())
            && (!self.alt || m.alt())
            && (!self.shift || m.shift())
            && self.lone.is_none_or(|vk| m.has(vk))
    }

    /// Its modifiers and no others. Asked when the main key goes down, so Ctrl + Space as talk keys leaves
    /// Ctrl + Shift + Space to whatever app uses it.
    pub fn mods_exact(&self, m: Mods) -> bool {
        self.ctrl == m.ctrl() && self.win == m.win() && self.alt == m.alt() && self.shift == m.shift()
    }

    /// Shift isn't one of the talk keys, so adding it can switch Fast / Accurate.
    pub fn shift_is_extra(&self) -> bool {
        !self.shift
    }

    /// Alt isn't one of the talk keys, so adding it can send the take to the scratchpad.
    pub fn alt_is_extra(&self) -> bool {
        !self.alt && self.lone != Some(RALT)
    }

    /// Windows and apps react when these are pressed and let go with nothing else (Alt opens the menu bar,
    /// Alt + Shift and Ctrl + Shift switch the keyboard language).
    pub fn needs_mask(&self) -> bool {
        self.alt || self.shift || self.lone == Some(RALT)
    }

    fn parts(&self, main: impl Fn(u16) -> String) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (on, name) in [(self.ctrl, "Ctrl"), (self.win, "Win"), (self.alt, "Alt"), (self.shift, "Shift")] {
            if on {
                out.push(name.into());
            }
        }
        match self.lone {
            Some(RALT) => out.push("Right Alt".into()),
            Some(_) => out.push("Right Ctrl".into()),
            None => {}
        }
        out.extend(self.main.map(main));
        out
    }

    /// "Ctrl + Win"
    pub fn label(&self) -> String {
        if *self == (TalkKeys { win: true, shift: true, main: Some(F23), ..Self::EMPTY }) {
            return "Copilot key".into(); // what that key sends
        }
        self.parts(key_name).join(" + ")
    }

    /// How it's written in the settings file: "ctrl+win", "right ctrl", "ctrl+shift+space".
    pub fn stored(&self) -> String {
        self.parts(key_stored).join("+").to_lowercase()
    }

    const EMPTY: TalkKeys = TalkKeys { ctrl: false, win: false, alt: false, shift: false, lone: None, main: None };

    /// Reads `stored()` back (also the names the Python app used: "windows", "left ctrl"). The same rules as
    /// in the window apply, so a hand-edited "ctrl+c" is refused too.
    pub fn parse(s: &str) -> Result<TalkKeys, String> {
        let mut held = Vec::new();
        for part in s.to_lowercase().split('+').map(str::trim).filter(|p| !p.is_empty()) {
            held.push(match part {
                "ctrl" | "control" | "left ctrl" => LCTRL,
                "right ctrl" => RCTRL,
                "win" | "windows" | "left windows" | "right windows" => LWIN,
                "alt" | "left alt" => LALT,
                "right alt" | "alt gr" => RALT,
                "shift" | "left shift" | "right shift" => LSHIFT,
                key => key_from_stored(key).ok_or_else(|| format!("There's no key called \"{key}\"."))?,
            });
        }
        Self::from_held(&held)
    }

    /// The keys someone held down in the window, as talk keys, or why they can't be.
    pub fn from_held(held: &[u16]) -> Result<TalkKeys, String> {
        let mut mods = Mods::NONE;
        let mut others: Vec<u16> = Vec::new();
        for &vk in held {
            if is_modifier(vk) {
                mods.set(vk, true);
            } else if !others.contains(&vk) {
                others.push(vk);
            }
        }
        let mut k = TalkKeys {
            ctrl: mods.ctrl(),
            win: mods.win(),
            alt: mods.alt(),
            shift: mods.shift(),
            lone: None,
            main: others.first().copied(),
        };
        if others.len() > 1 {
            return Err("Use Ctrl, Win, Alt or Shift with only one other key.".into());
        }
        let count = [k.ctrl, k.win, k.alt, k.shift].iter().filter(|&&on| on).count();
        let Some(main) = k.main else {
            return match count {
                0 => Err("No keys were held.".into()),
                1 => match mods.down().next() {
                    // By itself the side matters: the left ones are part of too many shortcuts.
                    Some(vk @ (RCTRL | RALT)) if mods.down().count() == 1 => {
                        (k.ctrl, k.alt, k.lone) = (false, false, Some(vk));
                        Ok(k)
                    }
                    _ => Err(format!(
                        "{} by itself is part of too many other shortcuts. Add another key, or use Right Ctrl or \
                         Right Alt.",
                        k.label()
                    )),
                },
                _ => Ok(k),
            };
        };
        if let Some(why) = k.reserved(main) {
            return Err(format!("{} can't be used: {why}.", k.label()));
        }
        if !(k.ctrl || k.win || k.alt || fine_alone(main)) {
            return Err(format!("You need {} for typing. Hold Ctrl, Win or Alt with it.", k.label()));
        }
        Ok(k)
    }

    /// The major ones, which are never taken over.
    fn reserved(&self, main: u16) -> Option<&'static str> {
        let only_ctrl = self.ctrl && !self.win && !self.alt && !self.shift;
        match main {
            DELETE if self.ctrl && self.alt => Some("Windows keeps it for the security screen"),
            0x4C if self.win => Some("Windows keeps Win + L for locking the PC"),
            ESC if self.ctrl && self.shift => Some("it opens Task Manager"),
            ESC => Some("Esc throws a take away"),
            TAB if self.alt => Some("it switches windows"),
            F4 if self.alt => Some("it closes windows"),
            0x43 if only_ctrl => Some("it's Copy"),
            0x56 if only_ctrl => Some("it's Paste"),
            0x58 if only_ctrl => Some("it's Cut"),
            0x5A if only_ctrl => Some("it's Undo"),
            0x59 if only_ctrl => Some("it's Redo"),
            0x41 if only_ctrl => Some("it's Select all"),
            0x53 if only_ctrl => Some("it's Save"),
            _ => None,
        }
    }

    /// What these keys normally do in Windows, for the well-known ones that Talk To Me takes over.
    pub fn normally(&self) -> Option<&'static str> {
        let main = self.main?;
        Some(match (self.ctrl, self.win, self.alt, self.shift, main) {
            (false, true, false, false, 0x48) => "Windows voice typing",
            (false, true, false, false, SPACE) => "switching the keyboard language",
            (false, true, false, false, TAB) => "Task View",
            (false, true, false, false, 0x41) => "Quick settings",
            (false, true, false, false, 0x43) => "Copilot",
            (false, true, false, false, 0x44) => "showing the desktop",
            (false, true, false, false, 0x45) => "File Explorer",
            (false, true, false, false, 0x47) => "Game Bar",
            (false, true, false, false, 0x49) => "Windows Settings",
            (false, true, false, false, 0x4B) => "Cast",
            (false, true, false, false, 0x4E) => "notifications",
            (false, true, false, false, 0x50) => "choosing a display",
            (false, true, false, false, 0x52) => "the Run box",
            (false, true, false, false, 0x53 | 0x51) => "Windows search",
            (false, true, false, false, 0x56) => "clipboard history",
            (false, true, false, false, 0x57) => "Widgets",
            (false, true, false, false, 0x58) => "the Start button's menu",
            (false, true, false, false, 0xBE | 0xBA) => "the emoji panel",
            (false, true, false, true, 0x53) => "the Snipping Tool",
            (false, true, false, true, F23) => "Copilot",
            (false, false, true, false, SPACE) => "the window menu",
            (false, false, false, false, CAPS_LOCK) => "Caps Lock",
            (false, false, false, false, PRINT_SCREEN) => "screenshots",
            (false, false, false, false, F1) => "Help",
            (false, false, false, false, 0x74) => "refreshing a page",
            (false, false, false, false, 0x7A) => "full screen",
            _ => return None,
        })
    }
}

/// Collects the keys held in the window: they count together until every one is let go.
#[derive(Default)]
pub struct Recorder {
    down: Vec<u16>,
    held: Vec<u16>,
    last: u32,
}

impl Recorder {
    pub const fn new() -> Self {
        Recorder { down: Vec::new(), held: Vec::new(), last: 0 }
    }
    pub fn reset(&mut self) {
        *self = Self::new();
    }
    pub fn is_empty(&self) -> bool {
        self.down.is_empty()
    }
    pub fn is_down(&self, vk: u16) -> bool {
        self.down.contains(&vk)
    }
    /// A key went down (`time` in ms). A key still marked as held long after its last repeat had a key-up that
    /// never arrived (Ctrl + Alt + Del does that), so everything starts over.
    pub fn press(&mut self, vk: u16, time: u32) {
        if self.down.contains(&vk) {
            if time.wrapping_sub(self.last) > REPEAT_GAP_MS {
                self.reset();
            } else {
                self.last = time;
                return;
            }
        }
        self.last = time;
        if self.down.is_empty() {
            self.held.clear();
        }
        self.down.push(vk);
        if !self.held.contains(&vk) {
            self.held.push(vk);
        }
    }
    /// A key was let go. Returns all the keys that were held once the last one is up.
    pub fn release(&mut self, vk: u16) -> Option<Vec<u16>> {
        self.down.retain(|&d| d != vk);
        (self.down.is_empty() && !self.held.is_empty()).then(|| std::mem::take(&mut self.held))
    }
    /// "Ctrl + Shift" while they're still held.
    pub fn label(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        for (vks, name) in
            [([LCTRL, RCTRL], "Ctrl"), ([LWIN, RWIN], "Win"), ([LALT, RALT], "Alt"), ([LSHIFT, RSHIFT], "Shift")]
        {
            if vks.iter().any(|v| self.held.contains(v)) {
                names.push(name.into());
            }
        }
        names.extend(self.held.iter().filter(|&&v| !is_modifier(v)).map(|&v| key_name(v)));
        names.join(" + ")
    }
}

/// Windows repeats a held key at least this often (its longest first delay is 1 s), so a key-down later than
/// this after the last one is a new press whose key-up was missed.
pub const REPEAT_GAP_MS: u32 = 1200;

#[cfg(test)]
mod tests {
    use super::*;

    fn held(vks: &[u16]) -> Result<TalkKeys, String> {
        TalkKeys::from_held(vks)
    }

    #[test]
    fn the_default_is_ctrl_win() {
        assert_eq!(TalkKeys::parse("ctrl+win"), Ok(TalkKeys::DEFAULT));
        assert_eq!(TalkKeys::DEFAULT.stored(), "ctrl+win");
        assert_eq!(TalkKeys::DEFAULT.label(), "Ctrl + Win");
        assert_eq!(TalkKeys::parse("ctrl+windows"), Ok(TalkKeys::DEFAULT), "the Python app's name for it");
    }

    #[test]
    fn everything_allowed_survives_the_settings_file() {
        let mods: [&[u16]; 9] = [
            &[],
            &[LCTRL],
            &[LWIN],
            &[LALT],
            &[RCTRL],
            &[RALT],
            &[LCTRL, LSHIFT],
            &[LCTRL, LALT],
            &[LCTRL, LALT, RSHIFT, RWIN],
        ];
        let mut ok = 0;
        for m in mods {
            for vk in (7..=0xFEu16).filter(|v| !is_modifier(*v) && !(0x10..=0x12).contains(v)) {
                let mut keys = m.to_vec();
                if vk > 7 {
                    keys.push(vk); // vk 7 stands for "no other key"
                }
                if let Ok(k) = held(&keys) {
                    assert_eq!(TalkKeys::parse(&k.stored()), Ok(k), "{}", k.stored());
                    ok += 1;
                }
            }
        }
        assert!(ok > 1000);
    }

    #[test]
    fn major_shortcuts_are_refused() {
        for s in [
            "ctrl+alt+delete",
            "ctrl+alt+shift+delete",
            "win+l",
            "ctrl+shift+esc",
            "ctrl+esc",
            "alt+tab",
            "alt+f4",
            "ctrl+c",
            "ctrl+v",
            "ctrl+x",
            "ctrl+z",
            "ctrl+a",
            "ctrl+s",
        ] {
            assert!(TalkKeys::parse(s).unwrap_err().contains("can't be used"), "{s}");
        }
    }

    #[test]
    fn other_shortcuts_can_be_taken_over() {
        for s in ["win+h", "win+space", "ctrl+space", "ctrl+shift+v", "ctrl+alt+d", "alt+space", "f9", "caps lock"] {
            assert!(TalkKeys::parse(s).is_ok(), "{s}");
        }
        assert_eq!(TalkKeys::parse("win+h").unwrap().normally(), Some("Windows voice typing"));
        assert_eq!(TalkKeys::parse("ctrl+alt+d").unwrap().normally(), None);
    }

    #[test]
    fn typing_keys_need_a_modifier() {
        for s in ["a", "shift+a", "space", "enter", "left", "num 5", "shift+space", "delete"] {
            assert!(TalkKeys::parse(s).unwrap_err().contains("for typing"), "{s}");
        }
    }

    #[test]
    fn one_modifier_alone() {
        for vk in [LCTRL, LALT, LSHIFT, RSHIFT, LWIN, RWIN] {
            assert!(held(&[vk]).is_err());
        }
        let right = held(&[RCTRL]).unwrap();
        assert_eq!((right.label().as_str(), right.stored().as_str()), ("Right Ctrl", "right ctrl"));
        let mut m = Mods::NONE;
        m.set(LCTRL, true);
        assert!(!right.mods_held(m), "the left Ctrl keeps working as usual");
        m.set(RCTRL, true);
        assert!(right.mods_held(m));
        assert!(held(&[LCTRL, RCTRL]).is_err());
        assert_eq!(held(&[RCTRL, RWIN]), Ok(TalkKeys::DEFAULT), "either side counts in a combination");
    }

    #[test]
    fn nonsense_is_refused() {
        assert!(held(&[]).is_err());
        assert!(held(&[LCTRL, 0x41, 0x42]).is_err());
        for s in ["", "+", "ctrl+banana", "f25", "key 1", "key 17", "key 999"] {
            assert!(TalkKeys::parse(s).is_err(), "{s}");
        }
    }

    #[test]
    fn only_the_exact_modifiers_start_a_key_combination() {
        let k = TalkKeys::parse("ctrl+space").unwrap();
        let mut m = Mods::NONE;
        m.set(LCTRL, true);
        assert!(k.mods_exact(m));
        m.set(LSHIFT, true);
        assert!(!k.mods_exact(m) && k.mods_held(m));
    }

    #[test]
    fn recorder_waits_for_every_key_up() {
        let mut r = Recorder::new();
        r.press(LCTRL, 0);
        r.press(SPACE, 100);
        r.press(SPACE, 600);
        assert_eq!(r.label(), "Ctrl + Space");
        assert_eq!(r.release(SPACE), None);
        assert_eq!(r.release(LCTRL), Some(vec![LCTRL, SPACE]));
        // Ctrl + Alt + Del: the key-ups never arrive; the next press starts over.
        r.press(LCTRL, 1000);
        r.press(LALT, 1100);
        r.press(LCTRL, 9000);
        assert_eq!(r.release(LCTRL), Some(vec![LCTRL]));
    }

    #[test]
    fn copilot_key_has_its_name() {
        assert_eq!(TalkKeys::parse("win+shift+f23").unwrap().label(), "Copilot key");
    }
}
