use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use kammil_core::{Piece, Prompt, aids::is_arabic, document, first_sentence, hint, sure_part};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    process::{Child, Command},
    sync::Mutex,
    task::JoinSet,
};
use tracing::info;

use crate::{MAX_LIST, MAX_TOKENS, sse};

/// How Qwen, StarCoder and others mark the text before, after and between.
const FILL_IN: [&str; 3] = ["<|fim_prefix|>", "<|fim_suffix|>", "<|fim_middle|>"];

/// How many tokens to look through for those that agree with what is typed.
const OTHERS: usize = 1000;

#[derive(Debug, Clone)]
pub struct LlamaConfig {
    pub program: PathBuf,
    pub model: PathBuf,
    /// The model leaves memory when unused for this long.
    pub idle: Duration,
}

/// A llama-server of our own, started when first needed.
pub struct Llama {
    config: LlamaConfig,
    client: reqwest::Client,
    server: Mutex<Slot>,
}

#[derive(Default)]
struct Slot {
    server: Option<Server>,
    /// At most one. A task of its own, as every key press drops the request
    /// that waits for it, and starting over each time would never end.
    loading: JoinSet<Result<Server>>,
}

struct Server {
    child: Child,
    url: String,
    key: String,
    /// The model knows how to fill in text between two others.
    fills_in: bool,
    used: Instant,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    content: String,
    #[serde(default)]
    stop: bool,
    #[serde(default)]
    stop_type: String,
    #[serde(default)]
    completion_probabilities: Vec<Token>,
}

#[derive(Deserialize)]
struct Token {
    bytes: Vec<u8>,
    logprob: f32,
    /// What else could stand here.
    #[serde(default)]
    top_logprobs: Vec<Token>,
}

#[derive(Default)]
struct Answer {
    text: String,
    pieces: Vec<Piece>,
}

impl Answer {
    fn add(&mut self, chunk: Chunk) {
        self.text.push_str(&chunk.content);
        let end = self.text.len();
        self.pieces.extend(chunk.completion_probabilities.iter().map(|t| Piece { end, probability: t.logprob.exp() }));
    }
}

/// The token to go on with where `typed` is still to come, and how likely it is.
///
/// Models read a word in pieces of their own, such as " Egypt". Only one that
/// has all of the typed letters will do: " the" is likelier than " there", but
/// after " the" and "re" a model no longer knows the word.
fn begin<'a>(tokens: &'a [Token], typed: &str) -> Option<(&'a str, f32)> {
    let texts = || tokens.iter().filter_map(|t| Some((std::str::from_utf8(&t.bytes).ok()?, t.logprob.exp())));
    let all: f32 = texts().filter(|(text, _)| text.starts_with(typed)).map(|(_, p)| p).sum();
    let whole = texts()
        // A space alone comes before numbers, which nobody can guess.
        .filter(|(text, p)| text.starts_with(typed) && !text.trim().is_empty() && !text.contains('\n') && *p > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((text, probability)) = whole {
        return Some((text, probability / all));
    }
    // A rare word: as much of it as possible.
    let part = texts().filter(|(text, _)| !text.trim().is_empty() && typed.starts_with(text));
    part.max_by_key(|(text, _)| text.len()).map(|(text, _)| (text, 1.0))
}

impl Llama {
    pub fn new(config: LlamaConfig) -> Result<Self> {
        // Never through a proxy: this only talks to our own process.
        let client = reqwest::Client::builder().no_proxy().build()?;
        Ok(Self { config, client, server: Mutex::default() })
    }

    /// Starts the server if needed; returns once the model is loaded.
    pub async fn warm_up(&self) -> Result<()> {
        self.address().await.map(drop)
    }

    /// Stops the server if it was not used lately.
    pub async fn rest(&self) {
        let mut slot = self.server.lock().await;
        // It may have loaded after the last request for it was dropped.
        if let Some(Ok(Ok(server))) = slot.loading.try_join_next() {
            slot.server = Some(server);
        }
        if slot.server.as_ref().is_some_and(|s| s.used.elapsed() >= self.config.idle) {
            info!("unloading the model");
            slot.server = None; // kills it
        }
    }

    pub async fn complete(&self, prompt: &Prompt) -> Result<Option<String>> {
        let (url, key, fills_in) = self.address().await?;
        let (mut text, typed) = document(prompt);
        let line = prompt.after.lines().next().unwrap_or_default();
        if fills_in && !line.trim().is_empty() {
            let [before, after, middle] = FILL_IN;
            text = format!("{before}{text}{after}{line}{middle}");
        }
        let mut answer = Answer::default();
        while answer.text.len() < typed.len() {
            // Asked for one token at a time, so that its competitors are known.
            let body = json!({ "prompt": text, "n_predict": 1, "n_probs": OTHERS });
            let mut next = Vec::new();
            self.stream(&url, &key, body, |chunk| {
                next.extend(chunk.completion_probabilities);
                false
            })
            .await?;
            let rest = &typed[answer.text.len()..];
            let others = next.first().map_or(&[][..], |token| &token.top_logprobs);
            // Nothing fits: the text as it is has to do.
            let (piece, probability) = begin(others, rest).unwrap_or((rest, 1.0));
            text.push_str(piece);
            answer.text.push_str(piece);
            answer.pieces.push(Piece { end: answer.text.len(), probability });
        }
        let body = json!({ "prompt": text, "n_predict": MAX_TOKENS, "stop": ["\n"], "n_probs": 1 });
        let start = answer.text.len();
        let sure = |answer: &Answer| sure_part(&answer.text, typed, &answer.pieces);
        let cut_off = self
            .stream(&url, &key, body, |chunk| {
                answer.add(chunk);
                let new = &answer.text[start..];
                !(new.contains('\n')
                    || first_sentence(new).len() < new.len()
                    || sure(&answer) < answer.text.trim_end().len())
            })
            .await?;
        let sure = sure(&answer);
        let cut_off = cut_off && sure == answer.text.trim_end().len();
        Ok(hint(prompt, &answer.text[..sure.max(typed.len())], typed, cut_off))
    }

    /// A list of words, separated by commas.
    pub async fn synonyms(&self, sentence: &str, word: &str) -> Result<String> {
        let (url, key, _) = self.address().await?;
        // A base model continues a pattern, in the language of the pattern.
        let examples = if is_arabic(word) {
            "الجملة: كان الجو جميلا أمس.\nالكلمة: جميلا\nمرادفات مناسبة: لطيفا، رائعا، بديعا، حسنا، ساحرا\n\n\
             الجملة: يجب أن نبدأ العمل فورا.\nالكلمة: نبدأ\nمرادفات مناسبة: نباشر، نشرع في، ننطلق في، نستهل"
        } else {
            "Sentence: The weather was good yesterday.\nWord: good\nSynonyms that fit: nice, pleasant, lovely, fine, great\n\n\
             Sentence: She helped them move the boxes.\nWord: helped\nSynonyms that fit: assisted, aided, supported"
        };
        let labels = if is_arabic(word) {
            ["الجملة", "الكلمة", "مرادفات مناسبة"]
        } else {
            ["Sentence", "Word", "Synonyms that fit"]
        };
        let [a, b, c] = labels;
        let prompt = format!("{examples}\n\n{a}: {sentence}\n{b}: {word}\n{c}:");
        let mut answer = Answer::default();
        let body = json!({ "prompt": prompt, "n_predict": MAX_LIST, "stop": ["\n"] });
        self.stream(&url, &key, body, |chunk| {
            answer.add(chunk);
            true
        })
        .await?;
        Ok(answer.text)
    }

    /// Gives what the model writes to `more`, until it says no or the model
    /// stops. Returns whether the length limit ended it.
    async fn stream(
        &self,
        url: &str,
        key: &str,
        mut body: serde_json::Value,
        mut more: impl FnMut(Chunk) -> bool,
    ) -> Result<bool> {
        body["temperature"] = json!(0);
        body["stream"] = json!(true);
        body["cache_prompt"] = json!(true);
        let request = self.client.post(format!("{url}/completion")).bearer_auth(key).json(&body);
        let mut cut_off = false;
        sse::read(request.send().await?, |data| {
            let chunk: Chunk = serde_json::from_str(data)?;
            cut_off = chunk.stop_type == "limit";
            let stop = chunk.stop;
            Ok(more(chunk) && !stop)
        })
        .await?;
        Ok(cut_off)
    }

    async fn address(&self) -> Result<(String, String, bool)> {
        let mut slot = self.server.lock().await;
        if let Some(server) = slot.server.as_mut() {
            if server.child.try_wait()?.is_none() {
                server.used = Instant::now();
                return Ok((server.url.clone(), server.key.clone(), server.fills_in));
            }
            slot.server = None;
        }
        if slot.loading.is_empty() {
            slot.loading.spawn(start(self.config.clone(), self.client.clone()));
        }
        let server = slot.loading.join_next().await.context("nothing loads")???;
        let address = (server.url.clone(), server.key.clone(), server.fills_in);
        slot.server = Some(server);
        Ok(address)
    }
}

async fn start(config: LlamaConfig, client: reqwest::Client) -> Result<Server> {
    let started = Instant::now();
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    // Other users of this computer can reach the port, so it needs a key.
    let mut random = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut random)?;
    let key: String = random.iter().map(|b| format!("{b:02x}")).collect();

    let mut command = Command::new(&config.program);
    command
        .arg("--model")
        .arg(&config.model)
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .args(["--ctx-size", "4096", "--parallel", "1", "--n-gpu-layers", "99", "--no-webui"])
        // It would keep up to 8 GB of old texts in memory, for little: ours are short.
        .args(["--cache-ram", "0", "--ctx-checkpoints", "4"])
        .env("LLAMA_API_KEY", &key) // not an argument: those are public
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // SAFETY: only makes one system call.
    unsafe {
        command.pre_exec(|| {
            // Also when we end in any other way. It has nothing to save, and
            // can take very long to stop when only asked to.
            rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL))?;
            Ok(())
        });
    }
    let mut child = command.spawn().with_context(|| format!("starting {}", config.program.display()))?;
    let url = format!("http://127.0.0.1:{port}");
    loop {
        if let Some(status) = child.try_wait()? {
            bail!("llama-server stopped while loading the model ({status})");
        }
        if started.elapsed() > Duration::from_secs(120) {
            bail!("the model took too long to load");
        }
        let health = client.get(format!("{url}/health")).timeout(Duration::from_secs(2));
        if health.send().await.is_ok_and(|r| r.status().is_success()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Models without these marks read them as several pieces of text.
    let body = json!({ "content": FILL_IN[0], "parse_special": true });
    let tokens = client.post(format!("{url}/tokenize")).bearer_auth(&key).json(&body).send().await?;
    let tokens: serde_json::Value = tokens.json().await?;
    let fills_in = tokens["tokens"].as_array().is_some_and(|t| t.len() == 1);
    // The graphics driver compiles its programs when a kind of work first
    // comes up, which takes seconds. Better now than under the user's hands.
    for words in [1, 12, 50, 300] {
        let body = json!({ "prompt": "word ".repeat(words), "n_predict": 2, "cache_prompt": false });
        client.post(format!("{url}/completion")).bearer_auth(&key).json(&body).send().await?.bytes().await?;
    }
    info!(fills_in, seconds = started.elapsed().as_secs_f32(), "model loaded");
    Ok(Server { child, url, key, fills_in, used: Instant::now() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, p: f32) -> Token {
        Token { bytes: text.into(), logprob: p.ln(), top_logprobs: vec![] }
    }

    #[test]
    fn a_word_begins_with_a_piece_that_has_all_that_is_typed() {
        let tokens = [token(" the", 0.5), token(" there", 0.03), token(" then", 0.02), token(" thereby", 0.01)];
        let (text, probability) = begin(&tokens, " ther").unwrap();
        assert_eq!(text, " there");
        assert!((probability - 0.75).abs() < 1e-3);
        assert_eq!(begin(&tokens, " the").unwrap().0, " the");
        assert_eq!(begin(&tokens, " cat"), None);
    }

    #[test]
    fn rare_words_begin_with_the_longest_piece() {
        let tokens = [token(" ", 0.4), token(" E", 0.1), token(" EG", 0.01), token("EGYPT", 0.01)];
        assert_eq!(begin(&tokens, " EGYP"), Some((" EG", 1.0)));
        assert_eq!(begin(&[token("YPT", 0.2), token("Y", 0.6)], "YP").unwrap().0, "YPT");
    }

    #[test]
    fn a_number_makes_the_next_word_less_likely() {
        let tokens = [token(" ", 0.6), token(" the", 0.2), token("the", 0.2)];
        let (text, probability) = begin(&tokens, " ").unwrap();
        assert_eq!(text, " the");
        assert!((probability - 0.25).abs() < 1e-3);
    }

    #[test]
    fn half_a_letter_is_no_piece() {
        let half = Token { bytes: vec![0xd8], logprob: 0.0, top_logprobs: vec![] };
        assert_eq!(begin(&[half], "ش"), None);
    }
}
