//! The text rules from talktome.py (the Python app), ported so both apps turn the same speech into the same
//! text: filler removal, numbers and times, spoken punctuation, voice formatting (lists, bold), Markdown -> HTML,
//! and your word list + auto-fixes. Ported from the Mac app's line-by-line port (TextPipeline.swift) and checked
//! against the same golden file (mac/Tests/TalkToMeCoreTests/golden.json, made by mac/tools/make_golden.py from
//! talktome.py's own code). When a rule changes in talktome.py, change it here too and re-run make_golden.py.

use fancy_regex::{Captures, Regex};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug)]
pub struct TextOptions {
    pub remove_fillers: bool,
    pub fix_numbers: bool,
    pub voice_punctuation: bool,
    pub voice_formatting: bool,
    pub auto_numbered_lists: bool,
    pub rich_paste: bool,
}

impl Default for TextOptions {
    fn default() -> Self {
        Self {
            remove_fillers: true,
            fix_numbers: true,
            voice_punctuation: true,
            voice_formatting: true,
            auto_numbered_lists: true,
            rich_paste: true,
        }
    }
}

// ---------------------------------------------------------------------------------------------- regex helpers

/// A regex that reads like Python's `re` (lookarounds included, via fancy-regex).
struct Rx {
    re: Regex,
}

/// One match, with owned positions so the text can be sliced freely.
struct M<'a> {
    s: &'a str,
    start: usize,
    end: usize,
    groups: Vec<Option<(usize, usize)>>,
    names: &'a HashMap<String, usize>,
}

impl<'a> M<'a> {
    fn text(&self) -> &'a str {
        &self.s[self.start..self.end]
    }
    fn g(&self, i: usize) -> Option<&'a str> {
        self.groups.get(i).copied().flatten().map(|(a, b)| &self.s[a..b])
    }
    fn n(&self, name: &str) -> Option<&'a str> {
        self.names.get(name).and_then(|&i| self.g(i))
    }
    fn span(&self, name: &str) -> Option<(usize, usize)> {
        self.names.get(name).and_then(|&i| self.groups.get(i).copied().flatten())
    }
}

const I: u8 = 1;
const S: u8 = 2;
const MULTI: u8 = 4;

struct Compiled {
    rx: Rx,
    names: HashMap<String, usize>,
}

impl Compiled {
    fn new(pattern: &str, flags: u8) -> Self {
        let mut p = String::new();
        if flags & I != 0 {
            p.push_str("(?i)");
        }
        if flags & S != 0 {
            p.push_str("(?s)");
        }
        if flags & MULTI != 0 {
            p.push_str("(?m)");
        }
        p.push_str(pattern);
        let re = Regex::new(&p).unwrap_or_else(|e| panic!("bad pattern {pattern}: {e}"));
        let names = re.capture_names().enumerate().filter_map(|(i, n)| n.map(|n| (n.to_string(), i))).collect();
        Self { rx: Rx { re }, names }
    }

    fn wrap<'a>(&'a self, s: &'a str, c: &Captures<str>) -> M<'a> {
        let m = c.get(0).unwrap();
        M {
            s,
            start: m.start(),
            end: m.end(),
            groups: (0..c.len()).map(|i| c.get(i).map(|g| (g.start(), g.end()))).collect(),
            names: &self.names,
        }
    }

    /// re.finditer
    fn all<'a>(&'a self, s: &'a str) -> Vec<M<'a>> {
        self.rx.re.captures_iter(s).filter_map(|c| c.ok()).map(|c| self.wrap(s, &c)).collect()
    }

    /// re.search
    fn first<'a>(&'a self, s: &'a str) -> Option<M<'a>> {
        self.rx.re.captures(s).ok().flatten().map(|c| self.wrap(s, &c))
    }

    fn test(&self, s: &str) -> bool {
        self.rx.re.is_match(s).unwrap_or(false)
    }

    /// re.match: only at the very start of the string.
    fn match_start<'a>(&'a self, s: &'a str) -> Option<M<'a>> {
        self.first(s).filter(|m| m.start == 0)
    }

    /// re.sub with a function. count 0 = all.
    fn sub_n(&self, s: &str, count: usize, f: impl Fn(&M) -> String) -> String {
        let mut out = String::with_capacity(s.len());
        let mut pos = 0;
        for (n, m) in self.all(s).iter().enumerate() {
            if count > 0 && n >= count {
                break;
            }
            out.push_str(&s[pos..m.start]);
            out.push_str(&f(m));
            pos = m.end;
        }
        out.push_str(&s[pos..]);
        out
    }

    fn sub(&self, s: &str, f: impl Fn(&M) -> String) -> String {
        self.sub_n(s, 0, f)
    }

    /// re.sub with a fixed replacement (no group references).
    fn sub_str(&self, s: &str, rep: &str) -> String {
        self.sub(s, |_| rep.to_string())
    }

    /// re.split (patterns without capture groups).
    fn split(&self, s: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut pos = 0;
        for m in self.all(s) {
            out.push(s[pos..m.start].to_string());
            pos = m.end;
        }
        out.push(s[pos..].to_string());
        out
    }
}

#[allow(unused_macros)]
macro_rules! rx {
    ($name:ident, $pat:expr) => {
        rx!($name, $pat, 0);
    };
    ($name:ident, $pat:expr, $flags:expr) => {
        #[allow(non_snake_case)]
        fn $name() -> &'static Compiled {
            static C: OnceLock<Compiled> = OnceLock::new();
            C.get_or_init(|| Compiled::new(&$pat, $flags))
        }
    };
}

// Python string helpers, so the port reads like the original.
fn py_lstrip<'a>(s: &'a str, chars: Option<&str>) -> &'a str {
    s.trim_start_matches(|c: char| chars.map_or(c.is_whitespace(), |cs| cs.contains(c)))
}
fn py_rstrip<'a>(s: &'a str, chars: Option<&str>) -> &'a str {
    s.trim_end_matches(|c: char| chars.map_or(c.is_whitespace(), |cs| cs.contains(c)))
}
fn py_strip<'a>(s: &'a str, chars: Option<&str>) -> &'a str {
    py_lstrip(py_rstrip(s, chars), chars)
}
fn strip(s: &str) -> &str {
    py_strip(s, None)
}
/// s[0].upper() + s[1:]
fn cap_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------- cleanup

rx!(FILLERS, r"(?<![\w'])(?:um+|uh+|uhm+|erm+|ah+|hmm+|mm+)(?![\w'])[,.]?\s*", I);
rx!(NEWPARA, r"[,.;]?\s*\bnew paragraph\b[,.;:]?\s*", I);
rx!(NEWLINE, r"[,.;]?\s*\bnew line\b[,.;:]?\s*", I);
const HALLUCINATIONS: [&str; 9] = [
    "thank you.",
    "thanks for watching!",
    "thank you for watching.",
    "you",
    "bye.",
    "thanks for watching.",
    ".",
    "thank you so much for watching!",
    "subtitles by the amara.org community",
];

// 9.30 -> 9:30 when it reads like a time: followed by am/pm/o'clock, or after a word like "at" or "by".
rx!(
    TIME_AFTER_WORD,
    String::from(r"\b(at|by|from|until|till|to|around|about|before|after|since|is|it's|be|was|and|or|between)(\s+)")
        + r"(1[0-2]|0?[1-9])\.([0-5]\d)(?!\d|[.,]\d|\s*(?:%|percent|million|billion|thousand|times|x\b|dollars|bucks|"
        + r"euros|pounds|cents|kilo|kg|km|miles|meters|metres|feet|inches|pounds|grams|liters|litres|gb|mb|tb|degrees))",
    I
);
rx!(TIME_BEFORE_AMPM, r"\b(1[0-2]|0?[1-9])\.([0-5]\d)(?=\s*(?:a\.?m\b|p\.?m\b|o'clock))", I);
// A letter O spoken for zero inside a number: 4O5, O8 1234, 20O.
rx!(O_IN_NUMBER, r"\b(?=[\dOo]*\d)(?=[\dOo]*[Oo])[\dOo]{2,}\b");

pub fn fix_numbers(t: &str) -> String {
    let t = TIME_AFTER_WORD().sub(t, |m| {
        format!("{}{}{}:{}", m.g(1).unwrap_or(""), m.g(2).unwrap_or(""), m.g(3).unwrap_or(""), m.g(4).unwrap_or(""))
    });
    let t = TIME_BEFORE_AMPM().sub(&t, |m| format!("{}:{}", m.g(1).unwrap_or(""), m.g(2).unwrap_or("")));
    O_IN_NUMBER().sub(&t, |m| m.text().replace(['O', 'o'], "0"))
}

rx!(MANY_SPACES, r"[ \t]{2,}");
rx!(SPACE_BEFORE_MARK, r" +([,.!?;:])");
rx!(LEADING_MARKS, r"^[,.;:\s]+");
rx!(LINE_START_LOWER, r"(^|\n)([a-z])");

pub fn local_cleanup(text: &str, o: &TextOptions) -> String {
    let mut t = strip(text).to_string();
    if o.remove_fillers {
        t = FILLERS().sub_str(&t, "");
    }
    t = NEWPARA().sub_str(&t, "\n\n");
    t = NEWLINE().sub_str(&t, "\n");
    t = MANY_SPACES().sub_str(&t, " ");
    t = SPACE_BEFORE_MARK().sub(&t, |m| m.g(1).unwrap_or("").to_string());
    t = LEADING_MARKS().sub_str(&t, "");
    if o.fix_numbers {
        t = fix_numbers(&t);
    }
    // Capitalize the start of the text and of each new line.
    t = LINE_START_LOWER().sub(&t, |m| m.g(1).unwrap_or("").to_string() + &m.g(2).unwrap_or("").to_uppercase());
    py_strip(&t, Some(" ")).to_string()
}

rx!(WORDS_AZ, r"[a-z']+");

/// Nothing worth pasting: empty, a known Whisper hallucination on a short take, or Whisper reading back
/// its word-list hint on near-silence.
pub fn is_junk(raw: &str, seconds: f32, hint: &str) -> bool {
    if raw.is_empty() {
        return true;
    }
    let low = raw.to_lowercase();
    if HALLUCINATIONS.contains(&strip(&low)) && seconds < 2.0 {
        return true;
    }
    let hint_low = hint.to_lowercase();
    let words: std::collections::HashSet<&str> = WORDS_AZ().all(&low).iter().map(|m| m.text()).collect();
    let vocab: std::collections::HashSet<&str> = WORDS_AZ().all(&hint_low).iter().map(|m| m.text()).collect();
    !words.is_empty() && words.is_subset(&vocab)
}

// ---------------------------------------------------------------------------------------------- formatting

rx!(
    LIST_MARK,
    String::from(r"[,.;]?\s*\b(?P<kind>")
        + r"(?:end|stop|close|exit)\s+(?:of\s+)?(?:the\s+)?(?:bullet(?:ed)?\s+|numbered\s+)?(?:list|bullets|points)"
        + r"|(?P<loose>(?:and|in)\s+(?:of\s+)?list)"
        + r"|(?:start\s+(?:a\s+)?|create\s+(?:a\s+)?|make\s+(?:a\s+)?)?bullet(?:ed)?[\s-]*(?:point[\s-]*)?list"
        + r"|bullet[\s-]*points"
        + r"|(?:start\s+(?:a\s+)?|create\s+(?:a\s+)?|make\s+(?:a\s+)?)?number(?:ed)?[\s-]*list"
        + r"|(?P<bullets>bullets)(?=[,.:;]|\s*$)"
        + r")\b[,.;:]?\s*",
    I
);
rx!(BOLD, r"\b(?:start\s+)?bold\b[,.:;]?\s*(?P<body>.+?)[,.;]?\s*\b(?:end|stop|un|close)[\s-]?bold\b", I | S);
rx!(BOLD_LOOSE, r"(?:\bstart\s+bold\b[,.:;]?|\bbold[,.:;])\s*(?P<body>.+?)[,.;]?\s*\b(?:and|in)\s+bold\b", I | S);
rx!(BOLD_OPEN, r"^\s*(?:start\s+)?bold\b[,.:;]\s*(?P<body>\S.*?)[\s.,;]*$", I | S);
rx!(SPOKEN_COLON, r"[,.]?\s*\bcolon\b[,.]?", I);
rx!(
    ITEM_WORD,
    String::from(r"[,.;:]?\s*\b(?:bullet(?:\s+point)?|next\s+(?:item|bullet|point)|new\s+(?:item|bullet))\b[,.:;]?\s*")
        + r"|\s*\n\s*",
    I
);
const NUM_WORDS: [&str; 10] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
const ORDINALS: [&str; 10] =
    ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];
rx!(
    ORDINAL,
    String::from(r"(?:(?<=^)|(?<=[.!?:;]\s)|(?<=\n))\s*(?P<ord>(?:")
        + &ORDINALS.join("|")
        + r")(?:ly)?"
        + r"|number\s+(?:"
        + &NUM_WORDS.join("|")
        + r"|\d{1,2}))\b(?:\s+(?:of\s+all|thing|up|off))?[,.:;]?\s*",
    I
);

fn ordinal_index(word: &str) -> usize {
    let lw = word.to_lowercase();
    let w = if lw.ends_with("ly") { lw.replace("ly", "") } else { lw };
    if w.starts_with("number") {
        let n = w.split_whitespace().last().unwrap_or("");
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return n.parse().unwrap_or(0);
        }
        return NUM_WORDS.iter().position(|x| *x == n).map_or(0, |i| i + 1);
    }
    ORDINALS.iter().position(|x| *x == w).map_or(0, |i| i + 1)
}

/// The longest run of in-order ordinals starting at 1 ("first ... second ... third"), as (start, end), or [].
fn ordinal_run(text: &str) -> Vec<(usize, usize)> {
    let mut run: Vec<(usize, usize)> = Vec::new();
    for m in ORDINAL().all(text) {
        let i = ordinal_index(m.n("ord").unwrap_or(""));
        if i == run.len() + 1 {
            run.push((m.start, m.end));
        } else if i == 1 && run.len() < 2 {
            run = vec![(m.start, m.end)];
        }
    }
    run
}

rx!(ITEM_LEAD, r"^\s*(?:and|then|also)\b\s*", I);
rx!(ITEM_TRAIL_AND, r"[,\s]+and$", I);
rx!(ITEM_FIRST_WORD, r"^(\*\*)?(\w)");

fn clean_item(p0: &str) -> String {
    let p = ITEM_LEAD().sub_str(py_strip(p0, Some(" ,.;:-\t\n")), "");
    let p = ITEM_TRAIL_AND().sub_str(&p, "");
    let p = py_strip(&p, Some(" ,.;:-"));
    if p.is_empty() {
        return String::new();
    }
    ITEM_FIRST_WORD().sub_n(p, 1, |m| m.g(1).unwrap_or("").to_string() + &m.g(2).unwrap_or("").to_uppercase())
}

rx!(AND_OR_START, r"(?:and|or)\b", I);
rx!(WORD, r"\w+");
rx!(AND_OR_SPLIT, r"\s+(?:and|or)\s+");

/// Split on commas. "A, B, and send it to Sarah, Bob and Ann": everything after the "and ..." piece belongs
/// to that last item. With short_only, only split when every piece is 3 words or fewer (a grocery list).
fn comma_split(sentence: &str, short_only: bool) -> Vec<String> {
    let parts: Vec<&str> = sentence.split(',').filter(|p| !py_strip(p, Some(" .;")).is_empty()).map(strip).collect();
    if parts.len() < 2 {
        return vec![sentence.to_string()];
    }
    let mut merged: Vec<String> = Vec::new();
    for p in parts {
        let n = merged.len();
        if n > 1 && AND_OR_START().match_start(&merged[n - 1]).is_some() {
            merged[n - 1] = format!("{}, {}", merged[n - 1], p);
        } else {
            merged.push(p.to_string());
        }
    }
    if merged.iter().any(|m| WORD().all(m).len() > 3) {
        return if short_only { vec![sentence.to_string()] } else { merged };
    }
    // A short list: "eggs, milk and bread" -> eggs / milk / bread.
    let last = AND_OR_SPLIT().split(merged.last().unwrap());
    if last.len() == 2 {
        merged.pop();
        merged.extend(last);
    }
    merged
}

rx!(HAS_SENTENCES, r"[.;?!]\s*\S");
rx!(SENTENCE_SPLIT, r"(?<=[.;?!])\s+");

fn items(seg: &str) -> Vec<String> {
    let run = ordinal_run(seg);
    let parts: Vec<String> = if ITEM_WORD().test(strip(seg)) {
        ITEM_WORD().split(seg) // explicit markers win; punctuation inside items is kept
    } else if run.len() >= 2 {
        let mut parts = vec![seg[..run[0].0].to_string()];
        for (i, &(_, end)) in run.iter().enumerate() {
            let next = if i + 1 < run.len() { run[i + 1].0 } else { seg.len() };
            parts.push(seg[end..next].to_string());
        }
        parts
    } else if HAS_SENTENCES().test(py_strip(seg, Some(" .;"))) {
        SENTENCE_SPLIT().split(seg).iter().flat_map(|s| comma_split(s, true)).collect()
    } else {
        comma_split(seg, false)
    };
    parts.iter().map(|p| clean_item(p)).filter(|p| !p.is_empty()).collect()
}

rx!(SENTENCE_END_THEN_MORE, r"[.!?]\s+(?=\S)");

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Bullet,
    Num,
}

/// "first ... second ... third ..." (3 or more, in order) becomes a numbered list.
/// The last item ends at its first sentence end when more text follows.
fn auto_numbered(t: &str) -> Option<Vec<(Kind, String)>> {
    let run = ordinal_run(t);
    if run.len() < 3 {
        return None;
    }
    let mut its: Vec<String> = Vec::new();
    for (i, &(_, end)) in run.iter().enumerate() {
        let next = if i + 1 < run.len() { run[i + 1].0 } else { t.len() };
        its.push(t[end..next].to_string());
    }
    let mut last = its.pop().unwrap();
    let mut after = String::new();
    if let Some(m) = SENTENCE_END_THEN_MORE().first(&last) {
        after = last[m.end..].to_string();
        last = last[..m.end].to_string();
    }
    its.push(last);
    Some(vec![
        (Kind::Text, t[..run[0].0].to_string()),
        (Kind::Num, its.iter().map(|s| strip(s)).collect::<Vec<_>>().join("\n")),
        (Kind::Text, after),
    ])
}

fn render(pieces: &[(Kind, String)]) -> String {
    let mut out = String::new();
    for (kind, seg0) in pieces {
        if *kind == Kind::Text {
            let seg = strip(seg0);
            if seg.is_empty() {
                continue;
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if out.ends_with('\n') {
                out.push_str(&cap_first(seg));
            } else {
                out.push_str(seg);
            }
        } else {
            let its = items(seg0);
            if its.is_empty() {
                continue;
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out = py_rstrip(&out, None).to_string() + "\n";
            }
            for (i, it) in its.iter().enumerate() {
                if *kind == Kind::Num {
                    out.push_str(&format!("{}. ", i + 1));
                } else {
                    out.push_str("- ");
                }
                out.push_str(it);
                out.push('\n');
            }
        }
    }
    let ends_nl = out.ends_with('\n');
    py_strip(&out, Some("\n")).to_string() + if ends_nl { "\n" } else { "" }
}

rx!(NUMBER_WORD, r"\bnumber");

/// Turns spoken formatting commands into Markdown.
pub fn apply_formatting(text: &str, o: &TextOptions) -> String {
    let t = SPOKEN_COLON().sub(text, |m| {
        if TALKING_ABOUT().test(&text[..m.start]) {
            m.text().to_string()
        } else {
            ":".into()
        }
    });
    let bold_body = |m: &M| format!("**{}**", py_strip(m.n("body").unwrap_or(""), Some(" ,.;")));
    let mut b = BOLD().sub(&t, bold_body);
    b = BOLD_LOOSE().sub(&b, bold_body);
    if b == t {
        b = BOLD_OPEN().sub(&t, bold_body);
    }
    let t = b;
    let mut pieces: Vec<(Kind, String)> = Vec::new();
    let mut pos = 0;
    let mut mode: Option<Kind> = None;
    for m in LIST_MARK().all(&t) {
        if m.start < pos {
            continue;
        }
        let kind = m.n("kind").unwrap_or("").to_lowercase();
        let loose = m.n("loose").is_some();
        if loose && mode.is_none() {
            continue; // "and list" / "in list" are ordinary words unless a list is open
        }
        let seg = &t[pos..m.start];
        let closing = loose || ["end", "stop", "close", "exit"].iter().any(|k| kind.starts_with(k)) || mode.is_some();
        if mode.is_none() && !closing {
            let dot = if t[m.start..].starts_with('.') { "." } else { "" };
            pieces.push((Kind::Text, format!("{seg}{dot}")));
            mode = Some(if NUMBER_WORD().test(&kind) { Kind::Num } else { Kind::Bullet });
        } else if let Some(md) = mode {
            pieces.push((md, seg.to_string()));
            mode = None;
        } else {
            pieces.push((Kind::Text, seg.to_string())); // stray "end list"
        }
        pos = m.end;
    }
    pieces.push((mode.unwrap_or(Kind::Text), t[pos..].to_string()));
    if pieces.len() == 1 {
        // No "bullet list": "bullet" before two or more items, or first/second/third, still makes a list.
        let words: Vec<_> = ITEM_WORD().all(&t).into_iter().filter(|m| !m.text().contains('\n')).collect();
        if words.len() >= 2 {
            pieces =
                vec![(Kind::Text, t[..words[0].start].to_string()), (Kind::Bullet, t[words[0].start..].to_string())];
        } else if o.auto_numbered_lists {
            if let Some(p) = auto_numbered(&t) {
                pieces = p;
            }
        }
    }
    if pieces.len() == 1 {
        return t;
    }
    render(&pieces)
}

// ---------------------------------------------------------------------------------------------- spoken punctuation

// Kinds: 'L' attaches to the word before (", ; : ) ."), 'R' attaches to the word after ("( and open quote"),
// 'J' joins both sides (hyphen, em dash). 'E' marks end a sentence, so the next word is capitalized.
const PUNCT_WORDS: [(&str, &str, char); 15] = [
    (r"semi[\s-]?colons?", ";", 'L'),
    (r"colon", ":", 'L'),
    (r"comma", ",", 'L'),
    (r"(?:period|full\s+stop)", ".", 'E'),
    (r"question\s+mark", "?", 'E'),
    (r"exclamation\s+(?:point|mark)", "!", 'E'),
    (r"(?:ellipsis|dot\s+dot\s+dot)", "...", 'L'),
    (r"(?:open|left|start)\s+(?:paren|parens|parenthesis|parentheses|parenthese)", "(", 'R'),
    (r"(?:close|closed|right|end)\s+(?:paren|parens|parenthesis|parentheses|parenthese)", ")", 'L'),
    (r"(?:open|left)\s+bracket", "[", 'R'),
    (r"(?:close|closed|right)\s+bracket", "]", 'L'),
    (r"(?:open|begin|start)\s+quotes?", "\"", 'R'),
    (r"(?:close|closed|end)\s+quotes?|unquote", "\"", 'L'),
    (r"(?:em|m)[\s-]?dash|dash", "\u{2014}", 'J'),
    (r"hyphen", "-", 'J'),
];
rx!(
    PUNCT_WORD,
    String::from(r"(?P<pre>[ \t]*[,.;:!?]*[ \t]*)\b(?P<w>")
        + &PUNCT_WORDS.iter().map(|p| format!("(?:{})", p.0)).collect::<Vec<_>>().join("|")
        + r")\b(?P<post>[,.;:!?]*)(?P<sp>[ \t]*)",
    I
);
fn punct_lookup() -> &'static Vec<(Compiled, &'static str, char)> {
    static L: OnceLock<Vec<(Compiled, &'static str, char)>> = OnceLock::new();
    L.get_or_init(|| PUNCT_WORDS.iter().map(|p| (Compiled::new(&format!("(?:{})$", p.0), I), p.1, p.2)).collect())
}
// Words that mean you're talking about the mark, not asking for it.
rx!(
    TALKING_ABOUT,
    String::from(r"\b(?:a|an|the|this|that|each|every|one|no|any|your|my|oxford|serial|trial|grace|")
        + r"waiting|time|same|short|long|test|cooling|of)\s*$",
    I
);
const LOWER: &str = "\u{E000}";
const UPPER: &str = "\u{E001}";
rx!(OF_AFTER, r"\s*of\b", I);
rx!(SENTENCE_MARK, r"[.!?]");
rx!(NOT_KEEP, r"[^.!?:;]");
rx!(AFTER_LOWER, String::from(LOWER) + r"(\s*)(?!I\b|I')([A-Z])(?=[a-z])");
rx!(AFTER_UPPER, String::from(UPPER) + r"(\s*)([a-z])");
rx!(SPACE_BEFORE_CLOSER, r"[ \t]+([,.;:!?)\]])");
rx!(SPACE_AFTER_OPENER, r"([(\[])[ \t]+");
rx!(TRAILING_SPACE, r"[ \t]+(\n|$)");
rx!(LEADING_SPACE, r"^[ \t]+");

pub fn apply_spoken_punctuation(text: &str) -> String {
    if !PUNCT_WORD().test(text) {
        return text.to_string();
    }
    let mut t = PUNCT_WORD().sub(text, |m| {
        let (ws, we) = m.span("w").unwrap_or((m.start, m.start));
        if TALKING_ABOUT().test(&text[..ws]) {
            return m.text().to_string();
        }
        let word = &text[ws..we];
        let lw = word.to_lowercase();
        if (lw == "period" || lw == "dash") && OF_AFTER().match_start(&text[we..]).is_some() {
            return m.text().to_string(); // "period of time", "dash of salt"
        }
        let Some((_, sym, kind)) = punct_lookup().iter().find(|p| p.0.match_start(word).is_some()) else {
            return m.text().to_string();
        };
        let whisper_end = SENTENCE_MARK().test(m.n("post").unwrap_or("")); // Whisper thought a sentence ended here
        match kind {
            'R' => {
                // Keep a real sentence end and drop pause commas. "3. Open paren. Maybe" (the command said as its
                // own sentence) is all pauses, so both periods go.
                let keep = if whisper_end { String::new() } else { NOT_KEEP().sub_str(m.n("pre").unwrap_or(""), "") };
                let tail = if whisper_end && keep.is_empty() { LOWER } else { "" };
                format!("{keep} {sym}{tail}")
            }
            'J' => format!("{sym}{}", if whisper_end { LOWER } else { "" }),
            'E' => format!("{sym} {UPPER}"),
            _ => format!("{sym} {}", if whisper_end { LOWER } else { "" }),
        }
    });
    t = AFTER_LOWER().sub(&t, |m| m.g(1).unwrap_or("").to_string() + &m.g(2).unwrap_or("").to_lowercase());
    t = AFTER_UPPER().sub(&t, |m| m.g(1).unwrap_or("").to_string() + &m.g(2).unwrap_or("").to_uppercase());
    t = t.replace(LOWER, "").replace(UPPER, "");
    t = SPACE_BEFORE_CLOSER().sub(&t, |m| m.g(1).unwrap_or("").to_string()); // no space before closing marks
    t = SPACE_AFTER_OPENER().sub(&t, |m| m.g(1).unwrap_or("").to_string()); // none after opening ones
    t = MANY_SPACES().sub_str(&t, " ");
    t = TRAILING_SPACE().sub(&t, |m| m.g(1).unwrap_or("").to_string());
    LEADING_SPACE().sub_str(&t, "")
}

// ---------------------------------------------------------------------------------------------- rich text

rx!(HAS_MARKDOWN, r"^(?:- |\d+\. )|\*\*", MULTI);
rx!(MD_BOLD, r"\*\*(.+?)\*\*");
rx!(MD_ITEM, r"^(- |\d+\. )(.*)$");

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#x27;")
}

/// Small Markdown subset (bullets, numbers, bold, line breaks) to HTML for rich-text apps.
pub fn markdown_to_html(md: &str) -> Option<String> {
    if !HAS_MARKDOWN().test(md) {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    let mut open: Option<&str> = None;
    for line in md.split('\n') {
        let esc = MD_BOLD().sub(&html_escape(line), |m| format!("<b>{}</b>", m.g(1).unwrap_or("")));
        let m = MD_ITEM().match_start(&esc);
        let tag = m.as_ref().map(|m| if m.g(1) == Some("- ") { "ul" } else { "ol" });
        if tag != open {
            if let Some(o) = open {
                out.push(format!("</{o}>"));
            }
            if let Some(t) = tag {
                out.push(format!("<{t}>"));
            }
            open = tag;
        }
        if let Some(m) = m {
            out.push(format!("<li>{}</li>", m.g(2).unwrap_or("")));
        } else if !strip(&esc).is_empty() {
            out.push(format!("<div>{esc}</div>"));
        }
    }
    if let Some(o) = open {
        out.push(format!("</{o}>"));
    }
    Some(out.concat())
}

// ---------------------------------------------------------------------------------------------- whole pipeline

/// What talktome.py's _handle does with Whisper's words, in the same order. Returns the text and, when it has
/// lists or bold, an HTML version for rich-text apps.
pub fn process(raw: &str, o: &TextOptions, fix: impl Fn(&str) -> String) -> (String, Option<String>) {
    let mut text = fix(&local_cleanup(raw, o));
    if o.voice_punctuation {
        text = apply_spoken_punctuation(&text);
    }
    if o.voice_formatting {
        text = apply_formatting(&text, o);
    }
    let html = if o.rich_paste && o.voice_formatting && !text.is_empty() { markdown_to_html(&text) } else { None };
    (text, html)
}

// ---------------------------------------------------------------------------------------------- your words

pub const WORDS_HEADER: &str = "# Your word list: names and jargon Talk To Me should spell your way.
# One word or phrase per line. Saved changes apply to your next dictation, no restart needed.
# The words are given to Whisper as hints (the first few hundred characters are used, so put the most important first).
";
pub const FIXES_HEADER: &str = "# Auto-fixes: words Whisper keeps getting wrong, and what they should be.
# One per line:   heard as -> should be      e.g.   Matthew -> Mathew
# Matches whole words, ignoring capitals. Saved changes apply to your next dictation, no restart needed.
# Tip: tray menu > Fix a word... adds lines here for you.
";

/// Python's re.escape (only used to sort the fixes the same way the Python app does).
fn py_re_escape(s: &str) -> String {
    let special = "()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c";
    s.chars().fold(String::new(), |mut out, c| {
        if special.contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

#[derive(Default)]
struct ListsState {
    stamps: HashMap<PathBuf, Option<(std::time::SystemTime, u64)>>,
    words: Vec<String>,
    hint: String,
    fixes: HashMap<String, String>,
    fix_re: Option<std::sync::Arc<Compiled>>,
}

/// The app's lists (set up by the worker at start; the Fix a word dialog uses them too).
pub static LISTS: OnceLock<PersonalLists> = OnceLock::new();

/// words.txt (hints for Whisper) and fixes.txt (find and replace after transcription), same files and format
/// as the Python app. Plain text so they're easy to edit; re-read only when a file changes.
pub struct PersonalLists {
    pub words_path: PathBuf,
    pub fixes_path: PathBuf,
    max_hint_chars: usize,
    state: Mutex<ListsState>,
}

fn read_lines(path: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(path) else { return Vec::new() };
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    raw.lines().map(strip).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
}

impl PersonalLists {
    pub fn new(folder: &Path, max_hint_chars: usize) -> Self {
        let words_path = folder.join("words.txt");
        let fixes_path = folder.join("fixes.txt");
        if !words_path.exists() {
            let _ = std::fs::write(&words_path, format!("{WORDS_HEADER}\n"));
        }
        if !fixes_path.exists() {
            let _ = std::fs::write(&fixes_path, FIXES_HEADER);
        }
        let l = Self { words_path, fixes_path, max_hint_chars, state: Mutex::new(ListsState::default()) };
        l.refresh();
        l
    }

    fn changed(st: &mut ListsState, path: &Path) -> bool {
        let stamp = std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if st.stamps.get(path) == Some(&stamp) {
            return false;
        }
        st.stamps.insert(path.to_path_buf(), stamp);
        true
    }

    /// Cheap when nothing changed (two stat calls).
    pub fn refresh(&self) {
        let mut st = self.state.lock().unwrap();
        if Self::changed(&mut st, &self.words_path) {
            let mut seen = std::collections::HashSet::new();
            let words: Vec<String> =
                read_lines(&self.words_path).into_iter().filter(|w| seen.insert(w.clone())).collect();
            let mut hint = String::new();
            for w in &words {
                let next = if hint.is_empty() { w.clone() } else { format!("{hint}, {w}") };
                if next.chars().count() > self.max_hint_chars {
                    break;
                }
                hint = next;
            }
            st.words = words;
            st.hint = hint;
        }
        if Self::changed(&mut st, &self.fixes_path) {
            let mut fixes: HashMap<String, String> = HashMap::new();
            let mut order: Vec<String> = Vec::new();
            for ln in read_lines(&self.fixes_path) {
                let Some((heard, right)) = ln.split_once("->") else { continue };
                let (heard, right) = (strip(heard), strip(right));
                if heard.is_empty() {
                    continue;
                }
                let key = heard.to_lowercase();
                if !fixes.contains_key(&key) {
                    order.push(key.clone());
                }
                fixes.insert(key, right.to_string());
            }
            st.fix_re = if fixes.is_empty() {
                None
            } else {
                // Longest first, like the Python app (stable for equal lengths).
                let mut alts: Vec<(usize, String)> = order
                    .iter()
                    .map(|h| {
                        let py_len = py_re_escape(h).replace("\\ ", " ").replace(' ', r"\s+").chars().count();
                        (py_len, fancy_regex::escape(h).replace(' ', r"\s+"))
                    })
                    .collect();
                alts.sort_by_key(|a| std::cmp::Reverse(a.0));
                let pat = format!(
                    r"(?<![\w'])(?:{})(?!\w)(?!'(?!s\b)\w)",
                    alts.into_iter().map(|a| a.1).collect::<Vec<_>>().join("|")
                );
                Some(std::sync::Arc::new(Compiled::new(&pat, I)))
            };
            st.fixes = fixes;
        }
    }

    pub fn hint(&self) -> String {
        self.state.lock().unwrap().hint.clone()
    }

    pub fn fix(&self, text: &str) -> String {
        let (rx, fixes) = {
            let st = self.state.lock().unwrap();
            (st.fix_re.clone(), st.fixes.clone())
        };
        let Some(rx) = rx else { return text.to_string() };
        if text.is_empty() {
            return String::new();
        }
        rx.sub(text, |m| {
            let got = m.text();
            let key = got.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
            let mut right = fixes.get(&key).cloned().unwrap_or_else(|| got.to_string());
            // Keep a capital at the start of a sentence. Possessive 's still matches ("Matthew's").
            let r0_lower = right.chars().next().is_some_and(|c| c.is_lowercase());
            let g0_upper = got.chars().next().is_some_and(|c| c.is_uppercase());
            if r0_lower && g0_upper {
                right = cap_first(&right);
            }
            right
        })
    }

    /// Tray > Fix a word...: "heard -> right", and optionally add the right spelling to the word list.
    pub fn add_fix(&self, heard: &str, right: &str, add_word: bool) {
        let heard = heard.split_whitespace().collect::<Vec<_>>().join(" ");
        let right = right.split_whitespace().collect::<Vec<_>>().join(" ");
        if heard.is_empty() {
            return;
        }
        if heard != right {
            let cur = std::fs::read_to_string(&self.fixes_path).unwrap_or_else(|_| FIXES_HEADER.to_string());
            let cur = cur.strip_prefix('\u{feff}').unwrap_or(&cur);
            let mut lines: Vec<&str> = cur
                .lines()
                .filter(|l| {
                    !l.contains("->")
                        || strip(l.split("->").next().unwrap_or("")).to_lowercase() != heard.to_lowercase()
                })
                .collect();
            while lines.last() == Some(&"") {
                lines.pop();
            }
            let new_line = format!("{heard} -> {right}");
            lines.push(&new_line);
            let _ = std::fs::write(&self.fixes_path, lines.join("\n") + "\n");
        }
        let known = self.state.lock().unwrap().words.iter().any(|w| w.to_lowercase() == right.to_lowercase());
        if add_word && !right.is_empty() && !known {
            let cur = std::fs::read_to_string(&self.words_path).unwrap_or_else(|_| WORDS_HEADER.to_string());
            let _ = std::fs::write(&self.words_path, format!("{}\n{right}\n", py_rstrip(&cur, Some("\n"))));
        }
        self.refresh();
    }
}

// ---------------------------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        config: String,
        raw: String,
        text: String,
        html: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Golden {
        configs: HashMap<String, HashMap<String, bool>>,
        words: String,
        fixes: String,
        hint: String,
        cases: Vec<Case>,
    }

    fn golden() -> Golden {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../mac/Tests/TalkToMeCoreTests/golden.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn lists(g: &Golden) -> (PersonalLists, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ttm-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("words.txt"), &g.words).unwrap();
        std::fs::write(dir.join("fixes.txt"), &g.fixes).unwrap();
        (PersonalLists::new(&dir, 500), dir)
    }

    #[test]
    fn matches_python_app() {
        let g = golden();
        let (l, _dir) = lists(&g);
        assert_eq!(l.hint(), g.hint);
        let mut failures = Vec::new();
        for c in &g.cases {
            let cfg = &g.configs[&c.config];
            let get = |k: &str| *cfg.get(k).unwrap_or(&true);
            let o = TextOptions {
                remove_fillers: get("remove_fillers"),
                fix_numbers: get("fix_numbers"),
                voice_punctuation: get("voice_punctuation"),
                voice_formatting: get("voice_formatting"),
                auto_numbered_lists: get("auto_numbered_lists"),
                rich_paste: get("rich_paste"),
            };
            let (text, html) = process(&c.raw, &o, |t| l.fix(t));
            if text != c.text || html != c.html {
                failures.push(format!(
                    "[{}] {:?}\n  want {:?} {:?}\n  got  {:?} {:?}",
                    c.config, c.raw, c.text, c.html, text, html
                ));
            }
        }
        assert!(failures.is_empty(), "{}/{} differ:\n{}", failures.len(), g.cases.len(), failures.join("\n"));
    }

    #[test]
    fn junk() {
        assert!(is_junk("", 1.0, ""));
        assert!(is_junk("Thank you.", 1.0, ""));
        assert!(!is_junk("Thank you.", 3.0, ""));
        assert!(is_junk("Claude, Anthropic", 3.0, "Claude, Anthropic, GitHub"));
        assert!(!is_junk("Ask Claude", 3.0, "Claude, Anthropic"));
    }

    #[test]
    fn add_fix() {
        let g = golden();
        let (l, dir) = lists(&g);
        l.add_fix("Jon  Doe", "John Doe", true);
        // A file written in the same instant can keep the same stamp: force a re-read.
        l.state.lock().unwrap().stamps.clear();
        l.refresh();
        assert_eq!(l.fix("I met jon doe today"), "I met John Doe today");
        assert!(std::fs::read_to_string(dir.join("words.txt")).unwrap().contains("John Doe"));
    }
}
