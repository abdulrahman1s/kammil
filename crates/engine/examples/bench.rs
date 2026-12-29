//! Speed and sample answers of a local model.
//!   bench LLAMA_SERVER MODEL.gguf

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use kammil_core::Prompt;
use kammil_engine::{Llama, LlamaConfig};

/// Text before the caret, text after it.
const CASES: &[(&str, &str)] = &[
    ("Hi Sarah,\n\nThank you for getting back to me so quickly. I wanted to follow up on", ""),
    ("Hey, are we still on for lunch tomorrow? I was thinking we could", ""),
    ("The meeting has been moved to Thursday because", ""),
    ("I'm sorry for the late rep", ""),
    ("Can you please send me the ", ""),
    ("The function returns an error when the input is empty, so we should", ""),
    ("To reproduce the bug, open the settings page and", ""),
    ("Thanks for the", " Let me know if you need anything else."),
    ("Write a Python script that reads a CSV file and", ""),
    ("السلام عليكم، أردت أن أسألك عن", ""),
    ("شكرا جزيلا على", ""),
    ("هل يمكنك إرسال الملف قبل", ""),
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let program = args.next().context("which llama-server?")?.into();
    let model = args.next().context("which model?")?.into();
    let llama = Llama::new(LlamaConfig { program, model, idle: Duration::from_secs(60) })?;
    let start = Instant::now();
    llama.warm_up().await?;
    println!("loaded in {:.1} s", start.elapsed().as_secs_f32());

    let mut times = Vec::new();
    for (before, after) in CASES {
        let prompt = Prompt { before: (*before).into(), after: (*after).into(), ..Default::default() };
        let start = Instant::now();
        let hint = llama.complete(&prompt).await?;
        let ms = start.elapsed().as_millis();
        let line = before.lines().last().unwrap_or_default();
        println!("{ms:>4} ms  {line}[{}]{after}", hint.as_deref().unwrap_or("-"));
    }
    // Speed as in real use: a growing text, one request per key.
    let text =
        "I have looked at the numbers again and I think we should wait until the end of the month before we decide";
    for (i, _) in text.char_indices().skip(5) {
        let prompt = Prompt { before: text[..i].into(), ..Default::default() };
        let start = Instant::now();
        llama.complete(&prompt).await?;
        times.push(start.elapsed().as_millis());
    }
    times.sort();
    println!(
        "{} keys: median {} ms, 95% within {} ms, worst {} ms",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1]
    );
    Ok(())
}
