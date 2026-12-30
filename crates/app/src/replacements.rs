use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use kammil_core::aids::MAX_PHRASE;

use crate::{store::Store, ui};

pub fn page(store: &Store) -> gtk::Widget {
    let main = ui::group("", "");
    main.add(&ui::switch(
        "Text replacement",
        "Type a shortcut to see its phrase, and press Tab to insert it",
        store.get().writing.replacements,
        {
            let store = store.clone();
            move |on| store.edit(|c| c.writing.replacements = on)
        },
    ));

    let group = ui::group("Shortcuts", "Such as omw for \u{201c}On my way!\u{201d}, or a short form of your address.");
    let add = ui::button("Add…", None);
    group.set_header_suffix(Some(&add));
    let list = ui::list("No shortcuts yet");
    group.add(&list);
    fill(&list, store);
    add.connect_clicked({
        let (store, list) = (store.clone(), list.clone());
        move |_| edit(&list, &store, None)
    });
    ui::page(&[&main, &group])
}

fn fill(list: &gtk::ListBox, store: &Store) {
    list.remove_all();
    for (shortcut, phrase) in &store.get().replacements {
        list.append(&row(list, store, shortcut, phrase));
    }
}

fn row(list: &gtk::ListBox, store: &Store, shortcut: &str, phrase: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(phrase))
        .title_lines(2)
        .subtitle(glib::markup_escape_text(shortcut))
        .activatable(true)
        .build();
    // The list holds its rows, so they must not hold the list.
    row.add_suffix(&ui::delete_button(shortcut, {
        let (store, list, shortcut) = (store.clone(), list.downgrade(), shortcut.to_owned());
        move || {
            store.edit(|c| drop(c.replacements.remove(&shortcut)));
            if let Some(list) = list.upgrade() {
                fill(&list, &store);
            }
        }
    }));
    row.connect_activated({
        let (store, list, shortcut) = (store.clone(), list.downgrade(), shortcut.to_owned());
        move |_| {
            if let Some(list) = list.upgrade() {
                edit(&list, &store, Some(&shortcut));
            }
        }
    });
    row
}

/// Placeholders, and what each puts into the phrase.
const PLACEHOLDERS: [(&str, &str, &str); 4] = [
    ("Date", "{date}", "Today, as 2026-12-30. {date:%d/%m/%Y} gives 30/12/2026"),
    ("Time", "{time}", "Now, as 14:05"),
    ("Clipboard", "{clipboard}", "The text you copied last"),
    ("Caret", "{cursor}", "Where you go on writing"),
];

/// Asks for a new shortcut, or changes the one named `old`.
fn edit(list: &gtk::ListBox, store: &Store, old: Option<&str>) {
    let phrase = old.and_then(|old| store.get().replacements.get(old).cloned()).unwrap_or_default();
    let replace = adw::EntryRow::builder().title("Replace").text(old.unwrap_or_default()).build();
    let with = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(10)
        .bottom_margin(10)
        .left_margin(12)
        .right_margin(12)
        .build();
    with.update_property(&[gtk::accessible::Property::Label("With")]);
    with.buffer().set_text(&phrase);
    let scroller = gtk::ScrolledWindow::builder().min_content_height(110).child(&with).build();
    let card = gtk::Box::builder().css_classes(["card"]).overflow(gtk::Overflow::Hidden).build();
    scroller.set_hexpand(true);
    card.append(&scroller);
    let label = gtk::Label::builder().label("With").xalign(0.0).css_classes(["heading"]).margin_top(6).build();
    let insert = gtk::Box::builder().spacing(6).homogeneous(true).build();
    for (name, placeholder, tip) in PLACEHOLDERS {
        let button = gtk::Button::builder().label(name).tooltip_text(tip).build();
        button.connect_clicked({
            let with = with.downgrade();
            move |_| {
                if let Some(with) = with.upgrade() {
                    with.buffer().delete_selection(true, true);
                    with.buffer().insert_at_cursor(placeholder);
                    with.grab_focus();
                }
            }
        });
        insert.append(&button);
    }
    let entries = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    entries.append(&replace);
    let problem = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["error", "caption"]).build();
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).width_request(380).build();
    content.append(&entries);
    content.append(&label);
    content.append(&card);
    content.append(&insert);
    content.append(&problem);

    let dialog = adw::AlertDialog::new(Some(if old.is_some() { "Edit Shortcut" } else { "New Shortcut" }), None);
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "Cancel"), ("save", "Save")]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");

    let old = old.map(str::to_owned);
    let check: Rc<dyn Fn()> = Rc::new({
        let (store, old) = (store.clone(), old.clone());
        let (dialog, replace, with) = (dialog.downgrade(), replace.downgrade(), with.downgrade());
        move || {
            let (Some(dialog), Some(replace), Some(with)) = (dialog.upgrade(), replace.upgrade(), with.upgrade())
            else {
                return;
            };
            let (shortcut, phrase) = (replace.text(), text(&with));
            let shortcut = shortcut.trim();
            let taken = old.as_deref() != Some(shortcut) && store.get().replacements.contains_key(shortcut);
            let told = if shortcut.contains(char::is_whitespace) {
                "A shortcut cannot have spaces."
            } else if taken {
                "This shortcut already has a phrase."
            } else if phrase.len() > MAX_PHRASE {
                "This phrase is too long to be inserted."
            } else {
                ""
            };
            problem.set_label(told);
            problem.set_visible(!told.is_empty());
            let complete = !shortcut.is_empty() && !phrase.trim().is_empty();
            dialog.set_response_enabled("save", complete && told.is_empty());
        }
    });
    check();
    replace.connect_changed({
        let check = check.clone();
        move |_| check()
    });
    with.buffer().connect_changed(move |_| check());
    dialog.connect_response(Some("save"), {
        let (store, list, replace, with) = (store.clone(), list.clone(), replace.clone(), with.clone());
        move |_, _| {
            let (shortcut, phrase) = (replace.text().trim().to_owned(), text(&with).trim().to_owned());
            store.edit(|c| {
                if let Some(old) = &old {
                    c.replacements.remove(old);
                }
                c.replacements.insert(shortcut, phrase);
            });
            fill(&list, &store);
        }
    });
    dialog.present(Some(list));
    replace.grab_focus();
}

fn text(view: &gtk::TextView) -> glib::GString {
    let buffer = view.buffer();
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
}
