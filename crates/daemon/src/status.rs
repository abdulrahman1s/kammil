//! What the tray and the settings app show, shared between the threads.

use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub paused: bool,
    /// Whether the focused app gets hints.
    pub allowed: bool,
    pub app_id: String,
    /// Why there are no hints, or empty.
    pub problem: String,
    /// Why the typing history does not work, or empty.
    pub history_problem: String,
}

#[derive(Clone, Default)]
pub struct Shared(Arc<(Mutex<Status>, Notify)>);

impl Shared {
    pub fn get(&self) -> Status {
        self.0.0.lock().unwrap().clone()
    }

    pub fn set(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.0.0.lock().unwrap();
        let old = status.clone();
        change(&mut status);
        if *status != old {
            self.0.1.notify_one();
        }
    }

    /// Returns after the next change. For one listener.
    pub async fn changed(&self) {
        self.0.1.notified().await;
    }
}
