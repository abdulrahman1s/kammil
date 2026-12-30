# Development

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
cargo test                 # unit tests, and random text and events
scripts/e2e                # hints, keys, passwords, crashes
tests/aids.sh              # emoji, corrections, other words, shortcuts, undo, dictionary
tests/arabic.sh            # right-to-left and mixed text
tests/settings.sh          # settings window, statistics, history
tests/models.sh            # models page, pausing and resuming a download
tests/usecases.sh local    # two windows, undo, Esc, an AI that crashes
tests/usecases.sh cloud    # a service that is slow or fails, and what it is sent
tests/screen.sh            # the text around the field, and what stays private
nix develop .#apps -c tests/realapps.sh firefox   # or chromium, editor
nix develop .#apps -c tests/screen.sh firefox     # or chromium, extension
```

The desktop tests type real keys into a private niri inside a headless Sway and
leave your own desktop alone. `SOFTWARE=1` runs them without a graphics card, as
CI does. `scripts/bb` builds on another machine over SSH, and `docs/record-demo`
records the animation above.

## Use cases

The desktop tests use a made-up AI, so they cannot tell whether hints are any
good. `tests/cases.toml` can: it describes what people write, where, and with
which settings. Each text is typed letter by letter with a real model, through
the same code as in the daemon, and every hint is checked: right language, one
line, nothing that only the model was told, no made-up links, no repetition. It
also counts how much typing Tab saves, and how many hints begin with the right
word.

```sh
cargo run --release -p kammil-engine --example cases -- llama-server MODEL.gguf
```

`--show` prints every hint, and a name runs one case. When a hint looks wrong in
daily use, add the situation to that file first, then fix it. CI runs them with
the smallest model.

### Unsure hints

llama-server tells how likely each token was. `sure_part` in `core/complete.rs`
cuts a hint where the model gets unsure, or drops it. The limits come from these
use cases, 2148 letters:

| Model | End of a word / next word / whole hint | Hints | Right | Typing saved |
|---|---|---|---|---|
| Gemma 4 E4B | 0.3 / 0.15 / 0.05 | 1779 | 63 % | 37 % |
| | **0.4 / 0.2 / 0.1** | 1615 | 68 % | 37 % |
| | 0.5 / 0.3 / 0.1 | 1522 | 69 % | 35 % |
| | 0.6 / 0.4 / 0.2 | 1308 | 74 % | 31 % |
| Qwen3.5 2B | **0.4 / 0.2 / 0.1** | 1512 | 70 % | 36 % |
| | 0.4 / 0.3 / 0.1 | 1458 | 72 % | 35 % |

A mark after a word is judged alone: "tomorrow" can be sure, and its question
mark not. For a word that is half typed, `begin` in `engine/llama.rs` looks for a
token that has all of its letters. Only the likeliest token would be wrong:
after " the" and "re" a model no longer knows the word "there".

Chat models are sure of nearly everything, so this helps them little (Gemma 4
E4B, chat: 52 % to 57 % right). Cloud services are not asked for likelihoods.

### Text around the field

`daemon/screen.rs` asks programs for it over AT-SPI, as a screen reader does. It
looks when a field gets the focus, and again when something new is begun there.
In the eight "seen:" cases (656 letters, Gemma 4 E4B) somebody answers a message:

| | Hints | Right | Typing saved |
|---|---|---|---|
| without the message (`--blind`) | 446 | 67 % | 31 % |
| with it | 555 | 74 % | 47 % |

Chromium shares nothing unless it is started with
`--force-renderer-accessibility=complete`, and a browser that runs as another user
cannot be asked at all. `browser/` is an extension that sends the same text to
`daemon/browser.rs` on 127.0.0.1:41877, which listens only while the feature is on
and hears only that extension. Another program could take the port while Kammil is
not running, and would then get that text.

Both leave out what stands beside the field and is at least half as tall as the
window, such as the list of all chats, and what is behind a dialog. The extension
also sees windows that a page draws without calling them dialogs. `tests/sites.sh`
tries it on the layouts of different kinds of sites.

Programs share their text only while `IsEnabled` of `org.a11y.Status` is set. The
daemon sets it, and takes it back when the switch is turned off.

## Models

The list is in `crates/engine/src/models.rs`. Its percentages come from
`scripts/score`: eleven texts written for this test are shown to a model word by
word, and its most likely next word is compared with the real one. "Arabic"
covers standard Arabic, Egyptian Arabic and Arabic mixed with English, 169 words
in all, so a few percent more or less mean little.

The best model that takes at most 55 % of the graphics card's memory is
recommended (`hardware.rs`).

## Release

Change `version` in `Cargo.toml` and push a tag with that version,
such as `v0.2.0`. A workflow then tests everything, builds a package for each
distro, installs it on a clean system, and publishes the release.
