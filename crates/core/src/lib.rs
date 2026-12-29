//! Everything about suggestions that needs no I/O.

pub mod aids;
mod complete;
pub mod config;
mod controller;
pub mod direction;
pub mod journal;
pub mod stats;
mod text;

pub use complete::{Prompt, document, first_sentence, hint, introduction};
pub use config::Config;
pub use controller::{Action, Binding, Bindings, Controller, Field, Key, Mods, Response};
pub use text::{appended, first_word, mostly_arabic};
