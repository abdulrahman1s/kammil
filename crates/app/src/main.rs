//! The settings window. It edits the settings file and tells the daemon to
//! read it again.

mod apps;
mod chart;
mod daemon;
mod general;
mod models;
mod personalization;
mod replacements;
mod setup;
mod shortcuts;
mod statistics;
mod store;
mod ui;

use adw::prelude::*;
use gtk::glib;
use store::Store;

const APP_ID: &str = "io.github.abdulrahman1s.Kammil.Settings";

fn main() -> glib::ExitCode {
    // `kammil-app statistics` opens that page.
    let page = std::env::args().nth(1).unwrap_or_default();
    if page == "--version" {
        println!("kammil-app {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| match app.active_window() {
        Some(window) => window.present(),
        None => open(app, &page),
    });
    app.run_with_args::<&str>(&[])
}

fn open(app: &adw::Application, first: &str) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Kammil")
        .default_width(920)
        .default_height(680)
        .width_request(360)
        .height_request(400)
        .build();
    let store = match Store::load() {
        Ok(store) => store,
        Err(error) => {
            // Saving would replace a file that the user can still repair.
            let page = adw::StatusPage::builder()
                .icon_name("dialog-error-symbolic")
                .title("The settings file cannot be read")
                .description(glib::markup_escape_text(&error))
                .build();
            let view = adw::ToolbarView::builder().content(&page).build();
            view.add_top_bar(&adw::HeaderBar::new());
            window.set_content(Some(&view));
            return window.present();
        }
    };

    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &WidgetExt::display(&window),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let pages: [(&str, &str, &str, gtk::Widget); 9] = [
        ("setup", "Setup", "emblem-system-symbolic", setup::page(&store)),
        ("models", "Models", "folder-download-symbolic", models::page(&store)),
        ("general", "General", "preferences-system-symbolic", general::page(&store)),
        ("personalization", "Personalization", "document-edit-symbolic", personalization::page(&store)),
        ("replacements", "Text Replacement", "edit-find-replace-symbolic", replacements::page(&store)),
        ("shortcuts", "Shortcuts", "input-keyboard-symbolic", shortcuts::page(&store)),
        ("apps", "Apps", "view-grid-symbolic", apps::page(&store)),
        ("statistics", "Statistics", "power-profile-performance-symbolic", statistics::page(&store)),
        ("about", "About", "help-about-symbolic", about()),
    ];

    let stack = gtk::Stack::new();
    let list = gtk::ListBox::builder()
        .css_classes(["navigation-sidebar"])
        .tab_behavior(gtk::ListTabBehavior::Item) // the arrow keys choose, Tab goes on to the page
        .build();
    for (name, title, icon, widget) in &pages {
        stack.add_named(widget, Some(name));
        let line = gtk::Box::builder().spacing(12).margin_top(4).margin_bottom(4).build();
        line.append(&gtk::Image::builder().icon_name(*icon).css_classes(["page-icon", name]).build());
        line.append(&gtk::Label::new(Some(title)));
        list.append(&line);
    }

    let sidebar = adw::ToolbarView::builder()
        .content(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&list).build())
        .build();
    sidebar.add_top_bar(&adw::HeaderBar::new());
    let content = adw::ToolbarView::builder().content(&store.toasts).build();
    store.toasts.set_child(Some(&stack));
    content.add_top_bar(&adw::HeaderBar::new());
    let content = adw::NavigationPage::new(&content, "Setup");
    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&sidebar, "Kammil"))
        .content(&content)
        .min_sidebar_width(200.0)
        .max_sidebar_width(240.0)
        .build();

    let names: Vec<(&str, &str)> = pages.iter().map(|(name, title, ..)| (*name, *title)).collect();
    let models = names.iter().position(|(name, _)| *name == "models").expect("a page of that name");
    let start = names.iter().position(|(name, _)| *name == first).unwrap_or(0);
    let show = {
        let split = split.clone();
        move |index: i32| {
            let (name, title) = names[index as usize];
            stack.set_visible_child_name(name);
            content.set_title(title);
            split.set_show_content(true);
        }
    };
    list.connect_row_selected({
        let show = show.clone();
        move |_, row| row.iter().for_each(|row| show(row.index()))
    });
    // On a narrow window, a page can be opened again after going back.
    list.connect_row_activated(move |_, row| show(row.index()));
    list.select_row(list.row_at_index(start as i32).as_ref());
    let action = gtk::gio::SimpleAction::new("models", None);
    action.connect_activate(move |_, _| list.select_row(list.row_at_index(models as i32).as_ref()));
    window.add_action(&action);

    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 640sp").expect("a valid condition"));
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(narrow);
    window.set_content(Some(&split));
    window.connect_close_request(move |window| {
        store.flush();
        if store.downloads.get() == 0 {
            return glib::Propagation::Proceed;
        }
        let dialog = adw::AlertDialog::new(
            Some("Pause the download?"),
            Some("Closing the window pauses it. You can go on from there the next time."),
        );
        dialog.add_responses(&[("stay", "Keep Downloading"), ("close", "Pause and Close")]);
        dialog.set_close_response("stay");
        dialog.set_default_response(Some("stay"));
        dialog.connect_response(Some("close"), {
            let window = window.clone();
            move |_, _| window.destroy()
        });
        dialog.present(Some(window));
        glib::Propagation::Stop
    });
    window.present();
}

fn about() -> gtk::Widget {
    let (page, group) = ui::page_with("Kammil", "Inline AI autocomplete for every text field on Linux.");
    let version = adw::ActionRow::builder().title("Version").subtitle(env!("CARGO_PKG_VERSION")).build();
    let privacy = adw::ActionRow::builder()
        .title("Privacy")
        .subtitle("No telemetry. With a local model, nothing you type leaves this computer.")
        .build();
    let license = adw::ActionRow::builder().title("License").subtitle("MIT").build();
    for row in [version, privacy, license] {
        row.add_css_class("property");
        group.add(&row);
    }
    page.upcast()
}
