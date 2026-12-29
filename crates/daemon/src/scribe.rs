//! Keeps the typing history, beside the Wayland loop.

use std::{
    sync::{Arc, RwLock, mpsc},
    thread,
};

use anyhow::Result;
use jiff::Timestamp;
use kammil_core::journal::{Record, similar};
use kammil_vault::history::History;

use crate::status::Shared;

enum Order {
    /// Read what there is, so that it is ready when needed.
    Open,
    Add(Record),
    Forget,
}

pub struct Scribe {
    orders: mpsc::Sender<Order>,
    records: Arc<RwLock<Vec<Record>>>,
}

impl Scribe {
    pub fn start(status: Shared) -> Result<Self> {
        let (orders, queue) = mpsc::channel();
        let records = Arc::new(RwLock::new(Vec::new()));
        let shared = records.clone();
        thread::Builder::new().name("scribe".into()).spawn(move || {
            let mut history: Option<History> = None;
            for order in queue {
                let result = (|| {
                    if let Order::Forget = order {
                        history = None;
                        shared.write().unwrap().clear();
                        return Ok(());
                    }
                    if history.is_none() {
                        history = Some(History::open()?);
                    }
                    let history = history.as_mut().unwrap();
                    if let Order::Add(record) = order {
                        history.add(record)?;
                    }
                    *shared.write().unwrap() = history.records.clone();
                    anyhow::Ok(())
                })();
                let problem = result.err().map(|e| format!("{e:#}")).unwrap_or_default();
                if !problem.is_empty() {
                    tracing::warn!("typing history: {problem}");
                }
                status.set(|s| s.history_problem = problem);
            }
        })?;
        Ok(Self { orders, records })
    }

    pub fn open(&self) {
        let _ = self.orders.send(Order::Open);
    }

    pub fn add(&self, app: String, text: String) {
        let _ = self.orders.send(Order::Add(Record { time: Timestamp::now().as_second(), app, text }));
    }

    pub fn forget(&self) {
        let _ = self.orders.send(Order::Forget);
    }

    pub fn similar(&self, app: &str, before: &str) -> Vec<String> {
        similar(&self.records.read().unwrap(), app, before)
    }
}
