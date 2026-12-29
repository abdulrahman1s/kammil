//! Talks to the daemon over D-Bus. It may not be running.

use gtk::{gio, glib};

const NAME: &str = "io.github.abdulrahman1s.Kammil";
const PATH: &str = "/io/github/abdulrahman1s/Kammil";
const TIMEOUT_MS: i32 = 5000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub running: bool,
    pub paused: bool,
    pub problem: String,
    pub history_problem: String,
}

async fn send(interface: &str, method: &str, arguments: Option<&glib::Variant>) -> Result<glib::Variant, glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    bus.call_future(Some(NAME), PATH, interface, method, arguments, None, gio::DBusCallFlags::NO_AUTO_START, TIMEOUT_MS)
        .await
}

/// Calls a method without arguments. A daemon that is not running reads the
/// current state when it starts, so a failure does not matter.
pub fn call(method: &'static str) {
    glib::spawn_future_local(async move {
        let _ = send(NAME, method, None).await;
    });
}

pub async fn status() -> Status {
    let Ok(reply) = send("org.freedesktop.DBus.Properties", "GetAll", Some(&(NAME,).into())).await else {
        return Status::default();
    };
    let properties = glib::VariantDict::new(Some(&reply.child_value(0)));
    let text = |name| properties.lookup::<String>(name).ok().flatten().unwrap_or_default();
    Status {
        running: true,
        paused: properties.lookup("Paused").ok().flatten().unwrap_or_default(),
        problem: text("Problem"),
        history_problem: text("HistoryProblem"),
    }
}

/// The graphics cards: name and memory in bytes.
pub async fn cards() -> Option<Vec<(String, u64)>> {
    send(NAME, "Cards", None).await.ok()?.child_value(0).get()
}

/// Tells about the daemon now and every other second, while `widget` is seen.
pub fn watch(widget: &impl gtk::prelude::IsA<gtk::Widget>, changed: impl Fn(Status) + 'static) {
    use gtk::prelude::*;
    let widget = widget.as_ref().downgrade();
    glib::spawn_future_local(async move {
        loop {
            match widget.upgrade() {
                Some(widget) if widget.is_mapped() => changed(status().await),
                Some(_) => {}
                None => return,
            }
            glib::timeout_future_seconds(if widget.upgrade().is_some_and(|w| w.is_mapped()) { 2 } else { 1 }).await;
        }
    });
}
