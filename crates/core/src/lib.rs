//! Everything about suggestions that needs no I/O.

pub mod aids;
mod complete;
pub mod config;
mod context;
mod controller;
pub mod direction;
pub mod journal;
pub mod stats;
mod text;

pub use complete::{Piece, Prompt, document, first_sentence, hint, sure_part};
pub use config::Config;
pub use context::{Place, prompt, uses_history, uses_screen};
pub use controller::{Action, Binding, Bindings, Controller, Field, Key, Mods, Response};
pub use text::{appended, first_word, mostly_arabic};
