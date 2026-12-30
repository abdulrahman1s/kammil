//! Looks up finished words, beside the Wayland loop: a dictionary takes a
//! moment to load, and finding corrections is slow.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, RwLock, mpsc},
    thread,
    time::Instant,
};

use anyhow::Result;
use kammil_core::aids::{Aid, Choice, Kind, distance, finished_word, is_arabic};
use spellbook::Dictionary;
use tracing::{debug, info, warn};

use crate::mailbox::{News, Sender};

pub struct Speller {
    orders: mpsc::Sender<(u64, String)>,
    /// The user's own words in lower case.
    own: Arc<RwLock<BTreeSet<String>>>,
}

impl Speller {
    pub fn start(news: Sender) -> Result<Self> {
        let (send, queue) = mpsc::channel::<(u64, String)>();
        let own = Arc::new(RwLock::new(BTreeSet::new()));
        let shared = own.clone();
        thread::Builder::new().name("speller".into()).spawn(move || {
            let mut dictionaries: Option<Vec<Dictionary>> = None;
            while let Ok(mut order) = queue.recv() {
                if let Some(newer) = queue.try_iter().last() {
                    order = newer;
                }
                let (id, before) = order;
                if let Some(aid) = correct(dictionaries.get_or_insert_with(load), &shared.read().unwrap(), &before) {
                    news.send(News::Aid { id, aid });
                }
            }
        })?;
        Ok(Self { orders: send, own })
    }

    /// These words are right, too.
    pub fn learn(&self, words: &BTreeSet<String>) {
        *self.own.write().unwrap() = words.iter().map(|word| word.to_lowercase()).collect();
    }

    pub fn check(&self, id: u64, before: &str) {
        if finished_word(before).is_some() {
            let _ = self.orders.send((id, before.to_owned()));
        }
    }
}

/// Folders that may hold Hunspell dictionaries, best first.
fn folders() -> Vec<PathBuf> {
    let list =
        |name: &str| std::env::var_os(name).map(|v| std::env::split_paths(&v).collect::<Vec<_>>()).unwrap_or_default();
    let mut folders = vec![kammil_core::config::data_folder().join("dictionaries")];
    folders.extend(list("KAMMIL_DICTIONARIES"));
    let mut shared = list("XDG_DATA_DIRS");
    if shared.is_empty() {
        shared = vec!["/usr/local/share".into(), "/usr/share".into()];
    }
    folders.extend(shared.into_iter().map(|folder| folder.join("hunspell")));
    folders
}

/// English, Arabic and the language of the system.
fn load() -> Vec<Dictionary> {
    let started = Instant::now();
    let locale = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    let locale = locale.split('.').next().unwrap_or_default().to_owned();
    let wanted = |name: &str| name == "en_US" || name == locale || name == "ar" || name.starts_with("ar_");
    let mut found = BTreeMap::new();
    for file in folders().iter().filter_map(|f| f.read_dir().ok()).flatten().flatten().map(|e| e.path()) {
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        if file.extension().is_some_and(|e| e == "dic") && wanted(&name) {
            found.entry(name).or_insert(file);
        }
    }
    let mut dictionaries = Vec::new();
    for (name, path) in found {
        let read = |path: PathBuf| std::fs::read_to_string(path).map_err(|e| e.to_string());
        let parsed = read(path.with_extension("aff"))
            .and_then(|aff| Dictionary::new(&aff, &read(path)?).map_err(|e| e.to_string()));
        match parsed {
            Ok(dictionary) => dictionaries.push(dictionary),
            Err(error) => warn!("dictionary {name}: {error}"),
        }
    }
    info!(count = dictionaries.len(), ms = started.elapsed().as_millis() as u64, "dictionaries loaded");
    dictionaries
}

fn correct(dictionaries: &[Dictionary], own: &BTreeSet<String>, before: &str) -> Option<Aid> {
    let known = |word: &str| dictionaries.iter().any(|d| d.check(word)) || own.contains(&word.to_lowercase());
    let (word, tail) = finished_word(before)?;
    if dictionaries.is_empty() || known(word) {
        return None;
    }
    // Mostly unknown words: a language without a dictionary.
    let earlier: Vec<&str> = before[..before.len() - word.len() - tail.len()]
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| w.chars().count() >= 3)
        .rev()
        .take(8)
        .collect();
    let unknown = earlier.iter().filter(|w| !known(w)).count();
    if unknown >= 2 && unknown * 2 > earlier.len() {
        return None;
    }
    let started = Instant::now();
    let allowed = if word.chars().count() <= 4 { 1 } else { 2 };
    let fits = |found: &String| distance(word, found) <= allowed && !found.contains([' ', '-']);
    let best = dictionaries.iter().find_map(|dictionary| {
        let mut found = Vec::new();
        dictionary.suggest(word, &mut found);
        found.into_iter().find(|f| is_arabic(f) == is_arabic(word) && fits(f))
    });
    debug!(ms = started.elapsed().as_millis() as u64, useful = best.is_some(), "spelling");
    let best = best?;
    let right = Choice { text: format!("{best}{tail}"), label: best, ..Default::default() };
    let label = format!("Add “{word}” to dictionary");
    let learn = Choice { label, text: word.to_owned(), learn: true, ..Default::default() };
    Aid::new(Kind::Typo, &format!("{word}{tail}"), vec![right, learn])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrections() {
        let words = "8\nI\nthe\nreceive\nletter\nthis\nwill\nyour\ntomorrow\n";
        let dictionary = Dictionary::new("SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\nREP 1\nREP ie ei\n", words).unwrap();
        let own = ["kammil".to_owned()].into();
        let fix = |before: &str| {
            correct(std::slice::from_ref(&dictionary), &own, before).map(|a| (a.old, a.choices[0].text.clone()))
        };
        assert_eq!(fix("I will recieve "), Some(("recieve ".into(), "receive ".into())));
        assert_eq!(fix("Your lettr, "), Some(("lettr, ".into(), "letter, ".into())));
        assert_eq!(fix("I will receive "), None);
        assert_eq!((fix("this Kammil "), fix("the kammil, ")), (None, None), "learned");
        assert_eq!(
            fix("I will recive your lettr tomorow, "),
            Some(("tomorow, ".into(), "tomorrow, ".into())),
            "typo after typo"
        );
        assert_eq!(fix("Ich habe deinen lettr "), None, "another language");
        assert_eq!(correct(&[], &own, "recieve "), None);
    }
}
