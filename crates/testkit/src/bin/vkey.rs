//! Types with real US key codes, unlike wtype, which invents its own keymap.
//!   vkey [--delay MS] 'Hello<Tab><Esc>' '<hold:a:600>' '<wait:500>' '<Alt+t>'
//! `<move:X:Y>` and `<click:X:Y>` use the mouse on a screen of 1280x800.

use std::{collections::HashMap, fs::File, io::Write, os::fd::AsFd, thread::sleep, time::Duration};

use anyhow::{Context, Result};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_pointer::ButtonState, wl_registry, wl_seat},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};
use xkbcommon::xkb;

struct State;

struct Typist {
    keyboard: ZwpVirtualKeyboardV1,
    mouse: ZwlrVirtualPointerV1,
    queue: EventQueue<State>,
    codes: HashMap<char, (u32, bool)>,
    delay: Duration,
    time: u32,
}

impl Typist {
    fn send(&mut self, code: u32, pressed: bool) -> Result<()> {
        self.time += 1;
        self.keyboard.key(self.time, code, pressed.into());
        self.queue.roundtrip(&mut State)?;
        Ok(())
    }

    fn mods(&mut self, mask: u32) -> Result<()> {
        self.keyboard.modifiers(mask, 0, 0, 0);
        self.queue.roundtrip(&mut State)?;
        Ok(())
    }

    fn tap(&mut self, code: u32, modifiers: &[(u32, u32)], hold: Duration) -> Result<()> {
        let mut mask = 0;
        for (key, bit) in modifiers {
            self.send(*key, true)?;
            mask |= bit;
            self.mods(mask)?;
        }
        self.send(code, true)?;
        sleep(hold);
        self.send(code, false)?;
        for (key, bit) in modifiers.iter().rev() {
            self.send(*key, false)?;
            mask &= !bit;
            self.mods(mask)?;
        }
        sleep(self.delay);
        Ok(())
    }

    fn mouse(&mut self, x: u32, y: u32, click: bool) -> Result<()> {
        // From beside it, as a mouse has to move to be noticed.
        for x in [x + 3, x] {
            self.time += 10;
            self.mouse.motion_absolute(self.time, x, y, 1280, 800);
            self.mouse.frame();
            self.queue.roundtrip(&mut State)?;
            sleep(Duration::from_millis(60));
        }
        for state in [ButtonState::Pressed, ButtonState::Released].into_iter().filter(|_| click) {
            self.time += 10;
            self.mouse.button(self.time, 0x110, state);
            self.mouse.frame();
            self.queue.roundtrip(&mut State)?;
            sleep(Duration::from_millis(30));
        }
        Ok(())
    }

    fn char(&mut self, c: char, hold: Duration) -> Result<()> {
        let (code, shift) = *self.codes.get(&c).with_context(|| format!("no key for {c:?}"))?;
        self.tap(code, if shift { &[(42, 1)] } else { &[] }, hold)
    }

    fn token(&mut self, token: &str) -> Result<()> {
        let tap = Duration::from_millis(5);
        let mut parts: Vec<&str> = token.split('+').collect();
        let token = parts.pop().context("which key?")?;
        let mut modifiers = Vec::new();
        for part in &parts {
            modifiers.push(match *part {
                "Shift" => (42, 1),
                "Ctrl" => (29, 4),
                "Alt" => (56, 8),
                _ => anyhow::bail!("unknown modifier {part}"),
            });
        }
        let code = match token.split(':').collect::<Vec<_>>()[..] {
            ["wait", ms] => {
                sleep(Duration::from_millis(ms.parse()?));
                return Ok(());
            }
            ["hold", c, ms] => {
                return self.char(c.chars().next().context("hold what?")?, Duration::from_millis(ms.parse()?));
            }
            [kind @ ("move" | "click"), x, y] => return self.mouse(x.parse()?, y.parse()?, kind == "click"),
            ["Tab"] => 15,
            ["Esc"] => 1,
            ["Enter"] => 28,
            ["Backspace"] => 14,
            ["Left"] => 105,
            ["Right"] => 106,
            ["Up"] => 103,
            ["Down"] => 108,
            ["End"] => 107,
            [other] if !modifiers.is_empty() && other.chars().count() == 1 => {
                self.codes[&other.chars().next().context("which key?")?].0
            }
            _ => anyhow::bail!("unknown token {token}"),
        };
        self.tap(code, &modifiers, tap)
    }
}

fn main() -> Result<()> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ())?;
    let manager: ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());

    let pointers: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ())?;
    let mouse = pointers.create_virtual_pointer(Some(&seat), &qh, ());

    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(&context, "", "", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS)
        .context("no US keymap")?;
    let mut text = keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1).into_bytes();
    text.push(0);
    let mut file = File::from(rustix::fs::memfd_create("keymap", rustix::fs::MemfdFlags::CLOEXEC)?);
    file.write_all(&text)?;
    keyboard.keymap(1, file.as_fd(), text.len() as u32);
    // A key that comes before the apps know this keyboard would be lost.
    queue.roundtrip(&mut State)?;
    sleep(Duration::from_millis(150));

    let mut codes = HashMap::new();
    for shift in [true, false] {
        for code in (2..=13).chain(16..=27).chain(30..=41).chain(43..=53).chain([57]) {
            for sym in keymap.key_get_syms_by_level(xkb::Keycode::new(code + 8), 0, shift.into()) {
                if let Some(c) = sym.key_char() {
                    codes.insert(c, (code, shift));
                }
            }
        }
    }

    let mut args = std::env::args().skip(1).peekable();
    let mut delay = 30;
    if args.next_if_eq("--delay").is_some() {
        delay = args.next().context("--delay needs a number")?.parse()?;
    }
    let mut typist = Typist { keyboard, mouse, queue, codes, delay: Duration::from_millis(delay), time: 0 };
    typist.queue.roundtrip(&mut State)?;
    sleep(Duration::from_millis(50));
    for arg in args {
        let mut rest = arg.as_str();
        while let Some(c) = rest.chars().next() {
            if let Some((token, tail)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
                typist.token(token)?;
                rest = tail;
            } else {
                typist.char(c, Duration::from_millis(5))?;
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);
delegate_noop!(State: ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ZwlrVirtualPointerV1);
