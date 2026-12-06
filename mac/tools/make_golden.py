"""Writes mac/Tests/TalkToMeCoreTests/golden.json: what the Windows app's text pipeline (talktome.py) makes of
each sample phrase. The Mac app's Swift port is tested against it, so both apps turn the same words into the
same text. Re-run after changing the text rules in talktome.py:   python mac/tools/make_golden.py

It runs only the text-cleanup code from talktome.py (no Windows parts), so it works on any computer."""
from __future__ import annotations

import json
import logging
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = (ROOT / "talktome.py").read_text(encoding="utf-8")


def section(start: str, end: str) -> str:
    a = SRC.index(start)
    return SRC[a:SRC.index(end, a)]


CODE = "\n".join([
    section("# --------------------------------------------------------------------------- Text cleanup",
            "# --------------------------------------------------------------------------- Your words and fixes"),
    section("class PersonalLists:", "LISTS = PersonalLists()"),
    section("# --------------------------------------------------------------------------- Spoken formatting",
            "LLM_SYSTEM ="),
])

PHRASES = [
    # cleanup: fillers, new line / paragraph, spaces, numbers
    "um so I was thinking uh we could meet tomorrow",
    "Hmm, let me check. Uhm, yes.",
    "first line new line second line new paragraph third part",
    "Hello , world .",
    ", starting with a comma",
    "Let's meet at 9.30 tomorrow.",
    "The meeting is at 10.15 am.",
    "It grew 3.25 percent last year.",
    "Call me at 4O5 555 1234.",
    "the umbrella and the hummingbird",
    "I'm going to the store.",
    # fixes
    "I talked to Matthew about it.",
    "matthew's notes are ready",
    "We use git hub and Pie Torch every day.",
    # spoken punctuation
    "Let me think semicolon this works",
    "He said open quote hello there close quote and left.",
    "Bring snacks open paren chips or cookies close paren please.",
    "Wait question mark really exclamation point",
    "That took a period of time.",
    "Add a comma here.",
    "well dash I'm not sure",
    "a well hyphen known fact",
    "Is it 3. Open paren. Maybe close paren.",
    "I need a dash of salt.",
    "and then dot dot dot nothing",
    "Note colon buy milk",
    # formatting
    "Here is my list. Bullet list eggs, milk, bread. End list. Thanks",
    "Shopping. Bullet list. Apples. Oranges. Pears. And list.",
    "Things to do bullet call mom bullet pay rent bullet clean",
    "Numbered list wake up, brush teeth, and eat breakfast end list",
    "First, open the app. Second, hold the keys. Third, talk.",
    "First of all I want to thank you. Second, I have a question. Third, we should talk. That's it.",
    "This is bold important stuff end bold okay",
    "Bold. Read this first.",
    "start bold urgent and bold please reply",
    "The list was long.",
    "I'd like to start a bullet list of ideas.",
    "Bullet points, alpha, beta, gamma.",
    "send it to Sarah, Bob and Ann",
    "Make a numbered list. Call the bank. Send the email to Sarah, Bob, and Ann. End list.",
    "new line bullet one new line bullet two",
    "Agenda colon new line first item new line second item",
    "Sincerely comma new line Mathew",
    "thank you.",
    "",
]

FIXES = "Matthew -> Mathew\ngit hub -> GitHub\nPie Torch -> PyTorch\n"
WORDS = "Claude\nAnthropic\nGitHub\n"

CONFIGS = {
    "default": {"remove_fillers": True, "fix_numbers": True, "voice_punctuation": True, "voice_formatting": True,
                "auto_numbered_lists": True, "rich_paste": True},
    "plain": {"remove_fillers": False, "fix_numbers": False, "voice_punctuation": False, "voice_formatting": False,
              "auto_numbered_lists": False, "rich_paste": False},
    "no_auto_numbers": {"remove_fillers": True, "fix_numbers": True, "voice_punctuation": True,
                        "voice_formatting": True, "auto_numbered_lists": False, "rich_paste": True},
}


def main() -> None:
    tmp = Path(tempfile.mkdtemp())
    (tmp / "words.txt").write_text(WORDS, encoding="utf-8")
    (tmp / "fixes.txt").write_text(FIXES, encoding="utf-8")
    cases = []
    for cname, cfg in CONFIGS.items():
        ns = {"re": re, "threading": __import__("threading"), "Path": Path, "log": logging.getLogger("golden"),
              "CFG": dict(cfg, max_hint_chars=500, vocabulary=[]), "said": lambda t: t,
              "WORDS_PATH": tmp / "words.txt", "FIXES_PATH": tmp / "fixes.txt",
              "WORDS_HEADER": "", "FIXES_HEADER": "", "__name__": "golden"}
        exec(compile("from __future__ import annotations\n" + CODE, "talktome.py", "exec"), ns)
        lists = ns["PersonalLists"]()
        for raw in PHRASES:
            text = lists.fix(ns["local_cleanup"](raw))
            if cfg["voice_punctuation"]:
                text = ns["apply_spoken_punctuation"](text)
            if cfg["voice_formatting"]:
                text = ns["apply_formatting"](text)
            html = ns["markdown_to_html"](text) if cfg["rich_paste"] and cfg["voice_formatting"] and text else None
            cases.append({"config": cname, "raw": raw, "text": text, "html": html})
    out = {"_note": "Generated by mac/tools/make_golden.py from talktome.py. Do not edit by hand.",
           "configs": CONFIGS, "words": WORDS, "fixes": FIXES, "hint": lists.hint, "cases": cases}
    dest = ROOT / "mac" / "Tests" / "TalkToMeCoreTests" / "golden.json"
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{len(cases)} cases -> {dest}")


if __name__ == "__main__":
    sys.exit(main())
