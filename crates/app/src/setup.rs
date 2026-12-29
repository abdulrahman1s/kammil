use std::path::{Path, PathBuf};

use adw::prelude::*;
use gtk::{gio, glib};
use kammil_core::config::Service;
use kammil_vault::keyring;

use crate::{daemon, models, store::Store, ui};

pub fn page(store: &Store) -> gtk::Widget {
    let config = store.get().clone();

    let state = ui::group("Status", "");
    let status = adw::ActionRow::builder().title("Checking…").build();
    let icon = gtk::Image::from_icon_name("content-loading-symbolic");
    status.add_prefix(&icon);
    let pause = ui::button("Pause", None);
    pause.set_visible(false);
    pause.connect_clicked(|_| daemon::call("Toggle"));
    status.add_suffix(&pause);
    state.add(&status);
    daemon::watch(&status.clone(), move |s| {
        let (title, subtitle, name, class) = if !s.running {
            ("Not running", "Start kammil-daemon to get suggestions".to_owned(), "process-stop-symbolic", "error")
        } else if !s.problem.is_empty() {
            ("Needs attention", s.problem, "dialog-warning-symbolic", "warning")
        } else if s.paused {
            ("Paused", String::new(), "media-playback-pause-symbolic", "dim-label")
        } else {
            ("Running", "Type in any text field to see hints".to_owned(), "object-select-symbolic", "success")
        };
        status.set_title(title);
        status.set_subtitle(&glib::markup_escape_text(&subtitle));
        icon.set_icon_name(Some(name));
        icon.set_css_classes(&[class]);
        pause.set_visible(s.running);
        pause.set_label(if s.paused { "Resume" } else { "Pause" });
    });

    let ai = ui::group("AI", "");
    let local = local(store);
    let openai = ui::group("OpenAI-compatible service", "OpenAI, OpenRouter, Groq, Ollama and others.");
    openai.add(&ui::entry("Address, up to the version", &config.ai.openai_url, {
        let store = store.clone();
        move |text| store.edit(|c| c.ai.openai_url = text.to_owned())
    }));
    openai.add(&ui::entry("Model", &config.ai.openai_model, {
        let store = store.clone();
        move |text| store.edit(|c| c.ai.openai_model = text.to_owned())
    }));
    openai.add(&key(store, |store| store.get().ai.openai_url.clone()));

    let claude = ui::group("Anthropic", "Haiku answers fastest, which matters most here.");
    claude.add(&ui::entry("Model", &config.ai.claude_model, {
        let store = store.clone();
        move |text| store.edit(|c| c.ai.claude_model = text.to_owned())
    }));
    claude.add(&key(store, |_| "anthropic".to_owned()));

    const SERVICES: [Service; 3] = [Service::Local, Service::OpenAi, Service::Anthropic];
    let groups = [local, openai, claude];
    let show = {
        let (groups, ai) = (groups.clone(), ai.clone());
        move |index: usize| {
            groups.iter().enumerate().for_each(|(i, group)| group.set_visible(i == index));
            ai.set_description(Some(if index == 0 {
                "Everything stays on this computer."
            } else {
                "The text near the caret is sent to this service while you type."
            }));
        }
    };
    let chosen = SERVICES.iter().position(|s| *s == config.ai.service).unwrap_or(0);
    show(chosen);
    let names = ["On this computer", "OpenAI-compatible service", "Anthropic"];
    ai.add(&ui::combo("Suggestions come from", &names, chosen as u32, {
        let store = store.clone();
        move |index| {
            show(index as usize);
            store.edit(|c| c.ai.service = SERVICES[index as usize]);
        }
    }));

    let [local, openai, claude] = &groups;
    ui::page(&[&state, &ai, local, openai, claude])
}

fn file_name(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => "None chosen".to_owned(),
    }
}

fn local(store: &Store) -> adw::PreferencesGroup {
    let ai = store.get().ai.clone();
    let group = ui::group("Local model", "Kammil uses base models, which continue a text. Chat models work less well.");
    let model = adw::ActionRow::builder()
        .title("Model")
        .subtitle(glib::markup_escape_text(&file_name(&ai.model)))
        .subtitle_lines(2)
        .build();
    let choose = ui::button("Choose a File…", None);
    model.add_suffix(&choose);
    group.add(&model);
    let chosen = {
        let store = store.clone();
        move |path: PathBuf| {
            model.set_subtitle(&glib::markup_escape_text(&file_name(&path)));
            store.edit(|c| c.ai.model = path);
        }
    };
    models::add(&group, store, chosen.clone());
    choose.connect_clicked(move |button| {
        let filter = gtk::FileFilter::new();
        filter.add_suffix("gguf");
        filter.set_name(Some("GGUF models"));
        let dialog = gtk::FileDialog::builder().title("Choose a model").default_filter(&filter).build();
        let window = button.root().and_downcast::<gtk::Window>();
        let chosen = chosen.clone();
        dialog.open(window.as_ref(), gio::Cancellable::NONE, move |file| {
            if let Some(path) = file.ok().and_then(|file| file.path()) {
                chosen(path);
            }
        });
    });
    let minutes = adw::SpinRow::with_range(1.0, 240.0, 1.0);
    minutes.set_title("Keep in memory");
    minutes.set_subtitle("Minutes without typing until the model is unloaded");
    minutes.set_value(ai.idle_minutes as f64);
    minutes.connect_value_notify({
        let store = store.clone();
        move |row| store.edit(|c| c.ai.idle_minutes = row.value() as u64)
    });
    group.add(&minutes);
    group.add(&ui::entry("llama-server program", &ai.llama_server.to_string_lossy(), {
        let store = store.clone();
        move |text| store.edit(|c| c.ai.llama_server = text.into())
    }));
    group
}

/// Keys go to the system keyring, never into the settings file.
fn key(store: &Store, service: fn(&Store) -> String) -> adw::PasswordEntryRow {
    let row = adw::PasswordEntryRow::builder().title("API key").show_apply_button(true).build();
    let store = store.clone();
    row.connect_apply(move |row| {
        let (row, store) = (row.clone(), store.clone());
        let (name, key) = (keyring::api_key(&service(&store)), row.text().trim().to_owned());
        glib::spawn_future_local(async move {
            let empty = key.is_empty();
            let result = gio::spawn_blocking(move || match empty {
                true => keyring::delete(&name),
                false => keyring::set(&name, key.as_bytes()),
            });
            match result.await {
                Ok(Ok(())) => {
                    row.set_text("");
                    row.set_title("API key (saved in the keyring)");
                    store.tell(if empty { "Key removed" } else { "Key saved in the system keyring" });
                    daemon::call("ReloadKeys");
                }
                Ok(Err(error)) => store.tell(&format!("Key not saved: {error:#}")),
                Err(_) => store.tell("Key not saved"),
            }
        });
    });
    row
}
