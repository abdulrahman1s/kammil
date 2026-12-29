//! The typing history: a file of records, each encrypted on its own, so that
//! adding one does not mean writing all of them again. A record is its length
//! (4 bytes, little endian), a nonce (24 bytes) and the encrypted JSON.

use std::{
    fs::{File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, Generate, Key, KeyInit},
};
use kammil_core::{config::data_folder, journal::Record};

const KEY: &str = "history key";
const NONCE: usize = 24;
/// Older records are dropped when the history is opened with more than this.
const MAX_RECORDS: usize = 5000;
const MAX_LENGTH: usize = 1 << 20;

pub struct History {
    path: PathBuf,
    cipher: XChaCha20Poly1305,
    /// Oldest first.
    pub records: Vec<Record>,
}

pub fn path() -> PathBuf {
    data_folder().join("history.bin")
}

impl History {
    /// Opens the user's history, with its key from the keyring.
    pub fn open() -> Result<Self> {
        let path = path();
        let key = match crate::keyring::get(KEY)? {
            Some(key) => key,
            None => {
                ensure!(count(&path) == 0, "the key of the typing history is missing from the keyring");
                let key = Key::<XChaCha20Poly1305>::generate().to_vec();
                crate::keyring::set(KEY, &key)?;
                key
            }
        };
        Self::with_key(path, &key)
    }

    fn with_key(path: PathBuf, key: &[u8]) -> Result<Self> {
        let cipher = XChaCha20Poly1305::new_from_slice(key).ok().context("the history key is damaged")?;
        let bytes = read(&path)?;
        let (mut records, mut used) = (Vec::new(), 0);
        for sealed in Sealed(&bytes) {
            used += 4 + sealed.len();
            let (nonce, text) = sealed.split_at(NONCE);
            let nonce = XNonce::try_from(nonce).expect("the length is right");
            let json = cipher.decrypt(&nonce, text).ok().context("the typing history does not fit its key")?;
            records.push(serde_json::from_slice(&json)?);
        }
        let mut history = Self { path, cipher, records };
        // Half a record at the end means that a write was interrupted.
        if history.records.len() > MAX_RECORDS || used < bytes.len() {
            history.records.drain(..history.records.len().saturating_sub(MAX_RECORDS));
            history.rewrite()?;
        }
        Ok(history)
    }

    pub fn add(&mut self, record: Record) -> Result<()> {
        // The settings app deletes the file to forget everything.
        if !self.path.exists() {
            self.records.clear();
        }
        let sealed = self.seal(&record)?;
        std::fs::create_dir_all(self.path.parent().context("no folder")?)?;
        private(OpenOptions::new().append(true).create(true)).open(&self.path)?.write_all(&sealed)?;
        self.records.push(record);
        Ok(())
    }

    fn seal(&self, record: &Record) -> Result<Vec<u8>> {
        let nonce = XNonce::generate();
        let text = self.cipher.encrypt(&nonce, &*serde_json::to_vec(record)?).ok().context("encryption failed")?;
        let mut sealed = ((NONCE + text.len()) as u32).to_le_bytes().to_vec();
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&text);
        Ok(sealed)
    }

    fn rewrite(&self) -> Result<()> {
        let temporary = self.path.with_extension("new");
        let mut file = private(OpenOptions::new().write(true).create(true).truncate(true)).open(&temporary)?;
        for record in &self.records {
            file.write_all(&self.seal(record)?)?;
        }
        file.sync_all()?;
        Ok(std::fs::rename(temporary, &self.path)?)
    }
}

fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    match File::open(path) {
        Ok(mut file) => file.read_to_end(&mut bytes)?,
        Err(e) if e.kind() == ErrorKind::NotFound => 0,
        Err(e) => return Err(e).context("typing history"),
    };
    Ok(bytes)
}

/// The records in a file, still encrypted.
struct Sealed<'a>(&'a [u8]);

impl<'a> Iterator for Sealed<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let (length, rest) = self.0.split_first_chunk()?;
        let length = u32::from_le_bytes(*length) as usize;
        if !(NONCE..=MAX_LENGTH).contains(&length) {
            return None;
        }
        let sealed = rest.get(..length)?;
        self.0 = &rest[length..];
        Some(sealed)
    }
}

/// How many records there are. Needs no key.
pub fn count(path: &Path) -> usize {
    read(path).map_or(0, |bytes| Sealed(&bytes).count())
}

/// Forgets everything. Without its key even a recovered file is unreadable,
/// but a running daemon still holds the key, so the key stays.
pub fn delete_all() -> std::io::Result<()> {
    match std::fs::remove_file(path()) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_unreadable_without_the_key() {
        let folder = std::env::temp_dir().join(format!("kammil-history-{}", std::process::id()));
        let path = folder.join("history.bin");
        let record = |text: &str| Record { time: 7, app: "mail".into(), text: text.into() };
        let mut h = History::with_key(path.clone(), &[1; 32]).unwrap();
        h.add(record("kind regards from me")).unwrap();
        h.add(record("مع أطيب التحيات")).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(4).any(|w| w == b"kind" || w == b"mail"));
        assert_eq!(count(&path), 2);
        assert_eq!(History::with_key(path.clone(), &[1; 32]).unwrap().records, h.records);
        assert!(History::with_key(path.clone(), &[2; 32]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "a wrong key changes nothing");

        // An interrupted write costs only that record.
        std::fs::write(&path, &bytes[..bytes.len() - 5]).unwrap();
        let mut h = History::with_key(path.clone(), &[1; 32]).unwrap();
        assert_eq!(h.records, [record("kind regards from me")]);
        h.add(record("one more")).unwrap();
        assert_eq!(count(&path), 2);

        // Deleted by the settings app.
        std::fs::remove_file(&path).unwrap();
        h.add(record("a fresh start")).unwrap();
        assert_eq!((h.records.len(), count(&path)), (1, 1));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
