//! Which window has the focus. The input method protocol does not say.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

use anyhow::{Context, Result};
use serde_json::Value;
use tracing::warn;

use crate::mailbox::{News, Sender, Window};

pub fn watch(news: Sender) -> Result<()> {
    std::thread::Builder::new().name("niri".into()).spawn(move || {
        loop {
            if let Err(error) = follow(&news) {
                warn!("window list: {error:#}");
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    })?;
    Ok(())
}

fn follow(news: &Sender) -> Result<()> {
    let path = std::env::var_os("NIRI_SOCKET").context("NIRI_SOCKET is not set; is this niri?")?;
    let mut socket = UnixStream::connect(path)?;
    socket.write_all(b"\"EventStream\"\n")?;
    let mut windows = Windows::default();
    let mut last = None;
    for line in BufReader::new(socket).lines() {
        windows.apply(&serde_json::from_str(&line?)?);
        let focused = windows.focused();
        if last.as_ref() != Some(&focused) {
            news.send(News::Window(focused.clone()));
            last = Some(focused);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Windows {
    all: HashMap<u64, Window>,
    focus: Option<u64>,
}

impl Windows {
    /// Events this does not know are of no interest, so newer versions of niri
    /// with more of them are fine.
    fn apply(&mut self, event: &Value) {
        if let Some(list) = event.pointer("/WindowsChanged/windows").and_then(Value::as_array) {
            self.all.clear();
            self.focus = None;
            list.iter().for_each(|w| self.put(w));
        } else if let Some(window) = event.pointer("/WindowOpenedOrChanged/window") {
            self.put(window);
        } else if let Some(change) = event.get("WindowFocusChanged") {
            self.focus = change["id"].as_u64();
        } else if let Some(changes) = event.pointer("/WindowLayoutsChanged/changes").and_then(Value::as_array) {
            for change in changes {
                if let Some(window) = change[0].as_u64().and_then(|id| self.all.get_mut(&id)) {
                    window.width = width(&change[1]);
                }
            }
        } else if let Some(id) = event.pointer("/WindowClosed/id").and_then(Value::as_u64) {
            self.all.remove(&id);
        }
    }

    fn put(&mut self, window: &Value) {
        let Some(id) = window["id"].as_u64() else { return };
        if window["is_focused"] == true {
            self.focus = Some(id);
        }
        let text = |key: &str| window[key].as_str().unwrap_or_default().to_owned();
        let pid = window["pid"].as_i64().and_then(|p| p.try_into().ok());
        self.all
            .insert(id, Window { app_id: text("app_id"), title: text("title"), pid, width: width(&window["layout"]) });
    }

    fn focused(&self) -> Window {
        self.focus.and_then(|id| self.all.get(&id)).cloned().unwrap_or_default()
    }
}

fn width(layout: &Value) -> i32 {
    layout["window_size"][0].as_i64().and_then(|w| w.try_into().ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn follows_the_focus() {
        let mut w = Windows::default();
        w.apply(&json!({"WindowsChanged": {"windows": [
            {"id": 1, "app_id": "brave-origin", "title": "Mail", "pid": 7, "is_focused": true,
             "layout": {"window_size": [800, 600]}},
            {"id": 2, "app_id": null, "title": null, "pid": null, "is_focused": false}]}}));
        assert_eq!(
            w.focused(),
            Window { app_id: "brave-origin".into(), title: "Mail".into(), pid: Some(7), width: 800 }
        );
        w.apply(&json!({"WindowLayoutsChanged": {"changes": [[1, {"window_size": [500, 600]}]]}}));
        assert_eq!(w.focused().width, 500);
        w.apply(&json!({"WindowFocusChanged": {"id": 2}}));
        assert_eq!(w.focused(), Window::default());
        w.apply(&json!({"SomethingNew": {}}));
        w.apply(&json!({"WindowOpenedOrChanged": {"window":
            {"id": 3, "app_id": "zed", "title": "a", "pid": 9, "is_focused": true}}}));
        assert_eq!(w.focused().app_id, "zed");
        w.apply(&json!({"WindowFocusChanged": {"id": null}}));
        assert_eq!(w.focused(), Window::default());
    }
}
