<div align="center">

# Kammil · كمّل

**AI autocomplete at your caret, in every app on Linux.**

[![CI](https://github.com/abdulrahman1s/kammil/actions/workflows/ci.yml/badge.svg)](https://github.com/abdulrahman1s/kammil/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<img src="docs/hint.png" width="560" alt="Grey text after the caret continues the word Hello">

</div>

Kammil shows a grey hint while you type; press Tab to take the next word. The
AI runs on your own computer by default. The name is Arabic for "continue".

> [!NOTE]
> Early development. It is made for [niri](https://github.com/YaLTeR/niri)
> first and is not packaged yet.

## What it does

| | |
|---|---|
| **Completes as you type**, word by word or all at once. Keep typing and the hint follows. | <img src="docs/hint.png" width="380" alt="Hint after the caret"> |
| **Works in the middle of a sentence.** The hint moves below the line, so it covers nothing. | <img src="docs/inside.png" width="380" alt="Hint below the line"> |
| **Fixes typing mistakes** when you finish a word. | <img src="docs/typo.png" width="380" alt="recieve is corrected to receive"> |
| **Finds the right word.** Select one and press a number to swap it. | <img src="docs/words.png" width="380" alt="Numbered other words for important"> |
| **Inserts emoji.** Type `:` and the start of a name. | <img src="docs/emoji.png" width="380" alt="List of emoji for :smil"> |

It can also learn your style from what you write (off by default), follow your
own instructions for all apps or a single one, or only finish the current word.

## Keys

| Key | While something is showing |
|---|---|
| <kbd>Tab</kbd> | takes the next word, or applies what is offered |
| <kbd>`</kbd> | takes the whole hint |
| <kbd>↑</kbd> <kbd>↓</kbd> | choose from a list |
| <kbd>1</kbd> … <kbd>5</kbd> | swap the selected word |
| <kbd>Esc</kbd> | closes it and pauses for a few seconds |

At any other time these keys do what they always do. The first two and Esc can
be changed in the settings.

## Settings

<img src="docs/statistics.png" alt="Statistics page with a bar chart of accepted words per day">

<details>
<summary>Personalization</summary>
<img src="docs/personalization.png" alt="Personalization page with typing history and custom instructions">
</details>

## Privacy

- With a local model, nothing you type leaves your computer. There is no telemetry.
- Cloud services are optional. They get the text near the caret and your
  instructions; the window title and earlier writing only if you allow each.
- Password fields and password managers are never read.
- Typing history is off by default. When on, it is encrypted, with the key in
  your system keyring.
- Statistics are numbers per day, never text.

## Where it works

Kammil is a Wayland input method, so apps need no plugin, but they have to
support Wayland text input.

| App | Works |
|---|---|
| GTK 4 apps, GNOME Text Editor | yes |
| Chromium, Brave | yes |
| Firefox | not tested yet |
| Zed, Ghostty | no: they do not share their text |
| Apps running through XWayland | no |

Only one input method can run at a time, so it does not run beside fcitx5 or IBus.

## Try it

You need [Nix](https://nixos.org/download/), niri, `llama-server` from
[llama.cpp](https://github.com/ggml-org/llama.cpp), and a *base* model as a GGUF
file, such as
[Qwen3.5-2B-Base](https://huggingface.co/mradermacher/Qwen3.5-2B-Base-GGUF).

```sh
nix develop
cargo build --release
target/release/kammil-app setup &   # choose the model
target/release/kammil-daemon
```

Instead of a local model you can use Anthropic, or any service with OpenAI's
API (OpenAI, OpenRouter, Groq, Ollama).

## Development

```mermaid
flowchart LR
  App[Focused app] <-->|text input| Niri[niri]
  Niri <-->|input method| D[kammil-daemon]
  D --> P[Hint at the caret]
  D <--> L[llama-server]
  D <-.->|optional| C[Cloud API]
  G[kammil-app] <-->|D-Bus| D
```

| Crate | Holds |
|---|---|
| `core` | every decision, without I/O: hints, aids, prompts, settings, statistics |
| `engine` | llama-server, OpenAI-compatible services, Anthropic |
| `vault` | API keys and the encrypted typing history |
| `daemon` | the input method, drawing, D-Bus and the tray |
| `app` | the settings window (GTK 4, libadwaita) |
| `testkit` | programs for the desktop tests |

```sh
cargo test                 # unit tests
scripts/e2e                # hints, keys, passwords, crashes
tests/aids.sh              # emoji, corrections, other words
tests/settings.sh          # settings window, statistics, history
```

The desktop tests type real keys into a private niri inside a headless Sway and
leave your own desktop alone. `SOFTWARE=1` runs them without a graphics card, as
CI does. `scripts/bb` builds on another machine over SSH.

## License

[MIT](LICENSE)
