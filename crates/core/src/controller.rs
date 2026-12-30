use std::time::{Duration, Instant};

use crate::{
    aids::{Aid, Kind, emoji, finished_word, selected_word},
    text::{appended, first_word},
};

/// The text field that has the keyboard, as far as the app describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    pub before: String,
    pub after: String,
    /// Text between `before` and `after`; typing would replace it.
    pub selected: String,
    /// A password or other field that must never be read.
    pub secure: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

/// A key press. `sym` is an XKB keysym, so a binding follows the character on
/// the active layout and not the position of the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub sym: u32,
    pub mods: Mods,
}

pub type Binding = Key;

#[derive(Debug, Clone)]
pub struct Bindings {
    pub accept_word: Binding,
    pub accept_all: Binding,
    pub dismiss: Binding,
}

impl Default for Bindings {
    fn default() -> Self {
        let plain = |sym| Key { sym, mods: Mods::default() };
        Self {
            accept_word: plain(0xff09), // Tab
            accept_all: plain(0x60),    // grave
            dismiss: plain(0xff1b),     // Escape
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Draw this text at the caret.
    Show(String),
    /// List these below the caret.
    Offer(Aid),
    Hide,
    /// Insert text at the caret. `first` is false for further words of a hint.
    Commit {
        text: String,
        first: bool,
    },
    /// Replace the selection, or this many bytes before the caret.
    Replace {
        bytes: usize,
        text: String,
    },
    /// Ask for a completion. The answer comes back with the same id.
    Request {
        id: u64,
        field: Field,
    },
    /// The caret is after a word that may be wrong, and no new hint is needed.
    /// An aid may come back with this id.
    Check {
        id: u64,
        before: String,
    },
    /// The last request is no longer wanted.
    Cancel,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// The key was used here and must not reach the app.
    pub consumed: bool,
    pub actions: Vec<Action>,
}

/// After Escape the field stays quiet for this long.
const PAUSE: Duration = Duration::from_secs(5);

/// Decides what to show, insert and ask for. It performs nothing itself.
#[derive(Debug, Default)]
pub struct Controller {
    pub bindings: Bindings,
    field: Option<Field>,
    hint: String,
    aid: Option<Aid>,
    last_id: u64,
    waiting: bool,
    /// A part of the hint was already inserted.
    taken: bool,
    /// Text before the caret as it was before our own insertion. The app may
    /// report it once more before it has handled the insertion.
    stale: Option<String>,
    paused_until: Option<Instant>,
    /// Something was typed since this field got the keyboard.
    writing: bool,
    /// The next change comes from Ctrl+V.
    pasting: bool,
}

impl Controller {
    pub fn new(bindings: Bindings) -> Self {
        Self { bindings, ..Default::default() }
    }

    /// The text before the caret, with what was accepted.
    pub fn before(&self) -> &str {
        self.field.as_ref().map_or("", |field| &field.before)
    }

    pub fn hint(&self) -> Option<&str> {
        (!self.hint.is_empty()).then_some(self.hint.as_str())
    }

    /// The app reported its text, or (`None`) no text field is focused.
    pub fn on_field(&mut self, field: Option<Field>, now: Instant) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some(new) = field.filter(|f| !f.secure) else {
            self.field = None;
            self.stale = None;
            self.paused_until = None;
            self.writing = false;
            self.pasting = false;
            self.drop_hint(&mut actions);
            return actions;
        };

        let old = self.field.take();
        if let Some(old) = &old {
            if *old == new {
                self.stale = None;
                self.field = Some(new);
                return actions;
            }
            if self.stale.as_deref() == Some(new.before.as_str()) {
                self.field = Some(old.clone());
                return actions;
            }
            let same_place = new.selected.is_empty() && old.after == new.after;
            if let Some(typed) = appended(&old.before, &new.before).filter(|_| same_place) {
                if typed.is_empty() {
                    // Only the reported window changed.
                    self.field = Some(new);
                    return actions;
                }
                if let Some(rest) = self.hint.strip_prefix(typed).filter(|r| !r.is_empty()) {
                    self.hint = rest.to_owned();
                    actions.push(Action::Show(self.hint.clone()));
                    if typed.ends_with(char::is_whitespace) && finished_word(&new.before).is_some() {
                        actions.push(Action::Check { id: self.last_id, before: new.before.clone() });
                    }
                    self.stale = None;
                    self.field = Some(new);
                    return actions;
                }
            }
        }

        self.stale = None;
        self.drop_hint(&mut actions);
        let pasted = std::mem::take(&mut self.pasting);
        let wrote = !pasted && old.is_some_and(|old| writes(&old, &new));
        self.writing |= wrote;
        // Somebody who reads, copies, pastes, erases or moves around in a text
        // needs no help. A selected word may be about to be copied, unless it
        // is in a text that is being written.
        let help = if new.selected.is_empty() {
            wrote || (!pasted && self.writing && emoji(&new.before).is_some())
        } else {
            self.writing
        };
        // Whoever goes back to a mistake wants to correct it.
        let mistake = !pasted && self.writing && new.selected.is_empty() && finished_word(&new.before).is_some();
        let paused = self.paused_until.is_some_and(|until| now < until);
        self.field = Some(new);
        if help {
            self.request(now, &mut actions);
        } else if mistake && !paused {
            self.last_id += 1;
            self.taken = false;
            actions.push(Action::Check { id: self.last_id, before: self.before().to_owned() });
        }
        actions
    }

    pub fn on_completion(&mut self, id: u64, text: &str) -> Vec<Action> {
        if !self.waiting || id != self.last_id || self.field.is_none() || self.aid.is_some() || text.is_empty() {
            return Vec::new();
        }
        self.hint = text.to_owned();
        self.taken = false;
        vec![Action::Show(self.hint.clone())]
    }

    /// An aid goes before a hint: a mistake should not stay behind.
    pub fn on_aid(&mut self, id: u64, aid: Aid) -> Vec<Action> {
        let fits = |field: &Field| match aid.kind {
            Kind::Words => field.selected == aid.old,
            _ => field.before.ends_with(&aid.old),
        };
        if id != self.last_id || self.taken || !self.field.as_ref().is_some_and(fits) {
            return Vec::new();
        }
        self.hint.clear();
        self.aid = Some(aid.clone());
        vec![Action::Offer(aid)]
    }

    fn on_aid_key(&mut self, key: Key, now: Instant) -> Response {
        let mut actions = Vec::new();
        let Some(aid) = &mut self.aid else { return Response::default() };
        let plain = key.mods == Mods::default();
        let last = aid.choices.len() - 1;
        let number = if plain && aid.kind == Kind::Words { digit(key.sym).filter(|n| *n <= last) } else { None };
        if key == self.bindings.dismiss {
            self.paused_until = Some(now + PAUSE);
            self.drop_hint(&mut actions);
            return Response { consumed: true, actions };
        } else if plain && last > 0 && matches!(key.sym, UP | DOWN) {
            aid.selected =
                if key.sym == DOWN { (aid.selected + 1) % (last + 1) } else { (aid.selected + last) % (last + 1) };
            return Response { consumed: true, actions: vec![Action::Offer(aid.clone())] };
        } else if key != self.bindings.accept_word && number.is_none() {
            return self.on_other_key(key);
        }
        let choice = number.unwrap_or(aid.selected);
        Response { consumed: true, actions: self.on_pick(choice, now) }
    }

    /// The mouse is over a choice.
    pub fn on_point(&mut self, choice: usize) -> Vec<Action> {
        match &mut self.aid {
            Some(aid) if choice < aid.choices.len() && choice != aid.selected => {
                aid.selected = choice;
                vec![Action::Offer(aid.clone())]
            }
            _ => Vec::new(),
        }
    }

    /// A choice was taken, with a key or a click.
    pub fn on_pick(&mut self, choice: usize, now: Instant) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some(aid) = &self.aid else { return actions };
        let Some(text) = aid.choices.get(choice).map(|choice| choice.text.clone()) else { return actions };
        let mut bytes = 0;
        let kind = aid.kind;
        if let Some(field) = &mut self.field {
            let old = field.before.clone();
            if kind == Kind::Words {
                field.selected.clear();
            } else if field.before.ends_with(&aid.old) {
                bytes = aid.old.len();
                field.before.truncate(old.len() - bytes);
            }
            field.before.push_str(&text);
            self.stale = Some(old);
        }
        self.drop_hint(&mut actions);
        actions.push(Action::Replace { bytes, text });
        self.request(now, &mut actions);
        actions
    }

    /// The app gets this key. If it changes more than the end of the text, what
    /// is shown no longer fits; not every app reports that (Firefox 161 does
    /// not after an accepted hint).
    fn on_other_key(&mut self, key: Key) -> Response {
        let mut actions = Vec::new();
        self.pasting = key.mods.ctrl && key.sym == u32::from(b'v') || key.mods.shift && key.sym == 0xff63;
        if edits(key) {
            self.drop_hint(&mut actions);
        }
        Response { consumed: false, actions }
    }

    pub fn on_key(&mut self, key: Key, now: Instant) -> Response {
        if self.aid.is_some() {
            return self.on_aid_key(key, now);
        }
        let mut actions = Vec::new();
        if self.hint.is_empty() {
            return Response::default();
        }
        let accepted = if key == self.bindings.accept_word {
            first_word(&self.hint).0.to_owned()
        } else if key == self.bindings.accept_all || key == ACCEPT_ALL {
            self.hint.clone()
        } else if key == self.bindings.dismiss {
            self.paused_until = Some(now + PAUSE);
            self.drop_hint(&mut actions);
            return Response { consumed: true, actions };
        } else {
            return self.on_other_key(key);
        };

        self.hint.drain(..accepted.len());
        if let Some(field) = &mut self.field {
            self.stale.get_or_insert_with(|| field.before.clone());
            field.before.push_str(&accepted);
        }
        let first = !std::mem::replace(&mut self.taken, true);
        actions.push(Action::Commit { text: accepted, first });
        if self.hint.is_empty() {
            self.drop_hint(&mut actions);
            actions.push(Action::Hide);
            self.request(now, &mut actions);
        } else {
            actions.push(Action::Show(self.hint.clone()));
        }
        Response { consumed: true, actions }
    }

    fn request(&mut self, now: Instant, actions: &mut Vec<Action>) {
        let Some(field) = &self.field else { return };
        let nothing = if field.selected.is_empty() {
            // Inside a word there is nothing to add.
            field.before.trim().is_empty() || field.after.starts_with(char::is_alphanumeric)
        } else {
            selected_word(&field.selected).is_none()
        };
        if nothing {
            return;
        }
        if self.paused_until.is_some_and(|until| now < until) {
            return;
        }
        self.paused_until = None;
        self.last_id += 1;
        self.waiting = true;
        self.taken = false;
        actions.push(Action::Request { id: self.last_id, field: field.clone() });
    }

    fn drop_hint(&mut self, actions: &mut Vec<Action>) {
        if std::mem::take(&mut self.waiting) {
            actions.push(Action::Cancel);
        }
        if self.aid.take().is_some() || !self.hint.is_empty() {
            self.hint.clear();
            actions.push(Action::Hide);
        }
    }
}

/// Shift+Tab. The usual key, grave, writes a letter on Arabic keyboards.
const ACCEPT_ALL: Key = Key { sym: 0xfe20, mods: Mods { ctrl: false, alt: false, shift: true, logo: false } };
const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;

/// Whether the change from one field to the other looks like typing. A paste
/// comes in one piece; so do a few letters if the app is slow.
fn writes(old: &Field, new: &Field) -> bool {
    let Some(typed) = appended(&old.before, &new.before).filter(|_| new.selected.is_empty()) else { return false };
    if old.after != new.after {
        // Apps may report only a part of a long text, which then moves along.
        let alike = |a: &str, b: &str| a.starts_with(b) || b.starts_with(a);
        let moved_over = old.after.strip_prefix(typed).is_some_and(|rest| alike(rest, &new.after));
        if moved_over || !alike(&old.after, &new.after) {
            return false;
        }
    }
    let letters = typed.chars().count();
    (1..=4).contains(&letters) || (letters <= 12 && letters > 0 && !typed.trim().contains(char::is_whitespace))
}

/// Enter, Backspace, Delete, Insert, the keys that move the caret, and Ctrl with
/// A, C, V, X, Y or Z. Not Ctrl+S: a hint would not come back by itself.
fn edits(key: Key) -> bool {
    matches!(key.sym, 0xff08 | 0xff63 | 0xff0d | 0xff50..=0xff57 | 0xff8d | 0xff95..=0xff9f | 0xffff)
        || (key.mods.ctrl && b"acvxyz".iter().any(|c| key.sym == u32::from(*c)))
}

/// 0 for the key 1, and so on; also on the number pad and in Arabic.
fn digit(sym: u32) -> Option<usize> {
    [0x31, 0xffb1, 0x100_0661].into_iter().find_map(|one| sym.checked_sub(one).filter(|n| *n < 9)).map(|n| n as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aids::{Choice, emoji};

    const TAB: u32 = 0xff09;

    fn key(sym: u32) -> Key {
        Key { sym, mods: Mods::default() }
    }

    fn field(before: &str) -> Option<Field> {
        Some(Field { before: before.into(), ..Default::default() })
    }

    /// A controller showing `hint` after `before`.
    fn showing(before: &str, hint: &str) -> Controller {
        let mut c = Controller::default();
        let mut start = before.to_owned();
        start.pop();
        assert_eq!(c.on_field(field(&start), Instant::now()), []);
        let actions = c.on_field(field(before), Instant::now());
        let Some(Action::Request { id, .. }) = actions.last() else { panic!("{actions:?}") };
        assert_eq!(c.on_completion(*id, hint), [Action::Show(hint.into())]);
        c
    }

    #[test]
    fn typing_the_hint_consumes_it() {
        let mut c = showing("Thanks", " for the reply");
        // The hint fits, but the word before it may be misspelt.
        assert_eq!(
            c.on_field(field("Thanks "), Instant::now()),
            [Action::Show("for the reply".into()), Action::Check { id: 1, before: "Thanks ".into() }]
        );
        assert_eq!(c.on_field(field("Thanks f"), Instant::now()), [Action::Show("or the reply".into())]);
    }

    #[test]
    fn shift_tab_takes_everything() {
        let mut c = showing("السلام", " عليكم ورحمة الله");
        let actions = c.on_key(ACCEPT_ALL, Instant::now()).actions;
        assert_eq!(actions[0], Action::Commit { text: " عليكم ورحمة الله".into(), first: true });
        assert_eq!(c.before(), "السلام عليكم ورحمة الله");
        assert!(!c.on_key(ACCEPT_ALL, Instant::now()).consumed);
    }

    #[test]
    fn typing_something_else_asks_again() {
        let mut c = showing("Thanks", " for the reply");
        let actions = c.on_field(field("Thanks!"), Instant::now());
        assert!(matches!(&actions[..], [Action::Cancel, Action::Hide, Action::Request { id: 2, .. }]), "{actions:?}");
        assert_eq!(c.on_completion(1, "late"), []);
    }

    #[test]
    fn tab_takes_one_word_at_a_time() {
        let now = Instant::now();
        let mut c = showing("Thanks", " for the");
        assert_eq!(
            c.on_key(key(TAB), now).actions,
            [Action::Commit { text: " for".into(), first: true }, Action::Show(" the".into())]
        );
        // The app repeats the old text, then reports ours: nothing changes.
        assert_eq!(c.on_field(field("Thanks"), now), []);
        assert_eq!(c.on_field(field("Thanks for"), now), []);
        let r = c.on_key(key(TAB), now);
        assert!(r.consumed);
        assert_eq!(r.actions[0], Action::Commit { text: " the".into(), first: false });
        assert!(matches!(r.actions.last(), Some(Action::Request { field, .. }) if field.before == "Thanks for the"));
        // With nothing showing, Tab belongs to the app.
        assert!(!c.on_key(key(TAB), now).consumed);
    }

    #[test]
    fn other_keys_and_modifiers_pass() {
        let mut c = showing("Thanks", " for");
        let shift_tab = Key { sym: TAB, mods: Mods { shift: true, ..Default::default() } };
        assert_eq!(c.on_key(shift_tab, Instant::now()), Response::default());
        assert_eq!(c.on_key(key(0x5c0), Instant::now()), Response::default()); // Arabic thal on the ` key
    }

    #[test]
    fn keys_that_edit_hide_the_hint_at_once() {
        let now = Instant::now();
        let ctrl_z = Key { sym: 0x7a, mods: Mods { ctrl: true, ..Default::default() } };
        for edit in [key(0xff08), key(0xff51), key(0xff0d), ctrl_z] {
            let mut c = showing("Thanks", " for the reply");
            assert_eq!(c.on_key(edit, now), Response { consumed: false, actions: vec![Action::Cancel, Action::Hide] });
            // The app has not said anything yet, or never will.
            assert!(!c.on_key(key(TAB), now).consumed);
        }
        let mut c = showing("Thanks", " for the reply");
        let ctrl = Key { sym: 0xffe3, mods: Mods { ctrl: true, ..Default::default() } };
        let save = Key { sym: 0x73, ..ctrl };
        assert_eq!(c.on_key(ctrl, now), Response::default());
        assert_eq!(c.on_key(save, now), Response::default());
        assert_eq!(c.on_key(key(0x20), now), Response::default());
    }

    #[test]
    fn help_only_while_writing() {
        let now = Instant::now();
        let asks = |c: &mut Controller, field: Option<Field>| {
            c.on_field(field, now).iter().any(|a| matches!(a, Action::Request { .. }))
        };
        let mut c = Controller::default();
        assert!(!asks(&mut c, field("A text that was there")), "opened");
        let inside = |selected: &str, after: &str| {
            Some(Field { before: "A text".into(), selected: selected.into(), after: after.into(), secure: false })
        };
        assert!(!asks(&mut c, inside("", " that was there")), "clicked into");
        assert!(!asks(&mut c, inside(" that", " was there")), "selected to copy");
        assert!(!asks(&mut c, field("A text that was there")), "back at the end");
        assert!(!asks(&mut c, field("A text that was there with a pasted sentence")), "pasted");
        assert!(!asks(&mut c, field("A text that was there with")), "erased");
        assert!(asks(&mut c, field("A text that was there with ")), "written");
        assert!(asks(&mut c, field("A text that was there with several")), "an app that is slow");
        let selected = Field { before: "A text ".into(), selected: "that".into(), after: " was".into(), secure: false };
        assert!(asks(&mut c, Some(selected)), "another word for one in this text");
        c.on_field(None, now);
        assert!(!asks(&mut c, inside(" that", " was there")), "another day");
        c.on_field(inside("", "s"), now);
        assert!(!asks(&mut c, field("A texts")), "moved over a letter");
        assert!(asks(&mut c, field("A textss")), "typed the same letter");
        // A link is long, and has no spaces.
        c.on_field(field("see "), now);
        assert!(!asks(&mut c, field("see https://example.org/page")));
    }

    #[test]
    fn going_back_to_a_mistake_offers_its_correction() {
        let now = Instant::now();
        let mut c = Controller::default();
        c.on_field(field("I recieve it "), now);
        assert_eq!(c.on_field(field("I recieve "), now), [], "only reading");
        c.on_field(field("I recieve i"), now);
        c.on_field(field("I recieve it"), now);
        let actions = c.on_field(field("I recieve "), now);
        let Some(Action::Check { id, .. }) = actions.last() else { panic!("{actions:?}") };
        let typo = Aid { kind: Kind::Typo, ..words("recieve ", &["receive "]) };
        assert_eq!(c.on_aid(*id, typo.clone()), [Action::Offer(typo)]);
        assert!(c.on_key(key(TAB), now).consumed);
    }

    #[test]
    fn a_short_paste_with_the_keyboard() {
        let now = Instant::now();
        let mut c = showing("Thanks", " for the reply");
        let paste = Key { sym: 0x76, mods: Mods { ctrl: true, ..Default::default() } };
        c.on_key(paste, now);
        assert_eq!(c.on_field(field("Thanks bro"), now), []);
        assert!(matches!(c.on_field(field("Thanks bro,"), now)[..], [Action::Request { .. }]));
    }

    #[test]
    fn escape_pauses_the_field() {
        let now = Instant::now();
        let mut c = showing("Thanks", " for");
        assert!(c.on_key(key(0xff1b), now).consumed);
        assert_eq!(c.on_field(field("Thanks "), now), []);
        assert!(!c.on_field(field("Thanks a"), now + PAUSE).is_empty());
    }

    #[test]
    fn passwords_and_selections_are_left_alone() {
        let now = Instant::now();
        let mut c = Controller::default();
        assert_eq!(c.on_field(Some(Field { before: "hunter2".into(), secure: true, ..Default::default() }), now), []);
        assert_eq!(
            c.on_field(Some(Field { before: "abc".into(), selected: "two words".into(), ..Default::default() }), now),
            []
        );
        assert_eq!(c.on_field(field(""), now), []);
    }

    fn words(old: &str, new: &[&str]) -> Aid {
        let choice = |w: &&str| Choice { label: w.to_string(), text: w.to_string() };
        Aid::new(Kind::Words, old, new.iter().map(choice).collect()).unwrap()
    }

    #[test]
    fn an_emoji_replaces_its_shortcode() {
        let now = Instant::now();
        let mut c = Controller::default();
        c.on_field(field("Nice :tad"), now);
        c.on_field(field("Nice :tada"), now);
        let aid = emoji("Nice :tada").unwrap();
        assert_eq!(c.on_aid(1, aid.clone()), [Action::Offer(aid)]);
        assert_eq!(c.on_completion(1, " late hint"), []);
        // Digits belong to the shortcode.
        assert!(!c.on_key(key(0x31), now).consumed);
        let r = c.on_key(key(TAB), now);
        assert!(r.actions.contains(&Action::Replace { bytes: 5, text: "🎉".into() }), "{r:?}");
        assert!(matches!(r.actions.last(), Some(Action::Request { field, .. }) if field.before == "Nice 🎉"));
        assert_eq!(c.on_field(field("Nice :tada"), now), []);
        assert_eq!(c.on_field(field("Nice 🎉"), now), []);
    }

    #[test]
    fn the_mouse_picks_too() {
        let now = Instant::now();
        let mut c = showing("so :jo", "y");
        c.on_field(field("so :joy"), now);
        let aid = emoji("so :joy").unwrap();
        c.on_aid(2, aid.clone());
        assert!(matches!(&c.on_point(1)[..], [Action::Offer(aid)] if aid.selected == 1));
        assert_eq!(c.on_point(1), [], "nothing new");
        assert_eq!((c.on_point(99), c.on_pick(99, now)), (vec![], vec![]));
        let actions = c.on_pick(1, now);
        assert!(actions.contains(&Action::Replace { bytes: 4, text: aid.choices[1].text.clone() }), "{actions:?}");
        assert_eq!(c.on_pick(1, now), [], "a second click");
    }

    #[test]
    fn a_number_picks_a_word() {
        let now = Instant::now();
        let mut c = showing("a good day", " out");
        let selected =
            Field { before: "a ".into(), selected: "good".into(), after: " day".into(), ..Default::default() };
        assert!(matches!(&c.on_field(Some(selected), now)[..], [.., Action::Request { id: 2, .. }]));
        c.on_aid(2, words("good", &["nice", "fine"]));
        assert_eq!(c.on_key(key(0x33), now), Response::default());
        assert!(matches!(&c.on_key(key(DOWN), now).actions[..], [Action::Offer(aid)] if aid.selected == 1));
        let r = c.on_key(key(0x31), now);
        assert!(r.consumed && r.actions.contains(&Action::Replace { bytes: 0, text: "nice".into() }), "{r:?}");
    }

    #[test]
    fn an_aid_covers_a_hint_and_goes_when_typing() {
        let now = Instant::now();
        let mut c = showing("I recieve ", "it");
        let typo = Aid { kind: Kind::Typo, ..words("recieve ", &["receive "]) };
        c.on_aid(1, typo.clone());
        let actions = c.on_field(field("I recieve i"), now);
        assert!(actions.contains(&Action::Hide) && matches!(actions.last(), Some(Action::Request { id: 2, .. })));
        assert_eq!(c.on_aid(1, typo.clone()), []);
        assert_eq!(c.on_aid(2, typo), [], "it no longer fits");
        assert_eq!(
            c.on_field(Some(Field { before: "ab".into(), after: "cd".into(), ..Default::default() }), now),
            [Action::Cancel]
        );
    }

    #[test]
    fn leaving_the_field_hides() {
        let mut c = showing("Thanks", " for");
        assert_eq!(c.on_field(None, Instant::now()), [Action::Cancel, Action::Hide]);
    }
}
