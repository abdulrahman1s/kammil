//! Fetches models. A download that stops goes on where it was, and a file gets
//! its final name only once its checksum is right.

use std::{
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use kammil_core::config::data_folder;
use reqwest::{StatusCode, header::RANGE};
use sha2::{Digest, Sha256};

use crate::models::Model;

/// What a download is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Reading what an earlier try left, which takes a while for large files.
    Checking,
    /// So many bytes are here.
    Bytes(u64),
    /// The connection broke; it is about to try again.
    Reconnecting,
}

const TRIES: u32 = 10;

impl Model {
    pub fn path(&self) -> PathBuf {
        let name = self.url.rsplit('/').next().unwrap_or(self.name);
        data_folder().join("models").join(name)
    }

    fn part(&self) -> PathBuf {
        self.path().with_extension("part")
    }

    pub fn is_here(&self) -> bool {
        self.path().metadata().is_ok_and(|m| m.len() == self.size)
    }

    /// The bytes that a stopped download left.
    pub fn so_far(&self) -> u64 {
        self.part().metadata().map_or(0, |m| m.len())
    }

    /// Deletes the model, or what a stopped download left of it.
    pub fn delete(&self) -> std::io::Result<()> {
        for path in [self.path(), self.part()] {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Dropping the future pauses the download: the next one goes on from there.
    pub async fn download(&self, progress: impl Fn(Progress)) -> Result<PathBuf> {
        let path = self.path();
        // For tests, which have a server of their own. The checksum still counts.
        let url = match std::env::var("KAMMIL_DOWNLOADS") {
            Ok(server) => self.url.replace("https://huggingface.co", &server),
            Err(_) => self.url.to_owned(),
        };
        fetch(&url, self.size, self.sha256, &path, progress).await?;
        Ok(path)
    }
}

async fn fetch(url: &str, size: u64, sha256: &str, path: &Path, progress: impl Fn(Progress)) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    std::fs::create_dir_all(folder)?;
    let part = path.with_extension("part");
    progress(Progress::Checking);
    let (mut hash, mut have) = read(&part).await?;
    if have > size {
        std::fs::remove_file(&part)?;
        (hash, have) = (Sha256::new(), 0);
    }
    let free = rustix::fs::statvfs(folder)?;
    let (needed, free) = (size - have, free.f_bavail * free.f_frsize);
    let gigabytes = |bytes: u64| bytes as f64 / 1e9;
    ensure!(
        free > needed,
        "not enough space on the disk: {:.1} GB needed, {:.1} GB free",
        gigabytes(needed),
        gigabytes(free)
    );

    // HTTP/1.1, as some networks stall long HTTP/2 downloads.
    let client = reqwest::Client::builder()
        .http1_only()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .build()?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&part)?;
    let mut failures = 0;
    while have < size {
        progress(Progress::Bytes(have));
        let before = have;
        // Asking again does not bring back a file that is gone.
        let mut refused = false;
        let result = async {
            let request = client.get(url).header(RANGE, format!("bytes={have}-"));
            let response = request.send().await?;
            let status = response.status();
            refused = status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS;
            ensure!(status.is_success(), "the server answered {status}");
            if have > 0 && status != StatusCode::PARTIAL_CONTENT {
                bail!("the server cannot continue a download");
            }
            let mut body = response.bytes_stream();
            while let Some(bytes) = body.next().await {
                let bytes = bytes?;
                file.write_all(&bytes)?;
                hash.update(&bytes);
                have += bytes.len() as u64;
                ensure!(have <= size, "the file is larger than expected");
                progress(Progress::Bytes(have));
            }
            Ok(())
        }
        .await;
        failures = if have > before { 0 } else { failures + 1 };
        if have < size && (failures >= TRIES || refused) {
            return Err(result.err().unwrap_or_else(|| anyhow::anyhow!("the download ended early")));
        }
        ensure!(have <= size, "the file is larger than expected");
        if have < size {
            progress(Progress::Reconnecting);
            tokio::time::sleep(Duration::from_millis(500 * u64::from(failures.min(6)))).await;
        }
    }
    file.sync_all()?;
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found != sha256 {
        std::fs::remove_file(&part)?;
        bail!("the downloaded file is damaged; please try again");
    }
    Ok(std::fs::rename(part, path)?)
}

/// The checksum and length of what is already there.
async fn read(path: &Path) -> Result<(Sha256, u64)> {
    let mut hash = Sha256::new();
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((hash, 0)),
        Err(e) => return Err(e.into()),
    };
    let (mut have, mut buffer) = (0, vec![0; 1 << 20]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok((hash, have)),
            n => {
                hash.update(&buffer[..n]);
                have += n as u64;
                tokio::task::yield_now().await; // so that it can be paused here too
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    const TEXT: &[u8] = b"0123456789";
    const SUM: &str = "84d89877f0d4041efb6bf91a16f0248f2fd573e6af05c19f96bedb9f882f7882";

    /// Serves `TEXT`, but hangs up after four bytes each time.
    async fn flaky() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/m.gguf", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 4096];
                let n = socket.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..n]).to_lowercase();
                let from: usize =
                    request.split("range: bytes=").nth(1).unwrap().split('-').next().unwrap().parse().unwrap();
                let rest = &TEXT[from..];
                let head = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\r\n", rest.len());
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&rest[..rest.len().min(4)]).await.unwrap();
            }
        });
        url
    }

    #[tokio::test]
    async fn goes_on_after_interruptions_and_checks_the_sum() {
        let folder = std::env::temp_dir().join(format!("kammil-download-{}", std::process::id()));
        let path = folder.join("m.gguf");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("m.part"), b"01").unwrap();
        let seen = std::cell::RefCell::new(vec![]);
        fetch(&flaky().await, 10, SUM, &path, |p| seen.borrow_mut().push(p)).await.unwrap();
        let seen = seen.into_inner();
        assert_eq!(seen[..2], [Progress::Checking, Progress::Bytes(2)], "it goes on");
        assert!(seen.contains(&Progress::Reconnecting) && seen.last() == Some(&Progress::Bytes(10)), "{seen:?}");
        assert_eq!(std::fs::read(&path).unwrap(), TEXT);
        std::fs::remove_file(&path).unwrap();

        let wrong = SUM.replace('8', "9");
        let error = fetch(&flaky().await, 10, &wrong, &path, |_| ()).await.unwrap_err();
        assert!(error.to_string().contains("damaged"), "{error}");
        assert!(!path.exists() && !folder.join("m.part").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn gives_up_at_once_when_the_file_is_gone() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/m.gguf", listener.local_addr().unwrap());
        let served = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            assert!(socket.read(&mut [0; 4096]).await.unwrap() > 0);
            socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        let folder = std::env::temp_dir().join(format!("kammil-gone-{}", std::process::id()));
        let error = fetch(&url, 10, SUM, &folder.join("m.gguf"), |_| ()).await.unwrap_err();
        assert!(error.to_string().contains("404"), "{error}");
        served.await.unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
