//! A window with one text field that writes its contents to a file.
//!   textwin view|entry|password FILE

use gtk4::{self as gtk, glib, prelude::*};

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, kind, file] = &args[..] else {
        eprintln!("usage: textwin view|entry|password FILE");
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
        let window = gtk::ApplicationWindow::builder().application(app).title("textwin").child(&field).build();
        window.present();
        field.grab_focus();
    });
    app.run_with_args::<&str>(&[])
}
