//! Where completions come from.

mod chat;
mod claude;
pub mod download;
pub mod hardware;
mod llama;
pub mod models;
mod sse;

use anyhow::Result;
use kammil_core::{
    Prompt,
    aids::{Aid, synonyms},
};

pub use chat::Chat;
pub use claude::Claude;
pub use llama::{Llama, LlamaConfig};

/// Dropping the future of [`Provider::complete`] cancels the request.
pub enum Provider {
    Llama(Box<Llama>),
    /// Any service with OpenAI's chat completions API.
    Chat(Chat),
    Claude(Box<Claude>),
}

impl Provider {
    /// A hint for the caret position in `prompt`, if there is a useful one.
    pub async fn complete(&self, prompt: &Prompt) -> Result<Option<String>> {
        match self {
            Self::Llama(llama) => llama.complete(prompt).await,
            Self::Chat(chat) => chat.complete(prompt).await,
            Self::Claude(claude) => claude.complete(prompt).await,
        }
    }

    /// Words that could stand in place of the selected one.
    pub async fn synonyms(&self, selection: &Selection) -> Result<Option<Aid>> {
        let question =
            || format!("<sentence>{}</sentence>\n<word>{}</word>", selection.sentence(), selection.word.trim());
        let answer = match self {
            Self::Llama(llama) => llama.synonyms(&selection.sentence(), selection.word.trim()).await?,
            Self::Chat(chat) => chat.answer(SYNONYMS, question(), MAX_LIST).await?.0,
            Self::Claude(claude) => claude.answer(SYNONYMS, question(), MAX_LIST).await?.map_or(String::new(), |a| a.0),
        };
        Ok(synonyms(&selection.word, &answer))
    }
}

/// A selected word and the text around it.
#[derive(Debug, Clone)]
pub struct Selection {
    pub before: String,
    pub word: String,
    pub after: String,
}

impl Selection {
    /// The sentence around the word, as far as it is on its line.
    fn sentence(&self) -> String {
        const ENDS: [char; 5] = ['.', '!', '?', '؟', '\n'];
        let before = self.before.rsplit(ENDS).next().unwrap_or_default();
        let after = self.after.split(ENDS).next().unwrap_or_default();
        format!("{before}{}{after}", self.word).trim().to_owned()
    }
}

const SYNONYMS: &str = "List up to five other words that could replace a word in a sentence without changing \
its meaning, the best first. Use the same language, inflection and part of speech as the word. Answer with the \
words only, separated by commas.";

/// How much one hint may take. About a dozen words in English, fewer in
/// languages that models split into more pieces.
const MAX_TOKENS: u32 = 24;
/// For a list of words.
const MAX_LIST: u32 = 60;
