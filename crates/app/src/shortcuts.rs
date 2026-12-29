use adw::prelude::*;
use gtk::{gdk, glib};
use kammil_core::config::Keys;

use crate::{store::Store, ui};

struct Action {
    title: &'static str,
    subtitle: &'static str,
    get: fn(&mut Keys) -> &mut String,
}

const ACTIONS: [Action; 3] = [
    Action { title: "Accept the next word", subtitle: "", get: |k| &mut k.accept_word },
    Action { title: "Accept the whole hint", subtitle: "", get: |k| &mut k.accept_all },
    Action {
        title: "Dismiss",
        subtitle: "Hides the hint and pauses in this text field for a few seconds",
        get: |k| &mut k.dismiss,
    },
];

pub fn page(store: &Store) -> gtk::Widget {
    let group = ui::group("While a hint is showing", "At any other time these keys do what they always do.");
    let reset = ui::button("Reset to Default", None);
    group.set_header_suffix(Some(&reset));
    let mut labels = Vec::new();
    for action in &ACTIONS {
        let row = adw::ActionRow::builder().title(action.title).subtitle(action.subtitle).activatable(true).build();
        let label = gtk::Label::builder().css_classes(["keycap"]).valign(gtk::Align::Center).build();
        row.add_suffix(&label);
        group.add(&row);
        let (store, shown) = (store.clone(), label.clone());
        row.connect_activated(move |row| capture(row, &store, action, &shown));
        labels.push(label);
    }
    let show = {
        let store = store.clone();
        move || {
            let mut keys = store.get().keys.clone();
            for (action, label) in ACTIONS.iter().zip(&labels) {
                label.set_label(&pretty((action.get)(&mut keys)));
            }
        }
    };
    show();
    let store = store.clone();
    reset.connect_clicked(move |_| {
        store.edit(|c| c.keys = Keys::default());
        show();
    });
    ui::page(&[&group])
}

fn capture(row: &adw::ActionRow, store: &Store, action: &'static Action, shown: &gtk::Label) {
    let page = adw::StatusPage::builder()
        .icon_name("input-keyboard-symbolic")
        .title(action.title)
        .description("Press the new key")
        .build();
    page.add_css_class("compact");
    let view = adw::ToolbarView::builder().content(&page).build();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    let dialog = adw::Dialog::builder().child(&view).content_width(360).follows_content_size(true).build();
    let keys = gtk::EventControllerKey::new();
    // Before the dialog itself, which closes on Escape and moves on Tab.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let (store, shown, dialog) = (store.clone(), shown.clone(), dialog.clone());
        move |_, key, _, mods| {
            let Some(name) = name(key, mods) else { return glib::Propagation::Stop };
            let mut current = store.get().keys.clone();
            let taken = ACTIONS.iter().find(|a| a.title != action.title && *(a.get)(&mut current) == name);
            if let Some(other) = taken {
                page.set_description(Some(&format!("{} is already used for “{}”", pretty(&name), other.title)));
            } else if key.to_unicode().is_some_and(char::is_alphanumeric) && !mods.intersects(COMMANDS) {
                page.set_description(Some("A letter or digit alone would get in the way of typing. Press another key"));
            } else if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::BackSpace | gdk::Key::space)
                && mods.is_empty()
            {
                page.set_description(Some("This key is needed for typing. Press another one"));
            } else {
                shown.set_label(&pretty(&name));
                store.edit(|c| *(action.get)(&mut c.keys) = name);
                dialog.force_close();
            }
            glib::Propagation::Stop
        }
    });
    dialog.add_controller(keys);
    dialog.present(Some(row));
}

const COMMANDS: gdk::ModifierType =
    gdk::ModifierType::CONTROL_MASK.union(gdk::ModifierType::ALT_MASK).union(gdk::ModifierType::SUPER_MASK);

/// The name that goes into the settings file, or nothing for Shift and such.
fn name(key: gdk::Key, mods: gdk::ModifierType) -> Option<String> {
    let key_name = match key {
        gdk::Key::ISO_Left_Tab => "Tab".into(),
        key => key.name()?,
    };
    let modifier = ["Shift_", "Control_", "Alt_", "Super_", "Meta_", "Hyper_", "ISO_", "Caps_", "Num_"];
    if modifier.iter().any(|m| key_name.starts_with(m)) {
        return None;
    }
    let mut name = String::new();
    for (mask, label) in [
        (gdk::ModifierType::CONTROL_MASK, "Ctrl+"),
        (gdk::ModifierType::ALT_MASK, "Alt+"),
        (gdk::ModifierType::SHIFT_MASK, "Shift+"),
        (gdk::ModifierType::SUPER_MASK, "Super+"),
    ] {
        if mods.contains(mask) {
            name.push_str(label);
        }
    }
    Some(name + &key_name)
}

fn pretty(name: &str) -> String {
    let (mods, key) = name.rsplit_once('+').map_or(("", name), |(m, k)| (m, k));
    let key = match key {
        "grave" => "`",
        "Escape" => "Esc",
        "Right" => "→",
        "Left" => "←",
        "Up" => "↑",
        "Down" => "↓",
        key => key,
    };
    if mods.is_empty() { key.to_owned() } else { format!("{} + {key}", mods.replace('+', " + ")) }
}
