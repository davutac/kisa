//! What the editor shows has to be what is sent, after any run of edits.

mod support;

use kisa_composer::{Command, ComposerDoc};
use rune::{Block, Key, Mark, Mods};
use support::{press, type_text};

type Shown = (Vec<(char, Vec<Mark>)>, Vec<Block>, Vec<u32>);

/// Every character with its marks, and every line with its block and whether it goes on a paragraph.
fn shown(doc: &ComposerDoc) -> Shown {
    let edit = doc.edit();
    let marks = |at: usize| {
        let mut marks: Vec<Mark> = edit
            .marks()
            .iter()
            .filter(|mark| mark.start <= at && at < mark.end)
            .map(|mark| mark.mark.clone())
            .collect();
        marks.sort_by_key(|mark| format!("{mark:?}"));
        marks
    };
    // The end of a paragraph has no marks in HTML.
    let is_end = |at: usize| {
        u32::try_from(edit.line_of_byte(at) + 1)
            .is_ok_and(|line| !edit.soft_breaks().contains(&line))
    };
    let marks = |at: usize, c: char| {
        if c == '\n' && is_end(at) {
            Vec::new()
        } else {
            marks(at)
        }
    };
    // HTML collapses spaces and tabs, which `opened` keeps with no-break ones.
    let text = edit
        .text
        .char_indices()
        .map(|(at, c)| {
            (
                if matches!(c, '\u{a0}' | '\t') { ' ' } else { c },
                marks(at, c),
            )
        })
        .collect();
    let mut blocks = edit.blocks().to_vec();
    blocks.resize(edit.text.matches('\n').count() + 1, Block::Paragraph);
    (text, blocks, edit.soft_breaks().to_vec())
}

fn opened(html: &str) -> ComposerDoc {
    let mut in_tag = false;
    let html: String = html
        .chars()
        .map(|c| {
            in_tag = (in_tag || c == '<') && c != '>';
            if matches!(c, ' ' | '\t') && !in_tag {
                '\u{a0}'
            } else {
                c
            }
        })
        .collect();
    ComposerDoc::new(&html)
}

/// A fixed sequence, so a failure happens again.
struct Steps(u64);

impl Steps {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % 1_000_003).unwrap_or(0) % below
    }
}

const COMMANDS: [Command; 13] = [
    Command::Bold,
    Command::Italic,
    Command::Underline,
    Command::Strike,
    Command::Code,
    Command::BulletList,
    Command::NumberedList,
    Command::Quote,
    Command::CodeBlock,
    Command::Rule,
    Command::Paragraph,
    Command::Undo,
    Command::Redo,
];

const TYPED: [&str; 14] = [
    "a",
    "é b",
    "\n",
    "- ",
    "1. ",
    "> ",
    "``` ",
    "--- ",
    "**c** ",
    "`d`",
    "https://e.com ",
    "\n\n",
    "{{date}}",
    "_f_",
];

const PASTED: [&str; 7] = [
    "<ul><li>x<ol><li>y</li></ol></li><li>z</li></ul>",
    "<p>x<br><b>y</b></p><hr><p>z</p>",
    "<blockquote><p>x</p><p>y</p></blockquote>",
    "<pre>x\ny</pre>",
    "<img src=\"cid:1\" alt=\"a.png\">",
    "<a href=\"https://x.y/\">z</a>",
    "<p>x</p><ul><li>y</li></ul><p>z</p>",
];

fn step(doc: &mut ComposerDoc, steps: &mut Steps) -> String {
    match steps.next(12) {
        0..=3 => {
            let text = TYPED[steps.next(TYPED.len())];
            type_text(doc, text);
            format!("type {text:?}")
        }
        4 | 5 => {
            let command = COMMANDS[steps.next(COMMANDS.len())];
            doc.run(command);
            format!("{command:?}")
        }
        6 | 7 => {
            let mut place = || {
                let mut at = steps.next(doc.edit().text.len() + 1);
                while !doc.edit().text.is_char_boundary(at) {
                    at -= 1;
                }
                at
            };
            let (from, to) = (place(), place());
            let to = if steps.next(2) == 0 { from } else { to };
            doc.edit_mut().set_selection(from, to);
            format!("select {from} {to}")
        }
        8 => {
            let html = PASTED[steps.next(PASTED.len())];
            doc.paste(Some(html), "x\ny");
            format!("paste {html}")
        }
        9 => {
            doc.paste(None, "x\n\ny **z** https://w.com");
            "paste text".into()
        }
        _ => {
            let keys = [
                (Key::Backspace, Mods::NONE),
                (Key::Delete, Mods::NONE),
                (Key::Tab, Mods::NONE),
                (Key::Tab, Mods::SHIFT),
                (Key::Enter, Mods::SHIFT),
            ];
            let (key, mods) = keys[steps.next(keys.len())].clone();
            press(doc, key.clone(), mods);
            format!("{key:?} {mods:?}")
        }
    }
}

#[test]
fn what_is_shown_is_what_is_sent() {
    let runs = std::env::var("RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(300);
    for seed in 1..=runs {
        let mut steps = Steps(seed * 0x9E37_79B9);
        let mut doc = ComposerDoc::new("<p>a</p>").with_variables(seed % 2 == 0);
        let mut log = Vec::new();
        for _ in 0..40 {
            let done = step(&mut doc, &mut steps);
            log.push(done);
            let html = doc.value().html;
            // Tiptap doesn't read all the line breaks of a code block that has nothing else, and
            // this follows it.
            let mut code = html
                .split("<pre><code>")
                .skip(1)
                .filter_map(|rest| rest.split('<').next());
            if code.any(|code| code.trim().is_empty()) {
                continue;
            }
            let sent = opened(&html);
            assert!(
                shown(&doc) == shown(&sent),
                "seed {seed}: {log:#?}\n{html}\n{:?}\n{:?}",
                shown(&doc),
                shown(&sent)
            );
        }
    }
}
