//! The bar chart of the statistics page.

use std::{cell::RefCell, f64::consts::PI, rc::Rc};

use adw::prelude::*;
use gtk::{cairo, gdk, glib, pango};
use kammil_core::stats::{Bar, Group};

use crate::statistics::{number, period};

const HEIGHT: i32 = 280;
/// Room for the date labels below the bars.
const BELOW: f64 = 24.0;
const ABOVE: f64 = 8.0;
const MAX_BAR: f64 = 24.0;
const ROUNDING: f64 = 4.0;

#[derive(Default)]
struct Data {
    bars: Vec<Bar>,
    group: Option<Group>,
    unit: String,
    /// The bar under the pointer, or chosen with the arrow keys.
    marked: Option<usize>,
}

pub struct Chart {
    pub area: gtk::DrawingArea,
    data: Rc<RefCell<Data>>,
}

impl Chart {
    pub fn new() -> Self {
        let area = gtk::DrawingArea::builder()
            .content_height(HEIGHT)
            .hexpand(true)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        let data = Rc::new(RefCell::new(Data::default()));
        area.set_draw_func({
            let data = data.clone();
            move |area, cr, width, height| {
                // Cairo keeps its own error; a missed frame is all it costs.
                let _ = draw(area, cr, f64::from(width), f64::from(height), &data.borrow());
            }
        });
        let mark = {
            let (area, data) = (area.downgrade(), data.clone());
            move |marked: Option<usize>| {
                let mut data = data.borrow_mut();
                if data.marked != marked {
                    data.marked = marked;
                    area.upgrade().iter().for_each(|area| area.queue_draw());
                }
            }
        };

        let pointer = gtk::EventControllerMotion::new();
        pointer.connect_motion({
            let (area, data, mark) = (area.downgrade(), data.clone(), mark.clone());
            move |_, x, _| {
                let Some(area) = area.upgrade() else { return };
                let (bars, highest) = {
                    let data = data.borrow();
                    (data.bars.len(), highest(&data.bars))
                };
                let plot = f64::from(area.width()) - axis_width(&area, highest);
                let index = (x / plot * bars as f64).floor();
                mark((x >= 0.0 && index < bars as f64).then_some(index as usize));
            }
        });
        pointer.connect_leave({
            let mark = mark.clone();
            move |_| mark(None)
        });
        area.add_controller(pointer);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let (data, mark) = (data.clone(), mark.clone());
            move |_, key, _, _| {
                let (last, marked) = {
                    let data = data.borrow();
                    (data.bars.len().saturating_sub(1), data.marked)
                };
                let next = match key {
                    gdk::Key::Left => marked.map_or(last, |i| i.saturating_sub(1)),
                    gdk::Key::Right => marked.map_or(0, |i| (i + 1).min(last)),
                    _ => return glib::Propagation::Proceed,
                };
                mark(Some(next));
                glib::Propagation::Stop
            }
        });
        area.add_controller(keys);
        area.connect_has_focus_notify(move |area| {
            if !area.has_focus() {
                mark(None);
            }
        });
        // The accent colour and dark mode are read while drawing.
        let style = adw::StyleManager::default();
        for property in ["dark", "accent-color"] {
            let area = area.downgrade();
            style.connect_notify_local(Some(property), move |_, _| {
                area.upgrade().iter().for_each(|area| area.queue_draw());
            });
        }
        Self { area, data }
    }

    pub fn show(&self, bars: Vec<Bar>, group: Group, unit: &str) {
        let best = bars.iter().max_by_key(|bar| bar.value).filter(|bar| bar.value > 0);
        let text = match best {
            Some(bar) => format!("{unit}, most on {}: {}", period(bar, group), number(bar.value)),
            None => "Nothing accepted in this time".to_owned(),
        };
        self.area.update_property(&[gtk::accessible::Property::Label(&text)]);
        *self.data.borrow_mut() = Data { bars, group: Some(group), unit: unit.to_lowercase(), marked: None };
        self.area.queue_draw();
    }
}

fn highest(bars: &[Bar]) -> u64 {
    bars.iter().map(|bar| bar.value).max().unwrap_or(0)
}

/// The distance between grid lines: 1, 2 or 5 with zeros, for 3 to 5 lines.
fn step(highest: u64) -> u64 {
    let mut size = 1;
    loop {
        for step in [size, 2 * size, 5 * size] {
            if highest <= step * 5 {
                return step;
            }
        }
        size *= 10;
    }
}

fn text(area: &gtk::DrawingArea, text: &str, points: f64, bold: bool) -> pango::Layout {
    let layout = area.create_pango_layout(Some(text));
    let mut font = area.pango_context().font_description().unwrap_or_default();
    font.set_size((points * f64::from(pango::SCALE)) as i32);
    if bold {
        font.set_weight(pango::Weight::Bold);
    }
    layout.set_font_description(Some(&font));
    layout
}

fn axis_width(area: &gtk::DrawingArea, highest: u64) -> f64 {
    let top = highest.div_ceil(step(highest)).max(1) * step(highest);
    f64::from(text(area, &number(top), 9.0, false).pixel_size().0) + 10.0
}

fn draw(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    width: f64,
    height: f64,
    data: &Data,
) -> Result<(), cairo::Error> {
    let Some(group) = data.group else { return Ok(()) };
    let ink = area.color();
    let ink = |alpha: f64| cr.set_source_rgba(ink.red().into(), ink.green().into(), ink.blue().into(), alpha);
    let highest = highest(&data.bars);
    let step = step(highest);
    let top = highest.div_ceil(step).max(1) * step;
    let plot = width - axis_width(area, highest);
    let floor = height - BELOW;
    let y = |value: u64| floor - (floor - ABOVE) * value as f64 / top as f64;

    cr.set_line_width(1.0);
    for value in (0..=top).step_by(step as usize) {
        let line = y(value).round() - 0.5;
        ink(if value == 0 { 0.3 } else { 0.12 });
        cr.move_to(0.0, line);
        cr.line_to(plot, line);
        cr.stroke()?;
        let label = text(area, &number(value), 9.0, false);
        ink(0.7);
        cr.move_to(plot + 8.0, line - f64::from(label.pixel_size().1) / 2.0);
        pangocairo::functions::show_layout(cr, &label);
    }

    let slot = plot / data.bars.len().max(1) as f64;
    let thick = (slot * 0.7).min(slot - 2.0).clamp(1.0, MAX_BAR);
    let accent = adw::StyleManager::default().accent_color_rgba();
    let format = if group == Group::Month { "%b %Y" } else { "%-d %b" };
    // The widest label decides how many fit.
    let room =
        f64::from(text(area, if group == Group::Month { "Mmm 0000" } else { "00 Mmm" }, 9.0, false).pixel_size().0)
            + 16.0;
    let every = (room / slot).ceil().max(1.0) as usize;
    for (i, bar) in data.bars.iter().enumerate() {
        let middle = slot * (i as f64 + 0.5);
        if bar.value > 0 {
            let alpha = if data.marked.is_none_or(|marked| marked == i) { 1.0 } else { 0.5 };
            cr.set_source_rgba(accent.red().into(), accent.green().into(), accent.blue().into(), alpha);
            // A small value must not look like none.
            column(cr, middle - thick / 2.0, y(bar.value).min(floor - 2.0), thick, floor);
            cr.fill()?;
        }
        // Counted from the end, so that today always has a label.
        if (data.bars.len() - 1 - i).is_multiple_of(every) {
            let label = text(area, &bar.from.strftime(format).to_string(), 9.0, false);
            let wide = f64::from(label.pixel_size().0);
            ink(0.7);
            cr.move_to((middle - wide / 2.0).clamp(0.0, (plot - wide).max(0.0)), floor + 6.0);
            pangocairo::functions::show_layout(cr, &label);
        }
    }

    if highest == 0 {
        let label = text(area, "Accepted suggestions will show up here", 11.0, false);
        let (wide, high) = label.pixel_size();
        ink(0.7);
        cr.move_to((plot - f64::from(wide)) / 2.0, (floor - f64::from(high)) / 2.0);
        pangocairo::functions::show_layout(cr, &label);
    } else if let Some((i, bar)) = data.marked.and_then(|i| Some((i, data.bars.get(i)?))) {
        bubble(area, cr, slot * (i as f64 + 0.5), y(bar.value), plot, bar, group, &data.unit)?;
    }
    if area.has_focus() && area.root().and_downcast::<gtk::Window>().is_some_and(|w| w.gets_focus_visible()) {
        cr.set_source_rgba(accent.red().into(), accent.green().into(), accent.blue().into(), 0.5);
        cr.set_line_width(2.0);
        cr.rectangle(1.0, 1.0, width - 2.0, height - 2.0);
        cr.stroke()?;
    }
    Ok(())
}

/// Rounded at the top, square where it stands.
fn column(cr: &cairo::Context, x: f64, top: f64, thick: f64, floor: f64) {
    let r = ROUNDING.min(thick / 2.0).min(floor - top);
    cr.new_sub_path();
    cr.arc(x + r, top + r, r, PI, 1.5 * PI);
    cr.arc(x + thick - r, top + r, r, 1.5 * PI, 2.0 * PI);
    cr.line_to(x + thick, floor);
    cr.line_to(x, floor);
    cr.close_path();
}

/// The value and period of one bar, above it if there is room.
#[allow(clippy::too_many_arguments)]
fn bubble(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    middle: f64,
    top: f64,
    plot: f64,
    bar: &Bar,
    group: Group,
    unit: &str,
) -> Result<(), cairo::Error> {
    const PADDING: f64 = 8.0;
    let value = text(area, &format!("{} {unit}", number(bar.value)), 11.0, true);
    let when = text(area, &period(bar, group), 9.0, false);
    let ((w1, h1), (w2, h2)) = (value.pixel_size(), when.pixel_size());
    let (wide, high) = (f64::from(w1.max(w2)) + 2.0 * PADDING, f64::from(h1 + h2) + 2.0 * PADDING);
    let x = (middle - wide / 2.0).clamp(0.0, (plot - wide).max(0.0));
    let y = (top - high - 6.0).max(0.0);
    let r = 8.0;
    cr.new_sub_path();
    for (cx, cy, from) in [
        (x + wide - r, y + r, -0.5),
        (x + wide - r, y + high - r, 0.0),
        (x + r, y + high - r, 0.5),
        (x + r, y + r, 1.0),
    ] {
        cr.arc(cx, cy, r, from * PI, (from + 0.5) * PI);
    }
    cr.close_path();
    cr.set_source_rgb(0.13, 0.13, 0.15);
    cr.fill_preserve()?;
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.15);
    cr.set_line_width(1.0);
    cr.stroke()?;
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.move_to(x + PADDING, y + PADDING);
    pangocairo::functions::show_layout(cr, &value);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.75);
    cr.move_to(x + PADDING, y + PADDING + f64::from(h1));
    pangocairo::functions::show_layout(cr, &when);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_steps() {
        assert_eq!([0, 3, 5, 6, 40, 342, 3174].map(step), [1, 1, 1, 2, 10, 100, 1000]);
    }
}
