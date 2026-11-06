//! Local time for the bar, and the month the calendar card shows.

use std::time::Duration;

use amane::Service;
use chrono::{Datelike, Local, NaiveDate, Timelike};

pub struct Clock {
    pub now: chrono::DateTime<Local>,
}

impl Service for Clock {
    fn new() -> Self {
        Self { now: Local::now() }
    }

    fn interval() -> Duration {
        Duration::from_secs(1)
    }

    // the bar shows minutes, so a new second alone redraws nothing
    fn update(&mut self) -> bool {
        let now = Local::now();
        let changed = (now.hour(), now.minute(), now.day()) != (self.now.hour(), self.now.minute(), self.now.day());
        self.now = now;
        changed
    }
}

/// The month shown by the calendar card, as (year, month 1-12). `None` means this month.
#[derive(Default)]
pub struct CalendarPage {
    pub shown: Option<(i32, u32)>,
}

impl Service for CalendarPage {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_secs(3600)
    }
}

impl CalendarPage {
    pub fn month(&self, today: NaiveDate) -> (i32, u32) {
        self.shown.unwrap_or((today.year(), today.month()))
    }

    pub fn step(months: i32) {
        let today = Local::now().date_naive();
        let mut page = CalendarPage::write();
        let (year, month) = page.month(today);
        let index = year * 12 + month as i32 - 1 + months;
        page.shown = Some((index.div_euclid(12), index.rem_euclid(12) as u32 + 1));
    }

    pub fn reset() {
        CalendarPage::write().shown = None;
    }
}

/// The days to show for a month, Monday first, padded with the neighbouring
/// months' days to whole weeks. Each entry is (date, inside the month).
pub fn month_grid(year: i32, month: u32) -> Vec<(NaiveDate, bool)> {
    let Some(first) = NaiveDate::from_ymd_opt(year, month, 1) else {
        return Vec::new();
    };

    let lead = first.weekday().num_days_from_monday() as i64;
    let start = first - chrono::Duration::days(lead);

    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    let days_in_month = next_month.map_or(31, |next| (next - first).num_days());

    let cells = (lead + days_in_month + 6) / 7 * 7;

    (0..cells)
        .map(|offset| {
            let date = start + chrono::Duration::days(offset);
            (date, date.month() == month)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn november_2026_starts_on_a_sunday() {
        let grid = month_grid(2026, 11);
        // 1 Nov 2026 is a Sunday, so six days of October lead
        assert_eq!(grid[0].0, NaiveDate::from_ymd_opt(2026, 10, 26).unwrap());
        assert!(!grid[5].1);
        assert_eq!(grid[6].0, NaiveDate::from_ymd_opt(2026, 11, 1).unwrap());
        assert!(grid[6].1);
        assert_eq!(grid.len() % 7, 0);
        assert_eq!(grid.iter().filter(|(_, inside)| *inside).count(), 30);
    }

    #[test]
    fn february_in_a_leap_year() {
        let grid = month_grid(2028, 2);
        assert_eq!(grid.iter().filter(|(_, inside)| *inside).count(), 29);
    }

    #[test]
    fn steps_across_years() {
        let index: i32 = 2026 * 12 + 12 - 1 + 1;
        assert_eq!((index.div_euclid(12), index.rem_euclid(12) + 1), (2027, 1));
    }
}
