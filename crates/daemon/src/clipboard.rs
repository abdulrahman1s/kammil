//! The clipboard, for phrases that ask for it. It is read only when one is
//! offered.

use std::{
    fs::File,
    io::Read,
    os::fd::{AsFd, OwnedFd},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use jiff::ZonedDateTime;
use kammil_core::aids::{MAX_PHRASE, filled};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tracing::warn;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child, protocol::wl_seat::WlSeat,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, EVT_DATA_OFFER_OPCODE, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
};

use crate::{
    State,
    mailbox::{News, Sender},
};

/// The app that has the text may hang.
const PATIENCE: Duration = Duration::from_secs(1);
const TYPES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// Password managers mark what they copy.
const SECRET: &str = "x-kde-passwordManagerHint";

/// The types that something on the clipboard can be had as.
type Types = Mutex<Vec<String>>;

pub struct Clipboard {
    device: Option<ExtDataControlDeviceV1>,
    offer: Option<ExtDataControlOfferV1>,
    news: Sender,
}

impl Clipboard {
    pub fn new(manager: Option<ExtDataControlManagerV1>, seat: &WlSeat, news: Sender, qh: &QueueHandle<State>) -> Self {
        let device = manager.map(|manager| manager.get_data_device(seat, qh, ()));
        if device.is_none() {
            warn!("the compositor does not share the clipboard");
        }
        Self { device, offer: None, news }
    }

    /// Offers this phrase once the clipboard is read.
    pub fn offer(&self, id: u64, typed: &str, phrase: String) -> Result<()> {
        let pipe = self.receive()?;
        let (news, typed) = (self.news.clone(), typed.to_owned());
        thread::Builder::new().name("clipboard".into()).spawn(move || {
            let text = pipe.map(read).unwrap_or_else(|| Ok(String::new())).unwrap_or_else(|error| {
                warn!("clipboard: {error:#}");
                String::new()
            });
            if let Some(aid) = filled(&typed, &phrase, &ZonedDateTime::now(), &text) {
                news.send(News::Aid { id, aid });
            }
        })?;
        Ok(())
    }

    /// `None` if there is no text, or a secret one.
    fn receive(&self) -> Result<Option<OwnedFd>> {
        let Some(offer) = &self.offer else { return Ok(None) };
        let Some(types) = offer.data::<Types>().map(|types| types.lock().unwrap()) else { return Ok(None) };
        let has = |name: &str| types.iter().any(|t| t == name);
        let Some(wanted) = TYPES.into_iter().find(|name| has(name)).filter(|_| !has(SECRET)) else { return Ok(None) };
        let (reader, writer) = std::io::pipe()?;
        offer.receive(wanted.into(), writer.as_fd());
        Ok(Some(reader.into()))
    }
}

/// Reads to the end, but no more than could be inserted.
fn read(pipe: OwnedFd) -> Result<String> {
    let until = Instant::now() + PATIENCE;
    let mut pipe = File::from(pipe);
    let mut bytes = Vec::new();
    let mut part = [0; 4096];
    while bytes.len() <= MAX_PHRASE {
        let left = until.saturating_duration_since(Instant::now());
        let left = Timespec { tv_sec: left.as_secs() as _, tv_nsec: left.subsec_nanos() as _ };
        match poll(&mut [PollFd::new(&pipe, PollFlags::IN)], Some(&left)) {
            Ok(0) => bail!("the app that has it does not answer"),
            Err(rustix::io::Errno::INTR) => continue,
            result => result?,
        };
        match pipe.read(&mut part)? {
            0 => break,
            n => bytes.extend_from_slice(&part[..n]),
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl Dispatch<ExtDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        device: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_data_control_device_v1::Event;
        match event {
            Event::Selection { id } => {
                if let Some(old) = std::mem::replace(&mut state.clipboard.offer, id) {
                    old.destroy();
                }
            }
            Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
            Event::Finished => {
                device.destroy();
                state.clipboard.device = None;
                state.clipboard.offer = None;
            }
            _ => {}
        }
    }

    event_created_child!(State, ExtDataControlDeviceV1, [
        EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, Types::default()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, Types> for State {
    fn event(
        _: &mut Self,
        _: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        types: &Types,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            types.lock().unwrap().push(mime_type);
        }
    }
}

delegate_noop!(State: ExtDataControlManagerV1);

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_until_the_end_or_enough() {
        let (reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all("مرحبا\n".as_bytes()).unwrap();
        drop(writer);
        assert_eq!(read(reader.into()).unwrap(), "مرحبا\n");
        let (reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(&[b'a'; 9000]).unwrap();
        assert!(read(reader.into()).unwrap().len() > MAX_PHRASE);
        let (reader, _writer) = std::io::pipe().unwrap();
        assert!(read(reader.into()).is_err(), "an app that hangs");
    }
}
