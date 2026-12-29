//! The D-Bus side: what the settings app, the tray and key bindings use.

use std::{process::Command, time::Duration};

use anyhow::Result;
use kammil_core::Config;
use kammil_engine::hardware;
use ksni::{
    TrayMethods,
    menu::{CheckmarkItem, MenuItem, StandardItem},
};
use tracing::warn;
use zbus::{connection, interface};

use crate::{
    mailbox::{News, Sender},
    status::Shared,
};

pub const NAME: &str = "io.github.abdulrahman1s.Kammil";
pub const PATH: &str = "/io/github/abdulrahman1s/Kammil";

struct Bus {
    news: Sender,
    status: Shared,
}

#[interface(name = "io.github.abdulrahman1s.Kammil")]
impl Bus {
    /// Read the settings file again.
    fn reload(&self) {
        self.news.send(News::Reload);
    }

    /// An API key in the keyring changed.
    fn reload_keys(&self) {
        self.news.send(News::ReloadKeys);
    }

    /// The typing history was deleted.
    fn forget_history(&self) {
        self.news.send(News::ForgetHistory);
    }

    /// The graphics cards and their memory in bytes. The settings app asks here
    /// because llama-server may be installed for this service only.
    async fn cards(&self) -> Vec<(String, u64)> {
        let work = tokio::task::spawn_blocking(|| {
            let program = Config::load(&Config::path()).unwrap_or_default().ai.llama_server;
            hardware::cards(&program)
        });
        match work.await {
            Ok(Ok(cards)) => cards.into_iter().map(|card| (card.name, card.memory)).collect(),
            Ok(Err(error)) => {
                warn!("graphics cards: {error:#}");
                vec![]
            }
            Err(_) => vec![],
        }
    }

    fn toggle(&self) {
        self.news.send(News::Pause(!self.status.get().paused));
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn paused(&self) -> bool {
        self.status.get().paused
    }

    /// The app that has the focus.
    #[zbus(property(emits_changed_signal = "false"))]
    fn app_id(&self) -> String {
        self.status.get().app_id
    }

    /// Why there are no hints, or empty.
    #[zbus(property(emits_changed_signal = "false"))]
    fn problem(&self) -> String {
        self.status.get().problem
    }

    /// Why the typing history does not work, or empty.
    #[zbus(property(emits_changed_signal = "false"))]
    fn history_problem(&self) -> String {
        self.status.get().history_problem
    }
}

struct Tray {
    news: Sender,
    status: Shared,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "kammil".into()
    }

    fn title(&self) -> String {
        "Kammil".into()
    }

    fn icon_name(&self) -> String {
        let status = self.status.get();
        if !status.problem.is_empty() {
            "dialog-warning-symbolic"
        } else if status.paused {
            "media-playback-pause-symbolic"
        } else {
            "input-keyboard-symbolic"
        }
        .into()
    }

    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        settings();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let status = self.status.get();
        let mut menu = Vec::new();
        if !status.problem.is_empty() {
            menu.push(StandardItem { label: status.problem.clone(), enabled: false, ..Default::default() }.into());
        }
        menu.push(
            CheckmarkItem {
                label: "Suggestions".into(),
                checked: !status.paused,
                activate: Box::new(|tray: &mut Self, _| {
                    tray.news.send(News::Pause(!tray.status.get().paused));
                }),
                ..Default::default()
            }
            .into(),
        );
        if !status.app_id.is_empty() {
            menu.push(
                CheckmarkItem {
                    label: format!("Suggestions in {}", status.app_id),
                    checked: status.allowed,
                    enabled: !status.paused && !Config::never(&status.app_id),
                    activate: Box::new(move |tray: &mut Self, _| {
                        tray.news.send(News::Allow { app_id: status.app_id.clone(), allow: !status.allowed });
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        menu.push(MenuItem::Separator);
        menu.push(
            StandardItem { label: "Settings".into(), activate: Box::new(|_, _| settings()), ..Default::default() }
                .into(),
        );
        menu
    }
}

/// Opens the settings app, which is installed next to this program.
fn settings() {
    let program = std::env::current_exe().map(|p| p.with_file_name("kammil-app")).unwrap_or_default();
    match Command::new(program).spawn() {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => warn!("settings app: {error}"),
    }
}

pub fn start(news: Sender, status: Shared) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    std::thread::Builder::new().name("bus".into()).spawn(move || runtime.block_on(run(news, status)))?;
    Ok(())
}

/// Hints work without the bus; only the settings app and the tray need it.
async fn run(news: Sender, status: Shared) {
    let bus = Bus { news: news.clone(), status: status.clone() };
    let _bus = match connection::Builder::session().serve_at(PATH, bus).name(NAME).build().await {
        Ok(bus) => bus,
        Err(error) => return warn!("no D-Bus: {error}"),
    };
    let tray = Tray { news, status: status.clone() };
    // The bar may start after us, or never.
    let handle = match tray.assume_sni_available(true).spawn().await {
        Ok(handle) => handle,
        Err(error) => {
            warn!("no tray: {error}");
            return std::future::pending().await;
        }
    };
    loop {
        status.changed().await;
        handle.update(|_| ()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
