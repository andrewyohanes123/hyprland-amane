//! The calendar card under the clock.

use amane::{Center, Color, Column, Full, Rectangle, Row, Service, Widget, children};
use chrono::Datelike;

use crate::services::clock::{CalendarPage, Clock, month_grid};
use crate::theme::{Colors, icons};
use crate::ui;

const CELL: f32 = 40.0;
const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

pub fn card(t: &Colors) -> Rectangle {
    let now = Clock::read().now;
    let today = now.date_naive();
    let (year, month) = CalendarPage::read().month(today);

    let month_name = chrono::NaiveDate::from_ymd_opt(year, month, 1)
        .map(|first| first.format("%B %Y").to_string())
        .unwrap_or_default();

    let showing_today = (year, month) == (today.year(), today.month());

    let header = Column::new(children![
        ui::text(now.format("%A").to_string(), 14.0, t.on_surface_variant),
        ui::strong(now.format("%-d %B %Y").to_string(), 22.0, t.on_surface),
    ])
    .gap(2.0);

    let mut nav = children![
        ui::strong(month_name, 15.0, t.on_surface),
        ui::grow(),
    ];
    if !showing_today {
        nav.push(Box::new(ui::icon_button(
            "cal:today",
            icons::TODAY,
            34.0,
            Color::TRANSPARENT,
            t.on_surface_variant,
            |_| CalendarPage::reset(),
        )));
    }
    nav.push(Box::new(ui::icon_button("cal:prev", icons::CHEVRON_LEFT, 34.0, Color::TRANSPARENT, t.on_surface, |_| {
        CalendarPage::step(-1)
    })));
    nav.push(Box::new(ui::icon_button("cal:next", icons::CHEVRON_RIGHT, 34.0, Color::TRANSPARENT, t.on_surface, |_| {
        CalendarPage::step(1)
    })));

    let width = CELL * 7.0;
    let nav = Row::new(nav).width(width).align(Center);

    let weekdays = Row::new(
        WEEKDAYS
            .iter()
            .enumerate()
            .map(|(index, day)| {
                let color = if index >= 5 { t.tertiary } else { t.on_surface_variant };
                Box::new(
                    Rectangle::new()
                        .width(CELL)
                        .height(28.0)
                        .align_child(Center, Center)
                        .child(ui::strong(*day, 12.0, color)),
                ) as Box<dyn Widget>
            })
            .collect(),
    );

    let mut weeks: Vec<Box<dyn Widget>> = Vec::new();
    for week in month_grid(year, month).chunks(7) {
        let days = week
            .iter()
            .enumerate()
            .map(|(index, (date, inside))| {
                let is_today = *date == today;
                let (fill, color) = if is_today {
                    (t.primary, t.on_primary)
                } else if !inside {
                    (Color::TRANSPARENT, t.outline_variant)
                } else if index >= 5 {
                    (Color::TRANSPARENT, t.tertiary)
                } else {
                    (Color::TRANSPARENT, t.on_surface)
                };
                let label = date.day().to_string();
                let text = if is_today { ui::strong(label, 14.0, color) } else { ui::text(label, 14.0, color) };
                Box::new(
                    Rectangle::new()
                        .width(CELL)
                        .height(CELL)
                        .align_child(Center, Center)
                        .child(
                            Rectangle::new()
                                .width(34.0)
                                .height(34.0)
                                .radius(Full)
                                .fill(fill)
                                .align_child(Center, Center)
                                .child(text),
                        ),
                ) as Box<dyn Widget>
            })
            .collect();
        weeks.push(Box::new(Row::new(days)));
    }

    let body = Column::new(children![
        header,
        ui::space(1.0, 6.0),
        nav,
        weekdays,
        Column::new(weeks),
    ])
    .gap(6.0);

    ui::card(t, width + ui::CARD_PADDING * 2.0, body)
}
