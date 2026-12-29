//! Models known to work well here: base models, which continue a text. Chat
//! models work less well.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Gemma,
    Qwen,
}

/// One file to download.
#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub family: Family,
    /// A few words for the list.
    pub short: &'static str,
    /// One or two sentences for when it is the recommended one.
    pub about: &'static str,
    /// Names one exact version, so that the checksum stays right.
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// Quick enough without a graphics card.
    pub light: bool,
    /// Of 100 next words, how many the first guess got right in our test.
    /// `docs/development.md` tells how that was measured.
    pub english: u8,
    pub arabic: u8,
    /// From 1 to 5, by the time the same test took.
    pub speed: u8,
}

/// Whether a file has the name of a chat model. Those talk about a text instead
/// of continuing it: in 26 of 302 hints, a base model in 1.
pub fn chats(file: &Path) -> bool {
    let name = file.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let part = |word: &str| name.split(|c: char| !c.is_alphanumeric()).any(|part| part == word);
    let tuned = ["instruct", "chat", "uncensored", "abliterated", "heretic", "assistant", "distill"];
    !part("base") && !part("pt") && (part("it") || tuned.iter().any(|word| name.contains(word)))
}

impl Family {
    pub fn maker(self) -> &'static str {
        match self {
            Self::Gemma => "Google",
            Self::Qwen => "Alibaba",
        }
    }
}

impl Model {
    /// About what it takes in memory: the file, and room for the text.
    pub fn memory(&self) -> u64 {
        self.size + self.size / 20 + (200 << 20)
    }

    pub fn score(&self) -> u32 {
        u32::from(self.english) + u32::from(self.arabic)
    }

    /// From 1 to 5, for the list.
    pub fn quality(&self) -> u8 {
        match self.score() {
            ..62 => 1,
            62..67 => 2,
            67..74 => 3,
            74..82 => 4,
            _ => 5,
        }
    }
}

/// From small to large. Those that another one beat in both quality and speed are
/// not here. Smaller files of Gemma 4 E4B (Q4) exist, but guessed far worse.
pub const MODELS: &[Model] = &[
    Model {
        name: "Gemma 3 1B",
        family: Family::Gemma,
        short: "The quickest",
        about: "Small and very quick, so it keeps up with your typing even without a graphics card. Good at common phrases in many languages.",
        url: "https://huggingface.co/mradermacher/gemma-3-1b-pt-GGUF/resolve/7b7786c254d101d73b3a231fa84fb72c0a2c518a/gemma-3-1b-pt.Q8_0.gguf",
        size: 1_069_304_992,
        sha256: "af49b02916c81acd449f7728c51dbca682cc67f34e6ffcfd4c14c4721a3a0805",
        light: true,
        english: 42,
        arabic: 27,
        speed: 5,
    },
    Model {
        name: "Qwen3.5 2B",
        family: Family::Qwen,
        short: "Small, better at English",
        about: "Small and quick. In the middle of a sentence it also minds what comes after the caret. Better at English than Arabic.",
        url: "https://huggingface.co/mradermacher/Qwen3.5-2B-Base-GGUF/resolve/85875686059c8887714b9cfbe4f091efc5484a2d/Qwen3.5-2B-Base.Q6_K.gguf",
        size: 1_556_391_040,
        sha256: "00d23f045e9bba59747b58573dc1c3b035dc2c3c266c6d06a18e405aa2421524",
        light: false,
        english: 44,
        arabic: 21,
        speed: 3,
    },
    Model {
        name: "Qwen3 4B",
        family: Family::Qwen,
        short: "Strong English, still quick",
        about: "Strong English for its size, and still quick. In the middle of a sentence it also minds what comes after the caret.",
        url: "https://huggingface.co/mradermacher/Qwen3-4B-Base-GGUF/resolve/ce314c106205af8647443c3e06009e349ef1eec6/Qwen3-4B-Base.Q6_K.gguf",
        size: 3_306_261_216,
        sha256: "bbdab7d0668c0319116413caa0990e5d98a1f64cd6d41bc1ec608eb0d25f55dd",
        light: false,
        english: 47,
        arabic: 28,
        speed: 4,
    },
    Model {
        name: "Gemma 4 E2B",
        family: Family::Gemma,
        short: "Quick, in many languages",
        about: "Quick and at home in many languages. A good all-rounder for smaller graphics cards.",
        url: "https://huggingface.co/mradermacher/gemma-4-E2B-GGUF/resolve/8ac9604b5142320322af3b5dc0ab411ddff89343/gemma-4-E2B.Q4_K_M.gguf",
        size: 3_427_861_984,
        sha256: "389c868898bffed97fd178646f88562cafecc6f60983a636bac53b131fd068a2",
        light: false,
        english: 44,
        arabic: 27,
        speed: 4,
    },
    Model {
        name: "Qwen3 8B",
        family: Family::Qwen,
        short: "Excellent English",
        about: "Excellent English and good Arabic. In the middle of a sentence it also minds what comes after the caret.",
        url: "https://huggingface.co/mradermacher/Qwen3-8B-Base-GGUF/resolve/11c0eaa7581c2cedab123814f676ff44da1bc7b0/Qwen3-8B-Base.Q4_K_M.gguf",
        size: 5_027_783_936,
        sha256: "5ff977770694e6792210e48575461859f0fe99f8e349cdefba0a8f670b5d02c7",
        light: false,
        english: 49,
        arabic: 30,
        speed: 3,
    },
    Model {
        name: "Qwen3.5 9B",
        family: Family::Qwen,
        short: "Excellent, takes its time",
        about: "Excellent English and very good Arabic, for a quick graphics card. In the middle of a sentence it also minds what comes after the caret.",
        url: "https://huggingface.co/mradermacher/Qwen3.5-9B-Base-GGUF/resolve/a750a7d23db1f1f0915476039b5fc71ce85d85eb/Qwen3.5-9B-Base.Q4_K_M.gguf",
        size: 5_629_109_312,
        sha256: "4171d5fec62a373744ca4f01ec9e2378c092a65f480c039e9c679d910351fda2",
        light: false,
        english: 49,
        arabic: 34,
        speed: 2,
    },
    Model {
        name: "Gemma 4 E4B",
        family: Family::Gemma,
        short: "Excellent, small for that",
        about: "Excellent in English and Arabic, dialects and mixed text included. It comes close to the largest model with half the memory.",
        url: "https://huggingface.co/ggml-org/gemma-4-E4B-GGUF/resolve/97c26af6b85cd7d6d86bc3e0f9f4dcc00ed64d6b/gemma-4-E4B-Q8_0.gguf",
        size: 8_031_218_528,
        sha256: "c217f77ae4a68e6cedc3ca7c28524b644491f9ae4bec06952f653a56371bcb85",
        light: false,
        english: 49,
        arabic: 36,
        speed: 3,
    },
    Model {
        name: "Gemma 4 26B",
        family: Family::Gemma,
        short: "The best Arabic",
        about: "The best Arabic of all, dialects and mixed text included, and excellent English. Only a part of it works on each word, so it is quick for its size.",
        url: "https://huggingface.co/mradermacher/gemma-4-26B-A4B-GGUF/resolve/6be9dc57c4d9b28a01abce61a2e8293bb11b55d9/gemma-4-26B-A4B.Q4_K_M.gguf",
        size: 16_795_999_232,
        sha256: "5049347370bb87ebfe4cb65a7588ff6cdd945c456f951256ced8ea203b5572a7",
        light: false,
        english: 47,
        arabic: 40,
        speed: 3,
    },
];

#[cfg(test)]
mod chat_tests {
    use super::*;

    #[test]
    fn the_list_has_no_chat_models() {
        for model in MODELS {
            assert!(!chats(&model.path()), "{}", model.name);
        }
    }

    #[test]
    fn chat_models_by_name() {
        for name in ["gemma-3-1b-it.Q8_0.gguf", "Qwen3-8B-Instruct.gguf", "Gemma-4-E4B-Uncensored-X-Q8_K_P.gguf"] {
            assert!(chats(Path::new(name)), "{name}");
        }
        for name in ["gemma-3-1b-pt.Q8_0.gguf", "Qwen3.5-2B-Base.Q6_K.gguf", "white-italian.gguf"] {
            assert!(!chats(Path::new(name)), "{name}");
        }
        for model in MODELS {
            assert!(!chats(Path::new(model.url.rsplit('/').next().unwrap())), "{}", model.name);
        }
    }
}
