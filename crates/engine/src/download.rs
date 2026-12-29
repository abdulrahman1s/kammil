//! Fetches models. A download that stops goes on where it was, and a file gets
//! its final name only once its checksum is right.

use std::{
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use kammil_core::config::data_folder;
use reqwest::{StatusCode, header::RANGE};
use sha2::{Digest, Sha256};
use std::io::Write;

/// A model known to work well here.
#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub about: &'static str,
    /// Names one exact version, so that the checksum stays right.
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub const MODELS: &[Model] = &[Model {
    name: "Qwen3.5 2B",
    about: "Fast, for a graphics card with 3 GB or more. English, Arabic and many others",
    url: "https://huggingface.co/mradermacher/Qwen3.5-2B-Base-GGUF/resolve/85875686059c8887714b9cfbe4f091efc5484a2d/Qwen3.5-2B-Base.Q6_K.gguf",
    size: 1_556_391_040,
    sha256: "00d23f045e9bba59747b58573dc1c3b035dc2c3c266c6d06a18e405aa2421524",
}];

const TRIES: u32 = 10;

impl Model {
    pub fn path(&self) -> PathBuf {
        let name = self.url.rsplit('/').next().unwrap_or(self.name);
        data_folder().join("models").join(name)
    }

    pub fn is_here(&self) -> bool {
        self.path().metadata().is_ok_and(|m| m.len() == self.size)
    }

    /// Dropping the future stops the download; what arrived is kept.
    /// `progress` gets the number of bytes so far.
    pub async fn download(&self, progress: impl Fn(u64)) -> Result<PathBuf> {
        let path = self.path();
        fetch(self.url, self.size, self.sha256, &path, progress).await?;
        Ok(path)
    }
}

async fn fetch(url: &str, size: u64, sha256: &str, path: &Path, progress: impl Fn(u64)) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    std::fs::create_dir_all(folder)?;
    let part = path.with_extension("part");
    let (mut hash, mut have) = read(&part)?;
    if have > size {
        std::fs::remove_file(&part)?;
        (hash, have) = (Sha256::new(), 0);
    }
    let free = rustix::fs::statvfs(folder)?;
    ensure!(free.f_bavail * free.f_frsize > size - have, "not enough space on the disk");

    // HTTP/1.1, as some networks stall long HTTP/2 downloads.
    let client = reqwest::Client::builder()
        .http1_only()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .build()?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&part)?;
    let mut failures = 0;
    while have < size {
        progress(have);
        let before = have;
        let result = async {
            let request = client.get(url).header(RANGE, format!("bytes={have}-"));
            let response = request.send().await?.error_for_status()?;
            if have > 0 && response.status() != StatusCode::PARTIAL_CONTENT {
                bail!("the server cannot continue a download");
            }
            let mut body = response.bytes_stream();
            while let Some(bytes) = body.next().await {
                let bytes = bytes?;
                file.write_all(&bytes)?;
                hash.update(&bytes);
                have += bytes.len() as u64;
                ensure!(have <= size, "the file is larger than expected");
                progress(have);
            }
            Ok(())
        }
        .await;
        failures = if have > before { 0 } else { failures + 1 };
        if have < size && failures >= TRIES {
            return Err(result.err().unwrap_or_else(|| anyhow::anyhow!("the download ended early")));
        }
        ensure!(have <= size, "the file is larger than expected");
        if have < size {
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
fn read(path: &Path) -> Result<(Sha256, u64)> {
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
        fetch(&flaky().await, 10, SUM, &path, |_| ()).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), TEXT);
        std::fs::remove_file(&path).unwrap();

        let wrong = SUM.replace('8', "9");
        let error = fetch(&flaky().await, 10, &wrong, &path, |_| ()).await.unwrap_err();
        assert!(error.to_string().contains("damaged"), "{error}");
        assert!(!path.exists() && !folder.join("m.part").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
