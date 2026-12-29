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
cargo test                 # unit tests
scripts/e2e                # hints, keys, passwords, crashes
tests/aids.sh              # emoji, corrections, other words
tests/arabic.sh            # right-to-left and mixed text
tests/settings.sh          # settings window, statistics, history
tests/models.sh            # models page, pausing and resuming a download
```

The desktop tests type real keys into a private niri inside a headless Sway and
leave your own desktop alone. `SOFTWARE=1` runs them without a graphics card, as
CI does. `scripts/bb` builds on another machine over SSH, and `docs/record-demo`
records the animation above.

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
