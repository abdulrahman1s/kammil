//! The settings file, shared by the daemon and the settings app.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    /// Told to the AI for every app, e.g. "British spelling, friendly tone."
    pub instructions: String,
    /// Count accepted words per day.
    pub statistics: bool,
    /// Keep what is written, encrypted. Whether the AI gets to see it is up to
    /// `context.history`.
    pub collect: bool,
    /// Words that are never wrong.
    pub dictionary: BTreeSet<String>,
    pub keys: Keys,
    pub writing: Writing,
    pub ai: Ai,
    pub context: Context,
    /// Phrases by the shortcut that is typed for them.
    pub replacements: BTreeMap<String, String>,
    /// By app ID, as `niri msg windows` shows it.
    pub apps: BTreeMap<String, App>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub accept_word: String,
    pub accept_all: String,
    pub dismiss: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Writing {
    /// Offer corrections of misspelt words.
    pub typos: bool,
    /// Offer emoji for `:shortcode`.
    pub emoji: bool,
    /// Offer the phrase for one of the shortcuts in `replacements`.
    pub replacements: bool,
    /// Offer other words for a selected one.
    pub synonyms: bool,
    /// Hints also where text follows the caret.
    pub inside: bool,
    /// Hints only finish the word being typed.
    pub only_word: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    #[default]
    Local,
    OpenAi,
    Anthropic,
}

impl Service {
    pub fn is_cloud(self) -> bool {
        self != Self::Local
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    pub service: Service,
    /// A GGUF file with a base model.
    pub model: PathBuf,
    pub llama_server: PathBuf,
    /// The local model leaves memory after this many idle minutes.
    pub idle_minutes: u64,
    /// The address of a service with OpenAI's API, up to the version.
    pub openai_url: String,
    pub openai_model: String,
    pub claude_model: String,
}

/// What the AI may see besides the text field. Cloud services get only what is
/// also allowed by the matching `cloud_` switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Context {
    pub window: bool,
    pub screen: bool,
    pub clipboard: bool,
    pub history: bool,
    pub cloud_window: bool,
    pub cloud_screen: bool,
    pub cloud_clipboard: bool,
    pub cloud_history: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    /// Unset means the default for this app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Never keep what is written here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    /// These differ here from what `writing` says for all apps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typos: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacements: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synonyms: Option<bool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            instructions: String::new(),
            statistics: true,
            collect: false,
            dictionary: BTreeSet::new(),
            keys: Keys::default(),
            writing: Writing::default(),
            ai: Ai::default(),
            context: Context::default(),
            replacements: BTreeMap::new(),
            apps: BTreeMap::new(),
        }
    }
}

impl Default for Keys {
    fn default() -> Self {
        Self { accept_word: "Tab".into(), accept_all: "grave".into(), dismiss: "Escape".into() }
    }
}

impl Default for Writing {
    fn default() -> Self {
        Self { typos: true, emoji: true, replacements: true, synonyms: true, inside: true, only_word: false }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self {
            service: Service::Local,
            model: PathBuf::new(),
            llama_server: "llama-server".into(),
            idle_minutes: 10,
            openai_url: "https://api.openai.com/v1".into(),
            openai_model: String::new(),
            claude_model: "claude-haiku-5-5".into(),
        }
    }
}

impl Default for Context {
    fn default() -> Self {
        Self {
            window: true,
            screen: false,
            clipboard: false,
            history: false,
            cloud_window: false,
            cloud_screen: false,
            cloud_clipboard: false,
            cloud_history: false,
        }
    }
}

/// Password managers are never read, whatever the settings say.
const NEVER: &[&str] =
    &["keepass", "bitwarden", "1password", "enpass", "seahorse", "pinentry", "org.gnome.world.secrets"];
/// Off until switched on: they do not share their text, or a shell runs in them.
const OFF: &[&str] =
    &["ghostty", "kitty", "foot", "alacritty", "wezterm", "xterm", "konsole", "ptyxis", "gnome.terminal"];

fn listed(list: &[&str], app_id: &str) -> bool {
    let id = app_id.to_lowercase();
    list.iter().any(|name| id.contains(name))
}

impl Config {
    pub fn allows(&self, app_id: &str) -> bool {
        let chosen = self.apps.get(app_id).and_then(|app| app.enabled);
        self.enabled && !Self::never(app_id) && chosen.unwrap_or(Self::on_by_default(app_id))
    }

    /// The help that this app gets.
    pub fn writing(&self, app_id: &str) -> Writing {
        let mut writing = self.writing.clone();
        if let Some(app) = self.apps.get(app_id) {
            writing.typos = app.typos.unwrap_or(writing.typos);
            writing.emoji = app.emoji.unwrap_or(writing.emoji);
            writing.replacements = app.replacements.unwrap_or(writing.replacements);
            writing.synonyms = app.synonyms.unwrap_or(writing.synonyms);
        }
        writing
    }

    pub fn never(app_id: &str) -> bool {
        listed(NEVER, app_id)
    }

    pub fn on_by_default(app_id: &str) -> bool {
        !listed(OFF, app_id)
    }

    /// Changes one app, and forgets it when nothing differs from the default.
    pub fn edit_app(&mut self, app_id: &str, change: impl FnOnce(&mut App)) {
        let app = self.apps.entry(app_id.to_owned()).or_default();
        change(app);
        if app.enabled == Some(Self::on_by_default(app_id)) {
            app.enabled = None;
        }
        if *app == App::default() {
            self.apps.remove(app_id);
        }
    }

    pub fn collects(&self, app_id: &str) -> bool {
        self.collect && self.allows(app_id) && !self.apps.get(app_id).is_some_and(|app| app.private)
    }

    pub fn path() -> PathBuf {
        folder("XDG_CONFIG_HOME", ".config").join("config.toml")
    }

    /// A missing file means the defaults.
    pub fn load(path: &Path) -> Result<Self, String> {
        read(path)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        replace(path, &toml::to_string_pretty(self).map_err(std::io::Error::other)?)
    }
}

pub fn data_folder() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share")
}

/// Our folder in the one that `variable` names, or in `~/default`.
fn folder(variable: &str, default: &str) -> PathBuf {
    let base = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(default)).join("kammil")
}

pub(crate) fn read<T: Default + serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Replaces the file in one step, so that a reader never sees half of it.
pub(crate) fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    // A link, as dotfile setups use, is kept and its target replaced.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let temporary = path.with_extension("toml.new");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps() {
        let mut c = Config::default();
        assert!(c.allows("brave-origin") && c.allows("org.gnome.TextEditor"));
        assert!(!c.allows("com.mitchellh.ghostty") && !c.allows("org.keepassxc.KeePassXC"));
        let on = App { enabled: Some(true), ..Default::default() };
        c.apps.insert("com.mitchellh.ghostty".into(), on.clone());
        c.apps.insert("org.keepassxc.KeePassXC".into(), on);
        assert!(c.allows("com.mitchellh.ghostty") && !c.allows("org.keepassxc.KeePassXC"));
        c.collect = true;
        assert!(c.collects("brave-origin") && !c.collects("org.keepassxc.KeePassXC"));
        c.apps.insert("brave-origin".into(), App { private: true, ..Default::default() });
        assert!(c.allows("brave-origin") && !c.collects("brave-origin"));
        c.edit_app("brave-origin", |app| app.private = false);
        assert!(!c.apps.contains_key("brave-origin"));
        c.edit_app("zed", |app| (app.typos, app.synonyms) = (Some(false), Some(true)));
        c.writing.synonyms = false;
        let (here, there) = (c.writing("zed"), c.writing("mail"));
        assert_eq!((here.typos, here.emoji, here.synonyms), (false, true, true));
        assert_eq!(there, c.writing);
        c.edit_app("zed", |app| (app.typos, app.synonyms) = (None, None));
        assert!(!c.apps.contains_key("zed"));
        c.enabled = false;
        assert!(!c.allows("brave-origin"));
    }

    #[test]
    fn saved_and_loaded() {
        let folder = std::env::temp_dir().join(format!("kammil-test-{}", std::process::id()));
        let path = folder.join("a/config.toml");
        assert_eq!(Config::load(&path), Ok(Config::default()));
        let mut c = Config { instructions: "أسلوب ودي".into(), ..Default::default() };
        c.ai.service = Service::Anthropic;
        c.apps.insert(
            "x.y".into(),
            App {
                enabled: Some(false),
                private: true,
                instructions: "short".into(),
                emoji: Some(false),
                ..Default::default()
            },
        );
        c.dictionary.insert("كمّل".into());
        c.replacements.insert("omw".into(), "On my way!".into());
        c.replacements.insert(":ش \"".into(), "شكرًا = 'ok'\n\n\"Omar\"\n".into());
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path), Ok(c));
        std::fs::write(&path, "[keys]\naccept_word = 'Right'\n").unwrap();
        let c = Config::load(&path).unwrap();
        assert_eq!((c.keys.accept_word.as_str(), c.keys.dismiss.as_str()), ("Right", "Escape"));
        std::fs::write(&path, "enabled = 'maybe'").unwrap();
        assert!(Config::load(&path).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
