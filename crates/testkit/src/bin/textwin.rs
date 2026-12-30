//! A window with one text field that writes its contents to a file.
//!   textwin view|entry|password|chat FILE
//! With `chat`, it has other text around the field, some of it private.

use gtk4::{self as gtk, glib, prelude::*};

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, kind, file] = &args[..] else {
        eprintln!("usage: textwin view|entry|password|chat FILE");
        return glib::ExitCode::FAILURE;
    };
    let app = gtk::Application::builder().application_id("dev.kammil.TextWin").build();
    let (kind, file) = (kind.clone(), file.clone());
    app.connect_activate(move |app| {
        let file = file.clone();
        let save = move |text: &str| std::fs::write(&file, text).expect("writing the contents");
        save("");
        let field: gtk::Widget = match kind.as_str() {
            "view" => {
                let view = gtk::TextView::builder().wrap_mode(gtk::WrapMode::Word).vexpand(true).build();
                view.buffer().connect_changed(move |b| save(&b.text(&b.start_iter(), &b.end_iter(), true)));
                view.upcast()
            }
            "password" => {
                let entry = gtk::PasswordEntry::new();
                entry.connect_changed(move |e| save(&e.text()));
                entry.upcast()
            }
            _ => {
                let entry = gtk::Entry::builder().valign(gtk::Align::Start).build();
                entry.connect_changed(move |e| save(&e.text()));
                entry.upcast()
            }
        };
        field.set_margin_top(24);
        field.set_margin_start(24);
        let child = if kind == "chat" { chat(&field) } else { field.clone() };
        let window = gtk::ApplicationWindow::builder().application(app).title("textwin").child(&child).build();
        window.present();
        field.grab_focus();
    });
    app.run_with_args::<&str>(&[])
}

fn chat(field: &gtk::Widget) -> gtk::Widget {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let hidden = gtk::Label::new(Some("A closed drawer"));
    hidden.set_visible(false);
    let password = gtk::PasswordEntry::builder().text("hunter2").build();
    let other = gtk::Entry::builder().text("4111 card number").build();
    page.append(&gtk::Label::new(Some("Khaled: Are you coming to the barbecue on Saturday?")));
    page.append(&gtk::Label::new(Some("Khaled: هات معاك التلج")));
    page.append(&hidden);
    page.append(&gtk::Button::with_label("Attach a file"));
    page.append(&password);
    page.append(&other);
    page.append(field);
    page.set_hexpand(true);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    list.append(&gtk::Label::new(Some("Omar: from another chat")));
    let window = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    window.append(&list);
    window.append(&page);
    window.upcast()
}
