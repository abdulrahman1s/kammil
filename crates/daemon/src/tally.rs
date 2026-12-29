//! Writes down how much was accepted, beside the Wayland loop.

use std::{sync::mpsc, thread, time::Duration};

use anyhow::Result;
use jiff::ZonedDateTime;
use kammil_core::stats::{Counts, Stats};
use tracing::warn;

/// Collects quick presses into one write.
const PATIENCE: Duration = Duration::from_millis(700);

pub struct Tally(mpsc::Sender<Counts>);

impl Tally {
    pub fn start() -> Result<Self> {
        let (send, queue) = mpsc::channel::<Counts>();
        thread::Builder::new().name("tally".into()).spawn(move || {
            while let Ok(mut counts) = queue.recv() {
                let day = ZonedDateTime::now().date();
                thread::sleep(PATIENCE);
                queue.try_iter().for_each(|more| counts += more);
                // Read each time, as the settings app may have cleared it. A
                // file that cannot be read is left as it is.
                let path = Stats::path();
                let result = Stats::load(&path).and_then(|mut stats| {
                    stats.add(day, counts);
                    stats.save(&path).map_err(|e| format!("{}: {e}", path.display()))
                });
                if let Err(error) = result {
                    warn!("statistics not saved: {error}");
                }
            }
        })?;
        Ok(Self(send))
    }

    pub fn add(&self, text: &str, first: bool) {
        let _ = self.0.send(Counts::of(text, first));
    }
}
