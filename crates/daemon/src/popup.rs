//! The surface that shows the hint on the caret's line.
//!
//! niri puts an input popup below the caret: at `caret.y + min_y + caret.height`,
//! where `min_y` is the top of the whole surface tree relative to the popup. An
//! invisible child surface one line above the popup makes `min_y` equal
//! `-caret.height`, which leaves the popup itself exactly on the caret's line.
//! In the same way, a child to the left of the popup moves it to the left, for
//! right-to-left text. Panels have no such child above them: niri puts them
//! below the line, or above it at the bottom of a window.
//!
//! niri does this only when the caret moves or the popup is new. So a change of
//! the tree's outline needs a new popup role. The surface stays mapped (as one
//! transparent pixel) while there is no hint.

use std::{fs::File, io::Write, os::fd::AsFd};

use anyhow::{Context as _, Result};
use kammil_core::aids::{Aid, Kind, is_arabic};
use tracing::debug;
use wayland_client::{
    QueueHandle,
    protocol::{wl_buffer, wl_compositor, wl_shm, wl_subcompositor, wl_subsurface, wl_surface},
};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_v2::ZwpInputMethodV2, zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
};

use crate::State;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caret {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Grey text that continues the line.
    Inline(String),
    /// Below the line, where the hint has no room or would not be in its place.
    Below(String),
    Aid(Aid),
}

/// Some apps report the height of the whole field; no line of text is taller.
const MAX_LINE: i32 = 80;
/// With less room than this many line heights, a hint goes below the line.
const MIN_ROOM: i32 = 3;

pub struct Popup {
    surface: wl_surface::WlSurface,
    anchor: wl_surface::WlSurface,
    anchor_role: wl_subsurface::WlSubsurface,
    role: ZwpInputPopupSurfaceV2,
    input_method: ZwpInputMethodV2,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    /// Where the choices of a list are.
    rows: Rows,
    pub scale: i32,
    pub caret: Caret,
    /// Lines of this field run from right to left.
    pub rtl: bool,
    /// Width of the window, or 0.
    pub window: i32,
    /// Where the anchor is, relative to the popup.
    anchored: (i32, i32),
    shown: Option<Shown>,
}

/// What is on screen, and everything its look depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    content: Content,
    rtl: bool,
    room: i32,
    height: i32,
    scale: i32,
}

/// Rows of equal height from `top` down, in units of the surface.
#[derive(Debug, Clone, Copy, Default)]
struct Rows {
    top: f64,
    height: f64,
    width: f64,
    count: usize,
}

impl Rows {
    fn at(&self, x: f64, y: f64) -> Option<usize> {
        let inside = self.count > 0 && (0.0..self.width).contains(&x) && y >= self.top;
        inside.then(|| ((y - self.top) / self.height) as usize).filter(|row| *row < self.count)
    }
}

impl Shown {
    /// The same list in the same place, with another row selected.
    fn same_box(&self, other: &Self) -> bool {
        let mut other = other.clone();
        if let (Content::Aid(a), Content::Aid(b)) = (&self.content, &mut other.content) {
            b.selected = a.selected;
        }
        *self == other
    }
}

impl Popup {
    pub fn new(
        compositor: &wl_compositor::WlCompositor,
        subcompositor: &wl_subcompositor::WlSubcompositor,
        shm: &wl_shm::WlShm,
        input_method: &ZwpInputMethodV2,
        qh: &QueueHandle<State>,
    ) -> Result<Self> {
        let surface = compositor.create_surface(qh, ());
        let anchor = compositor.create_surface(qh, ());
        let anchor_role = subcompositor.get_subsurface(&anchor, &surface, qh, ());
        let nowhere = compositor.create_region(qh, ());
        surface.set_input_region(Some(&nowhere));
        anchor.set_input_region(Some(&nowhere));
        nowhere.destroy();
        let role = input_method.get_input_popup_surface(&surface, qh, ());
        let mut popup = Self {
            surface,
            anchor,
            anchor_role,
            role,
            input_method: input_method.clone(),
            compositor: compositor.clone(),
            shm: shm.clone(),
            rows: Rows::default(),
            scale: 1,
            caret: Caret::default(),
            rtl: false,
            window: 0,
            anchored: (0, 0),
            shown: None,
        };
        attach(&popup.anchor, &blank(shm, qh)?, 1);
        popup.clear(qh)?;
        Ok(popup)
    }

    pub fn set_caret(&mut self, caret: Caret, qh: &QueueHandle<State>) -> Result<()> {
        self.caret = caret;
        match self.shown.as_ref().map(|shown| shown.content.clone()) {
            Some(content) => self.show(content, qh),
            None => Ok(()),
        }
    }

    pub fn show(&mut self, content: Content, qh: &QueueHandle<State>) -> Result<()> {
        let height = if self.caret.height > 0 { self.caret.height } else { 20 };
        let room = match (&content, self.rtl) {
            (Content::Inline(_), true) => self.caret.x,
            (Content::Inline(_), false) if self.window > 0 => self.window - self.caret.x,
            _ => i32::MAX,
        };
        let new = Shown { content, rtl: self.rtl, room, height, scale: self.scale };
        if self.shown.as_ref() == Some(&new) {
            return Ok(());
        }
        let (image, above) = match &new.content {
            Content::Inline(text) if room >= MIN_ROOM * height.min(MAX_LINE) => {
                (draw(text, height, self.rtl, room, self.scale)?, height)
            }
            Content::Inline(text) | Content::Below(text) => (panel(&[escape(text)], None, height, self.scale)?, 0),
            Content::Aid(aid) => (offer(aid, height, self.scale)?, 0),
        };
        let anchor = (if self.rtl { -self.shift(image.width / self.scale) } else { 0 }, -above);
        let moved = std::mem::replace(&mut self.anchored, anchor) != anchor;
        if moved {
            self.anchor_role.set_position(anchor.0, anchor.1);
        }
        self.rows = if matches!(new.content, Content::Aid(_)) { image.rows } else { Rows::default() };
        self.accept_clicks(qh);
        attach(&self.surface, &buffer(&self.shm, &image, qh)?, self.scale);
        debug!(rtl = self.rtl, inline = above > 0, x = self.caret.x, width = image.width / self.scale, "drawn");
        // A panel's height decides on which side of the line it fits.
        // Under the mouse, a list must not come and go for each row.
        let same_box = self.shown.as_ref().is_some_and(|old| old.same_box(&new));
        if moved || (above == 0 && !same_box) {
            self.role.destroy();
            self.role = self.input_method.get_input_popup_surface(&self.surface, qh, ());
        }
        self.shown = Some(new);
        Ok(())
    }

    /// How far left the anchor has to be for an image that ends at the caret.
    /// niri measures from the anchor to the right end of the image as if the
    /// anchor stood where the image begins, and moves everything to the left if
    /// that is too wide for the window. A nearer anchor makes up for it.
    fn shift(&self, width: i32) -> i32 {
        if self.window > 0 { width.min((self.window - self.caret.x).max(0)) } else { width }
    }

    pub fn clear(&mut self, qh: &QueueHandle<State>) -> Result<()> {
        self.shown = None;
        self.rows = Rows::default();
        self.accept_clicks(qh);
        attach(&self.surface, &blank(&self.shm, qh)?, 1);
        Ok(())
    }

    /// Only the rows of a list take the mouse; the app gets it everywhere else.
    fn accept_clicks(&self, qh: &QueueHandle<State>) {
        let region = self.compositor.create_region(qh, ());
        let Rows { top, height, width, count } = self.rows;
        if count > 0 {
            region.add(0, top as i32, width as i32, (height * count as f64).ceil() as i32);
        }
        self.surface.set_input_region(Some(&region));
        region.destroy();
    }

    /// The choice at this place of the popup.
    pub fn choice_at(&self, (x, y): (f64, f64)) -> Option<usize> {
        self.rows.at(x, y)
    }

    pub fn is_surface(&self, surface: &wl_surface::WlSurface) -> bool {
        self.surface == *surface
    }
}

struct Image {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
    rows: Rows,
}

fn attach(surface: &wl_surface::WlSurface, buffer: &wl_buffer::WlBuffer, scale: i32) {
    surface.set_buffer_scale(scale);
    surface.attach(Some(buffer), 0, 0);
    surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
    surface.commit();
}

fn blank(shm: &wl_shm::WlShm, qh: &QueueHandle<State>) -> Result<wl_buffer::WlBuffer> {
    buffer(shm, &Image { width: 1, height: 1, pixels: vec![0; 4], rows: Rows::default() }, qh)
}

fn buffer(shm: &wl_shm::WlShm, image: &Image, qh: &QueueHandle<State>) -> Result<wl_buffer::WlBuffer> {
    let mut file = File::from(rustix::fs::memfd_create("kammil-hint", rustix::fs::MemfdFlags::CLOEXEC)?);
    file.write_all(&image.pixels)?;
    let pool = shm.create_pool(file.as_fd(), image.pixels.len() as i32, qh, ());
    let (w, h) = (image.width, image.height);
    let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, qh, ());
    pool.destroy();
    Ok(buffer)
}

fn escape(text: &str) -> String {
    pango::glib::markup_escape_text(text).into()
}

fn offer(aid: &Aid, line_height: i32, scale: i32) -> Result<Image> {
    let rows: Vec<String> = aid
        .choices
        .iter()
        .enumerate()
        .map(|(i, choice)| match aid.kind {
            _ if choice.learn => format!("<span alpha=\"60%\">{}</span>", escape(&choice.label)),
            Kind::Emoji | Kind::Phrase => escape(&choice.label),
            Kind::Typo => format!(
                "<span alpha=\"60%\"><s>{}</s></span>  {}  <b>{}</b>",
                escape(aid.old.trim_end()),
                if is_arabic(&aid.old) { '←' } else { '→' },
                escape(&choice.label)
            ),
            Kind::Words => format!("<span alpha=\"60%\">{}</span>  {}", i + 1, escape(&choice.label)),
        })
        .collect();
    panel(&rows, (rows.len() > 1).then_some(aid.selected), line_height, scale)
}

/// Rows of text in a box, for a line of this height. Arabic rows are aligned to
/// the right.
fn panel(rows: &[String], selected: Option<usize>, line_height: i32, scale: i32) -> Result<Image> {
    const PADDING: f64 = 9.0;
    const EDGE: f64 = 5.0;
    const GAP: f64 = 3.0;
    let line_height = line_height.min(MAX_LINE);
    let layout_for = |cr: &cairo::Context, row: &str| {
        let layout = pangocairo::functions::create_layout(cr);
        let mut font = pango::FontDescription::from_string("Sans");
        font.set_absolute_size((f64::from(line_height) / 1.36).clamp(12.0, 20.0) * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        layout.set_single_paragraph_mode(true);
        layout.set_markup(row);
        layout
    };
    let probe = cairo::Context::new(&cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)?)?;
    let sizes: Vec<(i32, i32)> = rows.iter().map(|row| layout_for(&probe, row).pixel_size()).collect();
    let row_height = f64::from(sizes.iter().map(|s| s.1).max().unwrap_or(0)) + 6.0;
    let wide = f64::from(sizes.iter().map(|s| s.0).max().unwrap_or(0)) + 2.0 * (PADDING + EDGE);
    let high = row_height * rows.len() as f64 + 2.0 * EDGE;
    // It can end up below or above the line.
    let top = GAP;

    let (width, height) = ((wide.ceil() as i32 + 2) * scale, ((high + 2.0 * GAP).ceil() as i32 + 1) * scale);
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)?;
    {
        let cr = cairo::Context::new(&surface)?;
        cr.scale(f64::from(scale), f64::from(scale));
        rounded(&cr, 0.5, top + 0.5, wide, high, 8.0);
        cr.set_source_rgb(0.16, 0.16, 0.18);
        cr.fill_preserve()?;
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
        cr.set_line_width(1.0);
        cr.stroke()?;
        for (i, row) in rows.iter().enumerate() {
            let y = top + EDGE + row_height * i as f64;
            if selected == Some(i) {
                rounded(&cr, EDGE, y, wide - 2.0 * EDGE, row_height, 5.0);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.14);
                cr.fill()?;
            }
            cr.set_source_rgb(0.95, 0.95, 0.95);
            let layout = layout_for(&cr, row);
            let rtl = pango::find_base_dir(&layout.text()) == pango::Direction::Rtl;
            let x = if rtl { wide - EDGE - PADDING - f64::from(sizes[i].0) } else { EDGE + PADDING };
            cr.move_to(x, y + (row_height - f64::from(sizes[i].1)) / 2.0);
            pangocairo::functions::show_layout(&cr, &layout);
        }
    }
    surface.flush();
    let pixels = surface.data().context("reading the drawn panel")?.to_vec();
    let rows = Rows { top: top + EDGE, height: row_height, width: wide, count: rows.len() };
    Ok(Image { width, height, pixels, rows })
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, width: f64, height: f64, r: f64) {
    use std::f64::consts::FRAC_PI_2;
    cr.new_sub_path();
    for (cx, cy, turn) in [
        (x + width - r, y + r, -1.0),
        (x + width - r, y + height - r, 0.0),
        (x + r, y + height - r, 1.0),
        (x + r, y + r, 2.0),
    ] {
        cr.arc(cx, cy, r, turn * FRAC_PI_2, (turn + 1.0) * FRAC_PI_2);
    }
    cr.close_path();
}

/// Draws one line of grey text, vertically centred on the caret's line and at
/// most as wide as the room for it.
fn draw(text: &str, line_height: i32, rtl: bool, room: i32, scale: i32) -> Result<Image> {
    let layout_for = |cr: &cairo::Context| {
        let layout = pangocairo::functions::create_layout(cr);
        let mut font = pango::FontDescription::from_string("Sans");
        // Apps commonly use a line height of about 1.36 times the font size.
        font.set_absolute_size(f64::from(line_height.min(MAX_LINE)) / 1.36 * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        layout.set_single_paragraph_mode(true);
        // Mixed text has the order that the field will give it.
        layout.set_auto_dir(false);
        layout.context().set_base_dir(if rtl { pango::Direction::Rtl } else { pango::Direction::Ltr });
        layout.context_changed();
        layout.set_text(text);
        if layout.pixel_size().0 > room - 4 {
            layout.set_width((room - 4) * pango::SCALE);
            layout.set_ellipsize(pango::EllipsizeMode::End);
        }
        layout
    };
    let probe = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)?;
    // With a set width, a layout can begin beside its origin.
    let area = layout_for(&cairo::Context::new(&probe)?).pixel_extents().1;
    let (text_width, text_height) = (area.width(), area.height());

    let (width, height) = ((text_width + 2) * scale, line_height * scale);
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)?;
    {
        let cr = cairo::Context::new(&surface)?;
        cr.scale(f64::from(scale), f64::from(scale));
        cr.move_to(1. - f64::from(area.x()), f64::from(line_height - text_height) / 2.);
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.95);
        pangocairo::functions::show_layout(&cr, &layout_for(&cr));
    }
    surface.flush();
    let pixels = surface.data().context("reading the drawn hint")?.to_vec();
    Ok(Image { width, height, pixels, rows: Rows::default() })
}

#[cfg(test)]
mod tests {
    use super::Rows;

    #[test]
    fn rows_under_the_mouse() {
        let rows = Rows { top: 8.0, height: 28.0, width: 120.0, count: 3 };
        assert_eq!(
            [7.0, 8.0, 35.9, 36.0, 91.9, 92.0].map(|y| rows.at(50.0, y)),
            [None, Some(0), Some(0), Some(1), Some(2), None]
        );
        assert_eq!((rows.at(-1.0, 20.0), rows.at(120.0, 20.0)), (None, None));
        assert_eq!(Rows::default().at(0.0, 0.0), None);
    }
}
