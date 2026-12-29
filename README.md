<div align="center">

# Kammil · كمّل

**AI autocomplete at your caret, in every app on Linux.**

[![CI](https://github.com/abdulrahman1s/kammil/actions/workflows/ci.yml/badge.svg)](https://github.com/abdulrahman1s/kammil/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<img src="docs/demo.gif" width="800" alt="Typing with Kammil: hints are accepted with Tab, a misspelt word is corrected, an emoji is inserted, and an Arabic greeting is completed">

</div>

Kammil shows a grey hint while you type; press Tab to take the next word. The
AI runs on your own computer by default. The name is Arabic for "continue".

> [!NOTE]
> Early development. It is made for [niri](https://github.com/YaLTeR/niri)
> first.

## What it does

| | |
|---|---|
| **Completes as you type**, word by word or all at once. Keep typing and the hint follows. | <img src="docs/hint.png" width="380" alt="Hint after the caret"> |
| **Works in the middle of a sentence.** The hint moves below the line, so it covers nothing. | <img src="docs/inside.png" width="380" alt="Hint below the line"> |
| **Fixes typing mistakes** when you finish a word. | <img src="docs/typo.png" width="380" alt="recieve is corrected to receive"> |
| **Finds the right word.** Select one and press a number to swap it. | <img src="docs/words.png" width="380" alt="Numbered other words for important"> |
| **Writes Arabic too**, and Arabic mixed with English, in fields of either direction. | <img src="docs/arabic.png" width="380" alt="An Arabic hint to the left of the caret"> |
| **Inserts emoji.** Type `:` and the start of a name. | <img src="docs/emoji.png" width="380" alt="List of emoji for :smil"> |

It can also learn your style from what you write (off by default), follow your
own instructions for all apps or a single one, or only finish the current word.

## Keys

| Key | While something is showing |
|---|---|
| <kbd>Tab</kbd> | takes the next word, or applies what is offered |
| <kbd>`</kbd> or <kbd>Shift</kbd>+<kbd>Tab</kbd> | takes the whole hint |
| <kbd>↑</kbd> <kbd>↓</kbd> | choose from a list |
| <kbd>1</kbd> … <kbd>5</kbd> | swap the selected word |
| <kbd>Esc</kbd> | closes it and pauses for a few seconds |

At any other time these keys do what they always do. Tab, ` and Esc can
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

## Install

There are packages for Debian 13, Ubuntu 26.04, Fedora, openSUSE Tumbleweed and
Arch, and a module for NixOS. **[Installation guide](docs/install.md)**

On NixOS, add the flake and:

```nix
services.kammil.enable = true;
```

Instead of a model on your computer you can use Anthropic, or any service with
OpenAI's API (OpenAI, OpenRouter, Groq, Ollama).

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
nix develop                # compiler, libraries and the test desktop
cargo build
cargo test                 # unit tests
scripts/e2e                # hints, keys, passwords, crashes
tests/aids.sh              # emoji, corrections, other words
tests/arabic.sh            # right-to-left and mixed text
tests/settings.sh          # settings window, statistics, history
```

The desktop tests type real keys into a private niri inside a headless Sway and
leave your own desktop alone. `SOFTWARE=1` runs them without a graphics card, as
CI does. `scripts/bb` builds on another machine over SSH, and `docs/record-demo`
records the animation above.

To release, change `version` in `Cargo.toml` and push a tag with that version,
such as `v0.2.0`. A workflow then tests everything, builds a package for each
distro, installs it on a clean system, and publishes the release.

## License

[MIT](LICENSE)
