//! Right-to-left text. Apps do not say in which direction a field is laid out,
//! but the caret stands at the end of the paragraph and moves that way.

use crate::text::appended;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

use Direction::{Ltr, Rtl};

/// The direction of a letter. Digits, spaces and signs have none of their own.
fn strong(c: char) -> Option<Direction> {
    match c {
        '\u{200e}' => Some(Ltr),
        '\u{200f}' => Some(Rtl),
        '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' => c.is_alphabetic().then_some(Rtl),
        _ => c.is_alphabetic().then_some(Ltr),
    }
}

fn paragraph(text: &str) -> &str {
    text.rsplit('\n').next().unwrap_or_default()
}

fn first(text: &str) -> Option<Direction> {
    text.chars().find_map(strong)
}

/// Whether `hint` can be drawn after `before`, where the paragraph ends.
///
/// Arabic at the end of a left-to-right line grows to the left: new words go
/// before the ones already there and push them away. No hint can show that in
/// its place. The same goes for English at the end of a right-to-left line.
pub fn fits_inline(before: &str, hint: &str, base: Direction) -> bool {
    let Some(tail) = paragraph(before).chars().rev().find_map(strong) else { return true };
    // A number joins the text before it.
    let lead = hint.chars().find_map(|c| if c.is_numeric() { Some(tail) } else { strong(c) });
    tail == base || lead.is_some_and(|lead| lead == base)
}

/// Finds out the direction of a field from what is typed and how the caret moves.
#[derive(Debug, Default)]
pub struct Sense {
    before: String,
    caret: Option<(i32, i32)>,
    /// How far the caret moved to the right while this paragraph was typed.
    moved: i32,
    known: Option<Direction>,
}

impl Sense {
    /// Less than this may be rounding.
    const CLEAR: i32 = 3;

    /// The field after a change; apps may move the caret later than the text.
    /// `at_end` says that no text follows on this line.
    pub fn on_field(&mut self, before: &str, at_end: bool, (x, y): (i32, i32), line_height: i32) {
        let Some((old_x, old_y)) = self.caret else {
            self.caret = Some((x, y));
            self.before = before.to_owned();
            return;
        };
        let typed = appended(&self.before, before).filter(|typed| !typed.is_empty());
        // GTK reports the end of a line only along with the first letter after it.
        let new_line = typed.is_some_and(|typed| typed.contains('\n'));
        if new_line || paragraph(before).trim().is_empty() {
            // Each paragraph can have its own direction, often that of its
            // first letter.
            self.known = None;
            self.moved = 0;
        }
        if (x, y) == (old_x, old_y) {
            return;
        }
        if let Some(typed) = typed.map(paragraph).filter(|_| y == old_y && at_end) {
            let by = x - old_x;
            let letters = typed.chars().count() as i32;
            let first_letter = new_line || first(paragraph(&self.before)).is_none();
            if first_letter && by.abs() > letters * line_height.max(12) * 3 / 2 {
                // It decided the direction and the line changed sides.
                self.known = first(typed);
            } else {
                // Summed up, as لا is narrower than ل and moves the caret back.
                self.moved += by;
                if self.moved.abs() >= Self::CLEAR {
                    self.known = Some(if self.moved > 0 { Ltr } else { Rtl });
                }
            }
        } else if y != old_y {
            self.moved = 0;
        }
        self.caret = Some((x, y));
        self.before = before.to_owned();
    }

    /// Another field, or none, has the focus.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Until the caret has moved, that of the first letter, as most apps do it.
    pub fn direction(&self, before: &str) -> Direction {
        self.known.or_else(|| first(paragraph(before))).unwrap_or(Ltr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types the text letter by letter with these caret positions, like Chromium:
    /// first the text is reported, then the caret.
    fn typed(start: i32, text: &str, xs: &[i32]) -> Direction {
        let mut sense = Sense::default();
        sense.on_field("", true, (start, 10), 25);
        let mut before = String::new();
        let mut last = start;
        for (c, x) in text.chars().zip(xs) {
            before.push(c);
            sense.on_field(&before, true, (last, 10), 25);
            sense.on_field(&before, true, (*x, 10), 25);
            last = *x;
        }
        sense.direction(&before)
    }

    #[test]
    fn direction_from_the_caret() {
        // Measured in Chromium 157.
        assert_eq!(typed(65, "السلا", &[73, 89, 107, 116, 112]), Ltr);
        assert_eq!(typed(762, "السلا", &[754, 738, 720, 711, 715]), Rtl);
        // dir=auto: the line changes sides with the first letter.
        assert_eq!(typed(65, "ا", &[754]), Rtl);
        assert_eq!(typed(65, "السلا", &[754, 738, 720, 711, 715]), Rtl);
        // English in a right-to-left field.
        assert_eq!(typed(762, "abc", &[750, 738, 727]), Rtl);
        assert_eq!(typed(65, "abc", &[77, 89, 100]), Ltr);
    }

    #[test]
    fn a_cleared_field_starts_again() {
        let mut sense = Sense::default();
        for (text, x) in [("", 65), ("ا", 754), ("ال", 738), ("", 738), ("", 65), ("h", 65), ("h", 77)] {
            sense.on_field(text, true, (x, 10), 25);
        }
        assert_eq!(sense.direction("h"), Ltr);
        // A new line, which GTK turns around when the keyboard is switched.
        for (text, x, y) in [("hi", 90, 10), ("hi\n", 90, 10), ("hi\n", 32, 40), ("hi\n", 958, 40), ("hi\nا", 937, 40)]
        {
            sense.on_field(text, true, (x, y), 25);
        }
        assert_eq!(sense.direction("hi\nا"), Rtl);
        // GNOME Text Editor does not mention the line break at first.
        let mut sense = Sense::default();
        for (text, x, y) in [("o", 100, 10), ("ok", 111, 10), ("ok", 32, 40), ("ok\nا", 32, 40), ("ok\nا", 946, 40)] {
            sense.on_field(text, true, (x, y), 25);
        }
        assert_eq!(sense.direction("ok\nا"), Rtl);
    }

    #[test]
    fn a_guess_before_the_caret_moves() {
        let sense = Sense::default();
        assert_eq!(sense.direction("مرحبا"), Rtl);
        assert_eq!(sense.direction("مرحبا\nhello"), Ltr);
        assert_eq!(sense.direction("12"), Ltr);
    }

    #[test]
    fn hints_that_continue_the_line() {
        assert!(fits_inline("Hello ", "my friend", Ltr));
        assert!(fits_inline("السلام ", "عليكم", Rtl));
        // They would push the words that are there to the side.
        assert!(!fits_inline("السلام ", "عليكم", Ltr));
        assert!(!fits_inline("شكرا على email ", "from you", Rtl));
        assert!(!fits_inline("الساعة ", "5 مساء", Ltr));
        // The other script can follow where the line ends.
        assert!(fits_inline("Say ", "مرحبا to them", Ltr));
        assert!(fits_inline("السلام ", "my friend", Ltr));
        assert!(fits_inline("شكرا على email ", "أمس", Rtl));
        assert!(fits_inline("", "مرحبا", Ltr));
        assert!(fits_inline("مرحبا\nHello ", "there", Ltr));
    }
}
