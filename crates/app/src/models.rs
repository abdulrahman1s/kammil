//! The page with models for this computer, and their downloads.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use adw::prelude::*;
use gtk::{gio, glib};
use kammil_core::config::Service;
use kammil_engine::{
    download::Progress,
    hardware::{self, Card, Fit, Hardware},
    models::{Family, MODELS, Model, chats},
};
use tokio::sync::{mpsc, oneshot};

use crate::{daemon, store::Store, ui};

/// What to call the chosen model.
pub fn name(path: &Path) -> String {
    match (MODELS.iter().find(|m| m.path() == path), path.file_name()) {
        (Some(model), _) => model.name.to_owned(),
        (None, Some(file)) => file.to_string_lossy().into_owned(),
        (None, None) => "None chosen yet".to_owned(),
    }
}

/// The name of the chosen model, with a warning if it is a chat model.
pub fn about(path: &Path) -> String {
    let own = MODELS.iter().all(|m| m.path() != path);
    let name = name(path);
    if own && chats(path) {
        format!(
            "{name}\nA chat model: it tends to talk about your text instead of continuing it. Better choose a text-continuation model from the list."
        )
    } else {
        name
    }
}

/// The page's rows, told when another model is chosen.
type Rows = Rc<RefCell<Vec<Rc<dyn Fn()>>>>;

fn choose(store: &Store, rows: &Rows, path: PathBuf) {
    store.edit(|c| {
        c.ai.service = Service::Local;
        c.ai.model = path;
    });
    rows.borrow().iter().for_each(|refresh| refresh());
}

pub fn page(store: &Store) -> gtk::Widget {
    let rows = Rows::default();
    let best = adw::PreferencesGroup::new();
    let more = ui::group(
        "More models",
        "All of these are text-continuation models: they go on with what you write. Chat models, which answer it instead, are not listed. Quality is how often the first guess was right in our tests.",
    );
    let own = ui::group("Your own", "");
    own.add(&own_file(store, &rows));
    let page = ui::page(&[&best, &more, &own]);
    page.connect_map({
        let rows = rows.clone();
        move |_| rows.borrow().iter().for_each(|refresh| refresh())
    });

    let store = store.clone();
    glib::spawn_future_local(async move {
        let hardware = find(&store).await;
        let recommended = hardware.recommended();
        best.add(&hero(&store, &rows, recommended, &hardware));
        // Those that do not fit come last.
        let (fit, too_big): (Vec<_>, Vec<_>) =
            MODELS.iter().filter(|m| m.name != recommended.name).partition(|m| hardware.fit(m) != Fit::TooBig);
        for model in fit.into_iter().chain(too_big) {
            more.add(&line(&store, &rows, model, &hardware));
        }
    });
    page
}

async fn find(store: &Store) -> Hardware {
    let cards = match daemon::cards().await {
        Some(cards) => cards.into_iter().map(|(name, memory)| Card { name, memory }).collect(),
        None => {
            let program = store.get().ai.llama_server.clone();
            gio::spawn_blocking(move || hardware::cards(&program).unwrap_or_default()).await.unwrap_or_default()
        }
    };
    Hardware::new(cards)
}

fn whole(bytes: u64) -> String {
    format!("{} GB", (bytes as f64 / f64::from(1 << 30)).round())
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// How fast the last few seconds were.
#[derive(Default)]
struct Meter(VecDeque<(Instant, u64)>);

impl Meter {
    const WINDOW: Duration = Duration::from_secs(6);

    fn add(&mut self, now: Instant, bytes: u64) {
        self.0.push_back((now, bytes));
        while self.0.len() > 2 && now - self.0[0].0 > Self::WINDOW {
            self.0.pop_front();
        }
    }

    /// Bytes per second, once that can be told.
    fn speed(&self) -> Option<f64> {
        let ((start, from), (end, to)) = (self.0.front()?, self.0.back()?);
        let seconds = (*end - *start).as_secs_f64();
        (seconds >= 0.8).then(|| (to - from) as f64 / seconds)
    }
}

/// `4.3 MB/s · 12 min left`
fn pace(speed: f64, left: u64) -> String {
    let speed_text = match speed {
        s if s >= 1e6 => format!("{:.1} MB/s", s / 1e6),
        s => format!("{:.0} kB/s", s / 1e3),
    };
    if speed < 1e3 {
        return speed_text;
    }
    let seconds = left as f64 / speed;
    let time = match (seconds / 60.0).ceil() as u64 {
        _ if seconds < 60.0 => "less than a minute".to_owned(),
        minutes @ ..60 => format!("{minutes} min"),
        minutes => format!("{} h {} min", minutes / 60, minutes % 60),
    };
    format!("{speed_text} · {time} left")
}

fn share(bytes: u64, model: &Model) -> String {
    let percent = bytes * 100 / model.size;
    format!("{} of {} · {percent} %", gigabytes(bytes), gigabytes(model.size))
}

fn text(label: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder().label(label).xalign(0.0).css_classes(classes.to_vec()).build()
}

fn vertical(spacing: i32) -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(spacing).build()
}

/// The logo of the model's family.
fn badge(model: &Model, large: bool) -> gtk::Image {
    let logo: &'static [u8] = match model.family {
        Family::Gemma => include_bytes!("../icons/gemma.png"),
        Family::Qwen => include_bytes!("../icons/qwen.png"),
    };
    let logo = gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(logo)).expect("a good picture");
    gtk::Image::builder()
        .paintable(&logo)
        .pixel_size(if large { 46 } else { 30 })
        .css_classes(if large { ["badge", "large"].as_slice() } else { &["badge"] }.to_vec())
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// Five small bars, of which `level` are lit.
fn meter(name: &str, level: u8) -> gtk::Box {
    let meter = gtk::Box::builder().spacing(3).tooltip_text(format!("{name}: {level} of 5")).build();
    let label = text(name, &["caption", "dim-label"]);
    label.set_width_chars(7);
    meter.append(&label);
    for step in 1..=5 {
        let class = if step <= level { "lit" } else { "unlit" };
        let bar = gtk::Box::builder().css_classes(["step", class]).valign(gtk::Align::Center).build();
        meter.append(&bar);
    }
    meter
}

/// A large number and what it says.
fn figure(value: &str, caption: &str) -> gtk::Box {
    let figure = vertical(0);
    figure.append(&text(value, &["figure", "numeric"]));
    let caption = text(caption, &["caption", "dim-label"]);
    caption.set_wrap(true);
    figure.append(&caption);
    figure
}

/// The model that suits this computer best.
fn hero(store: &Store, rows: &Rows, model: &'static Model, hardware: &Hardware) -> gtk::Widget {
    let why = match &hardware.card {
        Some(card) => format!("Best for your {}", card.name),
        None => "Best for a computer without a graphics card".to_owned(),
    };
    let top = gtk::Box::builder().spacing(8).css_classes(["why"]).build();
    top.append(&gtk::Image::from_icon_name("starred-symbolic"));
    let why = text(&why, &["caption-heading"]);
    why.set_wrap(true);
    top.append(&why);

    let names = vertical(2);
    names.set_hexpand(true);
    names.set_valign(gtk::Align::Center);
    names.append(&text(model.name, &["title-2"]));
    names.append(&text(
        &format!("{} · {} · Text-continuation", model.family.maker(), gigabytes(model.size)),
        &["dim-label"],
    ));
    let Controls { used, remove, main, below } = controls(store, rows, model, true);
    main.add_css_class("pill");
    let head = gtk::Box::builder().spacing(14).build();
    head.append(&badge(model, true));
    head.append(&names);
    head.append(&used);
    head.append(&remove);
    head.append(&main);

    let about = text(model.about, &[]);
    about.set_wrap(true);
    let (of, total) = match &hardware.card {
        Some(card) => ("graphics memory", card.memory),
        None => ("memory", hardware.memory),
    };
    let figures = gtk::Box::builder().spacing(12).homogeneous(true).build();
    figures.append(&figure(&format!("{} %", model.english), "of English words guessed"));
    figures.append(&figure(&format!("{} %", model.arabic), "of Arabic words guessed"));
    figures.append(&figure(&gigabytes(model.memory()), &format!("of your {} {of}", whole(total))));

    let card = vertical(16);
    card.set_css_classes(&["card", "hero"]);
    card.append(&top);
    card.append(&head);
    card.append(&about);
    card.append(&figures);
    card.append(&below);
    card.upcast()
}

/// One of the other models, in a line.
fn line(store: &Store, rows: &Rows, model: &'static Model, hardware: &Hardware) -> adw::PreferencesRow {
    let size = gigabytes(model.size);
    let (about, class) = match hardware.fit(model) {
        Fit::Good => (format!("{size} · {}", model.short), "dim-label"),
        Fit::Tight => (format!("{size} · Leaves little graphics memory for games"), "warning"),
        Fit::Slow => (format!("{size} · Slow without a graphics card"), "warning"),
        Fit::TooBig => (format!("{size} · Needs {} of memory", gigabytes(model.memory())), "error"),
    };
    let words = vertical(2);
    words.set_hexpand(true);
    words.set_valign(gtk::Align::Center);
    words.append(&text(model.name, &["heading"]));
    let about = text(&about, &["caption", class]);
    about.set_wrap(true);
    words.append(&about);
    let meters = vertical(4);
    meters.set_valign(gtk::Align::Center);
    meters.append(&meter("Quality", model.quality()));
    meters.append(&meter("Speed", model.speed));

    let Controls { used, remove, main, below } = controls(store, rows, model, false);
    // One width, so that the meters of all rows stand below each other.
    let end = gtk::Box::builder().spacing(4).halign(gtk::Align::End).width_request(84).build();
    let space = gtk::Box::builder().hexpand(true).build();
    end.append(&space);
    end.append(&used);
    end.append(&remove);
    end.append(&main);
    end.set_hexpand(false); // the space inside would ask for it

    let top = gtk::Box::builder().spacing(14).build();
    top.append(&badge(model, false));
    top.append(&words);
    top.append(&meters);
    top.append(&end);
    let all = vertical(0);
    all.add_css_class("model");
    all.append(&top);
    all.append(&below);
    below.set_margin_top(12);
    adw::PreferencesRow::builder().title(model.name).activatable(false).child(&all).build()
}

enum News {
    Progress(Progress),
    Done(Result<PathBuf, String>),
}

#[derive(Default)]
struct Download {
    /// Dropping it pauses the download.
    running: RefCell<Option<oneshot::Sender<()>>>,
    /// Why the last try ended.
    problem: RefCell<String>,
    /// Tells news of an earlier try apart.
    round: Cell<u32>,
}

/// What a card or row shows for using and downloading its model.
struct Controls {
    used: gtk::Widget,
    remove: gtk::Button,
    main: gtk::Button,
    /// The progress of a download.
    below: gtk::Box,
}

/// With `large`, the button says in words what it does.
fn controls(store: &Store, rows: &Rows, model: &'static Model, large: bool) -> Controls {
    let used = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).css_classes(["success"]).build();
    used.append(&gtk::Image::from_icon_name("object-select-symbolic"));
    used.append(&text("In use", &["caption-heading"]));
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    let main = gtk::Button::builder().valign(gtk::Align::Center).build();

    let bar = gtk::ProgressBar::new();
    let amount = text("", &["caption", "numeric"]);
    amount.set_hexpand(true);
    amount.set_wrap(true);
    let speed = text("", &["caption", "numeric", "dim-label"]);
    let status = gtk::Box::builder().spacing(12).build();
    status.append(&amount);
    status.append(&speed);
    let below = vertical(6);
    below.append(&bar);
    below.append(&status);

    let state = Rc::new(Download::default());
    let refresh: Rc<dyn Fn()> = {
        let (store, state, used, main, remove, below, bar, amount, speed) = (
            store.clone(),
            state.clone(),
            used.clone(),
            main.clone(),
            remove.clone(),
            below.clone(),
            bar.clone(),
            amount.clone(),
            speed.clone(),
        );
        Rc::new(move || {
            let busy = state.running.borrow().is_some();
            let (here, so_far, problem) = (model.is_here(), model.so_far(), state.problem.borrow());
            let config = store.get();
            let in_use = here && config.ai.service == Service::Local && config.ai.model == model.path();
            used.set_visible(in_use);
            main.set_visible(!in_use);
            let (label, icon) = match () {
                _ if busy => ("Pause", "media-playback-pause-symbolic"),
                _ if here => ("Use", ""),
                _ if !problem.is_empty() => ("Retry", "view-refresh-symbolic"),
                _ if so_far > 0 => ("Resume", "media-playback-start-symbolic"),
                _ => ("Download", "folder-download-symbolic"),
            };
            if large || icon.is_empty() {
                main.set_label(label);
                main.remove_css_class("circular");
            } else {
                main.set_icon_name(icon);
                main.set_tooltip_text(Some(label));
                main.add_css_class("circular");
            }
            match large && !busy {
                true => main.add_css_class("suggested-action"),
                false => main.remove_css_class("suggested-action"),
            }
            remove.set_visible(!busy && !in_use && (here || so_far > 0));
            remove.set_tooltip_text(Some(if here { "Delete the file" } else { "Discard what was downloaded" }));
            below.set_visible(busy || (!here && (so_far > 0 || !problem.is_empty())));
            bar.set_visible(busy || so_far > 0);
            if !busy {
                bar.set_fraction(so_far as f64 / model.size as f64);
                speed.set_label("");
                match problem.as_str() {
                    "" => amount.set_label(&format!("Paused · {}", share(so_far, model))),
                    problem => amount.set_label(&format!("Stopped: {problem}")),
                }
                amount.set_css_classes(if problem.is_empty() {
                    &["caption", "numeric"]
                } else {
                    &["caption", "error"]
                });
            }
        })
    };
    refresh();
    rows.borrow_mut().push(refresh.clone());

    remove.connect_clicked({
        let (store, state, refresh) = (store.clone(), state.clone(), refresh.clone());
        move |button| {
            let (store, state, refresh) = (store.clone(), state.clone(), refresh.clone());
            let bytes = if model.is_here() { model.size } else { model.so_far() };
            ui::confirm(
                button,
                &format!("Delete {}?", model.name),
                &format!("This frees {}. You can download it again.", gigabytes(bytes)),
                "Delete",
                move || {
                    if let Err(error) = model.delete() {
                        store.tell(&format!("Not deleted: {error}"));
                    }
                    state.problem.take();
                    refresh();
                },
            );
        }
    });

    let controls = Controls { used: used.upcast(), remove, main: main.clone(), below };
    let (store, rows) = (store.clone(), rows.clone());
    main.connect_clicked(move |_| {
        if state.running.take().is_some() {
            store.downloads.update(|n| n - 1);
            return refresh();
        }
        if model.is_here() {
            return choose(&store, &rows, model.path());
        }
        let (stop, stopped) = oneshot::channel();
        *state.running.borrow_mut() = Some(stop);
        state.problem.take();
        state.round.update(|n| n + 1);
        store.downloads.update(|n| n + 1);
        refresh();
        amount.set_css_classes(&["caption", "numeric"]);
        amount.set_label("Connecting…");

        let (news, mut updates) = mpsc::unbounded_channel();
        gio::spawn_blocking(move || download(model, stopped, news));
        let round = state.round.get();
        let (state, store, rows, refresh) = (state.clone(), store.clone(), rows.clone(), refresh.clone());
        let (bar, amount, speed) = (bar.clone(), amount.clone(), speed.clone());
        glib::spawn_future_local(async move {
            let mut meter = Meter::default();
            while let Some(update) = updates.recv().await {
                if state.running.borrow().is_none() || state.round.get() != round {
                    return; // paused
                }
                match update {
                    News::Progress(Progress::Checking) if model.so_far() > 0 => {
                        amount.set_label("Checking what is here already…");
                    }
                    News::Progress(Progress::Checking) => {}
                    News::Progress(Progress::Reconnecting) => {
                        meter = Meter::default();
                        speed.set_label("Connection lost, trying again…");
                    }
                    News::Progress(Progress::Bytes(bytes)) => {
                        meter.add(Instant::now(), bytes);
                        bar.set_fraction(bytes as f64 / model.size as f64);
                        amount.set_label(&share(bytes, model));
                        if let Some(now) = meter.speed() {
                            speed.set_label(&pace(now, model.size - bytes));
                        }
                    }
                    News::Done(result) => {
                        state.running.take();
                        store.downloads.update(|n| n - 1);
                        match result {
                            Ok(path) => {
                                store.tell(&format!("{} is ready and in use", model.name));
                                choose(&store, &rows, path);
                            }
                            Err(error) => {
                                *state.problem.borrow_mut() = error;
                                refresh();
                            }
                        }
                    }
                }
            }
        });
    });
    controls
}

/// Runs on a thread of its own until done, or until `stopped` hears that its
/// other end is gone.
fn download(model: &Model, stopped: oneshot::Receiver<()>, news: mpsc::UnboundedSender<News>) {
    let last = Cell::new(None::<Instant>);
    let progress = |step| {
        let often = matches!(step, Progress::Bytes(_));
        if !often || last.get().is_none_or(|last| last.elapsed() > Duration::from_millis(200)) {
            last.set(often.then(Instant::now));
            let _ = news.send(News::Progress(step));
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => return drop(news.send(News::Done(Err(error.to_string())))),
    };
    runtime.block_on(async {
        tokio::select! {
            result = model.download(progress) => {
                let _ = news.send(News::Done(result.map_err(|e| explain(&e))));
            }
            _ = stopped => {}
        }
    });
}

/// The last cause says what happened; those before only repeat the address.
fn explain(error: &anyhow::Error) -> String {
    let cause = error.root_cause().to_string();
    if cause.contains("dns") || cause.contains("lookup") { "no internet connection".to_owned() } else { cause }
}

fn own_file(store: &Store, rows: &Rows) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title("Use another model").subtitle_lines(4).build();
    let button = ui::button("Choose a File…", None);
    row.add_suffix(&button);
    let refresh = {
        let (store, row) = (store.clone(), row.clone());
        move || {
            let path = store.get().ai.model.clone();
            let own = !path.as_os_str().is_empty() && MODELS.iter().all(|m| m.path() != path);
            row.set_subtitle(&if own {
                glib::markup_escape_text(&about(&path))
            } else {
                "A GGUF file with a text-continuation (base) model, not a chat model.".into()
            });
        }
    };
    refresh();
    rows.borrow_mut().push(Rc::new(refresh));
    let (store, rows) = (store.clone(), rows.clone());
    button.connect_clicked(move |button| {
        let filter = gtk::FileFilter::new();
        filter.add_suffix("gguf");
        filter.set_name(Some("GGUF models"));
        let dialog = gtk::FileDialog::builder().title("Choose a model").default_filter(&filter).build();
        let window = button.root().and_downcast::<gtk::Window>();
        let (store, rows) = (store.clone(), rows.clone());
        dialog.open(window.clone().as_ref(), gio::Cancellable::NONE, move |file| {
            let Some(path) = file.ok().and_then(|file| file.path()) else { return };
            if !chats(&path) {
                return choose(&store, &rows, path);
            }
            let ask = adw::AlertDialog::new(
                Some("This is a chat model"),
                Some("It is made to answer, so it tends to talk about your text instead of continuing it. The models in the list are text-continuation models."),
            );
            ask.add_responses(&[("cancel", "Cancel"), ("use", "Use Anyway")]);
            ask.set_close_response("cancel");
            ask.set_default_response(Some("cancel"));
            ask.connect_response(Some("use"), move |_, _| choose(&store, &rows, path.clone()));
            // Keys only reach it once the window of files is gone.
            let window = window.clone();
            glib::timeout_add_local_once(Duration::from_millis(200), move || ask.present(window.as_ref()));
        });
    });
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_that_of_the_last_seconds() {
        let (mut meter, start) = (Meter::default(), Instant::now());
        meter.add(start, 0);
        assert_eq!(meter.speed(), None, "too early to tell");
        for second in 1..=20 {
            // Fast at first, then 2 MB each second.
            let bytes = 500_000_000 + second * 2_000_000;
            meter.add(start + Duration::from_secs(second), bytes);
        }
        assert!((meter.speed().unwrap() - 2e6).abs() < 1.0);
    }

    #[test]
    fn tells_the_time_left() {
        assert_eq!(pace(4_300_000.0, 3_000_000_000), "4.3 MB/s · 12 min left");
        assert_eq!(pace(2_000_000.0, 15_000_000_000), "2.0 MB/s · 2 h 5 min left");
        assert_eq!(pace(5e6, 9_000_000), "5.0 MB/s · less than a minute left");
        assert_eq!(pace(0.0, 9_000_000), "0 kB/s");
    }
}
