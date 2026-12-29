use std::{cell::Cell, rc::Rc};

use adw::prelude::*;
use gtk::glib;
use jiff::{ZonedDateTime, civil::Date};
use kammil_core::stats::{Bar, Group, Metric, Stats, Summary};

use crate::{chart::Chart, store::Store, ui};

const RANGES: [(&str, Option<u16>); 5] = [
    ("Last 7 days", Some(7)),
    ("Last 30 days", Some(30)),
    ("Last 90 days", Some(90)),
    ("Last 12 months", Some(365)),
    ("All time", None),
];
const GROUPS: [(&str, Group); 3] = [("Day", Group::Day), ("Week", Group::Week), ("Month", Group::Month)];
const METRICS: [(&str, Metric); 3] =
    [("Completions", Metric::Completions), ("Words", Metric::Words), ("Characters", Metric::Characters)];

pub fn page(store: &Store) -> gtk::Widget {
    let today = ui::group("Today's activity", "");
    let (row, today_figures) = figures(&METRICS.map(|(name, _)| name));
    today.add(&row);

    let history = ui::group("Completion statistics", "");
    let filters = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(18)
        .row_spacing(6)
        .margin_bottom(12)
        .max_children_per_line(3)
        .build();
    let choice = Rc::new(Cell::new((1usize, 0usize, 1usize)));
    let range = dropdown(&filters, "Time range", &RANGES.map(|(name, _)| name), choice.get().0);
    let group = dropdown(&filters, "Group by", &GROUPS.map(|(name, _)| name), choice.get().1);
    let metric = dropdown(&filters, "Metric", &METRICS.map(|(name, _)| name), choice.get().2);
    history.add(&filters);

    let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["card"]).build();
    let chart = Chart::new();
    chart.area.set_margin_top(18);
    chart.area.set_margin_bottom(12);
    chart.area.set_margin_start(18);
    chart.area.set_margin_end(18);
    card.append(&chart.area);
    let table = gtk::Grid::builder().column_spacing(24).row_spacing(6).margin_top(6).build();
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(280)
        .child(&table)
        .build();
    let expander = gtk::Expander::builder()
        .label("Show as table")
        .margin_start(18)
        .margin_end(18)
        .margin_bottom(18)
        .child(&scroller)
        .build();
    card.append(&expander);
    history.add(&card);

    let totals = ui::group("", "");
    let (row, total_figures) = figures(&["Total", "Daily average (active days)"]);
    totals.add(&row);

    let data = ui::group("", "");
    let clear_row = adw::ActionRow::builder()
        .title("Statistics on this computer")
        .subtitle("Only numbers per day, never what you wrote")
        .build();
    let clear = ui::button("Clear…", Some("destructive-action"));
    clear_row.add_suffix(&clear);
    data.add(&clear_row);

    let shown = Rc::new(std::cell::RefCell::new(None::<(Stats, Date, (usize, usize, usize))>));
    let refresh: Rc<dyn Fn()> = Rc::new({
        let (store, choice) = (store.clone(), choice.clone());
        let clear = clear.clone();
        move || {
            let stats = match Stats::load(&Stats::path()) {
                Ok(stats) => stats,
                Err(error) => {
                    if shown.take().is_some() {
                        store.tell(&format!("Statistics cannot be read: {error}"));
                    }
                    return;
                }
            };
            let day = ZonedDateTime::now().date();
            let state = (stats, day, choice.get());
            if shown.borrow().as_ref() == Some(&state) {
                return;
            }
            let (stats, _, (range, group, metric)) = &state;
            for (label, (_, metric)) in today_figures.iter().zip(METRICS) {
                label.set_label(&number(stats.on(day).get(metric)));
            }
            let (unit, metric) = METRICS[*metric];
            let group = GROUPS[*group].1;
            let summary = stats.summary(day, RANGES[*range].1, group, metric);
            total_figures[0].set_label(&number(summary.total));
            total_figures[1].set_label(&number(summary.average));
            fill(&table, &summary, group, unit);
            chart.show(summary.bars, group, unit);
            clear.set_sensitive(!stats.days.is_empty());
            *shown.borrow_mut() = Some(state);
        }
    });
    for (index, menu) in [range, group, metric].into_iter().enumerate() {
        let (choice, refresh) = (choice.clone(), refresh.clone());
        menu.connect_selected_notify(move |menu| {
            let mut now = choice.get();
            *[&mut now.0, &mut now.1, &mut now.2][index] = menu.selected() as usize;
            choice.set(now);
            refresh();
        });
    }
    clear.connect_clicked({
        let (store, refresh) = (store.clone(), refresh.clone());
        move |button| {
            let (store, refresh) = (store.clone(), refresh.clone());
            ui::confirm(
                button,
                "Clear the statistics?",
                "The counts of all days are deleted. This cannot be undone.",
                "Clear",
                move || {
                    if let Err(error) = Stats::default().save(&Stats::path()) {
                        store.tell(&format!("Not cleared: {error}"));
                    }
                    refresh();
                },
            );
        }
    });

    let page = ui::page(&[&today, &history, &totals, &data]);
    refresh();
    // Follows along while the page is open.
    let weak = page.downgrade();
    glib::timeout_add_seconds_local(1, move || match weak.upgrade() {
        Some(page) => {
            if page.is_mapped() {
                refresh();
            }
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
    page
}

/// A card with a few big numbers side by side.
fn figures(names: &[&str]) -> (gtk::Box, Vec<gtk::Label>) {
    let card = gtk::Box::builder().spacing(36).css_classes(["card"]).build();
    let labels = names.iter().enumerate().map(|(i, name)| {
        let tile = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(if i == 0 { 18 } else { 0 })
            .build();
        tile.append(&gtk::Label::builder().label(*name).xalign(0.0).css_classes(["dim-label", "caption"]).build());
        let value = gtk::Label::builder().label("0").xalign(0.0).css_classes(["figure"]).build();
        tile.append(&value);
        card.append(&tile);
        value
    });
    let labels = labels.collect();
    (card, labels)
}

fn dropdown(into: &gtk::FlowBox, title: &str, choices: &[&str], selected: usize) -> gtk::DropDown {
    let line = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
    let label = gtk::Label::builder().label(title).xalign(0.0).css_classes(["caption-heading"]).build();
    let menu = gtk::DropDown::from_strings(choices);
    menu.set_selected(selected as u32);
    menu.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    line.append(&label);
    line.append(&menu);
    into.insert(&line, -1);
    menu
}

fn fill(table: &gtk::Grid, summary: &Summary, group: Group, unit: &str) {
    while let Some(child) = table.first_child() {
        table.remove(&child);
    }
    let cell = |text: &str, column, row, class: &str| {
        let label = gtk::Label::builder().label(text).xalign(column as f32).css_classes([class]).build();
        label.set_hexpand(column == 0);
        table.attach(&label, column, row, 1, 1);
    };
    cell("Period", 0, 0, "caption-heading");
    cell(unit, 1, 0, "caption-heading");
    let active = summary.bars.iter().rev().filter(|bar| bar.value > 0);
    for (row, bar) in active.enumerate() {
        cell(&period(bar, group), 0, row as i32 + 1, "body");
        cell(&number(bar.value), 1, row as i32 + 1, "numeric");
    }
}

pub fn period(bar: &Bar, group: Group) -> String {
    match group {
        Group::Day => bar.from.strftime("%a %-d %b %Y").to_string(),
        Group::Week => format!("{} – {}", bar.from.strftime("%-d %b"), bar.to.strftime("%-d %b %Y")),
        Group::Month => bar.from.strftime("%B %Y").to_string(),
    }
}

/// 1234567 as "1,234,567"
pub fn number(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
