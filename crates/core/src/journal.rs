//! Notes down what the user writes, for hints in their own style, and finds
//! what is worth showing the model again.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    controller::Field,
    text::{appended, mostly_arabic},
};

/// One stretch of writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Seconds since 1970.
    pub time: i64,
    pub app: String,
    pub text: String,
}

/// More than this in one step was pasted, not typed or accepted.
const PASTE: usize = 120;
/// In bytes; a longer text becomes several records.
const LONG: usize = 600;
const MIN_WORDS: usize = 4;

/// Follows one text field and collects only what is added to it. Text that was
/// already there may be someone else's.
#[derive(Debug, Default)]
pub struct Journal {
    last: Option<Field>,
    written: String,
}

impl Journal {
    /// `None` when there is no field, or none that may be noted down. Returns
    /// a text once it is finished: sent, left, or continued somewhere else.
    pub fn on_field(&mut self, field: Option<&Field>) -> Option<String> {
        let old = std::mem::replace(&mut self.last, field.filter(|f| !f.secure).cloned());
        let (Some(old), Some(new)) = (old, &self.last) else { return self.finish() };
        if old == *new || (old.before == new.before && old.after == new.after) {
            return None;
        }
        if old.after == new.after {
            if let Some(added) = appended(&old.before, &new.before).filter(|a| a.len() <= PASTE) {
                if self.written.is_empty() {
                    // Begin with the whole word, not in the middle of one.
                    let word = old.before.rfind(char::is_whitespace).map_or(old.before.as_str(), |i| &old.before[i..]);
                    self.written.push_str(word.trim_start());
                }
                self.written.push_str(added);
                let whole = self.written.ends_with(char::is_whitespace);
                return (self.written.len() > LONG && whole).then(|| self.finish()).flatten();
            }
            // Erased, or replaced by a correction.
            let same = old.before.char_indices().zip(new.before.chars()).take_while(|((_, a), b)| a == b);
            let same = same.last().map_or(0, |((i, c), _)| i + c.len_utf8());
            let (erased, added) = (&old.before[same..], &new.before[same..]);
            if same > 0
                && added.len() <= PASTE
                && let Some(rest) = self.written.strip_suffix(erased)
            {
                self.written.truncate(rest.len());
                self.written.push_str(added);
                return None;
            }
        }
        self.finish()
    }

    fn finish(&mut self) -> Option<String> {
        let words: Vec<String> =
            std::mem::take(&mut self.written).split_whitespace().filter(|w| !secret(w)).map(str::to_owned).collect();
        (words.len() >= MIN_WORDS).then(|| words.join(" "))
    }
}

/// Looks like a key, token, card or phone number.
fn secret(word: &str) -> bool {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    digits >= 9 || (word.len() >= 16 && digits >= 2 && letters >= 2)
}

const EXAMPLES: usize = 3;
/// Characters per example.
const SHORT: usize = 240;

/// Earlier writing that resembles what is being written, best last, which is
/// where a model gives it the most weight. `records` are oldest first.
pub fn similar(records: &[Record], app: &str, before: &str) -> Vec<String> {
    let wanted: HashSet<String> = words(before).collect();
    let mut known: HashMap<&str, usize> = HashMap::new();
    let sets: Vec<HashSet<String>> = records.iter().map(|r| words(&r.text).collect()).collect();
    for word in sets.iter().flatten().filter(|w| wanted.contains(*w)) {
        *known.entry(word).or_default() += 1;
    }
    let total = records.len() as f64;
    let language = mostly_arabic(before);
    let mut best: Vec<(f64, usize)> = records
        .iter()
        .zip(&sets)
        .enumerate()
        .filter(|(_, (r, _))| !before.contains(r.text.as_str()))
        // One in another language makes the model go on in that language.
        .filter(|(_, (r, _))| language.is_none() || mostly_arabic(&r.text) == language)
        .map(|(i, (record, set))| {
            // A shared rare word says more than a shared common one.
            let shared: f64 =
                set.iter().filter_map(|w| known.get(w.as_str())).map(|&n| (1.0 + total / n as f64).ln()).sum();
            let same_app = if record.app == app { 1.0 } else { 0.0 };
            (shared + same_app + (i + 1) as f64 / total, i)
        })
        .collect();
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    best.truncate(EXAMPLES);
    best.reverse();
    best.into_iter().map(|(_, i)| shorten(&records[i].text)).collect()
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3).map(str::to_lowercase)
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(SHORT) {
        Some((end, _)) => text[..end].rsplit_once(' ').map_or(&text[..end], |(whole, _)| whole).to_owned(),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(before: &str) -> Field {
        Field { before: before.into(), ..Default::default() }
    }

    fn write(journal: &mut Journal, steps: &[&str]) -> Vec<String> {
        steps.iter().filter_map(|s| journal.on_field(Some(&field(s)))).collect()
    }

    #[test]
    fn a_sent_message() {
        let mut j = Journal::default();
        assert_eq!(write(&mut j, &["", "Sound", "Sounds good, se", "Sounds good, s", "Sounds good, see you"]), [""; 0]);
        assert_eq!(write(&mut j, &["Sounds good, see them", ""]), ["Sounds good, see them"]);
        assert_eq!(j.on_field(None), None);
    }

    #[test]
    fn only_what_was_added() {
        let mut j = Journal::default();
        write(&mut j, &["Their long letter. My ans", "Their long letter. My answer is a clear yes"]);
        assert_eq!(j.on_field(None).as_deref(), Some("answer is a clear yes"));
        // A big paste, and the caret put elsewhere.
        write(&mut j, &["a ", &format!("a {}", "pasted words ".repeat(10))]);
        assert_eq!(j.on_field(None), None);
        write(&mut j, &["one", "one two three four five"]);
        let moved = Field { before: "one".into(), after: " two three four five".into(), ..Default::default() };
        assert_eq!(j.on_field(Some(&moved)).as_deref(), Some("one two three four five"));
    }

    #[test]
    fn no_secrets() {
        let mut j = Journal::default();
        write(&mut j, &["", "the key is sk-ab12cd34ef56gh78 and my card 4111111111111111 ok"]);
        assert_eq!(j.on_field(None).as_deref(), Some("the key is and my card ok"));
        write(&mut j, &["", "one two three four"]);
        let password = Field { secure: true, ..field("one two three four five") };
        j.on_field(Some(&password));
        assert_eq!(j.on_field(Some(&password)), None);
    }

    #[test]
    fn finds_what_fits() {
        let record = |app: &str, text: &str| Record { time: 0, app: app.into(), text: text.into() };
        let records = [
            record("mail", "The invoice for March is attached, kind regards"),
            record("chat", "want to play football tonight"),
            record("chat", "running late, sorry"),
            record("chat", "the build is green again"),
            record("notes", "buy milk and bread"),
        ];
        let found = similar(&records, "mail", "Hello, please find the invoice");
        assert_eq!((found.len(), found[2].as_str()), (3, records[0].text.as_str()));
        assert_eq!(similar(&[], "mail", "Hello"), [""; 0]);
    }

    #[test]
    fn only_in_the_same_language() {
        let record = |text: &str| Record { time: 0, app: "chat".into(), text: text.into() };
        let records = [record("hello my name is Omar"), record("ابعتلي ال file النهائي لو سمحت")];
        assert_eq!(similar(&records, "chat", "السلام عليكم ي"), [records[1].text.as_str()]);
        assert_eq!(similar(&records, "chat", "good morning, I"), [records[0].text.as_str()]);
        assert_eq!(similar(&records, "chat", "").len(), 2);
    }
}
