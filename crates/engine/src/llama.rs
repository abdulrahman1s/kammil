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
};
use tracing::info;

use crate::{MAX_LIST, MAX_TOKENS, sse};

/// How Qwen, StarCoder and others mark the text before, after and between.
const FILL_IN: [&str; 3] = ["<|fim_prefix|>", "<|fim_suffix|>", "<|fim_middle|>"];

/// How many other tokens to compare one with, to tell how likely it is among
/// those that agree with what is typed.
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
    server: Mutex<Option<Server>>,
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

/// How likely a token is among those that agree with `rest`, the typed text
/// that is still to come.
fn probability(token: &Token, rest: &[u8]) -> f32 {
    if rest.is_empty() {
        return token.logprob.exp();
    }
    let agrees = |t: &&Token| !t.bytes.is_empty() && (t.bytes.starts_with(rest) || rest.starts_with(&t.bytes));
    let others: f32 =
        token.top_logprobs.iter().filter(agrees).filter(|t| t.bytes != token.bytes).map(|t| t.logprob.exp()).sum();
    let this = token.logprob.exp();
    if this > 0.0 { this / (this + others) } else { 0.0 }
}

impl Llama {
    pub fn new(config: LlamaConfig) -> Result<Self> {
        // Never through a proxy: this only talks to our own process.
        let client = reqwest::Client::builder().no_proxy().build()?;
        Ok(Self { config, client, server: Mutex::new(None) })
    }

    /// Starts the server if needed; returns once the model is loaded.
    pub async fn warm_up(&self) -> Result<()> {
        self.address().await.map(drop)
    }

    /// Stops the server if it was not used lately.
    pub async fn rest(&self) {
        let mut server = self.server.lock().await;
        if server.as_ref().is_some_and(|s| s.used.elapsed() >= self.config.idle) {
            info!("unloading the model");
            *server = None; // kills it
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
        if !typed.is_empty() {
            // Hold the model to the typed word, and only that long: checking a
            // grammar for every word would triple the time.
            let grammar = format!(r"root ::= {} [^\n]*", quoted(typed));
            let body = json!({ "prompt": text, "n_predict": typed.len() + 1, "grammar": grammar, "n_probs": OTHERS });
            self.stream(&url, &key, body, &mut answer, typed, |answer| answer.text.len() >= typed.len()).await?;
            // The model may give up, or stop inside a letter.
            if !answer.text.starts_with(typed) {
                return Ok(None);
            }
            text.push_str(&answer.text);
        }
        let body = json!({ "prompt": text, "n_predict": MAX_TOKENS, "stop": ["\n"], "n_probs": 1 });
        let start = answer.text.len();
        let sure = |answer: &Answer| sure_part(&answer.text, typed, &answer.pieces);
        let cut_off = self
            .stream(&url, &key, body, &mut answer, "", |answer| {
                let new = &answer.text[start..];
                new.contains('\n')
                    || first_sentence(new).len() < new.len()
                    || sure(answer) < answer.text.trim_end().len()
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
        self.stream(&url, &key, body, &mut answer, "", |_| false).await?;
        Ok(answer.text)
    }

    /// Appends to `answer` until the model stops or `enough` says so. The model
    /// was held to begin with `typed`. Returns whether the length limit ended it.
    async fn stream(
        &self,
        url: &str,
        key: &str,
        mut body: serde_json::Value,
        answer: &mut Answer,
        typed: &str,
        enough: impl Fn(&Answer) -> bool,
    ) -> Result<bool> {
        body["temperature"] = json!(0);
        body["stream"] = json!(true);
        body["cache_prompt"] = json!(true);
        let request = self.client.post(format!("{url}/completion")).bearer_auth(key).json(&body);
        let mut cut_off = false;
        let mut read = 0;
        sse::read(request.send().await?, |data| {
            let chunk: Chunk = serde_json::from_str(data)?;
            answer.text.push_str(&chunk.content);
            for token in &chunk.completion_probabilities {
                let probability = probability(token, typed.as_bytes().get(read..).unwrap_or_default());
                read += token.bytes.len();
                answer.pieces.push(Piece { end: answer.text.len(), probability });
            }
            cut_off = chunk.stop_type == "limit";
            Ok(!chunk.stop && !enough(answer))
        })
        .await?;
        Ok(cut_off)
    }

    async fn address(&self) -> Result<(String, String, bool)> {
        let mut slot = self.server.lock().await;
        if let Some(server) = slot.as_mut() {
            if server.child.try_wait()?.is_none() {
                server.used = Instant::now();
                return Ok((server.url.clone(), server.key.clone(), server.fills_in));
            }
            *slot = None;
        }
        let server = self.start().await?;
        let address = (server.url.clone(), server.key.clone(), server.fills_in);
        *slot = Some(server);
        Ok(address)
    }

    async fn start(&self) -> Result<Server> {
        let started = Instant::now();
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        // Other users of this computer can reach the port, so it needs a key.
        let mut random = [0u8; 16];
        std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut random)?;
        let key: String = random.iter().map(|b| format!("{b:02x}")).collect();

        let mut command = Command::new(&self.config.program);
        command
            .arg("--model")
            .arg(&self.config.model)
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
        let mut child = command.spawn().with_context(|| format!("starting {}", self.config.program.display()))?;
        let url = format!("http://127.0.0.1:{port}");
        loop {
            if let Some(status) = child.try_wait()? {
                bail!("llama-server stopped while loading the model ({status})");
            }
            if started.elapsed() > Duration::from_secs(120) {
                bail!("the model took too long to load");
            }
            let health = self.client.get(format!("{url}/health")).timeout(Duration::from_secs(2));
            if health.send().await.is_ok_and(|r| r.status().is_success()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Models without these marks read them as several pieces of text.
        let body = json!({ "content": FILL_IN[0], "parse_special": true });
        let tokens = self.client.post(format!("{url}/tokenize")).bearer_auth(&key).json(&body).send().await?;
        let tokens: serde_json::Value = tokens.json().await?;
        let fills_in = tokens["tokens"].as_array().is_some_and(|t| t.len() == 1);
        // The graphics driver compiles its programs when a kind of work first
        // comes up, which takes seconds. Better now than under the user's hands.
        for words in [1, 12, 50, 300] {
            let body = json!({ "prompt": "word ".repeat(words), "n_predict": 2, "cache_prompt": false });
            self.client.post(format!("{url}/completion")).bearer_auth(&key).json(&body).send().await?.bytes().await?;
        }
        info!(fills_in, seconds = started.elapsed().as_secs_f32(), "model loaded");
        Ok(Server { child, url, key, fills_in, used: Instant::now() })
    }
}

/// A string in llama.cpp's grammar notation.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_competes_with_what_fits_the_typed_text() {
        let token = |text: &str, p: f32| Token { bytes: text.into(), logprob: p.ln(), top_logprobs: vec![] };
        let mut chosen = token("unding", 0.02);
        chosen.top_logprobs = vec![token("2", 0.5), token("unding", 0.02), token("und", 0.01), token("u", 0.01)];
        assert!((probability(&chosen, b"und") - 0.5).abs() < 1e-3);
        // Nothing typed is left, so everything competes.
        assert!((probability(&chosen, b"") - 0.02).abs() < 1e-3);
        assert_eq!(probability(&token("x", 0.0), b"x"), 0.0);
    }

    #[test]
    fn typed_text_cannot_leave_its_quotes() {
        assert_eq!(super::quoted(r#" a"b\"#), r#"" a\"b\\""#);
    }
}
