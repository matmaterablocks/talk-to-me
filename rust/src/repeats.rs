//! Whisper repeating itself. Background noise (a boiler, a fan, a long pause) can get Whisper stuck saying the
//! last thing it heard again and again: "It's been happening a lot, It's been happening a lot, ...". Sometimes
//! the copies vary a little, sometimes a sentence just comes out twice, and on long takes the copies can be
//! spread over the pieces transcribed while you talk. Pure text work, well under a millisecond, so every pass
//! and every whole take is checked.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Repeat {
    /// A phrase of 4+ words said twice back to back: "Let me check that. Let me check that." Fixed by
    /// dropping the extra copy; no second pass.
    Doubled,
    /// Stuck in a loop: a phrase 3+ times in a row, or most of the text is the same clauses over and over.
    /// Worth one more pass, since a loop can swallow what was said after it.
    Loop,
}

/// Longest phrase looked for, in words (a long sentence said twice).
const MAX_PHRASE: usize = 40;

fn norm(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '\u{2019}')
        .replace('\u{2019}', "'")
        .to_lowercase()
}

fn norm_all(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| norm(w)).collect()
}

/// False when the phrase is itself a shorter phrase repeated ("no no", "go on go on"): that's counted
/// with the shorter phrase instead.
fn primitive(p: &[String]) -> bool {
    let n = p.len();
    !(1..n).any(|d| n % d == 0 && (d..n).all(|k| p[k] == p[k - d]))
}

/// How bad `reps` back-to-back copies of an `n`-word phrase are. People do say "no no no no",
/// "very very very good", "Thank you. Thank you." and restart a short phrase ("I think, I think").
fn classify(n: usize, reps: usize) -> Option<Repeat> {
    if (reps >= 3 && n >= 3) || (reps >= 4 && n * reps >= 10) {
        Some(Repeat::Loop)
    } else if reps >= 2 && n >= 4 {
        Some(Repeat::Doubled)
    } else {
        None
    }
}

/// Back-to-back copies starting at word `i`: (phrase length, copies, kind), shortest phrase first.
fn run_at(w: &[String], i: usize) -> Option<(usize, usize, Repeat)> {
    for n in 1..=MAX_PHRASE {
        if i + 2 * n > w.len() {
            break;
        }
        if w[i + n..i + 2 * n] != w[i..i + n] || w[i].is_empty() {
            continue;
        }
        let mut reps = 2;
        while i + (reps + 1) * n <= w.len() && w[i + reps * n..i + (reps + 1) * n] == w[i..i + n] {
            reps += 1;
        }
        if !primitive(&w[i..i + n]) {
            continue;
        }
        if let Some(kind) = classify(n, reps) {
            return Some((n, reps, kind));
        }
    }
    None
}

/// Clauses (split after , . ; : ! ?) as word ranges.
fn clauses(words: &[&str]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, w) in words.iter().enumerate() {
        if w.ends_with([',', '.', ';', ':', '!', '?']) || i + 1 == words.len() {
            out.push(start..i + 1);
            start = i + 1;
        }
    }
    out
}

/// Loops whose copies vary a little ("It's been happening a lot, it's been happening a lot. It's been
/// happening, a lot,"): clauses that already came earlier make up at least half the words, 10 words or more.
fn clause_loop(words: &[&str], w: &[String]) -> bool {
    if words.len() < 15 {
        return false;
    }
    let mut seen = std::collections::HashSet::new();
    let mut again = 0;
    for c in clauses(words) {
        let key: Vec<&str> = w[c.clone()].iter().map(|s| s.as_str()).filter(|s| !s.is_empty()).collect();
        if key.len() >= 2 && !seen.insert(key.join(" ")) {
            again += c.len();
        }
    }
    again >= 10 && again * 2 >= words.len()
}

/// The worst repeat in `text`, if any.
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
pub fn check(text: &str) -> Option<Repeat> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let w = norm_all(&words);
    let mut worst = None;
    for i in 0..w.len() {
        if let Some((_, _, kind)) = run_at(&w, i) {
            worst = worst.max(Some(kind));
            if kind == Repeat::Loop {
                return worst;
            }
        }
    }
    if clause_loop(&words, &w) {
        return Some(Repeat::Loop);
    }
    worst
}

/// `text` with the repeats taken out: when most of it is clauses said over and over, later copies of a
/// clause are dropped; a loop keeps its first copy (and drops a cut-off copy at the very end); a doubled
/// phrase keeps its second copy (it runs on into what follows). Text without repeats comes back unchanged.
pub fn collapse(text: &str) -> String {
    let mut words: Vec<String> = dedupe_clauses(text.split_whitespace().map(String::from).collect());
    let mut w: Vec<String> = words.iter().map(|s| norm(s)).collect();
    let mut i = 0;
    while i < words.len() {
        let Some((n, reps, kind)) = run_at(&w, i) else {
            i += 1;
            continue;
        };
        match kind {
            Repeat::Loop => {
                let mut end = i + n * reps;
                // A last copy cut off part way ("... I have to. I have") when it ends the text.
                let rest = &w[end..];
                if !rest.is_empty() && rest.len() < n && rest == &w[i..i + rest.len()] {
                    end = w.len();
                }
                words.drain(i + n..end);
                w.drain(i + n..end);
            }
            Repeat::Doubled => {
                let capital = words[i].chars().next().is_some_and(char::is_uppercase);
                words.drain(i..i + n * (reps - 1));
                w.drain(i..i + n * (reps - 1));
                if capital {
                    let mut c = words[i].chars();
                    if let Some(first) = c.next() {
                        words[i] = first.to_uppercase().chain(c).collect();
                    }
                }
            }
        }
        // Same position again: what's left there may repeat with what comes next.
    }
    dedupe_clauses(words).join(" ")
}

/// When `clause_loop` says the text is mostly repeats: drops each clause said before, or that only repeats
/// the end of one said before ("And I have to. I have to."). Otherwise returns the words unchanged.
fn dedupe_clauses(words: Vec<String>) -> Vec<String> {
    let refs: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
    let w = norm_all(&refs);
    if !clause_loop(&refs, &w) {
        return words;
    }
    // Every clause seen so far (dropped ones too), as word lists.
    let mut seen: Vec<Vec<&str>> = Vec::new();
    let mut keep = Vec::new();
    for c in clauses(&refs) {
        let key: Vec<&str> = w[c.clone()].iter().map(|s| s.as_str()).filter(|s| !s.is_empty()).collect();
        let again = key.len() >= 2 && seen.iter().any(|s| s.ends_with(&key));
        if !again {
            keep.extend(refs[c].iter().map(|s| s.to_string()));
        }
        seen.push(key);
    }
    keep
}

/// Longest repeating stretch `token_loop` looks for, in tokens (a sentence is about 10-15).
const MAX_TOKEN_PHRASE: usize = 48;

/// While Whisper is still writing: true when its tokens so far end in the same stretch over and over (4+
/// copies covering 16+ tokens, or 3+ copies of 6+ tokens), so the pass can stop right there instead of
/// looping on to its token limit (each token costs time). Real speech doesn't repeat itself like that:
/// "no, no, no, no" or "Thank you. Thank you. Thank you." stay well under it.
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
pub fn token_loop(t: &[i32]) -> bool {
    let len = t.len();
    for n in 1..=MAX_TOKEN_PHRASE.min(len / 3) {
        let unit = &t[len - n..];
        let mut reps = 1;
        while (reps + 1) * n <= len && &t[len - (reps + 1) * n..len - reps * n] == unit {
            reps += 1;
        }
        if (reps >= 4 && n * reps >= 16) || (n >= 6 && reps >= 3) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_loops() {
        let looped = format!("And I have to. {}I have to", "I have to. ".repeat(30));
        assert_eq!(check(&looped), Some(Repeat::Loop));
        assert_eq!(collapse(&looped), "And I have to.");
        let mid = format!("Start here. {}then the rest.", "go on and ".repeat(6));
        assert_eq!(collapse(&mid), "Start here. go on and then the rest.");
        // Mathew's sample (12/9, boiler noise).
        let boiler = "It's been happening a lot, ".repeat(24);
        assert_eq!(check(&boiler), Some(Repeat::Loop));
        assert_eq!(collapse(&boiler), "It's been happening a lot,");
        // Three copies is already a loop for a phrase of 3+ words (2.0.0 needed four and 10+ words).
        let three = "Send it to Sam. Send it to Sam. Send it to Sam.";
        assert_eq!(check(three), Some(Repeat::Loop));
        assert_eq!(collapse(three), "Send it to Sam.");
        // Cut off part way through the last copy.
        assert_eq!(
            collapse(
                "Okay so it's been happening a lot, it's been happening a lot, it's been happening a lot, it's been"
            ),
            "Okay so it's been happening a lot,"
        );
        // Curly apostrophes count the same.
        assert_eq!(check("It\u{2019}s all fine, it's all fine, it\u{2019}s all fine."), Some(Repeat::Loop));
    }

    #[test]
    fn catches_loops_that_vary() {
        let varied = "It's been happening a lot, it's been happening a lot. It's been happening a lot, \
                      happening a lot, it's been happening a lot, it's been happening a lot. It's been, \
                      it's been happening a lot, happening a lot, it's been happening a lot.";
        assert_eq!(check(varied), Some(Repeat::Loop));
        assert_eq!(collapse(varied), "It's been happening a lot, It's been,");
    }

    #[test]
    fn fixes_doubled_sentences() {
        let d = "I'll send it over today. I'll send it over today.";
        assert_eq!(check(d), Some(Repeat::Doubled));
        assert_eq!(collapse(d), "I'll send it over today.");
        // Keeps the copy that runs on.
        assert_eq!(
            collapse("Okay. Let me check the build, let me check the build again."),
            "Okay. Let me check the build again."
        );
        // Across two pieces of a long take: the next piece starts by repeating the end of the last one.
        assert_eq!(
            collapse("and then we went to the store. we went to the store. And bought milk."),
            "and then we went to the store. And bought milk."
        );
    }

    #[test]
    fn leaves_real_speech_alone() {
        for ok in [
            "no no no no",
            "no no no no no no no no",
            "very very very very good",
            "We need to test, test, test it.",
            "Thank you. Thank you.",
            "Thank you. Thank you. Thank you. Thank you.",
            "I think, I think we should go.",
            "over and over and over again",
            "Bullet point check the logs, bullet point check the build, bullet point check the tests, \
             bullet point check the docs.",
            "Step one, open the app. Step two, open the settings. Step three, open the log.",
            "It's been happening a lot, but there's also some machine background noise and feedback.",
        ] {
            assert_eq!(check(ok), None, "{ok}");
            assert_eq!(collapse(ok), ok.split_whitespace().collect::<Vec<_>>().join(" "), "{ok}");
        }
        assert_eq!(collapse(""), "");
    }

    #[test]
    fn long_text_is_quick() {
        let text = "The quick brown fox jumps over the lazy dog while we talk about the build. ".repeat(1)
            + &"Some words that keep going on and on without repeating much at all here number ".repeat(1)
            + &(0..700).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
        let t = std::time::Instant::now();
        assert_eq!(check(&text), None);
        let _ = collapse(&text);
        assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
    }

    #[test]
    fn stops_token_loops() {
        // "It's been happening a lot," is about 7 tokens: stopped once the third copy is out.
        let phrase = [632, 338, 587, 5836, 257, 1256, 11];
        let mut t = vec![50, 51];
        for copies in 1..=3 {
            t.extend(phrase);
            assert_eq!(token_loop(&t), copies == 3, "{copies} copies");
        }
        // A short phrase needs 4 copies and 16+ tokens: "no, no, no, no," (8 tokens) keeps going.
        assert!(!token_loop(&[645, 11, 645, 11, 645, 11, 645, 11]));
        assert!(!token_loop(&[1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3])); // "Thank you." x4
        assert!(token_loop(&[1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4]));
        assert!(token_loop(&[9; 16]));
        assert!(!token_loop(&[9; 15]));
        // Ordinary text never stops.
        let text: Vec<i32> = (0..400).map(|i| (i * 7919 % 1000) as i32).collect();
        for end in 0..text.len() {
            assert!(!token_loop(&text[..end]));
        }
    }
}
