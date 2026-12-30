//! What a model is asked, and what of its answer is worth showing.

use crate::text::mostly_arabic;

/// Everything a completion may be based on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prompt {
    pub before: String,
    pub after: String,
    /// The window that the text is in.
    pub title: Option<String>,
    /// What the window shows above the text field.
    pub screen: Option<String>,
    /// Similar earlier writing.
    pub examples: Vec<String>,
    /// What the user wants the model to know and do.
    pub instructions: Vec<String>,
}

/// Comes before Arabic text. Without it, a model may go on in English, or
/// translate; an English title would have the same effect.
const ARABIC: &str = "النص التالي رسالة يكتبها شخص.";

/// What comes right before the text. A title looks like one in a document, not
/// like a sentence about the text: models like to repeat those.
fn heading(prompt: &Prompt) -> String {
    let arabic = mostly_arabic(&prompt.before) == Some(true);
    let title = prompt.title.as_deref().filter(|title| !arabic || mostly_arabic(title) == Some(true));
    let mut parts: Vec<&str> = title.into_iter().chain(prompt.screen.as_deref()).collect();
    if arabic && (title.is_none() || prompt.screen.is_some()) {
        parts.push(ARABIC);
    } else if !parts.is_empty() {
        parts.push("* * *");
    }
    parts.join("\n\n")
}

/// Copies a sentence that the user can see, instead of answering it.
fn copies_screen(prompt: &Prompt, said: &[String]) -> bool {
    const RUN: usize = 5;
    let Some(screen) = prompt.screen.as_deref().filter(|_| said.len() >= RUN) else { return false };
    let seen = bare(screen);
    said.windows(RUN).any(|run| seen.windows(RUN).any(|w| w == run))
}

/// Says again what comes before the text.
fn repeats_heading(prompt: &Prompt, hint: &str) -> bool {
    let start = prompt.before.char_indices().rev().nth(60).map_or(0, |(i, _)| i);
    let said = bare(&format!("{}{hint}", &prompt.before[start..])).join(" ");
    let quoted = |title: &String| {
        hint.split(['“', '"', '`', '«']).skip(1).any(|quote| {
            let quote = quote.split(['”', '"', '`', '»']).next().unwrap_or_default();
            bare(quote).len() > 1 && title.contains(quote)
        })
    };
    said.contains("النص التالي رسالة") || prompt.title.as_ref().is_some_and(quoted)
}

/// Says a direction to the model, such as "British spelling, friendly tone".
/// What users say about themselves is there to be used: "I teach in Cairo".
fn says_direction(prompt: &Prompt, hint: &str) -> bool {
    const PERSON: [&str; 14] =
        ["i", "i'm", "i’m", "i've", "am", "my", "me", "we", "our", "انا", "أنا", "اسمي", "اسمى", "إسمي"];
    let said = bare(hint);
    let sentences = prompt.instructions.iter().flat_map(|text| text.split(['.', '!', '?', '؟', '\n']));
    sentences.map(bare).filter(|s| s.len() >= 2 && !s.iter().any(|w| PERSON.contains(&w.as_str()))).any(|sentence| {
        let run = sentence.len().min(4);
        let written = bare(&prompt.before);
        let new = |words: &[String]| !written.windows(run).any(|w| w == words);
        sentence.windows(run).any(|words| new(words) && said.windows(run).any(|w| w == words))
    })
}

/// The words without signs around them, to compare them.
fn bare(text: &str) -> Vec<String> {
    let trimmed = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase());
    trimmed.filter(|w| !w.is_empty()).collect()
}

/// Leftovers of chats and web pages, unless the user writes such things.
fn without_markup<'a>(text: &'a str, before: &str) -> &'a str {
    let marks = ["**", "```", "[Insert", "* * *"];
    let mark = marks.iter().filter(|mark| !before.contains(**mark)).filter_map(|mark| text.find(mark)).min();
    // <em>, </p>, <think>, <|end|>
    let tag = |&(i, _): &(usize, &str)| {
        text[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '|' | '!'))
    };
    let tag = text.match_indices('<').find(tag).map(|(i, _)| i).filter(|_| !before.contains('<'));
    let first = mark.into_iter().chain(tag).min();
    first.map_or(text, |i| text[..i].trim_end_matches([' ', '[', '(', '"', '“']))
}

/// "goods (or lads, depending on context)" is about the text, not a part of it.
/// Chat models do this. Those who write in brackets themselves get them.
fn without_remarks<'a>(text: &'a str, before: &str) -> &'a str {
    if before.contains(['(', '[']) {
        return text;
    }
    let apart = |i: usize| text[..i].chars().next_back().or(before.chars().next_back()).is_none_or(char::is_whitespace);
    text.match_indices(['(', '[']).find(|&(i, _)| apart(i)).map_or(text, |(i, _)| text[..i].trim_end())
}

/// Addresses are made up, unless the user has begun to write one.
fn without_addresses<'a>(text: &'a str, before: &str) -> &'a str {
    let address = |word: &str| {
        if word.starts_with('<') && word.contains('@') {
            return true;
        }
        let word = word.trim_start_matches(['(', '[', '"', '“']);
        word.contains("://") || word.starts_with("www.") || word.split_once('@').is_some_and(|(_, at)| at.contains('.'))
    };
    let begun = before.rsplit(char::is_whitespace).next().unwrap_or_default();
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let whole = if at == 0 { format!("{begun}{word}") } else { word.to_owned() };
        if address(whole.trim()) && !(at == 0 && begun.contains(['/', '@', '.'])) {
            return text[..at].trim_end();
        }
        at += word.len();
    }
    text
}

/// A base model continues a document, so the prompt is one that ends near the
/// caret. Models read text in chunks such as " reply"; one that stops at
/// " rep" confuses them. So the word being typed, with the space before it, is
/// left out and returned separately: the answer has to begin with it.
pub fn document(prompt: &Prompt) -> (String, &str) {
    let mut text = String::new();
    for note in
        prompt.examples.iter().chain(&prompt.instructions).chain([&heading(prompt)]).filter(|n| !n.trim().is_empty())
    {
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
    text = without_remarks(without_markup(&text, &prompt.before), &prompt.before).to_owned();
    text = without_addresses(&text, &prompt.before).to_owned();
    text = without_following(&text, &prompt.after).to_owned();
    // No full stop where the sentence goes on.
    if prompt.after.trim_start_matches(' ').starts_with(|c: char| c.is_alphabetic() && !c.is_uppercase()) {
        text.truncate(text.trim_end_matches(['.', '!', '?', '؟']).len());
    }
    let words = bare(&text);
    if !text.chars().any(char::is_alphanumeric)
        || loops(&words)
        || echoes(&words, &prompt.before)
        || repeats_heading(prompt, &text)
        || says_direction(prompt, &text)
        || copies_screen(prompt, &words)
    {
        return None;
    }
    Some(text.trim_end().to_owned())
}

// How likely a hint has to be; docs/development.md has the measurements.
/// The end of the word being typed.
const REST_OF_WORD: f32 = 0.4;
/// A word of which nothing is typed yet.
const NEXT_WORD: f32 = 0.2;
/// All of the hint, with each word after the first.
const MORE_WORDS: f32 = 0.1;

/// A mark right after a word. A wrong one spoils the word: Tab takes both.
const MARK: f32 = 0.5;

/// A part of an answer, and how likely the model found it there.
#[derive(Debug, Clone, Copy)]
pub struct Piece {
    /// Where it ends in the answer.
    pub end: usize,
    pub probability: f32,
}

/// How much of `raw` the model is sure enough about to show. No hint is better
/// than a wrong one. `typed` is what the answer had to begin with.
pub fn sure_part(raw: &str, typed: &str, pieces: &[Piece]) -> usize {
    let new = raw.get(typed.len()..).unwrap_or_default();
    let new_word = typed.ends_with(char::is_whitespace) || typed.is_empty() || new.starts_with(char::is_whitespace);
    let mut pieces = pieces.iter().peekable();
    let (mut all, mut sure) = (1.0, 0);
    for (i, c) in new.char_indices() {
        let end = typed.len() + i + c.len_utf8();
        // A mark at the end is a guess of its own: "tomorrow" can be sure, and
        // its question mark not.
        let rest = raw[end..].split(char::is_whitespace).next().unwrap_or_default();
        let ends = rest.is_empty() || c.is_alphanumeric() && !rest.contains(char::is_alphanumeric);
        if c.is_whitespace() || !ends {
            continue;
        }
        // A piece can reach into the next word, which makes this one no less sure.
        let mut this = 1.0;
        while let Some(piece) = pieces.next_if(|piece| piece.end <= end) {
            this *= piece.probability;
        }
        all *= this;
        let mark = sure > 0 && !raw[sure..end].contains(char::is_alphanumeric);
        let enough = match (sure, new_word) {
            _ if mark => this >= MARK,
            (0, false) => all >= REST_OF_WORD,
            (0, true) => all >= NEXT_WORD,
            _ => all >= MORE_WORDS,
        };
        if !enough {
            break;
        }
        sure = end;
    }
    sure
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
fn loops(words: &[String]) -> bool {
    (1..=4).any(|n| words.windows(n * 3).any(|w| w[..n] == w[n..2 * n] && w[..n] == w[2 * n..]))
}

/// The hint only says again what was just written.
fn echoes(words: &[String], before: &str) -> bool {
    let written = bare(before);
    // "I'm in, I'm in"
    if (2..=words.len()).any(|n| written.ends_with(&words[..n])) {
        return true;
    }
    words.len() >= 3 && written[written.len().saturating_sub(60)..].windows(words.len()).any(|w| w == words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(before: &str, after: &str) -> Prompt {
        Prompt { before: before.into(), after: after.into(), ..Default::default() }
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
        assert_eq!(document(&at("شكرا جزي", "")), (format!("{ARABIC}\n\nشكرا"), " جزي"));
    }

    #[test]
    fn notes_come_first() {
        let p = Prompt { instructions: vec!["App: Mail".into(), " ".into()], ..at("Hi", "") };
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
    fn the_heading_fits_the_text() {
        let titled = |before: &str| document(&Prompt { title: Some("Inbox".into()), ..at(before, "") }).0;
        assert_eq!(titled("Hi Omar, "), "Inbox\n\n* * *\n\nHi Omar,");
        assert_eq!(titled("شكرا يا "), format!("{ARABIC}\n\nشكرا يا"));
    }

    #[test]
    fn the_heading_is_never_a_hint() {
        let said = |before: &str, raw: &str| {
            hint(&Prompt { title: Some("New issue · Brave".into()), ..at(before, "") }, raw, "", false)
        };
        // Real models said these.
        assert_eq!(said("The app crashes when I o", "pen the window “New issue · Brave”."), None);
        assert_eq!(said("idk why", " but it keeps saying \"New issue · Brave\"."), None);
        assert_eq!(said("شكرا.", &format!(" {ARABIC}")), None);
        assert_eq!(said("The app", " has a “New” button").as_deref(), Some(" has a “New” button"));
        assert_eq!(said("Please open a", " new issue on Brave").as_deref(), Some(" new issue on Brave"));
    }

    #[test]
    fn directions_are_for_the_model_and_facts_for_the_text() {
        let instructions = vec!["My name is Khaled. I am a teacher in Cairo. British spelling, friendly tone.".into()];
        let said = |before: &str, raw: &str| {
            hint(&Prompt { instructions: instructions.clone(), ..at(before, "") }, raw, "", false)
        };
        assert_eq!(said("Hello.", " I am a British spelling, friendly tone."), None);
        assert_eq!(said("Hello, I", " am a teacher in Cairo.").as_deref(), Some(" am a teacher in Cairo."));
        assert_eq!(said("I like the", " British spelling").as_deref(), Some(" British spelling"));
    }

    #[test]
    fn no_leftovers_of_chats_and_web_pages() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        assert_eq!(said("Hello. ", "<think>"), None);
        assert_eq!(said("I saw", " the film <em>The Last").as_deref(), Some(" the film"));
        assert_eq!(said("<p>I saw", " it</p>").as_deref(), Some(" it</p>"));
        assert_eq!(said("only if", " a < 5").as_deref(), Some(" a < 5"));
        assert_eq!(said("Your message", " regarding [**Insert Topic Here**].").as_deref(), Some(" regarding"));
        assert_eq!(said("This is **very** and", " **really** good").as_deref(), Some(" **really** good"));
        assert_eq!(said("From", ": <omar@example.org>"), None);
        assert_eq!(said("From", ": <omar@laptop>"), None);
    }

    #[test]
    fn no_remarks_about_the_text() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        assert_eq!(said("i have received goods", " (or lads, depending on context)"), None);
        assert_eq!(said("i have received goods ", "(or lads, depending on context)"), None);
        assert_eq!(said("i have", " received it (or them)").as_deref(), Some(" received it"));
        assert_eq!(said("call the function", " main() first").as_deref(), Some(" main() first"));
        assert_eq!(said("two (2) or", " three (3) days").as_deref(), Some(" three (3) days"));
    }

    #[test]
    fn no_made_up_addresses() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        assert_eq!(said("h", "ttps://www.example.org/"), None);
        assert_eq!(said("Read more", " at https://example.org/a now").as_deref(), Some(" at"));
        assert_eq!(said("Write to me", " at omar@example.org").as_deref(), Some(" at"));
        // The user began one, perhaps one they use often.
        assert_eq!(said("see https://git", "hub.com/rust").as_deref(), Some("hub.com/rust"));
        assert_eq!(said("me@", "example.org or by phone").as_deref(), Some("example.org or by phone"));
        assert_eq!(said("meet", " @ the office").as_deref(), Some(" @ the office"));
    }

    #[test]
    fn repetition_is_seen_through_signs_and_capitals() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        assert_eq!(said("Hello, please send the invoice. ", "Please send the invoice."), None);
        assert_eq!(said("اكتب لي برن", "ي أو برني - برني، برني، برني!"), None);
        assert_eq!(said("I'm in,", " I'm in"), None);
        assert_eq!(said("very", " well, very well done").as_deref(), Some(" well, very well done"));
    }

    #[test]
    fn arabic_goes_on_in_arabic() {
        let said = |before: &str, raw: &str| hint(&at(before, ""), raw, "", false);
        assert_eq!(said("السلام عليكم ي", " hello my name is"), None);
        assert_eq!(said("السلام عليكم ", "(As-salamu alaykum) - This is"), None);
        assert_eq!(said("ازيك عامل", " ايه؟” (How are you?)").as_deref(), Some(" ايه؟"));
        assert_eq!(said("انا بعت لك ال", " file النهائي امبارح").as_deref(), Some(" file النهائي امبارح"));
        assert_eq!(said("محتاج اعمل", " pull request قبل بكرة").as_deref(), Some(" pull request قبل بكرة"));
        assert_eq!(said("أعمل مدرسا", "ً في الإسكندرية").as_deref(), Some("ً في الإسكندرية"));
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

    /// What is shown of an answer, given in pieces.
    fn sure(typed: &str, answer: &[(&str, f32)]) -> String {
        let mut raw = String::new();
        let mut pieces = Vec::new();
        for (text, probability) in answer {
            raw.push_str(text);
            pieces.push(Piece { end: raw.len(), probability: *probability });
        }
        raw[..sure_part(&raw, typed, &pieces)].to_owned()
    }

    #[test]
    fn unsure_words_are_not_shown() {
        // The end of a word is a safer guess than a new one.
        assert_eq!(sure(" rec", &[(" receive", 0.35)]), "");
        assert_eq!(sure(" rec", &[(" receive", 0.45)]), " receive");
        assert_eq!(sure(" ", &[(" receive", 0.35)]), " receive");
        assert_eq!(sure(" ", &[(" receive", 0.15)]), "");
        // The word is complete, so what follows it is new.
        assert_eq!(sure(" the", &[(" the", 0.7), (" end", 0.5)]), " the end");
        // A word is as sure as all of its pieces together.
        assert_eq!(sure(" ", &[(" rec", 0.5), ("ei", 0.6), ("ve", 0.6)]), "");
        assert_eq!(sure("", &[]), "");
    }

    #[test]
    fn a_hint_ends_where_the_model_gets_unsure() {
        let answer = [(" for", 0.9), (" your", 0.8), (" gold", 0.1), (" bars", 0.9)];
        assert_eq!(sure(" ", &answer), " for your");
        // Every word is likely enough by itself, but not all of them.
        assert_eq!(sure(" ", &[(" a", 0.5), (" b", 0.5), (" c", 0.5), (" d", 0.5)]), " a b c");
        // The word is sure, its mark is not.
        assert_eq!(sure(" tomor", &[(" tomorrow", 0.9), ("?", 0.4), (" I", 0.9)]), " tomorrow");
        assert_eq!(sure(" tomor", &[(" tomorrow", 0.9), ("?", 0.6)]), " tomorrow?");
        assert_eq!(sure(" ", &[(" I", 0.9), ("'m", 0.1)]), "");
        // A letter can take more than one piece.
        assert_eq!(sure(" ", &[(" شكرا", 0.9), ("", 0.9), (" 🎉", 0.9)]), " شكرا 🎉");
    }
}
