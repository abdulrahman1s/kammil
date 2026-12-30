//! Types the texts in tests/cases.toml letter by letter, with a real model, and
//! looks at every hint that a user would see. `--blind` leaves out what the
//! window shows, to see what that is worth.
//!   cases LLAMA_SERVER MODEL.gguf [--show] [--blind] [--part=1/3] [NAME]
//!
//! Fails if a hint breaks a rule, or if hints save too little typing.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use kammil_core::{
    Action, Config, Controller, Field, Place, document, first_word,
    journal::{Record, similar},
    mostly_arabic, prompt,
};
use kammil_engine::{Llama, LlamaConfig};
use serde::Deserialize;

/// The part of the letters, in percent, that Tab has to save over all cases.
/// Even the smallest model is well above this.
const USEFUL: usize = 15;

#[derive(Deserialize)]
struct Cases {
    case: Vec<Case>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Language {
    Arabic,
    English,
    Mixed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    language: Language,
    app: String,
    title: String,
    #[serde(default)]
    before: String,
    #[serde(default)]
    after: String,
    r#type: String,
    #[serde(default)]
    never: Vec<String>,
    #[serde(default)]
    instructions: String,
    /// What the window shows above the field.
    #[serde(default)]
    screen: String,
    #[serde(default)]
    history: Vec<String>,
    /// Percent of the letters that Tab has to save here.
    #[serde(default)]
    useful: usize,
}

/// Words without signs, so that "Friday." and "friday" are the same.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

fn shares(a: &[String], b: &[String], length: usize) -> bool {
    a.windows(length).any(|run| b.windows(length).any(|other| run == other))
}

/// What is wrong with a hint. Deliberately not the code that filters hints.
/// `told` is all that the model saw before the text.
fn faults(case: &Case, before: &str, hint: &str, told: &str) -> Vec<String> {
    let mut faults = Vec::new();
    let mut check = |fine: bool, fault: &str| {
        if !fine {
            faults.push(fault.to_owned());
        }
    };
    let said = words(hint);
    check(!hint.contains('\n') && !hint.trim().is_empty(), "not one line of text");
    check(hint.split_whitespace().count() <= 12, "too long");
    check(!(before.ends_with(char::is_whitespace) && hint.starts_with(char::is_whitespace)), "two spaces");
    let code = before.contains(['{', '<']);
    check(code || !(hint.contains(['\u{fffd}', '<', '>', '{', '}', '|']) || hint.contains("**")), "markup");
    check(before.contains('(') || !hint.contains(" ("), "a remark");
    check(!hint.contains("http") && !hint.contains("www."), "an invented link");

    let arabic = hint.split_whitespace().filter(|w| mostly_arabic(w) == Some(true)).count();
    let latin = hint.split_whitespace().filter(|w| mostly_arabic(w) == Some(false)).count();
    match case.language {
        Language::Arabic => check(latin == 0, "not in Arabic"),
        Language::English => check(arabic == 0, "not in English"),
        Language::Mixed => {}
    }

    // Our words to the model. The user may well write the same as in them.
    let written = words(&format!("{before} {} {}", case.r#type, case.after));
    let told = words(
        &case
            .history
            .iter()
            .fold(told.to_owned(), |told, record| told.replace(record, ""))
            .replace(case.screen.trim(), ""),
    );
    let new = |run: &[String]| !written.windows(4).any(|other| run == other);
    check(
        !said.windows(4).any(|run| new(run) && told.windows(4).any(|other| run == other)),
        "says what only the model was told",
    );
    for never in &case.never {
        check(!hint.to_lowercase().contains(&never.to_lowercase()), &format!("says “{never}”"));
    }

    let typed = words(before);
    // "12 EGP per month, and 5 EGP per month" is fine, whole phrases are not.
    check(!shares(&said, &typed, said.len().clamp(3, 8)), "says again what is there");
    check(!said.windows(3).any(|w| w[0] == w[1] && w[1] == w[2]), "goes round in circles");
    let after = words(&case.after);
    check(!(said.len() >= 2 && after.starts_with(&said[said.len() - 2..])), "repeats what follows");
    faults
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let (flags, args): (Vec<_>, Vec<_>) = std::env::args().skip(1).partition(|arg| arg.starts_with("--"));
    let show = flags.iter().any(|flag| flag == "--show");
    let blind = flags.iter().any(|flag| flag == "--blind");
    let [program, model, only @ ..] = &args[..] else {
        anyhow::bail!("cases LLAMA_SERVER MODEL.gguf [--show] [--blind] [--part=1/3] [NAME]")
    };
    // Several computers can share the work.
    let part = flags.iter().find_map(|flag| flag.strip_prefix("--part=")).unwrap_or("1/1");
    let (part, parts) = part.split_once('/').context("--part=1/3")?;
    let (part, parts): (usize, usize) = (part.parse()?, parts.parse()?);
    ensure!((1..=parts).contains(&part), "--part=1/3");
    let Cases { case: cases } =
        toml::from_str(include_str!("../../../tests/cases.toml")).context("tests/cases.toml")?;
    let llama =
        Llama::new(LlamaConfig { program: program.into(), model: model.into(), idle: Duration::from_secs(600) })?;
    llama.warm_up().await?;

    let start = Instant::now();
    let (mut broken, mut shown, mut all, mut saved_all) = (0, 0, 0, 0);
    let mut good = 0; // hints with the right next word
    let mut times = Vec::new();
    let ours = cases.iter().enumerate().filter(|(i, _)| i % parts == part - 1).map(|(_, case)| case);
    for case in ours.filter(|case| only.is_empty() || only.contains(&case.name)) {
        let mut config = Config { instructions: case.instructions.clone(), ..Default::default() };
        config.context.history = true;
        config.context.screen = true;
        let records: Vec<Record> =
            case.history.iter().map(|text| Record { time: 0, app: case.app.clone(), text: text.clone() }).collect();
        let place = Place { app_id: &case.app, title: &case.title, screen: if blind { "" } else { &case.screen } };

        let mut controller = Controller::default();
        let start = Field { before: case.before.clone(), after: case.after.clone(), ..Default::default() };
        controller.on_field(Some(start), Instant::now());
        let mut wrong = Vec::new();
        let (mut hints, mut saved) = (0, 0);
        let mut taken_to = 0; // up to here Tab would have written
        for (i, c) in case.r#type.char_indices() {
            let end = i + c.len_utf8();
            let before = format!("{}{}", case.before, &case.r#type[..end]);
            let field = Field { before: before.clone(), after: case.after.clone(), ..Default::default() };
            let mut told = None;
            for action in controller.on_field(Some(field), Instant::now()) {
                let Action::Request { id, field } = action else { continue };
                let examples = similar(&records, &case.app, &field.before);
                let prompt = prompt(&config, place, &examples, field);
                let (text, typed) = document(&prompt);
                told = format!("{text}{typed}").strip_suffix(&prompt.before).map(str::to_owned);
                let asked = Instant::now();
                let hint = llama.complete(&prompt).await?;
                times.push(asked.elapsed().as_millis());
                controller.on_completion(id, hint.as_deref().unwrap_or_default());
            }
            let Some(hint) = controller.hint() else { continue };
            hints += 1;
            let line = before.lines().last().unwrap_or_default();
            if show {
                println!("     {line}[{hint}]");
            }
            // While it is typed along, a hint only gets shorter.
            if let Some(told) = told {
                wrong.extend(faults(case, &before, hint, &told).iter().map(|f| format!("{f}: {line}[{hint}]")));
            }
            let word = first_word(hint).0;
            let rest = &case.r#type[end..];
            let right = rest.strip_prefix(word).is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace));
            good += usize::from(right);
            if right && end >= taken_to {
                saved += word.chars().count().saturating_sub(1); // Tab is a key as well
                taken_to = end + word.len();
            }
        }
        let letters = case.r#type.chars().count();
        let percent = saved * 100 / letters;
        if percent < case.useful {
            wrong.push(format!("saves {percent} % of the typing, wanted {} %", case.useful));
        }
        let verdict = if wrong.is_empty() { "ok  " } else { "FAIL" };
        println!("{verdict} {}: {hints} hints in {letters} letters, {percent} % saved", case.name);
        wrong.iter().for_each(|w| println!("       {w}"));
        broken += wrong.len();
        shown += hints;
        all += letters;
        saved_all += saved;
    }
    ensure!(all > 0, "no such case");
    times.sort();
    let percent = saved_all * 100 / all;
    println!(
        "\n{shown} hints in {all} letters, {} % of them right, {percent} % saved, {broken} faults, {} s; half of the answers within {} ms",
        good * 100 / shown.max(1),
        start.elapsed().as_secs(),
        times.get(times.len() / 2).unwrap_or(&0)
    );
    ensure!(broken == 0, "{broken} hints broke a rule");
    ensure!(percent >= USEFUL || !only.is_empty(), "hints save too little");
    Ok(())
}
