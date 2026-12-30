//! Help besides completions: emoji, the user's own shortcuts, typing mistakes
//! and better words.

use std::collections::BTreeMap;

use jiff::{ZonedDateTime, fmt::strtime};

/// What an aid offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// What is shown.
    pub label: String,
    /// What is inserted.
    pub text: String,
    /// What is inserted behind the caret.
    pub tail: String,
    /// Inserts nothing: `text` is a word that is right.
    pub learn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Emoji,
    /// A correction of the word before the caret.
    Typo,
    /// Numbered replacements for the selected word.
    Words,
    /// What the user's shortcut stands for.
    Phrase,
}

/// Something to insert in place of `old`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aid {
    pub kind: Kind,
    /// The text before the caret that goes away; for `Words`, the selection.
    pub old: String,
    pub choices: Vec<Choice>,
    pub selected: usize,
}

impl Aid {
    /// `None` if there is nothing to choose.
    pub fn new(kind: Kind, old: &str, choices: Vec<Choice>) -> Option<Self> {
        (!choices.is_empty()).then(|| Self { kind, old: old.to_owned(), choices, selected: 0 })
    }
}

const MAX_EMOJI: usize = 6;

/// The emoji for the `:shortcode` that is being typed at the end of `before`.
pub fn emoji(before: &str) -> Option<Aid> {
    let start = before.rfind(':')?;
    let query = &before[start + 1..];
    let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '+' | '-');
    // Not in "std::io", "12:30" or "http://".
    let apart = before[..start].chars().next_back().is_none_or(char::is_whitespace);
    if !apart
        || query.is_empty()
        || query.starts_with(|c: char| c.is_ascii_digit() && query != "100")
        || !query.chars().all(fits)
    {
        return None;
    }
    let mut found: Vec<(usize, usize, &str, &str)> = emojis::iter()
        .filter_map(|emoji| {
            let rank = |code: &str| match code.find(query)? {
                0 if code == query => Some(0),
                0 => Some(1),
                i if code.as_bytes()[i - 1] == b'_' => Some(2),
                _ => None,
            };
            let (rank, code) =
                emoji.shortcodes().filter_map(|code| Some((rank(code)?, code))).min_by_key(|c| (c.0, c.1.len()))?;
            Some((rank, code.len(), code, emoji.as_str()))
        })
        .collect();
    found.sort_by_key(|&(rank, length, ..)| (rank, length));
    found.truncate(MAX_EMOJI);
    let choice = |(_, _, code, emoji): (usize, usize, &str, &str)| Choice {
        label: format!("{emoji}  {code}"),
        text: emoji.into(),
        ..Default::default()
    };
    Aid::new(Kind::Emoji, &before[start..], found.into_iter().map(choice).collect())
}

/// Phrases by their shortcut.
type Replacements = BTreeMap<String, String>;

/// The shortcut at the end of `before` as it was typed, and its phrase.
fn shortcut<'a>(list: &Replacements, before: &'a str) -> Option<(&'a str, String)> {
    let apart = |start: usize| {
        let previous = before[..start].chars().next_back();
        previous.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '"' | '\'' | '“' | '‘' | '«'))
    };
    let find = |typed: &str| before.len().checked_sub(typed.len()).filter(|at| before.ends_with(typed) && apart(*at));
    list.iter()
        .filter(|(short, phrase)| !short.is_empty() && !phrase.is_empty())
        .filter_map(|(short, phrase)| {
            // At the start of a sentence, a phone or a habit writes "Omw".
            let exact = find(short).map(|at| (at, true, phrase.clone()));
            let (at, exact, phrase) = exact.or_else(|| Some((find(&capital(short))?, false, capital(phrase))))?;
            Some((&before[at..], exact, phrase))
        })
        .max_by_key(|(typed, exact, _)| (typed.len(), *exact))
        .map(|(typed, _, phrase)| (typed, phrase))
}

/// The user's shortcut that has just been typed, and its phrase, in which the
/// placeholders are still to be filled in.
pub fn phrase<'a>(list: &Replacements, before: &'a str) -> Option<(&'a str, String)> {
    shortcut(list, before)
}

const CLIPBOARD: &str = "{clipboard}";

pub fn asks_clipboard(phrase: &str) -> bool {
    phrase.contains(CLIPBOARD)
}

const LONG_PHRASE: usize = 60;
/// In bytes. Wayland cannot carry much more in one piece.
pub const MAX_PHRASE: usize = 3500;

/// Offers a phrase with its placeholders filled in. `None` if nothing is left
/// of it, or too much to insert.
pub fn filled(typed: &str, phrase: &str, now: &ZonedDateTime, clipboard: &str) -> Option<Aid> {
    let (text, tail) = fill(phrase, now, clipboard);
    let whole = format!("{text}{tail}");
    if whole.trim().is_empty() || whole.len() > MAX_PHRASE {
        return None;
    }
    let line = whole.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ⏎ ");
    let label = match line.char_indices().nth(LONG_PHRASE) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    };
    Aid::new(Kind::Phrase, typed, vec![Choice { label, text, tail, ..Default::default() }])
}

/// What goes before the caret and what goes after it. `{date}` and `{time}` can
/// have a format, as in `{date:%d/%m/%Y}`. Other braces stay as they are.
fn fill(phrase: &str, now: &ZonedDateTime, clipboard: &str) -> (String, String) {
    let clean = |text: &str| text.replace("\r\n", "\n").replace('\0', "");
    let phrase = clean(phrase);
    let mut parts = [String::new(), String::new()];
    let mut at = 0;
    let mut rest = phrase.as_str();
    while let Some(start) = rest.find('{') {
        parts[at].push_str(&rest[..start]);
        rest = &rest[start..];
        let name = rest.find('}').map(|end| &rest[1..end]);
        let format = |format: &str| strtime::format(format, now).ok();
        let value = match name.map(|name| name.split_once(':').unwrap_or((name, ""))) {
            Some(("date", "")) => format("%Y-%m-%d"),
            Some(("time", "")) => format("%H:%M"),
            Some(("date" | "time", wanted)) => format(wanted),
            Some(("clipboard", "")) => Some(clean(clipboard).trim_end().to_owned()),
            Some(("cursor", "")) => Some(String::new()),
            _ => None,
        };
        match (value, name) {
            (Some(value), Some(name)) => {
                parts[at].push_str(&value);
                if name == "cursor" {
                    at = 1;
                }
                rest = &rest[name.len() + 2..];
            }
            _ => {
                parts[at].push('{');
                rest = &rest[1..];
            }
        }
    }
    parts[at].push_str(rest);
    parts.into()
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

/// The word that was just finished, and what follows it (a space or a
/// punctuation mark with one), if it is worth looking up.
pub fn finished_word(before: &str) -> Option<(&str, &str)> {
    let end = before.trim_end_matches([' ', ',', '.', '!', '?', ';', ':', '،', '؟', '؛']).len();
    let (text, tail) = before.split_at(end);
    if tail.is_empty() || tail.len() > 3 || !tail.ends_with(' ') || tail.starts_with([':', ' ']) && tail.len() > 1 {
        return None;
    }
    let start = text.rfind(char::is_whitespace).map_or(0, |i| i + text[i..].chars().next().map_or(0, char::len_utf8));
    let word = text[start..].trim_start_matches(['(', '"', '\'', '“', '«', '*', '_']);
    let plain = word.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’') || is_mark(c));
    let begins = text[..start].trim_end();
    let sentence_start =
        begins.is_empty() || begins.ends_with(['.', '!', '?', '؟', ':']) || text[..start].ends_with('\n');
    // A capital inside a sentence is a name, more capitals an abbreviation.
    let capitals = word.chars().filter(|c| c.is_uppercase()).count();
    let name = capitals > usize::from(sentence_start && word.starts_with(char::is_uppercase));
    (plain && !name && word.chars().count() >= 3).then_some((word, tail))
}

/// Arabic vowel marks, which are not letters.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{64b}'..='\u{652}' | '\u{670}')
}

/// Letters to add, drop, change or swap to get from one word to the other.
pub fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<_>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let change = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1).min(row[j - 1] + 1).min(rows[i - 1][j - 1] + change);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// The selection if it is one word that could be swapped for another.
pub fn selected_word(selected: &str) -> Option<&str> {
    let word = selected.trim();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    let whole = word.chars().all(|c| c.is_alphabetic() || is_mark(c) || matches!(c, '\'' | '’' | '-'));
    (whole && (2..=30).contains(&letters)).then_some(word)
}

const MAX_WORDS: usize = 5;

/// Makes choices of a model's list of synonyms.
pub fn synonyms(selected: &str, answer: &str) -> Option<Aid> {
    let word = selected_word(selected)?;
    let upper = word.starts_with(char::is_uppercase);
    // The app selects a double-clicked word with its space at times.
    let space = &selected[selected.trim_end().len()..];
    let mut choices: Vec<Choice> = Vec::new();
    for found in answer.lines().find(|l| !l.trim().is_empty())?.split([',', '،', ';']) {
        let mut found = found.trim().trim_matches(['.', '"', '*']).to_owned();
        if upper {
            found = capital(&found);
        }
        let fits = !found.is_empty()
            && found.split_whitespace().count() <= 3
            && found.chars().all(|c| c.is_alphabetic() || is_mark(c) || matches!(c, ' ' | '-' | '\'' | '’'))
            && is_arabic(&found) == is_arabic(word)
            && found.to_lowercase() != word.to_lowercase()
            && choices.iter().all(|c| c.label != found);
        if fits {
            choices.push(Choice { text: format!("{found}{space}"), label: found, ..Default::default() });
        }
    }
    choices.truncate(MAX_WORDS);
    Aid::new(Kind::Words, selected, choices)
}

pub fn is_arabic(text: &str) -> bool {
    text.contains(|c: char| matches!(c, '\u{621}'..='\u{64a}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_by_shortcode() {
        let first = |before| emoji(before).map(|aid| (aid.old, aid.choices[0].text.clone()));
        assert_eq!(first("Nice :tada"), Some((":tada".into(), "🎉".into())));
        assert_eq!(first(":+1"), Some((":+1".into(), "👍".into())));
        assert_eq!(first(":100"), Some((":100".into(), "💯".into())));
        assert!(emoji("so :smi").unwrap().choices.iter().any(|c| c.text == "😄"));
        for none in ["std::io", "at 12:30", "note: ", ":", "see :zzzzqq", "a :Big", "http://x"] {
            assert_eq!(emoji(none), None, "{none}");
        }
    }

    #[test]
    fn shortcuts() {
        let list: Replacements = [
            ("omw", "On my way!"),
            ("brb", "be right back"),
            ("US", "United States"),
            ("us", "all of us"),
            ("@@", "me@example.org"),
            (":)", "🙂"),
            ("سع", "السلام عليكم"),
            ("", "nothing"),
        ]
        .map(|(short, phrase)| (short.into(), phrase.into()))
        .into();
        let found = |before: &'static str| phrase(&list, before);
        for (before, old, text) in [
            ("omw", "omw", "On my way!"),
            ("ok, Omw", "Omw", "On my way!"),
            ("(brb", "brb", "be right back"),
            ("Brb", "Brb", "Be right back"),
            ("the US", "US", "United States"),
            ("Us", "Us", "All of us"),
            ("at @@", "@@", "me@example.org"),
            ("ok\n:)", ":)", "🙂"),
            ("قال سع", "سع", "السلام عليكم"),
        ] {
            assert_eq!(found(before), Some((old, text.to_owned())), "{before}");
        }
        for none in ["om", "omw ", "omwx", "xomw", "OMW", "bus", "me@@", " ", ""] {
            assert_eq!(found(none), None, "{none}");
        }
    }

    #[test]
    fn placeholders() {
        let now: ZonedDateTime = "2026-03-09T14:05:00[UTC]".parse().unwrap();
        let fill = |phrase: &str| fill(phrase, &now, "a {date}\r\nb\0\n");
        for (phrase, text, tail) in [
            ("On {date} at {time}.", "On 2026-03-09 at 14:05.", ""),
            ("{date:%d/%m/%Y}, {time:%H:%M:%S}", "09/03/2026, 14:05:00", ""),
            ("see {clipboard}!", "see a {date}\nb!", ""),
            ("Dear {cursor},\n\nOmar", "Dear ", ",\n\nOmar"),
            ("({cursor}) {date}{cursor}", "(", ") 2026-03-09"),
            ("{ {x} {{time}} {date:%!} {cursor:1} {", "{ {x} {14:05} {date:%!} {cursor:1} {", ""),
            ("شكرًا {cursor}؟", "شكرًا ", "؟"),
        ] {
            assert_eq!(fill(phrase), (text.to_owned(), tail.to_owned()), "{phrase}");
        }
        let label = |phrase: &str| filled("x", phrase, &now, "").map(|aid| aid.choices[0].label.clone());
        assert_eq!(label("Regards,\n\n Omar").as_deref(), Some("Regards, ⏎ Omar"));
        assert_eq!(label(&"é".repeat(200)).unwrap().chars().count(), 61);
        assert_eq!((label("{clipboard}"), label(&"a".repeat(MAX_PHRASE + 1))), (None, None));
    }

    #[test]
    fn words_worth_checking() {
        assert_eq!(finished_word("I recieve "), Some(("recieve", " ")));
        assert_eq!(finished_word("Did you recieve, "), Some(("recieve", ", ")));
        assert_eq!(finished_word("Thsi "), Some(("Thsi", " ")));
        assert_eq!(finished_word("مرحبا "), Some(("مرحبا", " ")));
        for none in ["recieve", "I met Sarra ", "the NASSA ", "a x86_64 ", "it is ok  ", "to "] {
            assert_eq!(finished_word(none), None, "{none}");
        }
    }

    #[test]
    fn distances() {
        assert_eq!(
            [("recieve", "receive"), ("teh", "the"), ("same", "same"), ("cat", "dog")].map(|(a, b)| distance(a, b)),
            [1, 1, 0, 3]
        );
    }

    #[test]
    fn lists_of_synonyms() {
        let labels = |word: &str, answer: &str| -> Vec<String> {
            synonyms(word, answer).map_or(Vec::new(), |a| a.choices.into_iter().map(|c| c.text).collect())
        };
        assert_eq!(
            labels("Important ", " significant, crucial, important, crucial, 5\nSentence"),
            ["Significant ", "Crucial "]
        );
        assert_eq!(labels("مفيدا", " نافعا، مثمرا، useful"), ["نافعا", "مثمرا"]);
        assert_eq!(labels("two words", " a, b"), [""; 0]);
    }
}
