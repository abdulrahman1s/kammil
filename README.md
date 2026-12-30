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
| **Expands your own shortcuts.** Type `omw` and press Tab for "On my way!". Phrases can have several lines, the date, the clipboard and a place for the caret. | |

It can also learn your style from what you write (off by default), follow your
own instructions for all apps or a single one, or only finish the current word.
Names it takes for mistakes can go into your dictionary, and each kind of help
can be off in some apps, such as corrections in a code editor.

Switch on **Text around the field** to let it read what the window shows, such
as the message you are answering. Its hints then fit the conversation.

## Keys

| Key | While something is showing |
|---|---|
| <kbd>Tab</kbd> | takes the next word, or applies what is offered |
| <kbd>`</kbd> or <kbd>Shift</kbd>+<kbd>Tab</kbd> | takes the whole hint |
| <kbd>↑</kbd> <kbd>↓</kbd> or the mouse | choose from a list |
| <kbd>1</kbd> … <kbd>5</kbd> | swap the selected word |
| <kbd>Backspace</kbd> | right after a correction or a phrase: brings back what you typed (Firefox may just erase a letter) |
| <kbd>Esc</kbd> | closes it and pauses for a few seconds |

At any other time these keys do what they always do. Tab, ` and Esc can
be changed in the settings.

## Settings

<img src="docs/statistics.png" alt="Statistics page with a bar chart of accepted words per day">

<details>
<summary>Models: picks one that suits your computer</summary>
<img src="docs/models.png" alt="Models page: one recommended for the graphics card, and others with their quality and speed">
</details>

<details>
<summary>Personalization</summary>
<img src="docs/personalization.png" alt="Personalization page with typing history and custom instructions">
</details>

### Phrases

| In a phrase | Becomes |
|---|---|
| `{date}`, `{time}` | 2026-12-30, 14:05 |
| `{date:%d/%m/%Y}` | 30/12/2026, or any other [format](https://docs.rs/jiff/latest/jiff/fmt/strtime/index.html) |
| `{clipboard}` | the text you copied last |
| `{cursor}` | nothing; you go on writing there |

## Privacy

- With a local model, nothing you type leaves your computer. There is no telemetry.
- Cloud services are optional. They get the text near the caret and your
  instructions; the window title, the text around the field and earlier writing only if you
  allow each.
- Password fields and password managers are never read.
- The clipboard is read only when you type a shortcut whose phrase has `{clipboard}`,
  and never when a password manager marked it as secret.
- The text around the field is off by default. When on, it is read when
  you go to a field or begin something new there. It is never saved, and other
  fields and hidden parts are left out.
- Typing history is off by default. When on, it is encrypted, with the key in
  your system keyring.
- Statistics are numbers per day, never text.

## Where it works

Kammil is a Wayland input method, so apps need no plugin, but they have to
support Wayland text input.

Hints come only while you write. Copying, pasting, erasing, selecting or moving
around in a text brings none, and neither do fields for passwords, e-mail
addresses, numbers and dates. When a local model is unsure how your text goes
on, it shows nothing instead of a wrong guess.

| App | Works |
|---|---|
| GTK 4 apps, GNOME Text Editor | yes |
| Chromium, Brave | yes |
| Firefox | yes; the hint can sit a letter too far left |
| Zed, Ghostty | no: they do not share their text |
| Apps running through XWayland | no |

For the text around the field, Chromium and Brave need either a
[small extension](docs/install.md#chromium-and-brave) or to be started with
`--force-renderer-accessibility=complete`. GTK apps and Firefox need nothing.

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

A model file of your own has to be a *base* model, often with "base" in its name.
Chat models, also called "it" or "instruct", are made to answer: they tend to
talk about your text instead of continuing it. All models in the app's list fit.

## License

[MIT](LICENSE). To build it yourself or help, see [Development](docs/development.md).
