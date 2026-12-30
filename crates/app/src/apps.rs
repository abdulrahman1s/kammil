use std::{collections::BTreeSet, rc::Rc};

use adw::prelude::*;
use gtk::{gio, glib};
use kammil_core::{
    Config,
    config::{App, Writing},
};

use crate::{store::Store, ui};

pub fn page(store: &Store) -> gtk::Widget {
    let group = ui::group(
        "Apps",
        "Open apps and those you changed. Terminals start switched off, because they do not share their text. \
         Password managers are never read.",
    );
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    group.add(&list);
    let shown = Rc::new(std::cell::RefCell::new(BTreeSet::new()));
    // Each time the page is opened, as other apps may be open by then.
    list.connect_map({
        let store = store.clone();
        move |list| {
            let (store, list, shown) = (store.clone(), list.clone(), shown.clone());
            glib::spawn_future_local(async move {
                let mut ids: BTreeSet<String> = store.get().apps.keys().cloned().collect();
                ids.extend(open_apps().await);
                let mut shown = shown.borrow_mut();
                for id in ids {
                    if shown.insert(id.clone()) {
                        list.append(&row(&store, &id));
                    }
                }
            });
        }
    });
    list.set_placeholder(Some(
        &gtk::Label::builder()
            .label("No open apps found")
            .margin_top(18)
            .margin_bottom(18)
            .css_classes(["dim-label"])
            .build(),
    ));
    ui::page(&[&group])
}

/// App IDs of the windows that niri knows.
async fn open_apps() -> Vec<String> {
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
    let arguments = ["niri", "msg", "--json", "windows"].map(std::ffi::OsStr::new);
    let Ok(niri) = gio::Subprocess::newv(&arguments, flags) else { return Vec::new() };
    let Ok((Some(text), _)) = niri.communicate_utf8_future(None).await else { return Vec::new() };
    let windows: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
    let own = |id: &str| id == crate::APP_ID;
    windows
        .iter()
        .filter_map(|w| w["app_id"].as_str())
        .filter(|id| !id.is_empty() && !own(id))
        .map(str::to_owned)
        .collect()
}

/// A kind of writing help, its setting for all apps, and the one for one app.
type Help = (&'static str, fn(&Writing) -> bool, fn(&mut App) -> &mut Option<bool>);

const HELP: [Help; 4] = [
    ("Correct typing mistakes", |w| w.typos, |app| &mut app.typos),
    ("Emoji", |w| w.emoji, |app| &mut app.emoji),
    ("Text replacement", |w| w.replacements, |app| &mut app.replacements),
    ("Find the right word", |w| w.synonyms, |app| &mut app.synonyms),
];

fn row(store: &Store, id: &str) -> adw::ExpanderRow {
    let file = format!("{id}.desktop");
    let info = gio::AppInfo::all().into_iter().find(|app| app.id().is_some_and(|id| id.eq_ignore_ascii_case(&file)));
    let title = info.as_ref().map_or_else(|| id.into(), |info| info.name());
    let row = adw::ExpanderRow::builder()
        .title(glib::markup_escape_text(&title))
        .subtitle(glib::markup_escape_text(id))
        .build();
    let icon = gtk::Image::builder().pixel_size(32).build();
    match info.and_then(|info| info.icon()) {
        Some(found) => icon.set_from_gicon(&found),
        None => icon.set_icon_name(Some("application-x-executable-symbolic")),
    }
    row.add_prefix(&icon);
    if Config::never(id) {
        row.set_subtitle("Password managers are never read");
        row.set_enable_expansion(false);
        row.set_sensitive(false);
        return row;
    }

    let app = store.get().apps.get(id).cloned().unwrap_or_default();
    let toggle = gtk::Switch::builder()
        .active(app.enabled.unwrap_or(Config::on_by_default(id)))
        .valign(gtk::Align::Center)
        .tooltip_text("Suggestions in this app")
        .build();
    row.add_suffix(&toggle);
    let edit = {
        let (store, id) = (store.clone(), id.to_owned());
        move |change: Box<dyn FnOnce(&mut App)>| store.edit(|c| c.edit_app(&id, change))
    };
    toggle.connect_active_notify({
        let edit = edit.clone();
        move |toggle| {
            let on = toggle.is_active();
            edit(Box::new(move |app| app.enabled = Some(on)));
        }
    });
    for (title, general, own) in HELP {
        let on = {
            let (store, id) = (store.clone(), id.to_owned());
            move || general(&store.get().writing(&id))
        };
        let help = ui::switch(title, "", on(), {
            let (store, edit, on) = (store.clone(), edit.clone(), on.clone());
            move |wanted| {
                if wanted != on() {
                    // What is the same as everywhere goes on following that.
                    let differs = wanted != general(&store.get().writing);
                    edit(Box::new(move |app| *own(app) = differs.then_some(wanted)));
                }
            }
        });
        // It may have changed for all apps.
        help.connect_map(move |help| help.set_active(on()));
        row.add_row(&help);
    }
    row.add_row(&ui::switch(
        "Collect typing history here",
        "Only while collecting is on under Personalization",
        !app.private,
        {
            let edit = edit.clone();
            move |on| edit(Box::new(move |app| app.private = !on))
        },
    ));
    row.add_row(&ui::entry("AI instructions for this app", &app.instructions, move |text| {
        let text = text.to_owned();
        edit(Box::new(move |app| app.instructions = text));
    }));
    row
}
