//! Secrets by name, in the keyring that the desktop unlocks at login.

use std::{future::Future, time::Duration};

use anyhow::{Context, Result};

/// Asking the user to unlock the keyring counts too.
const PATIENCE: Duration = Duration::from_secs(60);

/// The name of the API key for a service address.
pub fn api_key(url: &str) -> String {
    format!("api-key {}", url.trim_end_matches('/'))
}

fn attributes(name: &str) -> Vec<(&str, &str)> {
    vec![("application", "kammil"), ("name", name)]
}

fn block<T>(work: impl Future<Output = oo7::Result<T>>) -> Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = runtime.block_on(async { tokio::time::timeout(PATIENCE, work).await });
    result.context("the keyring did not answer")?.context("system keyring")
}

pub fn get(name: &str) -> Result<Option<Vec<u8>>> {
    block(async {
        let keyring = oo7::Keyring::new().await?;
        keyring.unlock().await?;
        match keyring.search_items(&attributes(name)).await?.first() {
            Some(item) => Ok(Some(item.secret().await?.as_bytes().to_vec())),
            None => Ok(None),
        }
    })
}

pub fn set(name: &str, secret: &[u8]) -> Result<()> {
    block(async {
        let keyring = oo7::Keyring::new().await?;
        keyring.unlock().await?;
        keyring.create_item(&format!("Kammil: {name}"), &attributes(name), secret, true).await
    })
}

pub fn delete(name: &str) -> Result<()> {
    block(async {
        let keyring = oo7::Keyring::new().await?;
        keyring.unlock().await?;
        keyring.delete(&attributes(name)).await
    })
}
