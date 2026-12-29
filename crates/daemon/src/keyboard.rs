//! The keyboard while we hold it: decodes keys and passes the rest on.

use std::{collections::HashSet, os::fd::OwnedFd};

use anyhow::{Context as _, Result};
use kammil_core::{Key, Mods};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use xkbcommon::xkb;

const XKB_V1: u32 = 1;

/// "Tab", "Ctrl+Right", "Shift+Tab"
pub fn parse(name: &str) -> Option<Key> {
    let mut mods = Mods::default();
    let mut parts: Vec<&str> = name.split('+').map(str::trim).collect();
    let key = parts.pop()?;
    for part in parts {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" => mods.alt = true,
            "shift" => mods.shift = true,
            "super" | "mod" => mods.logo = true,
            _ => return None,
        }
    }
    let mut sym = xkb::keysym_from_name(key, xkb::KEYSYM_CASE_INSENSITIVE);
    if mods.shift && sym == xkb::Keysym::Tab {
        sym = xkb::Keysym::ISO_Left_Tab; // what Shift+Tab types
    }
    (sym != xkb::Keysym::NoSymbol).then_some(Key { sym: sym.raw(), mods })
}

pub struct Keyboard {
    virtual_keyboard: ZwpVirtualKeyboardV1,
    context: xkb::Context,
    state: Option<xkb::State>,
    /// Keys whose press we used; their release must not reach the app either.
    pub swallowed: HashSet<u32>,
}

impl Keyboard {
    pub fn new(virtual_keyboard: ZwpVirtualKeyboardV1) -> Self {
        Self {
            virtual_keyboard,
            context: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            state: None,
            swallowed: HashSet::new(),
        }
    }

    pub fn keymap(&mut self, fd: OwnedFd, size: u32) -> Result<()> {
        use std::os::fd::AsFd;
        self.virtual_keyboard.keymap(XKB_V1, fd.as_fd(), size);
        // SAFETY: the compositor hands out a sealed, read-only keymap file.
        let keymap = unsafe {
            xkb::Keymap::new_from_fd(
                &self.context,
                fd,
                size as usize,
                xkb::KEYMAP_FORMAT_TEXT_V1,
                xkb::KEYMAP_COMPILE_NO_FLAGS,
            )
        }?
        .context("the compositor sent an unusable keymap")?;
        self.state = Some(xkb::State::new(&keymap));
        Ok(())
    }

    pub fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(state) = &mut self.state {
            state.update_mask(depressed, latched, locked, 0, 0, group);
            self.virtual_keyboard.modifiers(depressed, latched, locked, group);
        }
    }

    pub fn decode(&self, code: u32) -> Option<Key> {
        let state = self.state.as_ref()?;
        let on = |name| state.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
        Some(Key {
            sym: state.key_get_one_sym((code + 8).into()).raw(),
            mods: Mods {
                ctrl: on(xkb::MOD_NAME_CTRL),
                alt: on(xkb::MOD_NAME_ALT),
                shift: on(xkb::MOD_NAME_SHIFT),
                logo: on(xkb::MOD_NAME_LOGO),
            },
        })
    }

    pub fn forward(&self, time: u32, code: u32, pressed: bool) {
        if self.state.is_some() {
            self.virtual_keyboard.key(time, code, pressed.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kammil_core::{Bindings, config::Keys};

    #[test]
    fn key_names() {
        let (names, default) = (Keys::default(), Bindings::default());
        assert_eq!(parse(&names.accept_word), Some(default.accept_word));
        assert_eq!(parse(&names.accept_all), Some(default.accept_all));
        assert_eq!(parse(&names.dismiss), Some(default.dismiss));
        assert_eq!(parse("Shift+Tab").unwrap().sym, 0xfe20);
        assert!(parse("ctrl + right").unwrap().mods.ctrl);
        assert_eq!(parse("Hyper+Tab"), None);
        assert_eq!(parse("NoSuchKey"), None);
    }
}
