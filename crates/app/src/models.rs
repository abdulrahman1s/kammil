//! Models to download, in the setup page.

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use adw::prelude::*;
use gtk::{gio, glib};
use kammil_engine::download::{MODELS, Model};

use crate::{store::Store, ui};

enum News {
    Bytes(u64),
    Done(Result<PathBuf, String>),
}

pub fn add(group: &adw::PreferencesGroup, store: &Store, chosen: impl Fn(PathBuf) + Clone + 'static) {
    for model in MODELS {
        row(group, store, model, chosen.clone());
    }
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

fn row(
    group: &adw::PreferencesGroup,
    store: &Store,
    model: &'static Model,
    chosen: impl Fn(PathBuf) + Clone + 'static,
) {
    let about = format!("{} · {}", gigabytes(model.size), model.about);
    let row = adw::ActionRow::builder().title(model.name).subtitle(&about).build();
    let bar = gtk::ProgressBar::builder().valign(gtk::Align::Center).width_request(120).visible(false).build();
    let button = ui::button("", None);
    row.add_suffix(&bar);
    row.add_suffix(&button);
    group.add(&row);

    let running: Rc<RefCell<Option<tokio::sync::oneshot::Sender<()>>>> = Rc::default();
    let refresh = {
        let (store, button, bar, row, running) =
            (store.clone(), button.clone(), bar.clone(), row.clone(), running.clone());
        move || {
            let busy = running.borrow().is_some();
            let used = store.get().ai.model == model.path();
            bar.set_visible(busy);
            button.set_sensitive(busy || !(used && model.is_here()));
            button.set_label(match (busy, model.is_here(), used) {
                (true, ..) => "Stop",
                (_, true, true) => "In use",
                (_, true, false) => "Use",
                _ => "Download",
            });
            if !busy {
                row.set_subtitle(&about);
            }
        }
    };
    refresh();
    // Another model may have been chosen meanwhile.
    row.connect_map({
        let refresh = refresh.clone();
        move |_| refresh()
    });

    let store = store.clone();
    button.connect_clicked(move |_| {
        if let Some(stop) = running.take() {
            let _ = stop.send(());
            return refresh();
        }
        if model.is_here() {
            chosen(model.path());
            return refresh();
        }
        let (stop, stopped) = tokio::sync::oneshot::channel();
        *running.borrow_mut() = Some(stop);
        bar.set_fraction(0.0);
        refresh();
        let (news, mut updates) = tokio::sync::mpsc::unbounded_channel();
        let work = gio::spawn_blocking(move || download(model, stopped, news));
        let (row, bar, store, running, refresh, chosen) =
            (row.clone(), bar.clone(), store.clone(), running.clone(), refresh.clone(), chosen.clone());
        glib::spawn_future_local(async move {
            while let Some(update) = updates.recv().await {
                match update {
                    News::Bytes(bytes) => {
                        bar.set_fraction(bytes as f64 / model.size as f64);
                        row.set_subtitle(&format!("{} of {}", gigabytes(bytes), gigabytes(model.size)));
                    }
                    News::Done(result) => {
                        running.take();
                        match result {
                            Ok(path) => {
                                store.tell(&format!("{} is ready", model.name));
                                chosen(path);
                            }
                            Err(error) => store.tell(&format!("Download failed: {error}")),
                        }
                        refresh();
                    }
                }
            }
            let _ = work.await;
        });
    });
}

fn download(
    model: &Model,
    stopped: tokio::sync::oneshot::Receiver<()>,
    news: tokio::sync::mpsc::UnboundedSender<News>,
) {
    let last = std::cell::Cell::new(std::time::Instant::now());
    let progress = |bytes| {
        if last.get().elapsed() > Duration::from_millis(200) {
            last.set(std::time::Instant::now());
            let _ = news.send(News::Bytes(bytes));
        }
    };
    let result =
        tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string()).and_then(
            |runtime| {
                runtime.block_on(async {
                    tokio::select! {
                        result = model.download(progress) => Ok(Some(result.map_err(|e| format!("{e:#}")))),
                        _ = stopped => Ok(None),
                    }
                })
            },
        );
    match result {
        Ok(Some(done)) => drop(news.send(News::Done(done))),
        Ok(None) => {}
        Err(error) => drop(news.send(News::Done(Err(error)))),
    }
}
