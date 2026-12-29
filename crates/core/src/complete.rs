//! What a model is asked, and what of its answer is worth showing.

use crate::text::mostly_arabic;

/// Everything a completion may be based on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prompt {
    pub before: String,
    pub after: String,
    /// Notes for the model, most important first: instructions, the app, what
    /// is on screen, similar earlier writing.
    pub notes: Vec<String>,
}

/// The note that comes right before the text. On its own, a window title is
/// something that a model likes to repeat; with nothing at all, it continues
/// some web page. It is in the language of the text, or the model may go on in
/// English, or translate.
pub fn introduction(title: Option<&str>, before: &str) -> String {
    match title {
        // Titles are often English, which has the same effect.
        _ if mostly_arabic(before) == Some(true) => "النص التالي رسالة يكتبها شخص.".to_owned(),
        Some(title) => format!("What follows was typed into the window “{title}”."),
        None => "What follows is a message that somebody is typing.".to_owned(),
    }
}

/// Whether the hint, with the words before it, says our own introduction again.
fn introduces(before: &str, hint: &str) -> bool {
    let start = before.char_indices().rev().nth(60).map_or(0, |(i, _)| i);
    let text = format!("{}{hint}", &before[start..]);
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let hint = hint.trim().to_lowercase();
    ["what follows was typed", "what follows is a message that", "النص التالي رسالة"].iter().any(|ours| {
        // Also when cut off early, as in " What follows was".
        words.contains(ours) || (hint.contains(' ') && ours.starts_with(&hint))
    })
}

/// A base model continues a document, so the prompt is one that ends near the
/// caret. Models read text in chunks such as " reply"; one that stops at
/// " rep" confuses them. So the word being typed, with the space before it, is
/// left out and returned separately: the answer has to begin with it.
pub fn document(prompt: &Prompt) -> (String, &str) {
    let mut text = String::new();
    for note in prompt.notes.iter().filter(|n| !n.trim().is_empty()) {
        text.push_str(note.trim());
        text.push_str("\n\n");
    }
    let before = prompt.before.as_str();
    let split = match before.rfind(char::is_whitespace) {
        Some(i) if before[i..].starts_with(' ') && !before[..i].trim().is_empty() => i,
        Some(i) => i + before[i..].chars().next().map_or(0, char::len_utf8),
        None => 0,
    };
    let (start, typed) = before.split_at(split);
    text.push_str(start);
    if text.is_empty() || typed.len() > MAX_TYPED {
        text.push_str(typed);
        return (text, "");
    }
    (text, typed)
}

/// Longer "words" are links and the like; they are not worth redoing.
const MAX_TYPED: usize = 60;

const MAX_WORDS: usize = 12;
/// A clause shorter than this is not worth stopping at.
const MIN_CLAUSE: usize = 3;

/// Turns a raw answer into a hint, or nothing if it would not help.
///
/// `typed` is what the answer has to begin with, see [`document`]. `cut_off`
/// says that the model hit its length limit, so that the last word may be
/// incomplete.
pub fn hint(prompt: &Prompt, raw: &str, typed: &str, cut_off: bool) -> Option<String> {
    let raw = raw.strip_prefix(typed)?;
    let mut text = raw.split(['\n', '\r']).next()?.trim_end().to_owned();
    if cut_off && !raw.contains('\n') {
        text.truncate(text.rfind(char::is_whitespace)?);
    }
    if prompt.before.ends_with(char::is_whitespace) {
        text = text.trim_start().to_owned();
    }
    text = limit_words(own_language(own_script(first_sentence(&text), &prompt.before), &prompt.before));
    text = without_following(&text, &prompt.after).to_owned();
    // No full stop where the sentence goes on.
    if prompt.after.trim_start_matches(' ').starts_with(|c: char| c.is_alphabetic() && !c.is_uppercase()) {
        text.truncate(text.trim_end_matches(['.', '!', '?', '؟']).len());
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if !text.chars().any(char::is_alphanumeric)
        || loops(&words)
        || echoes(&words, &prompt.before)
        || introduces(&prompt.before, &text)
    {
        return None;
    }
    Some(text.trim_end().to_owned())
}

/// Up to and including the first sentence end that has more text after it.
pub fn first_sentence(text: &str) -> &str {
    let ends = |&(i, c): &(usize, char)| {
        matches!(c, '.' | '!' | '?' | '؟') && text[i + c.len_utf8()..].starts_with(char::is_whitespace)
    };
    text.char_indices().find(ends).map_or(text, |(i, c)| &text[..i + c.len_utf8()])
}

/// Small models trained on much Chinese text can drift into it.
fn own_script<'a>(text: &'a str, before: &str) -> &'a str {
    let east_asian = |c: char| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{ff00}'..='\u{ffef}');
    if before.contains(east_asian) {
        return text;
    }
    text.find(east_asian).map_or(text, |i| &text[..i])
}

/// More English words than this in a row are not Arabic mixed with English.
const MAX_ENGLISH: usize = 2;

/// After Arabic, models like to add a translation or go on in English.
fn own_language<'a>(text: &'a str, before: &str) -> &'a str {
    let latin = |word: &str| mostly_arabic(word) == Some(false);
    let switched = before.split_whitespace().next_back().is_some_and(latin);
    if mostly_arabic(before) != Some(true) || switched {
        return text;
    }
    let end = |i: usize| text[..i].trim_end_matches([' ', '(', '[', '"', '“', '”', '-', '–']);
    let mut run = (0, 0); // where English words began, and how many there are
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        match mostly_arabic(word) {
            Some(false) if word.starts_with(['(', '[']) => return end(at),
            Some(false) if run.1 == MAX_ENGLISH => return end(run.0),
            Some(false) => run = (if run.1 == 0 { at } else { run.0 }, run.1 + 1),
            Some(true) => run = (0, 0),
            None => {}
        }
        at += word.len();
    }
    text
}

/// At most `MAX_WORDS`, preferring to stop where a clause ends.
fn limit_words(text: &str) -> String {
    let ends: Vec<usize> = text
        .char_indices()
        .filter(|&(i, c)| !c.is_whitespace() && text[i + c.len_utf8()..].chars().next().is_none_or(char::is_whitespace))
        .map(|(i, c)| i + c.len_utf8())
        .collect();
    if ends.len() <= MAX_WORDS {
        return text.to_owned();
    }
    let clause = ends[MIN_CLAUSE - 1..MAX_WORDS]
        .iter()
        .rev()
        .find(|&&end| text[..end].ends_with(['.', ',', ';', ':', '!', '?', '،', '؛', '؟']));
    text[..*clause.unwrap_or(&ends[MAX_WORDS - 1])].to_owned()
}

/// Drops the end of a hint that repeats what already follows the caret.
fn without_following<'a>(text: &'a str, after: &str) -> &'a str {
    let after = after.trim_start();
    if after.is_empty() {
        return text;
    }
    let overlaps = |i: &usize| {
        let tail = text[*i..].trim();
        tail.chars().any(char::is_alphanumeric) && after.starts_with(tail)
    };
    text.char_indices().map(|(i, _)| i).find(overlaps).map_or(text, |i| &text[..i])
}

/// "the same the same the same"
fn loops(words: &[&str]) -> bool {
    (1..=4).any(|n| words.windows(n * 3).any(|w| w[..n] == w[n..2 * n] && w[..n] == w[2 * n..]))
}

/// The hint only says again what was just written.
fn echoes(words: &[&str], before: &str) -> bool {
    if words.len() < 3 {
        return false;
    }
    let written: Vec<&str> = before.split_whitespace().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
    written.windows(words.len()).any(|w| w == words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(before: &str, after: &str) -> Prompt {
        Prompt { before: before.into(), after: after.into(), notes: vec![] }
    }

    #[test]
    fn the_word_being_typed_is_moved_into_the_answer() {
        let p = at("Sorry for the late rep", "");
        assert_eq!(document(&p), ("Sorry for the late".into(), " rep"));
        assert_eq!(hint(&p, " reply, I was away", " rep", false).as_deref(), Some("ly, I was away"));
        assert_eq!(hint(&p, " answer", " rep", false), None);
        assert_eq!(document(&at("Thanks for ", "")), ("Thanks for".into(), " "));
        assert_eq!(document(&at("Hi,\n\nTha", "")), ("Hi,\n\n".into(), "Tha"));
        assert_eq!(document(&at("Hel", "")), ("Hel".into(), ""));
        assert_eq!(document(&at("شكرا جزي", "")), ("شكرا".into(), " جزي"));
    }

    #[test]
    fn notes_come_first() {
        let p = Prompt { notes: vec!["App: Mail".into(), " ".into()], ..at("Hi", "") };
        assert_eq!(document(&p), ("App: Mail\n\n".into(), "Hi"));
    }

    #[test]
    fn answers_are_one_line_of_whole_words() {
        let p = at("I will", "");
        assert_eq!(hint(&p, " be there\nBest", "", false).as_deref(), Some(" be there"));
        assert_eq!(hint(&p, " be there tomorr", "", true).as_deref(), Some(" be there"));
        assert_eq!(hint(&p, "\nBest", "", false), None);
        assert_eq!(hint(&p, " ...", "", false), None);
    }

    #[test]
    fn long_answers_stop_at_a_clause() {
        let long = " come by tomorrow at five, unless you would rather meet at the office on Monday";
        assert_eq!(hint(&at("I can", ""), long, "", false).as_deref(), Some(" come by tomorrow at five,"));
        let plain = " a b c d e f g h i j k l m n o p";
        assert_eq!(hint(&at("I", ""), plain, "", false).as_deref(), Some(" a b c d e f g h i j k l"));
        let arabic = " سأصل غدا صباحا، ثم نذهب معا الى المكتب لكي نكمل العمل الذي بدأناه امس";
        assert_eq!(hint(&at("أظن", ""), arabic, "", false).as_deref(), Some(" سأصل غدا صباحا،"));
    }

    #[test]
    fn one_sentence_in_the_users_script() {
        let p = at("It moved because", "");
        assert_eq!(hint(&p, " of the weather. It was", "", false).as_deref(), Some(" of the weather."));
        assert_eq!(hint(&p, " version 2.5 is out", "", false).as_deref(), Some(" version 2.5 is out"));
        assert_eq!(hint(&p, " of rain 修改语法", "", false).as_deref(), Some(" of rain"));
        assert_eq!(hint(&at("我们", ""), "明天见", "", false).as_deref(), Some("明天见"));
    }

    #[test]
    fn useless_answers_are_dropped() {
        assert_eq!(hint(&at("It is", ""), " very very very good", "", false), None);
        assert_eq!(hint(&at("see you at the office. I will", ""), " see you at the", "", false), None);
    }

    #[test]
    fn our_own_introduction_is_never_a_hint() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        for note in [introduction(Some("Kammil"), "I am"), introduction(None, "")] {
            assert_eq!(said("I am 21 years old.", &format!(" {note}")), None);
            assert_eq!(said("I am 21 years old.\nWhat", note.strip_prefix("What").unwrap()), None);
        }
        assert_eq!(said("شكرا.", &format!(" {}", introduction(Some("Chat"), "شكرا."))), None);
        assert_eq!(said("Thanks.", " What follows was"), None);
        assert_eq!(said("Thanks.", " What follows is the list").as_deref(), Some(" What follows is the list"));
        assert_eq!(said("There", " is a message that I missed").as_deref(), Some(" is a message that I missed"));
    }

    #[test]
    fn arabic_goes_on_in_arabic() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        assert_eq!(said("السلام عليكم ي", " hello my name is"), None);
        assert_eq!(said("السلام عليكم ", "(As-salamu alaykum) - This is"), None);
        assert_eq!(said("ازيك عامل", " ايه؟” (How are you?)").as_deref(), Some(" ايه؟"));
        assert_eq!(said("انا بعت لك ال", " file النهائي امبارح").as_deref(), Some(" file النهائي امبارح"));
        assert_eq!(said("محتاج اعمل", " pull request قبل بكرة").as_deref(), Some(" pull request قبل بكرة"));
        // The user went over to English.
        assert_eq!(said("السلام عليكم يا جماعة hello", " my name is Omar").as_deref(), Some(" my name is Omar"));
        assert_eq!(said("Hello, my name", " is Omar from Cairo").as_deref(), Some(" is Omar from Cairo"));
    }

    #[test]
    fn text_after_the_caret_is_not_repeated() {
        let p = at("Thanks for the", " reply yesterday.");
        assert_eq!(hint(&p, " quick reply", "", false).as_deref(), Some(" quick"));
        assert_eq!(hint(&p, " reply yesterday", "", false), None);
    }

    #[test]
    fn no_full_stop_inside_a_sentence() {
        let inside = |after: &str| {
            let prompt = Prompt { before: "It was moved to".into(), after: after.into(), ..Default::default() };
            hint(&prompt, " the next week.", "", false)
        };
        assert_eq!(inside(" because of rain.").as_deref(), Some(" the next week"));
        assert_eq!(inside(" Then we left.").as_deref(), Some(" the next week."));
    }
}
