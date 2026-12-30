//! Rules that hold for any text and any order of events. The events are random
//! but the same in every run, so that a failure can be repeated.

use std::time::{Duration, Instant};

use kammil_core::{
    Action, Controller, Field, Key, Mods, Prompt,
    aids::{self, Aid, Choice, Kind},
    appended,
    direction::{Direction, Sense, fits_inline},
    document, first_word, hint,
    journal::{Journal, Record, similar},
};

/// SplitMix64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
    fn text(&mut self, most: usize) -> String {
        (0..self.below(most + 1)).map(|_| self.pick(PIECES)).collect()
    }
}

/// What makes text difficult: several bytes per letter, signs made of several
/// characters, invisible ones, both directions, all kinds of spaces.
const PIECES: &[&str] = &[
    "a",
    "the",
    "Hello",
    "word",
    "don't",
    "e\u{301}",
    "é",
    "ß",
    "I",
    "3.5",
    "12:30",
    ":smile",
    "std::io",
    "https://a.b/c?d=e",
    " ",
    " ",
    " ",
    " ",
    " ",
    "  ",
    "\t",
    "\n",
    "\r",
    "\r\n",
    "\u{a0}",
    "\u{200f}",
    "\u{200e}",
    "\u{200b}",
    "\u{feff}",
    ".",
    ",",
    "?",
    "!",
    "…",
    "\"",
    "\\",
    "“",
    "(",
    ")",
    "-",
    "`",
    "؟",
    "،",
    "؛",
    "ا",
    "السلام",
    "عليكم",
    "لا",
    "شُكْرًا",
    "٣",
    "ازيك",
    "file",
    "我们",
    "🙂",
    "👨‍👩‍👧",
    "👍🏽",
    "🇪🇬",
];

fn field(before: &str, after: &str) -> Field {
    Field { before: before.into(), after: after.into(), ..Default::default() }
}

#[test]
fn hints_are_short_single_lines_from_the_answer() {
    let mut random = Random(1);
    let mut shown = 0;
    for _ in 0..60_000 {
        let prompt = Prompt {
            before: random.text(12),
            after: random.text(4),
            examples: vec![random.text(3)],
            instructions: vec![random.text(3)],
            title: Some(random.text(3)),
            screen: Some(random.text(6)),
        };
        let (text, typed) = document(&prompt);
        assert!(format!("{text}{typed}").ends_with(&prompt.before), "{prompt:?}");
        let answer = random.text(24);
        let raw = format!("{typed}{answer}");
        let Some(hint) = hint(&prompt, &raw, typed, random.below(2) == 0) else { continue };
        shown += 1;
        let told = format!("{prompt:?} and {answer:?} gave {hint:?}");
        assert!(answer.contains(&hint), "{told}");
        assert!(!hint.contains(['\n', '\r']), "{told}");
        assert!(hint.chars().any(char::is_alphanumeric), "{told}");
        assert!(hint.split_whitespace().count() <= 12, "{told}");
        assert!(!hint.ends_with(char::is_whitespace), "{told}");
        let doubled = prompt.before.ends_with(char::is_whitespace) && hint.starts_with(char::is_whitespace);
        assert!(!doubled, "{told}");
    }
    assert!(shown > 10_000, "only {shown} hints, so this checks little");
}

#[test]
fn small_helpers_take_any_text() {
    let mut random = Random(2);
    for _ in 0..30_000 {
        let (old, new) = (random.text(12), random.text(12));
        let (word, rest) = first_word(&new);
        assert_eq!(format!("{word}{rest}"), new);
        assert!(new.trim().is_empty() || !word.trim().is_empty(), "no progress with {new:?}");
        assert!(appended(&old, &format!("{old}{word}")).is_none_or(|typed| typed == word));
        if let Some(typed) = appended(&old, &new) {
            assert!(new.ends_with(typed));
        }
        if let Some(aid) = aids::emoji(&new) {
            assert!(new.ends_with(&aid.old) && aid.selected < aid.choices.len());
        }
        if let Some(aid) = aids::synonyms(&old, &new) {
            assert!(!aid.choices.is_empty() && aid.choices.iter().all(|c| !c.text.is_empty()));
        }
        fits_inline(&old, &new, Direction::Rtl);
    }
}

#[test]
fn the_direction_of_any_field() {
    let mut random = Random(3);
    let mut sense = Sense::default();
    let mut text = String::new();
    for _ in 0..30_000 {
        match random.below(12) {
            0 => sense.reset(),
            1 => text.clear(),
            _ => text.push_str(random.pick(PIECES)),
        }
        let caret = (random.below(900) as i32 - 50, random.below(4) as i32 * 25);
        sense.on_field(&text, random.below(4) > 0, caret, random.below(40) as i32);
        sense.direction(&text);
        text = text.chars().rev().take(200).collect::<Vec<_>>().into_iter().rev().collect();
    }
}

#[test]
fn passwords_never_reach_the_history() {
    let mut random = Random(4);
    let mut journal = Journal::default();
    let mut kept = Vec::new();
    for _ in 0..4_000 {
        // Each stay in a field is a few steps of typing.
        let secure = random.below(3) == 0;
        let mut text = if random.below(2) == 0 { random.text(5) } else { String::new() };
        for _ in 0..random.below(12) {
            text.push_str(if secure { " hunter2" } else { " word" });
            let field = Field { before: text.clone(), secure, ..Default::default() };
            kept.extend(journal.on_field(Some(&field)));
        }
        if random.below(2) == 0 {
            kept.extend(journal.on_field(None));
        }
    }
    assert!(kept.len() > 100);
    assert!(kept.iter().all(|text| !text.contains("hunter2")));

    let records: Vec<Record> = kept.into_iter().map(|text| Record { time: 0, app: "a".into(), text }).collect();
    for _ in 0..50 {
        assert!(similar(&records, "a", &random.text(8)).len() <= 3);
    }
}

/// An app's text field and what the user sees, driven only by the actions.
#[derive(Default, Debug)]
struct Desk {
    field: Option<Field>,
    shown: Option<String>,
    offered: Option<Aid>,
    asked: Option<u64>,
}

impl Desk {
    fn perform(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Show(text) => {
                    assert!(!text.is_empty());
                    self.shown = Some(text);
                    self.offered = None;
                }
                Action::Offer(aid) => {
                    assert!(aid.selected < aid.choices.len());
                    self.offered = Some(aid);
                    self.shown = None;
                }
                Action::Hide => (self.shown, self.offered) = (None, None),
                Action::Commit { text, .. } => {
                    assert!(!text.is_empty());
                    self.field.as_mut().expect("text only goes into a field").before.push_str(&text);
                }
                Action::Replace { bytes, after, text, tail } => {
                    let field = self.field.as_mut().expect("text only goes into a field");
                    field.selected.clear();
                    let start = field.before.len().checked_sub(bytes).expect("only text that is there goes away");
                    field.before.truncate(start); // panics inside a letter
                    field.before.push_str(&text);
                    field.after.replace_range(..after, &tail);
                }
                Action::Learn(word) => assert!(!word.is_empty()),
                Action::Request { id, field } => {
                    assert_eq!(Some(&field), self.field.as_ref(), "asked about another text");
                    assert!(!field.secure);
                    self.asked = Some(id);
                }
                Action::Check { .. } | Action::Cancel => {}
            }
        }
    }
}

#[test]
fn any_order_of_events_keeps_app_and_daemon_together() {
    const KEYS: [u32; 8] = [0xff09, 0x60, 0xff1b, 0xff54, 0xff52, 0xff08, 0x31, 0x61]; // Tab ` Esc Down Up Backspace 1 a
    let mut random = Random(5);
    let mut controller = Controller::default();
    controller.replacements = [("a", "an a"), (":smile", "🙂"), ("لا", "نعم")].map(|(s, p)| (s.into(), p.into())).into();
    let mut desk = Desk::default();
    let mut now = Instant::now();
    let (mut accepted, mut aided, mut consumed, mut undos) = (0, 0, 0, 0);
    for step in 0..200_000 {
        now += Duration::from_millis(random.below(8000) as u64);
        let old = desk.field.clone();
        let event = random.below(20);
        match event {
            // An answer, sometimes one that comes too late.
            0..=4 => {
                let id = desk.asked.unwrap_or(0);
                let late = random.below(5) == 0;
                let actions = controller.on_completion(if late { id.wrapping_sub(1) } else { id }, &random.text(6));
                assert!(!late || actions.is_empty(), "a late answer was shown");
                desk.perform(actions);
            }
            5 | 6 => {
                let field = desk.field.clone().unwrap_or_default();
                let (kind, old) = if field.selected.is_empty() {
                    let start = field.before.rfind(' ').map_or(0, |i| i + 1);
                    (Kind::Typo, field.before[start..].to_owned())
                } else {
                    (Kind::Words, field.selected)
                };
                let tail = if kind == Kind::Typo { random.text(2) } else { String::new() };
                let choices = (0..1 + random.below(3)).map(|i| format!("w{i}")).map(|w| Choice {
                    label: w.clone(),
                    text: w,
                    tail: tail.clone(),
                    learn: tail.len() == 1,
                });
                let aid = Aid::new(kind, &old, choices.collect()).unwrap();
                let actions = controller.on_aid(desk.asked.unwrap_or(0), aid);
                aided += actions.len();
                desk.perform(actions);
            }
            7..=11 => {
                let shift = random.below(6) == 0;
                let undo = controller.undo_until().is_some() && random.below(2) == 0;
                let sym = if undo { 0xff08 } else { KEYS[random.below(KEYS.len())] };
                let key = Key { sym, mods: Mods { shift, ..Default::default() } };
                let visible = desk.shown.is_some() || desk.offered.is_some();
                let response = controller.on_key(key, now);
                let undone = key.sym == 0xff08 && !shift && response.consumed;
                undos += usize::from(undone);
                assert!(visible || undone || !response.consumed, "a key was taken with nothing to see");
                let hides = response.actions.iter().all(|a| matches!(a, Action::Hide | Action::Cancel));
                assert!(response.consumed || hides, "the app gets the key as well");
                consumed += usize::from(response.consumed);
                desk.perform(response.actions);
                accepted += usize::from(old != desk.field);
                // Some apps first report what they had before.
                if random.below(3) == 0 && old != desk.field && old.as_ref().is_some_and(|f| f.selected.is_empty()) {
                    desk.perform(controller.on_field(old, now));
                }
                desk.perform(controller.on_field(desk.field.clone(), now));
            }
            _ => {
                // Mostly in a field that can have hints.
                let leaves = random.below(6) == 0;
                match (event, &mut desk.field) {
                    (12, field) if leaves => *field = None,
                    (13, field) if leaves => *field = Some(Field { secure: true, ..self::field(&random.text(3), "") }),
                    (14, field) => *field = Some(self::field(&random.text(6), &random.text(3))),
                    (15, Some(field)) => drop(field.before.pop()),
                    (16, Some(field)) if !field.secure => field.selected = random.text(1),
                    (17, Some(field)) if desk.shown.is_some() => {
                        field.before.extend(desk.shown.as_ref().unwrap().chars().next()); // types along
                    }
                    (_, Some(field)) => {
                        field.selected.clear();
                        field.before.push_str(random.pick(PIECES));
                    }
                    (_, None) => {}
                }
                desk.perform(controller.on_field(desk.field.clone(), now));
            }
        }
        let told = format!("step {step}, event {event}: {desk:?}");
        assert_eq!(controller.hint(), desk.shown.as_deref(), "{told}");
        let open = desk.field.as_ref().filter(|f| !f.secure);
        assert_eq!(controller.before(), open.map_or("", |f| f.before.as_str()), "{told}");
        assert!(open.is_some() || (desk.shown.is_none() && desk.offered.is_none()), "{told}");
    }
    assert!(undos > 50, "only {undos} undone");
    assert!(accepted > 1_000 && aided > 1_000 && consumed > accepted, "{accepted} {aided} {consumed}: checks little");
}
