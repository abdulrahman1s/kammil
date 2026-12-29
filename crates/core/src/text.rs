/// Splits off what one "accept word" press inserts: any leading whitespace and
/// the word after it. Trailing punctuation belongs to the word.
pub fn first_word(text: &str) -> (&str, &str) {
    let start = text.len() - text.trim_start().len();
    let end = text[start..].find(char::is_whitespace).map_or(text.len(), |i| start + i);
    text.split_at(end)
}

/// Letters and vowel marks.
fn arabic(c: char) -> bool {
    matches!(c, '\u{610}'..='\u{61a}' | '\u{620}'..='\u{65f}' | '\u{670}' | '\u{66e}'..='\u{6d3}')
}

/// Whether the text is mostly Arabic, or nothing if it has no letters. An
/// English word here and there does not change that, nor the other way round.
pub fn mostly_arabic(text: &str) -> Option<bool> {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    (letters > 0).then(|| text.chars().filter(|&c| arabic(c)).count() * 2 >= letters)
}

/// The most text one step (a key press, an accepted hint, a paste) may add and
/// still count as "the user continued typing".
const MAX_STEP: usize = 256;
/// How much of the older text must still be recognisable in the newer one.
const MIN_OVERLAP: usize = 12;

/// What was typed between two snapshots of the text before the caret, if the
/// newer one only continues the older one.
///
/// Apps may report a window of the text rather than all of it (Chromium sends
/// about 100 characters), so the start of the text can slide away as the user
/// types. Only the end is compared.
pub fn appended<'a>(old: &str, new: &'a str) -> Option<&'a str> {
    if let Some(rest) = new.strip_prefix(old) {
        // An empty field says nothing about where the new text came from, but
        // everything in it was added.
        return (rest.len() <= MAX_STEP).then_some(rest);
    }
    let starts = new.char_indices().map(|(i, _)| i).chain([new.len()]).rev().take_while(|i| new.len() - i <= MAX_STEP);
    for at in starts {
        let kept = &new[..at];
        if kept.len() < MIN_OVERLAP {
            return None;
        }
        if old.ends_with(kept) {
            return Some(&new[at..]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(first_word(" for the reply"), (" for", " the reply"));
        assert_eq!(first_word("ks, all"), ("ks,", " all"));
        assert_eq!(first_word("done"), ("done", ""));
        assert_eq!(first_word(" على الرد"), (" على", " الرد"));
        assert_eq!(first_word(""), ("", ""));
    }

    #[test]
    fn languages() {
        assert_eq!(mostly_arabic("send the ملف"), Some(false));
        assert_eq!(mostly_arabic("ابعت ال file"), Some(true));
        assert_eq!(mostly_arabic("12:30 …"), None);
        // Vowel marks, also on their own at the start of a hint.
        assert_eq!(mostly_arabic("شُكْرًا"), Some(true));
        assert_eq!(mostly_arabic("\u{64b}"), Some(true));
    }

    #[test]
    fn continued_text() {
        assert_eq!(appended("Hello", "Hello w"), Some(" w"));
        assert_eq!(appended("Hello", "Hello"), Some(""));
        assert_eq!(appended("", "a"), Some("a"));
        assert_eq!(appended("Hello", "Hell"), None);
        assert_eq!(appended("Hello", "Goodbye"), None);
    }

    #[test]
    fn continued_text_in_a_sliding_window() {
        let old = "the quick brown fox jumps over";
        assert_eq!(appended(old, "quick brown fox jumps over t"), Some(" t"));
        assert_eq!(appended(old, "quick brown fox jumps ov"), None);
        assert_eq!(appended("السلام عليكم ورحمة", "عليكم ورحمة ا"), Some(" ا"));
    }
}
