//! The text around the field from our browser extension, for browsers that do
//! not share it with other programs. Listens on this computer only.

use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tracing::{debug, warn};

use crate::mailbox::{News, Sender};

/// Also in browser/worker.js.
const PORT: u16 = 41877;
/// Follows from the key in browser/manifest.json. Browsers name the sender, so
/// a web page cannot tell us anything.
const EXTENSION: &str = "chrome-extension://fijcjlhamfpomomiejfobboddnmciojn";
const LIMIT: usize = 64 * 1024;

#[derive(Default, Deserialize)]
pub struct Page {
    pub title: String,
    pub text: String,
}

/// Runs until it is dropped.
pub async fn listen(news: Sender) {
    let listener = match TcpListener::bind(("127.0.0.1", PORT)).await {
        Ok(listener) => listener,
        Err(error) => {
            warn!("no text from the browser extension: {error}");
            return std::future::pending().await;
        }
    };
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        let found = timeout(Duration::from_secs(1), receive(&mut stream)).await;
        let status = match found.context("too slow").flatten() {
            Ok(page) => {
                debug!(length = page.text.len(), "text from the browser");
                news.send(News::Page(page));
                "204 No Content"
            }
            Err(error) => {
                debug!("browser extension: {error:#}");
                "403 Forbidden"
            }
        };
        let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = timeout(Duration::from_secs(1), stream.write_all(answer.as_bytes())).await;
    }
}

async fn receive(stream: &mut TcpStream) -> Result<Page> {
    let mut data = Vec::new();
    loop {
        if let Some(body) = body(&data)? {
            return Ok(serde_json::from_slice(body)?);
        }
        ensure!(data.len() < LIMIT, "too much");
        ensure!(stream.read_buf(&mut data).await? > 0, "ended early");
    }
}

/// What a complete request from the extension says.
fn body(data: &[u8]) -> Result<Option<&[u8]>> {
    let Some(end) = data.windows(4).position(|part| part == b"\r\n\r\n") else { return Ok(None) };
    let head = std::str::from_utf8(&data[..end])?;
    let header = |name: &str| {
        let mut lines = head.lines().filter_map(|line| line.split_once(':'));
        lines.find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
    };
    ensure!(header("origin") == Some(EXTENSION), "from somebody else");
    let length: usize = header("content-length").context("no length")?.parse()?;
    ensure!(length <= LIMIT, "too much");
    Ok(data[end + 4..].get(..length))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(origin: &str, length: usize, body: &str) -> Vec<u8> {
        format!("POST / HTTP/1.1\r\nHost: a\r\nOrigin: {origin}\r\nContent-Length: {length}\r\n\r\n{body}").into()
    }

    #[test]
    fn only_the_extension_is_heard() {
        assert_eq!(body(&request(EXTENSION, 2, "{}")).unwrap(), Some(&b"{}"[..]));
        assert_eq!(body(&request(EXTENSION, 9, "{}")).unwrap(), None);
        assert_eq!(body(b"POST / HTTP/1.1\r\nHo").unwrap(), None);
        assert!(body(&request("https://example.com", 2, "{}")).is_err());
        assert!(body(b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}").is_err());
        assert!(body(&request(EXTENSION, usize::MAX, "")).is_err());
    }
}
