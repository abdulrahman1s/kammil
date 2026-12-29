//! The surface that shows the hint on the caret's line.
//!
//! niri puts an input popup below the caret: at `caret.y + min_y + caret.height`,
//! where `min_y` is the top of the whole surface tree relative to the popup. An
//! invisible child surface one line above the popup makes `min_y` equal
//! `-caret.height`, which leaves the popup itself exactly on the caret's line.
//! The popup stays mapped (as one transparent pixel) while there is no hint, so
//! that niri always computes the position from the same tree.

use std::{fs::File, io::Write, os::fd::AsFd};

use anyhow::{Context as _, Result};
use kammil_core::aids::{Aid, Kind};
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
    /// Below the line, as other text follows the caret.
    Below(String),
    Aid(Aid),
}

/// Some apps report the height of the whole field; no line of text is taller.
const MAX_LINE: i32 = 80;

pub struct Popup {
    surface: wl_surface::WlSurface,
    anchor: wl_surface::WlSurface,
    anchor_role: wl_subsurface::WlSubsurface,
    role: ZwpInputPopupSurfaceV2,
    shm: wl_shm::WlShm,
    pub scale: i32,
    caret: Caret,
    /// Height of the caret line the anchor was placed for.
    anchored: i32,
    shown: Option<Content>,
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
            shm: shm.clone(),
            scale: 1,
            caret: Caret::default(),
            anchored: 0,
            shown: None,
        };
        popup.place_anchor(20);
        attach(&popup.anchor, &blank(shm, qh)?, 1);
        popup.clear(qh)?;
        Ok(popup)
    }

    pub fn set_caret(&mut self, caret: Caret, input_method: &ZwpInputMethodV2, qh: &QueueHandle<State>) -> Result<()> {
        self.caret = caret;
        if caret.height > 0 && caret.height != self.anchored {
            self.place_anchor(caret.height);
            self.surface.commit();
            // niri positions a popup only when the caret moves or the popup is
            // new, and it has just done the former with the old anchor.
            self.role.destroy();
            self.role = input_method.get_input_popup_surface(&self.surface, qh, ());
            if let Some(content) = self.shown.take() {
                self.show(content, qh)?;
            }
        }
        Ok(())
    }

    pub fn show(&mut self, content: Content, qh: &QueueHandle<State>) -> Result<()> {
        if self.shown.as_ref() == Some(&content) {
            return Ok(());
        }
        let height = if self.caret.height > 0 { self.caret.height } else { 20 };
        let image = match &content {
            Content::Inline(text) => draw(text, height, self.scale)?,
            Content::Below(text) => panel(&[escape(text)], None, height, self.scale)?,
            Content::Aid(aid) => offer(aid, height, self.scale)?,
        };
        let buffer = buffer(&self.shm, &image, qh)?;
        attach(&self.surface, &buffer, self.scale);
        self.shown = Some(content);
        Ok(())
    }

    pub fn clear(&mut self, qh: &QueueHandle<State>) -> Result<()> {
        self.shown = None;
        attach(&self.surface, &blank(&self.shm, qh)?, 1);
        Ok(())
    }

    pub fn is_surface(&self, surface: &wl_surface::WlSurface) -> bool {
        self.surface == *surface
    }

    fn place_anchor(&mut self, height: i32) {
        self.anchor_role.set_position(0, -height);
        self.anchored = height;
    }
}

struct Image {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

fn attach(surface: &wl_surface::WlSurface, buffer: &wl_buffer::WlBuffer, scale: i32) {
    surface.set_buffer_scale(scale);
    surface.attach(Some(buffer), 0, 0);
    surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
    surface.commit();
}

fn blank(shm: &wl_shm::WlShm, qh: &QueueHandle<State>) -> Result<wl_buffer::WlBuffer> {
    buffer(shm, &Image { width: 1, height: 1, pixels: vec![0; 4] }, qh)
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
            Kind::Emoji => escape(&choice.label),
            Kind::Typo => format!(
                "<span alpha=\"60%\"><s>{}</s></span>  →  <b>{}</b>",
                escape(aid.old.trim_end()),
                escape(&choice.label)
            ),
            Kind::Words => format!("<span alpha=\"60%\">{}</span>  {}", i + 1, escape(&choice.label)),
        })
        .collect();
    panel(&rows, (rows.len() > 1).then_some(aid.selected), line_height, scale)
}

/// Rows of text in a box under the caret's line. The popup begins at the top
/// of that line, so the image has an empty strip of its height.
fn panel(rows: &[String], selected: Option<usize>, line_height: i32, scale: i32) -> Result<Image> {
    const PADDING: f64 = 9.0;
    const EDGE: f64 = 5.0;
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
    let top = f64::from(line_height) + 3.0;

    let (width, height) = ((wide.ceil() as i32 + 2) * scale, ((top + high).ceil() as i32 + 2) * scale);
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
            cr.move_to(EDGE + PADDING, y + (row_height - f64::from(sizes[i].1)) / 2.0);
            pangocairo::functions::show_layout(&cr, &layout_for(&cr, row));
        }
    }
    surface.flush();
    let pixels = surface.data().context("reading the drawn panel")?.to_vec();
    Ok(Image { width, height, pixels })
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

/// Draws one line of grey text, vertically centred on the caret's line.
fn draw(text: &str, line_height: i32, scale: i32) -> Result<Image> {
    let layout_for = |cr: &cairo::Context| {
        let layout = pangocairo::functions::create_layout(cr);
        let mut font = pango::FontDescription::from_string("Sans");
        // Apps commonly use a line height of about 1.36 times the font size.
        font.set_absolute_size(f64::from(line_height.min(MAX_LINE)) / 1.36 * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        layout.set_single_paragraph_mode(true);
        layout.set_text(text);
        layout
    };
    let probe = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)?;
    let (text_width, text_height) = layout_for(&cairo::Context::new(&probe)?).pixel_size();

    let (width, height) = ((text_width + 2) * scale, line_height * scale);
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)?;
    {
        let cr = cairo::Context::new(&surface)?;
        cr.scale(f64::from(scale), f64::from(scale));
        cr.move_to(1., f64::from(line_height - text_height) / 2.);
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.95);
        pangocairo::functions::show_layout(&cr, &layout_for(&cr));
    }
    surface.flush();
    let pixels = surface.data().context("reading the drawn hint")?.to_vec();
    Ok(Image { width, height, pixels })
}
