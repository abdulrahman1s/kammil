//! The settings being edited.

use std::{
    cell::{Cell, Ref, RefCell},
    rc::Rc,
    time::Duration,
};

use gtk::glib;
use kammil_core::Config;

use crate::daemon;

/// Typing in a text box should not write the file for every letter.
const PATIENCE: Duration = Duration::from_millis(400);

#[derive(Clone)]
pub struct Store {
    config: Rc<RefCell<Config>>,
    timer: Rc<RefCell<Option<glib::SourceId>>>,
    pub toasts: adw::ToastOverlay,
    /// How many are running.
    pub downloads: Rc<Cell<u32>>,
}

impl Store {
    pub fn load() -> Result<Self, String> {
        let config = Config::load(&Config::path())?;
        Ok(Self {
            config: Rc::new(RefCell::new(config)),
            timer: Rc::default(),
            toasts: adw::ToastOverlay::new(),
            downloads: Rc::default(),
        })
    }

    pub fn get(&self) -> Ref<'_, Config> {
        self.config.borrow()
    }

    /// Reads what the daemon or somebody else may have changed.
    pub fn refresh(&self) {
        if self.timer.borrow().is_none()
            && let Ok(config) = Config::load(&Config::path())
        {
            *self.config.borrow_mut() = config;
        }
    }

    /// Changes the settings now and saves them a moment later.
    pub fn edit(&self, change: impl FnOnce(&mut Config)) {
        // The tray writes the same file, so begin with what it says.
        self.refresh();
        change(&mut self.config.borrow_mut());
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        let store = self.clone();
        *self.timer.borrow_mut() = Some(glib::timeout_add_local_once(PATIENCE, move || {
            store.timer.take();
            store.save();
        }));
    }

    /// Saves what is still waiting.
    pub fn flush(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
            self.save();
        }
    }

    fn save(&self) {
        match self.config.borrow().save(&Config::path()) {
            Ok(()) => daemon::call("Reload"),
            Err(error) => self.tell(&format!("Settings not saved: {error}")),
        }
    }

    pub fn tell(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(glib::markup_escape_text(text)).build());
    }
}
