//! Left side of the bar: workspaces, the app on this monitor, and what's playing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use amane::{
    Animation, Button, Center, Column, Easing, Full, Image, Monitor, Rectangle, Row, Scroll, Service,
    Stack, Weight, Widget, Workspaces, children,
};

use super::{Anchor, BarMetrics, island, island_with, toggle};
use crate::services::apps_index::AppIndex;
use crate::services::hypr::Hypr;
use crate::services::now_playing::NowPlaying;
use crate::services::ui_state::{Panel, Ui};
use crate::settings::{BarItem, BarSettings};
use crate::theme::{Colors, icons};
use crate::ui;

/// How much wider the active workspace's slot is than the others.
const ACTIVE_STRETCH: f32 = 1.75;
const LABEL_WIDTH: f32 = 260.0;

/// The focused-workspace pill slides and stretches between slots; one per monitor.
struct Pill {
    x: Animation<f32>,
    width: Animation<f32>,
}

thread_local! {
    static PILLS: RefCell<HashMap<String, Pill>> = RefCell::new(HashMap::new());
}

pub fn islands(t: &Colors, m: &BarMetrics, bar: &BarSettings, monitor: &Monitor) -> Vec<Box<dyn Widget>> {
    let mut islands: Vec<Box<dyn Widget>> = Vec::new();
    let mut x = m.start();

    if bar.shows(BarItem::Workspaces) {
        let workspaces = workspaces(t, m, monitor);
        x += ui::width_of(&workspaces) + m.gap;
        islands.push(Box::new(workspaces));
    }

    if bar.shows(BarItem::App) {
        let app = focused_app(t, m, monitor);
        x += ui::width_of(&app) + m.gap;
        islands.push(Box::new(app));
    }

    if bar.shows(BarItem::Media)
        && let Some(media) = spotify(t, m, monitor, x)
    {
        islands.push(Box::new(media));
    }

    islands
}

/// Left edges and widths of evenly spaced slots, the active one stretched.
pub fn slot_layout(count: usize, active: usize, slot: f32, gap: f32) -> Vec<(f32, f32)> {
    let mut x = 0.0;
    (0..count)
        .map(|index| {
            let width = if index == active { slot * ACTIVE_STRETCH } else { slot };
            let placed = (x, width);
            x += width + gap;
            placed
        })
        .collect()
}

fn workspaces(t: &Colors, m: &BarMetrics, monitor: &Monitor) -> Rectangle {
    let list: Vec<(i64, String, bool, bool, u32)> = Workspaces::read()
        .list()
        .iter()
        .filter(|workspace| workspace.output() == Some(monitor.name.as_str()))
        .map(|workspace| {
            let label = workspace
                .name()
                .map(|name| name.chars().take(2).collect())
                .unwrap_or_else(|| workspace.index().to_string());
            (workspace.id(), label, workspace.active(), workspace.focused(), workspace.windows())
        })
        .collect();

    let active = list.iter().position(|(_, _, active, _, _)| *active).unwrap_or(0);
    let monitor_focused = list.iter().any(|(_, _, _, focused, _)| *focused);

    let slot = m.island - 8.0;
    let gap = (m.spacing * 0.5).round();
    let layout = slot_layout(list.len().max(1), active, slot, gap);
    let (target_x, target_width) = layout.get(active).copied().unwrap_or((0.0, slot * ACTIVE_STRETCH));

    let (pill_x, pill_width) = PILLS.with_borrow_mut(|pills| {
        let pill = pills.entry(monitor.name.clone()).or_insert_with(|| Pill {
            x: Animation::new(target_x).duration(Duration::from_millis(280)).easing(Easing::Out),
            width: Animation::new(target_width).duration(Duration::from_millis(280)).easing(Easing::Out),
        });
        pill.x.to(target_x);
        pill.width.to(target_width);
        (pill.x.value(), pill.width.value())
    });

    let mut slots: Vec<Box<dyn Widget>> = Vec::new();
    for (index, (id, label, is_active, _, windows)) in list.iter().enumerate() {
        let width = layout[index].1;
        let color = if *is_active {
            t.on_primary
        } else if *windows > 0 {
            t.on_surface
        } else {
            t.on_surface_variant
        };

        let id = *id;
        let mut slot_rect = Rectangle::new()
            .width(width)
            .height(slot)
            .radius(Full)
            .align_child(Center, Center)
            .on_click(move |_| Workspaces::focus(id))
            .child(ui::text(label.clone(), 13.0, color).weight(if *is_active { Weight::Bold } else { Weight::Medium }));

        if *is_active {
            slot_rect = slot_rect.cursor(amane::Pointer);
        } else {
            // inactive workspaces stand out from the island: a lighter surface and a thin
            // outline, a little stronger for those that have windows
            let (fill, edge) = if *windows > 0 {
                (crate::theme::Colors::layer(t.surface_container_highest, t.on_surface, 0.10), crate::theme::alpha(t.outline, 0.55))
            } else {
                (t.surface_container_highest, crate::theme::alpha(t.outline_variant, 0.8))
            };
            slot_rect = ui::interactive(slot_rect.border(1.0, edge), &format!("bar:ws:{}:{id}", monitor.name), fill, t.on_surface);
        }
        slots.push(Box::new(slot_rect));
    }

    let width = layout.last().map(|(x, width)| x + width).unwrap_or(slot);

    // the focused monitor's pill is primary, the others' quieter
    let pill = Rectangle::new()
        .width(pill_width)
        .height(slot)
        .radius(Full)
        .fill(if monitor_focused { t.primary } else { t.secondary })
        .translate(pill_x, 0.0);

    let ids: Vec<i64> = list.iter().map(|(id, ..)| *id).collect();
    let content = Stack::new(children![pill, Row::new(slots).gap(gap)]).width(width).height(slot);

    island_with(t, m, content, 4.0).on_scroll(move |scroll: Scroll| step_workspace(&ids, active, scroll))
}

fn step_workspace(ids: &[i64], active: usize, scroll: Scroll) {
    if ids.is_empty() || scroll.y.abs() < 0.5 {
        return;
    }
    let next = if scroll.y > 0.0 { (active + 1).min(ids.len() - 1) } else { active.saturating_sub(1) };
    if next != active {
        Workspaces::focus(ids[next]);
    }
}

/// A heading over a smaller second line, as wide as the longer one (up to a limit).
pub(super) fn two_lines(heading: &str, detail: &str, heading_color: amane::Color, detail_color: amane::Color) -> Column {
    let top = ui::strong(heading, 13.0, heading_color);
    let bottom = ui::text(detail, 11.5, detail_color);
    let width = ui::width_of(&top).max(ui::width_of(&bottom)).min(LABEL_WIDTH);

    let mut lines: Vec<Box<dyn Widget>> = vec![Box::new(
        Rectangle::new().width(width).height(16.0).align_child(amane::Start, Center).child(ui::strong(heading, 13.0, heading_color).elide()),
    )];
    if !detail.is_empty() {
        lines.push(Box::new(
            Rectangle::new().width(width).height(14.0).align_child(amane::Start, Center).child(ui::text(detail, 11.5, detail_color).elide()),
        ));
    }
    Column::new(lines).gap(1.0)
}

fn focused_app(t: &Colors, m: &BarMetrics, monitor: &Monitor) -> Rectangle {
    let (shown, focused) = {
        let hypr = Hypr::read();
        (hypr.window_on(&monitor.name), hypr.focused_monitor == monitor.name)
    };

    let Some((class, title)) = shown else {
        let content = Row::new(children![
            ui::icon(icons::DESKTOP_WINDOWS, 18.0, t.on_surface_variant),
            two_lines("Desktop", "No windows", t.on_surface, t.on_surface_variant),
        ])
        .gap(m.inner_gap + 2.0)
        .align(Center);
        return island(t, m, content);
    };

    let index = AppIndex::read();
    let entry = index.for_class(&class);
    let name = entry.map(|entry| entry.name.clone()).unwrap_or_else(|| pretty_class(&class));
    let icon_path = entry.and_then(|entry| entry.icon_path.clone());
    drop(index);

    let leading: Box<dyn Widget> = match icon_path {
        Some(path) => Box::new(Rectangle::new().width(22.0).height(22.0).fill(Image::contain(path).thumbnail(44, 44))),
        None => Box::new(ui::icon(icons::WEB_ASSET, 20.0, t.on_surface_variant)),
    };

    let heading = if focused { t.on_surface } else { t.on_surface_variant };
    let detail = if title == name { String::new() } else { title };

    let content = Row::new(vec![leading, Box::new(two_lines(&name, &detail, heading, t.on_surface_variant))])
        .gap(m.inner_gap + 2.0)
        .align(Center);
    island(t, m, content)
}

fn pretty_class(class: &str) -> String {
    let last = class.rsplit('.').next().unwrap_or(class);
    let mut letters = last.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

fn spotify(t: &Colors, m: &BarMetrics, monitor: &Monitor, x: f32) -> Option<Rectangle> {
    let spotify = NowPlaying::read().clone();
    if !spotify.active {
        return None;
    }

    let open = Ui::read().is_open(&Panel::Media, &monitor.name);

    let cover: Box<dyn Widget> = match &spotify.art {
        Some(path) => Box::new(
            Rectangle::new().width(28.0).height(28.0).radius(8.0).fill(Image::cover(path.clone()).thumbnail(64, 64)),
        ),
        None => Box::new(
            Rectangle::new()
                .width(28.0)
                .height(28.0)
                .radius(8.0)
                .fill(t.secondary_container)
                .align_child(Center, Center)
                .child(ui::icon(icons::MUSIC_NOTE, 16.0, t.on_secondary_container)),
        ),
    };

    let state = if spotify.playing { icons::PAUSE } else { icons::PLAY_ARROW };
    let title = if spotify.title.is_empty() { spotify.identity.clone() } else { spotify.title.clone() };

    let content = Row::new(vec![
        cover,
        Box::new(two_lines(&title, &spotify.artist, t.on_surface, t.on_surface_variant)),
        Box::new(ui::icon(state, 18.0, t.primary)),
    ])
    .gap(m.inner_gap + 2.0)
    .align(Center);

    let fill = if open { t.secondary_container } else { super::island_fill(t) };
    let key = format!("bar:spotify:{}", monitor.name);
    let monitor = monitor.name.clone();

    // the cover sits close to the island's rounded end
    let rect = island_with(t, m, content, (m.island - 28.0) / 2.0 + 2.0)
        .on_click(move |button| match button {
            Button::Middle => NowPlaying::play_pause(),
            _ => toggle(Panel::Media, &monitor, Anchor::Left(x)),
        })
        .on_scroll(|scroll: Scroll| {
            if scroll.y > 0.5 {
                NowPlaying::next();
            } else if scroll.y < -0.5 {
                NowPlaying::previous();
            }
        });

    Some(ui::interactive(rect, &key, fill, t.on_surface))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_even_and_the_active_one_wider() {
        let layout = slot_layout(4, 1, 28.0, 6.0);
        assert_eq!(layout[0], (0.0, 28.0));
        assert_eq!(layout[1], (34.0, 49.0));
        assert_eq!(layout[2], (89.0, 28.0));
        // equal gaps everywhere
        for pair in layout.windows(2) {
            assert_eq!(pair[1].0 - (pair[0].0 + pair[0].1), 6.0);
        }
    }
}
