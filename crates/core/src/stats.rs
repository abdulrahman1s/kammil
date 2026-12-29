//! How much was accepted on each day. Only numbers are kept, never text.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};

use crate::config::{data_folder, replace};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    /// Hints of which at least one word was taken.
    pub completions: u64,
    pub words: u64,
    pub characters: u64,
}

impl Counts {
    /// Counts one insertion. `first` is false for further words of a hint.
    pub fn of(text: &str, first: bool) -> Self {
        Self {
            completions: first.into(),
            words: text.split_whitespace().filter(|w| w.contains(char::is_alphanumeric)).count() as u64,
            characters: text.chars().count() as u64,
        }
    }

    pub fn get(&self, metric: Metric) -> u64 {
        match metric {
            Metric::Completions => self.completions,
            Metric::Words => self.words,
            Metric::Characters => self.characters,
        }
    }
}

impl std::ops::AddAssign for Counts {
    fn add_assign(&mut self, other: Self) {
        self.completions += other.completions;
        self.words += other.words;
        self.characters += other.characters;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Completions,
    Words,
    Characters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Day,
    /// Monday to Sunday.
    Week,
    Month,
}

impl Group {
    fn start(self, day: Date) -> Date {
        match self {
            Self::Day => day,
            Self::Week => back(day, day.weekday().to_monday_zero_offset().into()),
            Self::Month => day.first_of_month(),
        }
    }

    fn next(self, start: Date) -> Date {
        let step = match self {
            Self::Day => Span::new().days(1),
            Self::Week => Span::new().days(7),
            Self::Month => Span::new().months(1),
        };
        start.saturating_add(step)
    }
}

fn back(day: Date, days: i64) -> Date {
    day.saturating_sub(Span::new().days(days))
}

/// One bar of the chart. The first and last may cover only a part of their
/// week or month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub from: Date,
    pub to: Date,
    pub value: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Without gaps, oldest first.
    pub bars: Vec<Bar>,
    pub total: u64,
    /// Per day on which anything was accepted.
    pub average: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub days: BTreeMap<Date, Counts>,
}

impl Stats {
    pub fn add(&mut self, day: Date, counts: Counts) {
        *self.days.entry(day).or_default() += counts;
    }

    pub fn on(&self, day: Date) -> Counts {
        self.days.get(&day).copied().unwrap_or_default()
    }

    /// The last `days` days up to and including `today`, or everything.
    pub fn summary(&self, today: Date, days: Option<u16>, group: Group, metric: Metric) -> Summary {
        let first = match days {
            Some(days) => back(today, i64::from(days.max(1)) - 1),
            None => self.days.keys().next().copied().unwrap_or(today).min(today),
        };
        let mut summary = Summary::default();
        let mut start = group.start(first);
        while start <= today {
            let next = group.next(start);
            if next <= start {
                break; // the end of the calendar
            }
            summary.bars.push(Bar { from: start.max(first), to: back(next, 1).min(today), value: 0 });
            start = next;
        }
        let mut active = 0;
        for (day, counts) in self.days.range(first..=today) {
            let value = counts.get(metric);
            let bar = summary.bars.partition_point(|bar| bar.to < *day);
            summary.bars[bar].value += value;
            summary.total += value;
            active += u64::from(*counts != Counts::default());
        }
        summary.average = (summary.total + active / 2).checked_div(active).unwrap_or(0);
        summary
    }

    pub fn path() -> PathBuf {
        data_folder().join("statistics.toml")
    }

    /// A missing file means that nothing was counted yet.
    pub fn load(path: &Path) -> Result<Self, String> {
        crate::config::read(path)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        replace(path, &toml::to_string(self).map_err(std::io::Error::other)?)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn stats(days: &[(Date, u64)]) -> Stats {
        let mut stats = Stats::default();
        for &(day, words) in days {
            stats.add(day, Counts { completions: 1, words, characters: words * 5 });
        }
        stats
    }

    #[test]
    fn counting() {
        assert_eq!(Counts::of(" for the reply!", true), Counts { completions: 1, words: 3, characters: 15 });
        assert_eq!(Counts::of("ause", false), Counts { completions: 0, words: 1, characters: 4 });
        assert_eq!(Counts::of(" شكرا جزيلا", true).words, 2);
        assert_eq!(Counts::of(" — ", true).words, 0);
    }

    #[test]
    fn days_have_no_gaps() {
        let today = date(2026, 3, 1);
        let s = stats(&[(date(2026, 1, 1), 99), (date(2026, 2, 27), 10), (today, 5), (date(2026, 3, 2), 7)]);
        let sum = s.summary(today, Some(4), Group::Day, Metric::Words);
        assert_eq!(sum.bars.iter().map(|b| b.value).collect::<Vec<_>>(), [0, 10, 0, 5]);
        assert_eq!(sum.bars[0].from, date(2026, 2, 26));
        assert_eq!((sum.total, sum.average), (15, 8));
        assert_eq!(s.summary(today, None, Group::Day, Metric::Completions).bars.len(), 60);
    }

    #[test]
    fn weeks_and_months() {
        // 2026-12-29 is a Tuesday.
        let today = date(2026, 12, 29);
        let s = stats(&[(date(2026, 12, 20), 1), (date(2026, 12, 21), 2), (date(2026, 12, 27), 4), (today, 8)]);
        let weeks = s.summary(today, Some(10), Group::Week, Metric::Words).bars;
        let bar = |from, to, value| Bar { from, to, value };
        assert_eq!(
            weeks,
            [
                bar(date(2026, 12, 20), date(2026, 12, 20), 1),
                bar(date(2026, 12, 21), date(2026, 12, 27), 6),
                bar(date(2026, 12, 28), today, 8),
            ]
        );
        let months = s.summary(today, Some(365), Group::Month, Metric::Characters).bars;
        // 365 days reach back to 2025-12-30, so December is there twice.
        assert_eq!((months.len(), months[12].value), (13, 75));
        assert_eq!((months[0].from, months[0].to), (date(2025, 12, 30), date(2025, 12, 31)));
    }

    #[test]
    fn empty_and_saved() {
        let today = date(2026, 12, 29);
        let none = Stats::default().summary(today, None, Group::Month, Metric::Words);
        assert_eq!((none.bars.len(), none.total, none.average), (1, 0, 0));
        let folder = std::env::temp_dir().join(format!("kammil-stats-{}", std::process::id()));
        let path = folder.join("statistics.toml");
        assert_eq!(Stats::load(&path), Ok(Stats::default()));
        let s = stats(&[(today, 3)]);
        s.save(&path).unwrap();
        assert_eq!(Stats::load(&path), Ok(s));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
