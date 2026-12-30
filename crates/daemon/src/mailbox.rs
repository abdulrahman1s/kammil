//! News from other threads for the Wayland loop.

use std::{
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    sync::{Arc, mpsc},
    time::Instant,
};

use anyhow::Result;
use kammil_core::aids::Aid;
use rustix::event::{EventfdFlags, eventfd};

use crate::browser::Page;

pub enum News {
    Answer {
        id: u64,
        text: String,
        /// When the text that this answers was reported.
        asked: Instant,
    },
    /// An offer for the text of this request.
    Aid {
        id: u64,
        aid: Aid,
    },
    /// Another window has the focus, or its title changed.
    Window(Window),
    /// What the window shows around the text field.
    Screen {
        id: u64,
        text: String,
    },
    /// The same from the browser extension.
    Page(Page),
    /// The settings file changed.
    Reload,
    ReloadKeys,
    ForgetHistory,
    Pause(bool),
    Allow {
        app_id: String,
        allow: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Window {
    pub app_id: String,
    pub title: String,
    pub pid: Option<i32>,
    /// 0 if unknown.
    pub width: i32,
}

#[derive(Clone)]
pub struct Sender {
    queue: mpsc::Sender<News>,
    wake: Arc<OwnedFd>,
}

impl Sender {
    pub fn send(&self, news: News) {
        let _ = self.queue.send(news);
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
    }
}

pub struct Mailbox {
    queue: mpsc::Receiver<News>,
    wake: Arc<OwnedFd>,
}

impl Mailbox {
    /// Readable when [`Self::take`] has something.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }

    pub fn take(&self) -> Vec<News> {
        let _ = rustix::io::read(&*self.wake, &mut [0u8; 8]);
        self.queue.try_iter().collect()
    }
}

pub fn mailbox() -> Result<(Sender, Mailbox)> {
    let (send, queue) = mpsc::channel();
    let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
    Ok((Sender { queue: send, wake: wake.clone() }, Mailbox { queue, wake }))
}
