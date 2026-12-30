mod browser;
mod bus;
mod clipboard;
mod keyboard;
mod mailbox;
mod mouse;
mod niri;
mod popup;
mod screen;
mod scribe;
mod speller;
mod status;
mod tally;
mod thinker;

use std::{
    io::IsTerminal,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use browser::Page;
use clipboard::Clipboard;
use jiff::ZonedDateTime;
use kammil_core::{
    Action, Bindings, Config, Controller, Field, Place, Prompt, aids,
    config::Writing,
    direction::{self, Direction, Sense},
    first_word,
    journal::Journal,
    mostly_arabic, prompt, uses_history, uses_screen,
};
use kammil_engine::Selection;
use keyboard::Keyboard;
use mailbox::{News, Window, mailbox};
use popup::{Caret, Content, Popup};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use screen::{Look, Screen};
use scribe::Scribe;
use speller::Speller;
use status::Shared;
use tally::Tally;
use thinker::Thinker;
use tracing::{debug, info, warn};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard::KeyState, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_subcompositor, wl_subsurface, wl_surface,
    },
};
use wayland_protocols_misc::{
    zwp_input_method_v2::client::{
        zwp_input_method_keyboard_grab_v2::{self, ZwpInputMethodKeyboardGrabV2},
        zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
        zwp_input_method_v2::{self, ZwpInputMethodV2},
        zwp_input_popup_surface_v2::{self, ZwpInputPopupSurfaceV2},
    },
    zwp_virtual_keyboard_v1::client::{
        zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
    },
};

/// The keyboard is given back once nothing was shown or typed for this long.
/// Giving it back between two quick key presses could lose the second one.
const GRAB_LINGER: Duration = Duration::from_millis(300);

/// `content_purpose` values that are never read: password and pin.
const SECURE_PURPOSES: [u32; 2] = [8, 9];
/// Fields for free text; no help with numbers, addresses, dates or a terminal.
const TEXT_PURPOSES: [u32; 2] = [0, 1];
/// `content_hint` bits for hidden text and sensitive data.
const SECURE_HINTS: u32 = 0x40 | 0x80;

#[derive(Default, Clone)]
struct Pending {
    active: bool,
    /// The focus has just come to this field.
    entered: bool,
    text: Option<(String, usize, usize)>,
    hint: u32,
    purpose: u32,
}

pub struct State {
    input_method: ZwpInputMethodV2,
    popup: Popup,
    mouse: mouse::Mouse,
    sense: Sense,
    keyboard: Keyboard,
    grab: Option<ZwpInputMethodKeyboardGrabV2>,
    release_at: Option<Instant>,
    pending: Pending,
    /// Number of `done` events, which every commit has to name.
    serial: u32,
    controller: Controller,
    thinker: Thinker,
    tally: Tally,
    speller: Speller,
    /// The last request was for a word being typed, or before other text.
    in_word: bool,
    inside: bool,
    config: Config,
    /// The help that the app with the focus gets.
    writing: Writing,
    clipboard: Clipboard,
    window: Window,
    /// The app that the journal is about; it can finish after a switch.
    writing_in: String,
    status: Shared,
    journal: Journal,
    scribe: Scribe,
    examples: Examples,
    surroundings: Surroundings,
    stopped: bool,
}

impl State {
    fn done(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        self.serial += 1;
        self.update(qh)?;
        if self.pending.active {
            // Chromium up to at least 159 sends its next change only after the
            // last one was answered, even if there is nothing to insert.
            self.input_method.commit(self.serial);
        } else {
            self.release_grab();
        }
        Ok(())
    }

    fn allowed(&self) -> bool {
        !self.status.get().paused && self.config.allows(&self.window.app_id)
    }

    /// Looks at the field again after it, the window or the settings changed.
    fn update(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        let allowed = self.allowed();
        self.status.set(|s| s.allowed = allowed);
        let secure = SECURE_PURPOSES.contains(&self.pending.purpose) || self.pending.hint & SECURE_HINTS != 0;
        let text = secure || TEXT_PURPOSES.contains(&self.pending.purpose);
        let field = (self.pending.active && allowed && text).then(|| {
            let (text, cursor, anchor) = self.pending.text.clone().unwrap_or_default();
            let (from, to) = (cursor.min(anchor), cursor.max(anchor));
            Field {
                before: text.get(..from).unwrap_or_default().to_owned(),
                after: text.get(to..).unwrap_or_default().to_owned(),
                selected: text.get(from..to).unwrap_or_default().to_owned(),
                secure,
            }
        });
        debug!(
            active = self.pending.active,
            before = field.as_ref().map(|f| f.before.len()),
            after = field.as_ref().map(|f| f.after.len()),
            secure = field.as_ref().map(|f| f.secure),
            purpose = self.pending.purpose,
            hint = self.pending.hint,
            "field"
        );
        match &field {
            Some(field) if !field.secure => {
                let Caret { x, y, height, .. } = self.popup.caret;
                self.sense.on_field(&field.before, line_end(&field.after), (x, y), height);
                self.popup.rtl = self.sense.direction(&field.before) == Direction::Rtl;
            }
            _ => self.sense.reset(),
        }
        let entered = std::mem::take(&mut self.pending.entered);
        let open = field.as_ref().filter(|field| !field.secure);
        self.surroundings.on_field(open.map(|field| field.before.as_str()), entered, &self.window);
        let kept = field.as_ref().filter(|_| self.config.collects(&self.window.app_id));
        if let Some(text) = self.journal.on_field(kept) {
            self.scribe.add(self.writing_in.clone(), text);
        }
        self.writing_in.clone_from(&self.window.app_id);
        let actions = self.controller.on_field(field, Instant::now());
        self.perform(actions, qh)
    }

    /// Follows the settings for the app that has the focus.
    fn adapt(&mut self) {
        self.writing = self.config.writing(&self.window.app_id);
        self.controller.replacements =
            if self.writing.replacements { self.config.replacements.clone() } else { Default::default() };
    }

    /// Saves settings that were changed here and not in the settings app.
    fn save(&self) {
        if let Err(error) = self.config.save(&Config::path()) {
            warn!("settings not saved: {error}");
        }
    }

    /// Reads the history in advance if it will be needed.
    fn open_history(&self) {
        if self.config.collect || self.config.context.history {
            self.scribe.open();
        }
    }

    fn news(&mut self, news: News, qh: &QueueHandle<Self>) -> Result<()> {
        match news {
            News::Answer { id, mut text, asked } => {
                if self.config.writing.only_word {
                    if !self.in_word || text.starts_with(char::is_whitespace) {
                        return Ok(());
                    }
                    text = first_word(&text).0.to_owned();
                }
                let actions = self.controller.on_completion(id, &text);
                if !actions.is_empty() {
                    debug!(ms = asked.elapsed().as_millis() as u64, "hint shown");
                }
                return self.perform(actions, qh);
            }
            News::Aid { id, aid } => {
                let actions = self.controller.on_aid(id, aid);
                return self.perform(actions, qh);
            }
            News::Screen { id, text } => {
                self.surroundings.on_look(id, text);
                return Ok(());
            }
            News::Page(page) => {
                self.surroundings.page = page;
                return Ok(());
            }
            News::Window(window) => {
                self.status.set(|s| s.app_id.clone_from(&window.app_id));
                self.popup.window = window.width;
                self.window = window;
            }
            News::Reload => match Config::load(&Config::path()) {
                Ok(config) => {
                    self.controller.bindings = bindings(&config);
                    self.speller.learn(&config.dictionary);
                    if config.ai != self.config.ai {
                        self.thinker.switch(config.ai.clone());
                    }
                    self.config = config;
                    self.surroundings.switch(&self.config);
                    self.open_history();
                    info!("settings read again");
                }
                Err(error) => warn!("keeping the old settings: {error}"),
            },
            News::Pause(paused) => {
                info!(paused);
                self.status.set(|s| s.paused = paused);
            }
            News::Allow { app_id, allow } => {
                self.config.edit_app(&app_id, |app| app.enabled = Some(allow));
                self.save();
            }
            News::ReloadKeys => self.thinker.switch(self.config.ai.clone()),
            News::ForgetHistory => {
                self.journal = Journal::default();
                self.examples = Examples::default();
                self.scribe.forget();
            }
        }
        self.adapt();
        self.update(qh)
    }

    fn prompt(&mut self, field: Field) -> Prompt {
        let Window { app_id, title, .. } = &self.window;
        let examples =
            if uses_history(&self.config) { self.examples.get(&self.scribe, app_id, &field.before) } else { &[] };
        prompt(&self.config, Place { app_id, title, screen: self.surroundings.text(title) }, examples, field)
    }

    fn perform(&mut self, actions: Vec<Action>, qh: &QueueHandle<Self>) -> Result<()> {
        for action in actions {
            match action {
                Action::Show(text) => {
                    let base = if self.popup.rtl { Direction::Rtl } else { Direction::Ltr };
                    let inline = !self.inside && direction::fits_inline(self.controller.before(), &text, base);
                    self.popup.show(if inline { Content::Inline(text) } else { Content::Below(text) }, qh)?;
                    self.take_grab(qh);
                }
                Action::Offer(aid) => {
                    self.popup.show(Content::Aid(aid), qh)?;
                    self.take_grab(qh);
                }
                Action::Replace { bytes, after, text, tail } => {
                    if bytes + after > 0 {
                        self.input_method.delete_surrounding_text(bytes as u32, after as u32);
                    }
                    self.input_method.commit_string(text + &tail);
                    self.input_method.commit(self.serial);
                    // An input method cannot place the caret, but arrow keys can.
                    let rtl = mostly_arabic(&tail).unwrap_or(self.popup.rtl);
                    self.keyboard.tap(if rtl { keyboard::RIGHT } else { keyboard::LEFT }, keyboard::caret_stops(&tail));
                }
                Action::Learn(word) => {
                    self.config.dictionary.insert(word);
                    self.speller.learn(&self.config.dictionary);
                    self.save();
                }
                Action::Hide => {
                    self.popup.clear(qh)?;
                    self.release_at = Some(Instant::now() + GRAB_LINGER);
                }
                Action::Commit { text, first } => {
                    if self.config.statistics {
                        self.tally.add(&text, first);
                    }
                    self.input_method.commit_string(text);
                    self.input_method.commit(self.serial);
                }
                Action::Request { id, field } => self.request(id, field, qh)?,
                Action::Check { id, before } => {
                    if self.writing.typos {
                        self.speller.check(id, &before);
                    }
                }
                Action::Cancel => self.thinker.cancel(),
            }
        }
        Ok(())
    }

    /// Finds out who can help with this text.
    fn request(&mut self, id: u64, field: Field, qh: &QueueHandle<Self>) -> Result<()> {
        let writing = &self.writing;
        if !field.selected.is_empty() {
            if writing.synonyms {
                let Field { before, selected, after, .. } = field;
                self.thinker.synonyms(id, Selection { before, word: selected, after });
            }
            return Ok(());
        }
        let mut aid = None;
        if let Some((typed, phrase)) = aids::phrase(&self.controller.replacements, &field.before) {
            if aids::asks_clipboard(&phrase) {
                return self.clipboard.offer(id, typed, phrase);
            }
            aid = aids::filled(typed, &phrase, &ZonedDateTime::now(), "");
        }
        if let Some(aid) = aid.or_else(|| writing.emoji.then(|| aids::emoji(&field.before)).flatten()) {
            let actions = self.controller.on_aid(id, aid);
            return self.perform(actions, qh);
        }
        if writing.typos {
            self.speller.check(id, &field.before);
        }
        self.in_word = field.before.ends_with(|c: char| c.is_alphanumeric());
        self.inside = !line_end(&field.after);
        if (self.inside && !writing.inside) || (writing.only_word && !self.in_word) {
            return Ok(());
        }
        let prompt = self.prompt(field);
        self.thinker.ask(id, prompt);
        Ok(())
    }

    fn take_grab(&mut self, qh: &QueueHandle<Self>) {
        self.release_at = None;
        if self.grab.is_none() {
            debug!("keyboard taken");
            self.grab = Some(self.input_method.grab_keyboard(qh, ()));
        }
    }

    fn release_grab(&mut self) {
        self.release_at = None;
        self.keyboard.swallowed.clear();
        if let Some(grab) = self.grab.take() {
            debug!("keyboard given back");
            grab.release();
        }
    }

    fn key(&mut self, time: u32, code: u32, pressed: bool, qh: &QueueHandle<Self>) -> Result<()> {
        self.keyboard.time = time;
        if self.release_at.is_some() {
            self.release_at = Some(Instant::now() + GRAB_LINGER);
        }
        if !pressed {
            if !self.keyboard.swallowed.remove(&code) {
                self.keyboard.forward(time, code, false);
            }
            return Ok(());
        }
        if let Some(key) = self.keyboard.decode(code) {
            let response = self.controller.on_key(key, Instant::now());
            self.perform(response.actions, qh)?;
            if response.consumed {
                self.keyboard.swallowed.insert(code);
                return Ok(());
            }
        }
        self.keyboard.forward(time, code, true);
        Ok(())
    }

    /// Releases an idle grab and says how long until this has to run again.
    fn tick(&mut self) -> Option<Duration> {
        let at = self.release_at?;
        let at = self.controller.undo_until().map_or(at, |until| until.max(at));
        let left = at.saturating_duration_since(Instant::now());
        if left.is_zero() && self.keyboard.swallowed.is_empty() {
            self.release_grab();
            return None;
        }
        Some(left.max(Duration::from_millis(20)))
    }
}

/// Nothing follows the caret on its line.
fn line_end(after: &str) -> bool {
    after.lines().next().unwrap_or_default().trim().is_empty()
}

/// The text around the field, which is read when the focus comes to it and when
/// something new is begun there: by then an answer may have come.
struct Surroundings {
    reader: Screen,
    on: bool,
    text: String,
    /// From the browser extension, which tells when it changes.
    page: Page,
    /// Of the last look.
    id: u64,
    looked: Option<(i32, Instant)>,
}

impl Surroundings {
    const FRESH: Duration = Duration::from_secs(2);

    fn start(news: mailbox::Sender, config: &Config) -> Result<Self> {
        let reader = Screen::start(news)?;
        let mut new = Self { reader, on: false, text: String::new(), page: Page::default(), id: 0, looked: None };
        new.switch(config);
        Ok(new)
    }

    fn switch(&mut self, config: &Config) {
        self.on = uses_screen(config);
        self.reader.switch(self.on);
        if !self.on {
            self.page = Page::default();
        }
        self.forget();
    }

    fn forget(&mut self) {
        self.text.clear();
        self.id += 1;
        self.looked = None;
    }

    /// `before` is the text before the caret of a field that gets hints.
    fn on_field(&mut self, before: Option<&str>, entered: bool, window: &Window) {
        let (Some(before), Some(pid), true) = (before, window.pid, self.on) else {
            return self.forget();
        };
        let begun = before.chars().nth(1).is_none();
        let elsewhere = entered || self.looked.is_none_or(|(of, _)| of != pid);
        if elsewhere {
            self.forget();
        } else if !begun || self.looked.is_some_and(|(_, at)| at.elapsed() < Self::FRESH) {
            return;
        }
        self.id += 1;
        self.looked = Some((pid, Instant::now()));
        self.reader.look(Look { id: self.id, pid, title: window.title.clone() });
    }

    /// A browser adds its name to the title of the page.
    fn text(&self, window: &str) -> &str {
        // The rest can be a counter, as in "(2) Inbox".
        let letters = |title: &str| title.chars().filter(|c| c.is_alphabetic()).collect::<String>();
        let title = letters(&self.page.title);
        let here = !title.is_empty() && letters(window).contains(&title);
        if self.text.is_empty() && here { &self.page.text } else { &self.text }
    }

    fn on_look(&mut self, id: u64, text: String) {
        if id == self.id {
            self.text = text;
        }
    }
}

/// Similar earlier writing. It stays the same while a text grows, as the model
/// has to read everything after a change again.
#[derive(Default)]
struct Examples {
    app_id: String,
    before: String,
    texts: Vec<String>,
}

impl Examples {
    /// Characters after which another look may find something better.
    const FRESH: usize = 60;

    fn get(&mut self, scribe: &Scribe, app_id: &str, before: &str) -> &[String] {
        let grown = before.strip_prefix(self.before.as_str()).map(str::len);
        let switched = mostly_arabic(&self.before) != mostly_arabic(before);
        if self.app_id != app_id || self.before.is_empty() || switched || grown.is_none_or(|n| n > Self::FRESH) {
            self.texts = scribe.similar(app_id, before);
            self.app_id = app_id.to_owned();
            self.before = before.to_owned();
        }
        &self.texts
    }
}

/// Key names are those of XKB, with "Shift+" and the like in front.
fn bindings(config: &Config) -> Bindings {
    let default = Bindings::default();
    let parse = |name: &str, default| {
        keyboard::parse(name).unwrap_or_else(|| {
            warn!("unknown key {name:?} in the settings");
            default
        })
    };
    Bindings {
        accept_word: parse(&config.keys.accept_word, default.accept_word),
        accept_all: parse(&config.keys.accept_all, default.accept_all),
        dismiss: parse(&config.keys.dismiss, default.dismiss),
    }
}

fn main() -> Result<()> {
    if std::env::args().nth(1).is_some_and(|arg| arg == "--version") {
        println!("kammil-daemon {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("KAMMIL_LOG").unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();

    let config = Config::load(&Config::path()).map_err(anyhow::Error::msg)?;
    let (sender, mailbox) = mailbox()?;
    let status = Shared::default();

    let connection = Connection::connect_to_env().context("connecting to the Wayland compositor")?;
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let qh = queue.handle();
    let missing = "the compositor does not offer input methods to this program";
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ())?;
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let subcompositor: wl_subcompositor::WlSubcompositor = globals.bind(&qh, 1..=1, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let methods: ZwpInputMethodManagerV2 = globals.bind(&qh, 1..=1, ()).context(missing)?;
    let keyboards: ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ()).context(missing)?;

    let input_method = methods.get_input_method(&seat, &qh, ());
    let clipboard = Clipboard::new(globals.bind(&qh, 1..=1, ()).ok(), &seat, sender.clone(), &qh);
    let mut state = State {
        popup: Popup::new(&compositor, &subcompositor, &shm, &input_method, &qh)?,
        mouse: mouse::Mouse::new(globals.bind(&qh, 1..=1, ()).ok()),
        sense: Sense::default(),
        keyboard: Keyboard::new(keyboards.create_virtual_keyboard(&seat, &qh, ())),
        input_method,
        grab: None,
        release_at: None,
        pending: Pending::default(),
        serial: 0,
        controller: Controller::new(bindings(&config)),
        writing: Writing::default(),
        clipboard,
        thinker: Thinker::start(config.ai.clone(), sender.clone(), status.clone())?,
        tally: Tally::start()?,
        speller: Speller::start(sender.clone())?,
        surroundings: Surroundings::start(sender.clone(), &config)?,
        in_word: false,
        inside: false,
        config,
        window: Window::default(),
        writing_in: String::new(),
        journal: Journal::default(),
        scribe: Scribe::start(status.clone())?,
        examples: Examples::default(),
        status: status.clone(),
        stopped: false,
    };
    state.adapt();
    state.speller.learn(&state.config.dictionary);
    queue.roundtrip(&mut state)?;
    niri::watch(sender.clone())?;
    bus::start(sender, status)?;
    state.open_history();
    info!("ready");

    while !state.stopped {
        queue.dispatch_pending(&mut state)?;
        let timeout = state.tick();
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else { continue };
        let timeout = timeout.map(|t| Timespec { tv_sec: t.as_secs() as _, tv_nsec: t.subsec_nanos() as _ });
        let (wayland, answered) = {
            let mut fds = [
                PollFd::from_borrowed_fd(guard.connection_fd(), PollFlags::IN),
                PollFd::from_borrowed_fd(mailbox.fd(), PollFlags::IN),
            ];
            match poll(&mut fds, timeout.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if wayland {
            // What the user typed counts before what the AI thought about it.
            guard.read()?;
            queue.dispatch_pending(&mut state)?;
        } else {
            drop(guard);
        }
        if answered {
            for news in mailbox.take() {
                state.news(news, &qh)?;
            }
        }
    }
    bail!("another input method (such as fcitx5 or IBus) is already running")
}

impl Dispatch<ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        match event {
            Event::Activate => state.pending = Pending { active: true, entered: true, ..Default::default() },
            Event::Deactivate => state.pending.active = false,
            Event::SurroundingText { text, cursor, anchor } => {
                state.pending.text = Some((text, cursor as usize, anchor as usize));
            }
            Event::ContentType { hint, purpose } => {
                state.pending.hint = u32::from(hint);
                state.pending.purpose = u32::from(purpose);
            }
            Event::Done => {
                if let Err(error) = state.done(qh) {
                    warn!("{error:#}");
                }
            }
            Event::Unavailable => state.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputPopupSurfaceV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputPopupSurfaceV2,
        event: zwp_input_popup_surface_v2::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let zwp_input_popup_surface_v2::Event::TextInputRectangle { x, y, width, height } = event {
            let caret = Caret { x, y, width, height };
            debug!(?caret);
            if let Err(error) = state.popup.set_caret(caret, qh) {
                warn!("{error:#}");
            }
        }
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use zwp_input_method_keyboard_grab_v2::Event;
        let result = match event {
            Event::Keymap { fd, size, .. } => state.keyboard.keymap(fd, size),
            Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                state.keyboard.modifiers(mods_depressed, mods_latched, mods_locked, group);
                Ok(())
            }
            Event::Key { time, key, state: key_state, .. } => {
                state.key(time, key, key_state == WEnum::Value(KeyState::Pressed), qh)
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            warn!("{error:#}");
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(
        state: &mut Self,
        surface: &wl_surface::WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event
            && state.popup.is_surface(surface)
        {
            state.popup.scale = factor.max(1);
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(
        _: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            buffer.destroy();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: wl_compositor::WlCompositor);
delegate_noop!(State: wl_subcompositor::WlSubcompositor);
delegate_noop!(State: wl_subsurface::WlSubsurface);
delegate_noop!(State: wl_region::WlRegion);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ZwpInputMethodManagerV2);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);
