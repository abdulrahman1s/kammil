use adw::prelude::*;
use gtk::{gio, glib};
use kammil_vault::history;

use crate::{daemon, store::Store, ui};

const EXAMPLE: &str =
    "For example: I am a software developer in Cairo and write in English and Arabic. Friendly, short sentences.";

pub fn page(store: &Store) -> gtk::Widget {
    let config = store.get().clone();

    let typing = ui::group("Typing history", "");
    let collect = ui::switch(
        "Collect what I write",
        "Kammil can keep what you type and accept in the apps where it is active, to suggest phrases in your style.\n\n\
         It is encrypted and stays on this computer. Password fields and password managers are always left out, and \
         you can leave out more under Apps.\n\n\
         Leave this off if you work with sensitive information, or do not want most of your writing recorded.",
        config.collect,
        {
            let store = store.clone();
            move |on| store.edit(|c| c.collect = on)
        },
    );
    let refer = ui::switch(
        "Use it for suggestions",
        "The AI sees a few earlier pieces that resemble your text. Now and then this brings up an unrelated topic. \
         When off, writing is still collected but not used.",
        config.context.history,
        {
            let store = store.clone();
            move |on| store.edit(|c| c.context.history = on)
        },
    );
    let existing = adw::ActionRow::builder().title("Existing data").build();
    let delete = ui::button("Delete All…", Some("destructive-action"));
    existing.add_suffix(&delete);
    typing.add(&collect);
    typing.add(&refer);
    typing.add(&existing);

    let refresh = {
        let (existing, delete) = (existing.downgrade(), delete.downgrade());
        move |problem: String| {
            let (existing, delete) = (existing.clone(), delete.clone());
            glib::spawn_future_local(async move {
                let count = gio::spawn_blocking(|| history::count(&history::path())).await.unwrap_or(0);
                let (Some(existing), Some(delete)) = (existing.upgrade(), delete.upgrade()) else { return };
                let mut text = match count {
                    0 => "Nothing has been collected.".to_owned(),
                    1 => "1 piece of writing has been collected.".to_owned(),
                    n => format!("{n} pieces of writing have been collected."),
                };
                if !problem.is_empty() {
                    text = format!("{text}\nNot working: {problem}");
                }
                existing.set_subtitle(&glib::markup_escape_text(&text));
                delete.set_sensitive(count > 0);
            });
        }
    };
    daemon::watch(&existing, {
        let refresh = refresh.clone();
        move |status| refresh(status.history_problem)
    });
    delete.connect_clicked({
        let store = store.clone();
        move |button| {
            let (store, refresh) = (store.clone(), refresh.clone());
            ui::confirm(
                button,
                "Delete the typing history?",
                "Everything that was collected so far is deleted. This cannot be undone.",
                "Delete All",
                move || {
                    match history::delete_all() {
                        Ok(()) => store.tell("Typing history deleted"),
                        Err(error) => store.tell(&format!("Not deleted: {error}")),
                    }
                    daemon::call("ForgetHistory");
                    refresh(String::new());
                },
            );
        }
    });

    let custom = ui::group(
        "Custom AI instructions",
        "Tell the AI what matters for your writing, such as your work, your languages and your tone. \
         Keep it short, as too much makes suggestions worse.",
    );
    let reset = ui::button("Reset to Default", None);
    custom.set_header_suffix(Some(&reset));
    let text = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .build();
    text.update_property(&[gtk::accessible::Property::Label("Custom AI instructions")]);
    text.buffer().set_text(&config.instructions);
    let example = gtk::Label::builder()
        .label(EXAMPLE)
        .wrap(true)
        .xalign(0.0)
        .valign(gtk::Align::Start)
        .margin_top(12)
        .margin_start(12)
        .margin_end(12)
        .can_target(false)
        .css_classes(["dim-label"])
        .build();
    let scroller = gtk::ScrolledWindow::builder().min_content_height(150).child(&text).build();
    let overlay =
        gtk::Overlay::builder().child(&scroller).css_classes(["card"]).overflow(gtk::Overflow::Hidden).build();
    overlay.add_overlay(&example);
    custom.add(&overlay);

    let show = move |text: &str| {
        example.set_visible(text.is_empty());
    };
    show(&config.instructions);
    reset.set_sensitive(!config.instructions.is_empty());
    text.buffer().connect_changed({
        let (store, reset) = (store.clone(), reset.clone());
        move |buffer| {
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            show(&text);
            reset.set_sensitive(!text.is_empty());
            store.edit(|c| c.instructions = text.trim().to_owned());
        }
    });
    reset.connect_clicked(move |_| text.buffer().set_text(""));

    ui::page(&[&typing, &custom, &dictionary(store)])
}

/// Words that are never corrected.
fn dictionary(store: &Store) -> adw::PreferencesGroup {
    let group = ui::group(
        "Your dictionary",
        "Names and other words that are right. You can also add one where it is taken for a mistake.",
    );
    let list = ui::list("No words yet");
    let add = adw::EntryRow::builder().title("Add a word").show_apply_button(true).build();
    let entry = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    entry.append(&add);
    list.set_margin_top(12);
    group.add(&entry);
    group.add(&list);
    add.connect_apply({
        let (store, list) = (store.clone(), list.clone());
        move |add| {
            let words: Vec<String> = add.text().split_whitespace().map(str::to_owned).collect();
            store.edit(|c| c.dictionary.extend(words));
            add.set_text("");
            fill(&list, &store);
        }
    });
    list.connect_map({
        let store = store.clone();
        move |list| {
            store.refresh();
            fill(list, &store);
        }
    });
    group
}

fn fill(list: &gtk::ListBox, store: &Store) {
    list.remove_all();
    for word in &store.get().dictionary {
        let row = adw::ActionRow::builder().title(glib::markup_escape_text(word)).build();
        row.add_suffix(&ui::delete_button(word, {
            let (store, list, word) = (store.clone(), list.downgrade(), word.clone());
            move || {
                store.edit(|c| {
                    c.dictionary.remove(&word);
                });
                if let Some(list) = list.upgrade() {
                    fill(&list, &store);
                }
            }
        }));
        list.append(&row);
    }
}
