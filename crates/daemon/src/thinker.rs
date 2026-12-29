//! Runs the AI beside the Wayland loop, which must never wait for it.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use kammil_core::{
    Prompt,
    aids::synonyms,
    config::{Ai, Service},
};
use kammil_engine::{Chat, Claude, Llama, LlamaConfig, Provider, Selection};
use kammil_vault::keyring;
use tokio::sync::mpsc;
use tracing::{debug, warn};

use crate::{
    mailbox::{News, Sender},
    status::Shared,
};

/// Lets a burst of keys pass before asking.
const DEBOUNCE: Duration = Duration::from_millis(35);
/// After this long, a local model that could not be used is tried again. It may
/// be on a drive that was not there yet.
const RETRY: Duration = Duration::from_secs(5);
/// A selection grows while the mouse is still moving.
const SELECTING: Duration = Duration::from_millis(250);

enum Question {
    Continue(Prompt),
    Synonyms(Selection),
}

enum Order {
    Ask { id: u64, question: Question, at: Instant },
    Cancel,
    Use(Ai),
}

pub struct Thinker(mpsc::UnboundedSender<Order>);

impl Thinker {
    pub fn start(ai: Ai, news: Sender, status: Shared) -> Result<Self> {
        let (orders, queue) = mpsc::unbounded_channel();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        std::thread::Builder::new().name("ai".into()).spawn(move || runtime.block_on(run(ai, queue, news, status)))?;
        Ok(Self(orders))
    }

    pub fn ask(&self, id: u64, prompt: Prompt) {
        self.send(id, Question::Continue(prompt));
    }

    pub fn synonyms(&self, id: u64, selection: Selection) {
        self.send(id, Question::Synonyms(selection));
    }

    fn send(&self, id: u64, question: Question) {
        let _ = self.0.send(Order::Ask { id, question, at: Instant::now() });
    }

    pub fn cancel(&self) {
        let _ = self.0.send(Order::Cancel);
    }

    /// Changes to another service or model.
    pub fn switch(&self, ai: Ai) {
        let _ = self.0.send(Order::Use(ai));
    }
}

enum Source {
    Ai(Box<Provider>),
    /// Always the same hint, for tests.
    Fixed(String),
}

impl Source {
    async fn new(ai: &Ai) -> Result<Self> {
        if let Ok(text) = std::env::var("KAMMIL_FIXED") {
            return Ok(Self::Fixed(text));
        }
        Ok(Self::Ai(Box::new(match ai.service {
            Service::Local => {
                let model = std::env::var_os("KAMMIL_MODEL").map_or(ai.model.clone(), Into::into);
                anyhow::ensure!(!model.as_os_str().is_empty(), "no local model is chosen yet");
                anyhow::ensure!(model.exists(), "the model {} does not exist", model.display());
                Provider::Llama(Box::new(Llama::new(LlamaConfig {
                    program: std::env::var_os("KAMMIL_LLAMA_SERVER").map_or(ai.llama_server.clone(), Into::into),
                    model,
                    idle: Duration::from_secs(ai.idle_minutes.max(1) * 60),
                })?))
            }
            Service::OpenAi => {
                anyhow::ensure!(!ai.openai_model.is_empty(), "no cloud model is chosen yet");
                let key = match api_key(&ai.openai_url).await {
                    // Services on this computer, such as Ollama, need none.
                    Err(error) if on_this_computer(&ai.openai_url) => {
                        debug!("asking without a key: {error:#}");
                        None
                    }
                    key => key?,
                };
                Provider::Chat(Chat::new(&ai.openai_url, key, ai.openai_model.clone())?)
            }
            Service::Anthropic => {
                Provider::Claude(Box::new(Claude::new(api_key(ANTHROPIC).await?, ai.claude_model.clone(), None)?))
            }
        })))
    }

    async fn warm_up(&self) -> Result<()> {
        match self {
            Self::Ai(provider) => match &**provider {
                Provider::Llama(llama) => llama.warm_up().await.context("local AI"),
                _ => Ok(()),
            },
            Self::Fixed(_) => Ok(()),
        }
    }

    async fn rest(&self) {
        if let Self::Ai(provider) = self
            && let Provider::Llama(llama) = &**provider
        {
            llama.rest().await;
        }
    }

    async fn answer(&self, id: u64, question: &Question, asked: Instant) -> Result<Option<News>> {
        let hint = |text| News::Answer { id, text, asked };
        Ok(match (self, question) {
            (Self::Ai(provider), Question::Continue(prompt)) => {
                tokio::time::sleep(DEBOUNCE).await;
                provider.complete(prompt).await?.map(hint)
            }
            (Self::Ai(provider), Question::Synonyms(selection)) => {
                tokio::time::sleep(SELECTING).await;
                provider.synonyms(selection).await?.map(|aid| News::Aid { id, aid })
            }
            (Self::Fixed(text), Question::Continue(_)) => Some(hint(text.clone())),
            (Self::Fixed(_), Question::Synonyms(selection)) => {
                synonyms(&selection.word, "first, second, third").map(|aid| News::Aid { id, aid })
            }
        })
    }
}

/// The name that the settings app keeps the key under.
const ANTHROPIC: &str = "anthropic";

fn on_this_computer(url: &str) -> bool {
    let address = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = address.split('/').next().unwrap_or_default();
    let host = host.strip_prefix('[').map_or_else(|| host.split(':').next(), |v6| v6.split(']').next());
    matches!(host, Some("localhost" | "127.0.0.1" | "::1"))
}

async fn api_key(service: &str) -> Result<Option<String>> {
    let name = keyring::api_key(service);
    let key = tokio::task::spawn_blocking(move || keyring::get(&name)).await??;
    key.map(String::from_utf8).transpose().context("the API key is damaged")
}

async fn run(mut ai: Ai, mut orders: mpsc::UnboundedReceiver<Order>, news: Sender, status: Shared) {
    let report = |problem: Option<anyhow::Error>| {
        let text = problem.map(|p| format!("{p:#}")).unwrap_or_default();
        if !text.is_empty() && status.get().problem != text {
            warn!("{text}");
        }
        status.set(|s| s.problem = text);
    };
    let mut next = None;
    loop {
        let tried = Instant::now();
        let source = match Source::new(&ai).await {
            Ok(source) => {
                report(source.warm_up().await.err());
                Some(source)
            }
            Err(error) => {
                report(Some(error));
                None
            }
        };
        ai = loop {
            let order = match next.take() {
                Some(order) => order,
                None => tokio::select! {
                    order = orders.recv() => match order { Some(order) => order, None => return },
                    () = tokio::time::sleep(Duration::from_secs(30)) => {
                        if let Some(source) = &source {
                            source.rest().await;
                        }
                        continue;
                    }
                },
            };
            if source.is_none()
                && ai.service == Service::Local
                && matches!(order, Order::Ask { .. })
                && tried.elapsed() > RETRY
            {
                next = Some(order);
                break ai;
            }
            let (id, question, at) = match order {
                Order::Ask { id, question, at } => (id, question, at),
                Order::Cancel => continue,
                Order::Use(ai) => break ai,
            };
            let Some(source) = &source else { continue };
            tokio::select! {
                biased;
                // Any newer order replaces this one; that drops the request.
                order = orders.recv() => match order { Some(order) => next = Some(order), None => return },
                result = source.answer(id, &question, at) => match result {
                    Ok(answer) => {
                        report(None);
                        debug!(ms = at.elapsed().as_millis() as u64, useful = answer.is_some(), "completion");
                        if let Some(answer) = answer {
                            news.send(answer);
                        }
                    }
                    Err(error) => report(Some(error.context("no completion"))),
                },
            }
        };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn services_on_this_computer() {
        for url in ["http://localhost:11434/v1", "http://127.0.0.1/v1", "http://[::1]:8080/v1", "localhost:1234"] {
            assert!(super::on_this_computer(url), "{url}");
        }
        for url in ["https://api.openai.com/v1", "https://localhost.example.org/v1", "http://127.0.0.1.nip.io", ""] {
            assert!(!super::on_this_computer(url), "{url}");
        }
    }
}
