//! Small helpers for the pages.

use adw::prelude::*;

pub fn page(groups: &[&adw::PreferencesGroup]) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    groups.iter().for_each(|group| page.add(*group));
    page.upcast()
}

pub fn page_with(title: &str, description: &str) -> (adw::PreferencesPage, adw::PreferencesGroup) {
    let page = adw::PreferencesPage::new();
    let group = group(title, description);
    page.add(&group);
    (page, group)
}

pub fn group(title: &str, description: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(title).description(description).build()
}

pub fn switch(title: &str, subtitle: &str, active: bool, changed: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).active(active).build();
    row.connect_active_notify(move |row| changed(row.is_active()));
    row
}

/// An entry that tells about its text once it is confirmed.
pub fn entry(title: &str, text: &str, changed: impl Fn(&str) + 'static) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title(title).text(text).show_apply_button(true).build();
    row.connect_apply(move |row| changed(row.text().trim()));
    row
}

pub fn combo(title: &str, choices: &[&str], selected: u32, changed: impl Fn(u32) + 'static) -> adw::ComboRow {
    let row = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(choices)).selected(selected).build();
    row.connect_selected_notify(move |row| changed(row.selected()));
    row
}

pub fn button(label: &str, class: Option<&str>) -> gtk::Button {
    let button = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
    class.iter().for_each(|class| button.add_css_class(class));
    button
}

/// A list with a frame, and what it says when it is empty.
pub fn list(empty: &str) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let label = gtk::Label::builder().label(empty).margin_top(18).margin_bottom(18).css_classes(["dim-label"]).build();
    list.set_placeholder(Some(&label));
    list
}

/// For a row with this name.
pub fn delete_button(name: &str, clicked: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(format!("Delete {name}"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.connect_clicked(move |_| clicked());
    button
}

/// Asks before something that cannot be undone.
pub fn confirm(on: &impl IsA<gtk::Widget>, title: &str, text: &str, verb: &str, confirmed: impl Fn() + 'static) {
    let dialog = adw::AlertDialog::new(Some(title), Some(text));
    dialog.add_responses(&[("cancel", "Cancel"), ("go", verb)]);
    dialog.set_response_appearance("go", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("go"), move |_, _| confirmed());
    dialog.present(Some(on));
}
