//! What this computer can run.

use std::{path::Path, process::Command};

use anyhow::{Context, Result};

use crate::models::{MODELS, Model};

/// A graphics card, as llama.cpp sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub memory: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hardware {
    /// The best one with memory of its own.
    pub card: Option<Card>,
    pub memory: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Good,
    /// Little room is left for games and other programs.
    Tight,
    /// Without a graphics card of its own memory, larger models lag behind.
    Slow,
    TooBig,
}

/// Asks llama-server, which knows the cards of every maker.
pub fn cards(llama_server: &Path) -> Result<Vec<Card>> {
    let output = Command::new(llama_server).arg("--list-devices").output().context("starting llama-server")?;
    Ok(parse(&String::from_utf8_lossy(&output.stdout), &String::from_utf8_lossy(&output.stderr)))
}

/// Lines such as `  Vulkan0: NVIDIA GeForce RTX 5090 (32607 MiB, 25120 MiB free)`.
fn parse(stdout: &str, stderr: &str) -> Vec<Card> {
    let card = |line: &str| {
        let (name, memory) = line.strip_prefix("  ")?.split_once(": ")?.1.rsplit_once(" (")?;
        let memory: u64 = memory.split_once(" MiB, ")?.0.parse().ok()?;
        Some(Card { name: name.trim().to_owned(), memory: memory << 20 })
    };
    stdout.lines().chain(stderr.lines()).filter_map(card).collect()
}

/// Graphics inside the processor count the computer's own memory as theirs, but
/// it is slow. Nothing tells them apart except the name.
fn is_separate(name: &str) -> bool {
    let name = name.to_lowercase();
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    if name.contains("llvmpipe") || name.contains("radeon graphics") {
        return false;
    }
    if name.contains("intel") {
        // Arc A770 and B580 are cards; "Arc Graphics" and "Arc 140V" are not.
        return words.any(|w| {
            w.strip_prefix(['a', 'b']).is_some_and(|n| n.len() >= 3 && n.starts_with(|c: char| c.is_ascii_digit()))
        });
    }
    // Radeon 780M is inside a processor, RX 7600M a card in a laptop.
    !name.contains("radeon")
        || name.contains(" rx ")
        || !words.any(|w| w.len() == 4 && w.strip_suffix('m').is_some_and(|n| n.parse::<u32>().is_ok()))
}

impl Hardware {
    pub fn new(cards: Vec<Card>) -> Self {
        let card = cards.into_iter().filter(|card| is_separate(&card.name)).max_by_key(|card| card.memory);
        let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let kilobytes =
            info.lines().find_map(|line| line.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse().ok());
        Self { card, memory: kilobytes.unwrap_or(0u64) << 10 }
    }

    pub fn fit(&self, model: &Model) -> Fit {
        let needed = model.memory();
        match &self.card {
            Some(card) if needed <= card.memory / 100 * 55 => Fit::Good,
            Some(card) if needed <= card.memory / 100 * 90 => Fit::Tight,
            Some(_) => Fit::TooBig,
            None if needed > self.memory / 2 => Fit::TooBig,
            None if model.light => Fit::Good,
            None => Fit::Slow,
        }
    }

    /// The best model that runs well and leaves room for everything else.
    pub fn recommended(&self) -> &'static Model {
        MODELS.iter().filter(|m| self.fit(m) == Fit::Good).max_by_key(|m| m.score()).unwrap_or(&MODELS[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_llama_server_lists() {
        let text = "Available devices:\n  Vulkan0: NVIDIA GeForce RTX 5090 (32607 MiB, 25120 MiB free)\n  \
                    Vulkan1: AMD Radeon 780M Graphics (RADV PHOENIX) (15990 MiB, 15000 MiB free)\n";
        let cards = parse(text, "load_backend: loaded CPU backend\n");
        assert_eq!(cards[0], Card { name: "NVIDIA GeForce RTX 5090".into(), memory: 32607 << 20 });
        assert_eq!(cards[1].name, "AMD Radeon 780M Graphics (RADV PHOENIX)");
        assert_eq!(parse("Available devices:\n  (none)\n", ""), []);
    }

    #[test]
    fn graphics_inside_the_processor_are_not_a_card() {
        for name in [
            "NVIDIA GeForce RTX 5090",
            "AMD Radeon RX 7900 XTX (RADV NAVI31)",
            "AMD Radeon RX 7600M XT (RADV NAVI33)",
            "Intel(R) Arc(tm) A770 Graphics (DG2)",
            "Intel(R) Arc(tm) B580 Graphics (BMG G21)",
        ] {
            assert!(is_separate(name), "{name}");
        }
        for name in [
            "AMD Radeon 780M Graphics (RADV PHOENIX)",
            "AMD Radeon Graphics (RADV RENOIR)",
            "Intel(R) UHD Graphics 770 (ADL-S GT1)",
            "Intel(R) Arc(tm) Graphics (MTL)",
            "llvmpipe (LLVM 21.1.0, 256 bits)",
        ] {
            assert!(!is_separate(name), "{name}");
        }
    }

    #[test]
    fn recommends_what_fits() {
        let with = |gigabytes: u64| Hardware {
            card: Some(Card { name: "card".into(), memory: gigabytes << 30 }),
            memory: 32 << 30,
        };
        let without = Hardware { card: None, memory: 16 << 30 };
        assert!(without.recommended().light);
        let mut last = 0;
        for gigabytes in [2, 4, 8, 12, 16, 24, 32] {
            let model = with(gigabytes).recommended();
            assert!(model.score() >= last, "{gigabytes} GB: {}", model.name);
            assert!(model.memory() < gigabytes << 30);
            last = model.score();
        }
    }
}
