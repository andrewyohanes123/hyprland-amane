//! The widget layout editor in Settings → Desktop: a map of every connected screen's
//! grid. A click picks a widget and a click on a cell moves it there, so nothing has to
//! be dragged. Changes go through the same placement rules and per-screen layouts as
//! the desktop itself, and show there at once.

use std::sync::Mutex;

use amane::{Center, Color, Column, Rectangle, Row, Service, Stack, Widget, children};

use super::{capacity, grid, layout, new_tile, set_menu};
use crate::services::hypr::Hypr;
use crate::settings::{Settings, TileConfig, TileKind, TileSize};
use crate::theme::{Colors, icons};
use crate::ui;

/// Space between the map's cells.
const GAP: f32 = 3.0;
/// The largest a cell and its gap get, so a wide window doesn't blow the map up.
const MOST_PITCH: f32 = 36.0;

/// The picked widget. The kind is kept too: a layout changed from the desktop
/// meanwhile may hold another widget at that index.
#[derive(Clone, PartialEq)]
struct Picked {
    monitor: String,
    index: usize,
    kind: TileKind,
}

static PICKED: Mutex<Option<Picked>> = Mutex::new(None);
/// Why the last change didn't happen (or not fully): the screen and the message.
static NOTICE: Mutex<Option<(String, String)>> = Mutex::new(None);

fn pick(value: Option<Picked>) {
    if let Ok(mut picked) = PICKED.lock() {
        *picked = value;
    }
}

fn notice(monitor: &str, message: Option<String>) {
    if let Ok(mut notice) = NOTICE.lock() {
        *notice = message.map(|message| (monitor.to_string(), message));
    }
}

/// The layout after one widget changed, or `None` when the screen has no room for it.
fn changed(tiles: &[TileConfig], index: usize, (columns, rows): (u32, u32), change: impl FnOnce(&mut TileConfig)) -> Option<Vec<TileConfig>> {
    let mut tiles = tiles.to_vec();
    change(tiles.get_mut(index)?);
    grid::resolve(&mut tiles, index, columns, rows);
    grid::is_settled(&tiles, columns, rows).then_some(tiles)
}

fn save(monitor: &str, tiles: Vec<TileConfig>) {
    // an open tile menu on the desktop points at a tile by its index
    set_menu(None);
    let monitor = monitor.to_string();
    Settings::change(move |settings| {
        settings.tiles.insert(monitor, tiles);
    });
}

fn edit(picked: &Picked, change: impl FnOnce(&mut TileConfig)) {
    let tiles = layout(&picked.monitor);
    if tiles.get(picked.index).is_none_or(|tile| tile.kind != picked.kind) {
        return;
    }
    match changed(&tiles, picked.index, capacity(&picked.monitor), change) {
        Some(tiles) => {
            notice(&picked.monitor, None);
            save(&picked.monitor, tiles);
        }
        None => notice(&picked.monitor, Some(String::from("There is no room for that on this screen."))),
    }
}

fn add(monitor: &str, kind: TileKind) {
    let mut tiles = layout(monitor);
    let (columns, rows) = capacity(monitor);
    match new_tile(&tiles, kind, columns, rows) {
        Some(tile) => {
            tiles.push(tile);
            pick(Some(Picked { monitor: monitor.to_string(), index: tiles.len() - 1, kind }));
            notice(monitor, None);
            save(monitor, tiles);
        }
        None => notice(monitor, Some(format!("There is no room for {} on this screen.", kind.label()))),
    }
}

fn remove(picked: &Picked) {
    let mut tiles = layout(&picked.monitor);
    if tiles.get(picked.index).is_some_and(|tile| tile.kind == picked.kind) {
        tiles.remove(picked.index);
        pick(None);
        notice(&picked.monitor, None);
        save(&picked.monitor, tiles);
    }
}

fn copy_to_all(from: &str, monitors: &[String]) {
    let tiles = layout(from);
    let mut layouts = Vec::new();
    let mut short = Vec::new();
    for monitor in monitors.iter().filter(|monitor| *monitor != from) {
        let (columns, rows) = capacity(monitor);
        let refitted = grid::refit(&tiles, columns, rows);
        if refitted.len() < tiles.len() {
            short.push(monitor.clone());
        }
        layouts.push((monitor.clone(), refitted));
    }
    pick(None);
    notice(from, (!short.is_empty()).then(|| format!("Not every widget fits on {}.", short.join(", "))));
    set_menu(None);
    Settings::change(move |settings| settings.tiles.extend(layouts));
}

/// The "Widget layout" card.
pub fn section(t: &Colors, width: f32) -> Rectangle {
    let inner = width - 40.0;
    let monitors = Hypr::read().monitors.clone();
    let picked = PICKED.lock().ok().and_then(|picked| picked.clone());
    let notice = NOTICE.lock().ok().and_then(|notice| notice.clone());

    let hint = ui::text("Click a widget, then click where its top left corner should go.", 13.0, t.on_surface_variant).wrap().max_lines(2);
    let hint_height = hint.height_in(inner);
    let mut rows: Vec<Box<dyn Widget>> = vec![Box::new(Rectangle::new().width(inner).height(hint_height).child(hint))];

    for monitor in &monitors {
        let tiles = layout(monitor);
        let picked = picked
            .clone()
            .filter(|picked| picked.monitor == *monitor && tiles.get(picked.index).is_some_and(|tile| tile.kind == picked.kind));

        let mut header = children![ui::icon(icons::DESKTOP_WINDOWS, 18.0, t.on_surface_variant), ui::strong(monitor.clone(), 15.0, t.on_surface), ui::grow()];
        if monitors.len() > 1 {
            let (from, all) = (monitor.clone(), monitors.clone());
            header.push(Box::new(ui::pill_button(
                &format!("editor:copy:{monitor}"),
                Some(icons::CONTENT_COPY),
                "Copy to all screens",
                34.0,
                t.secondary_container,
                t.on_secondary_container,
                move |_| copy_to_all(&from, &all),
            )));
        }

        let mut parts: Vec<Box<dyn Widget>> = vec![Box::new(Row::new(header).gap(8.0).align(Center).width(inner))];
        parts.push(Box::new(map(t, monitor, &tiles, picked.as_ref(), inner)));
        if let Some(picked) = &picked {
            parts.push(Box::new(controls(t, picked, tiles[picked.index].size, inner)));
        }
        if let Some((_, message)) = notice.as_ref().filter(|(name, _)| name == monitor) {
            parts.push(Box::new(ui::text(message.clone(), 13.0, t.error)));
        }
        if let Some(choices) = missing(t, monitor, &tiles, inner) {
            parts.push(Box::new(choices));
        }
        rows.push(Box::new(Column::new(parts).gap(12.0).width(inner)));
    }

    crate::settings_window::group(t, "Widget layout", width, rows)
}

/// One screen's grid with its widgets in place.
fn map(t: &Colors, monitor: &str, tiles: &[TileConfig], picked: Option<&Picked>, inner: f32) -> Rectangle {
    let (columns, rows) = capacity(monitor);
    let padding = 8.0;
    let pitch = ((inner - padding * 2.0 + GAP) / columns as f32).min(MOST_PITCH);
    let cell = pitch - GAP;
    let at = |column: u32, row: u32| (column as f32 * pitch, row as f32 * pitch);
    let (width, height) = (columns as f32 * pitch - GAP, rows as f32 * pitch - GAP);

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let (x, y) = at(column, row);
            let rect = Rectangle::new().width(cell).height(cell).radius(4.0);
            // the cells only answer while there is a widget to put on them
            let rect = match picked.cloned() {
                Some(picked) => {
                    let rect = rect.on_click(move |_| {
                        edit(&picked, |tile| {
                            tile.column = column;
                            tile.row = row;
                        })
                    });
                    ui::interactive(rect, &format!("editor:cell:{monitor}:{column}:{row}"), t.surface_container_highest, t.primary)
                }
                None => rect.fill(t.surface_container_highest),
            };
            layers.push(Box::new(rect.translate(x, y)));
        }
    }

    for (index, tile) in tiles.iter().enumerate() {
        let (x, y) = at(tile.column, tile.row);
        let (across, down) = tile.size.cells();
        let (tile_width, tile_height) = (across as f32 * pitch - GAP, down as f32 * pitch - GAP);
        let chosen = picked.is_some_and(|picked| picked.index == index);
        let (fill, content) = if chosen { (t.primary, t.on_primary) } else { (t.secondary_container, t.on_secondary_container) };

        let icon_size = (cell * 0.75).min(20.0);
        let mut parts = children![ui::icon(icon(tile.kind), icon_size, content)];
        // a name only where it can be read
        if across > 2 {
            let room = tile_width - icon_size - 14.0;
            let label = ui::strong(tile.kind.label(), 12.0, content);
            if ui::width_of(&label) <= room {
                parts.push(Box::new(label));
            }
        }

        let next = (!chosen).then(|| Picked { monitor: monitor.to_string(), index, kind: tile.kind });
        let monitor = monitor.to_string();
        let rect = Rectangle::new()
            .width(tile_width)
            .height(tile_height)
            .radius(6.0)
            .align_child(Center, Center)
            .on_click({
                let monitor = monitor.clone();
                move |_| {
                    notice(&monitor, None);
                    pick(next.clone());
                }
            })
            .child(Row::new(parts).gap(6.0).align(Center));
        layers.push(Box::new(ui::interactive(rect, &format!("editor:tile:{monitor}:{index}"), fill, content).translate(x, y)));
    }

    // a layout saved on a larger screen may reach past the grid
    let screen = Rectangle::new()
        .width(width + padding * 2.0)
        .height(height + padding * 2.0)
        .radius(14.0)
        .fill(t.surface_container_low)
        .clip()
        .padding(padding)
        .child(Stack::new(layers).width(width).height(height));
    Rectangle::new().width(inner).height(height + padding * 2.0).align_child(Center, Center).child(screen)
}

/// Size, one-cell steps and removal for the picked widget.
fn controls(t: &Colors, picked: &Picked, size: TileSize, inner: f32) -> Column {
    let sizes: Vec<(Option<char>, &str)> = TileSize::ALL.iter().map(|size| (None, size.label())).collect();
    let current = TileSize::ALL.iter().position(|other| *other == size).unwrap_or(0);
    let resize = picked.clone();
    let sizes = ui::segmented("editor:size", &sizes, current, inner.min(400.0), t, move |index| {
        edit(&resize, |tile| tile.size = TileSize::ALL[index]);
    });

    // steps reach the cells the widget itself covers, which a click can't
    let step = |name: &str, codepoint: char, dx: i32, dy: i32| {
        let picked = picked.clone();
        Box::new(ui::icon_button(&format!("editor:step:{name}"), codepoint, 36.0, t.secondary_container, t.on_secondary_container, move |_| {
            edit(&picked, |tile| {
                tile.column = tile.column.saturating_add_signed(dx);
                tile.row = tile.row.saturating_add_signed(dy);
            })
        })) as Box<dyn Widget>
    };
    let gone = picked.clone();
    let actions = Row::new(vec![
        step("left", icons::CHEVRON_LEFT, -1, 0),
        step("up", icons::ARROW_UPWARD, 0, -1),
        step("down", icons::ARROW_DOWNWARD, 0, 1),
        step("right", icons::CHEVRON_RIGHT, 1, 0),
        Box::new(ui::grow()),
        Box::new(ui::pill_button("editor:remove", Some(icons::DELETE), "Remove", 36.0, Color::TRANSPARENT, t.error, move |_| remove(&gone))),
    ])
    .gap(8.0)
    .align(Center)
    .width(inner);

    Column::new(children![ui::strong(picked.kind.label(), 14.0, t.on_surface), sizes, actions]).gap(10.0).width(inner)
}

/// "Add widget" and the kinds this screen doesn't show yet.
fn missing(t: &Colors, monitor: &str, tiles: &[TileConfig], inner: f32) -> Option<Column> {
    let gap = 8.0;
    let mut lines: Vec<Vec<Box<dyn Widget>>> = vec![Vec::new()];
    let mut used = 0.0;
    for kind in TileKind::ALL.into_iter().filter(|kind| tiles.iter().all(|tile| tile.kind != *kind)) {
        let name = monitor.to_string();
        let button = ui::pill_button(
            &format!("editor:add:{monitor}:{kind:?}"),
            Some(icons::ADD),
            kind.label(),
            34.0,
            t.secondary_container,
            t.on_secondary_container,
            move |_| add(&name, kind),
        );
        let width = ui::width_of(&button);
        if used > 0.0 && used + width > inner {
            lines.push(Vec::new());
            used = 0.0;
        }
        used += width + gap;
        lines.last_mut()?.push(Box::new(button));
    }
    if lines[0].is_empty() {
        return None;
    }
    let mut parts = children![ui::text("Add widget", 13.0, t.on_surface_variant)];
    parts.extend(lines.into_iter().map(|line| Box::new(Row::new(line).gap(gap)) as Box<dyn Widget>));
    Some(Column::new(parts).gap(gap).width(inner))
}

fn icon(kind: TileKind) -> char {
    match kind {
        TileKind::Cpu => icons::DEVELOPER_BOARD,
        TileKind::Memory => icons::MEMORY,
        TileKind::Disk => icons::HARD_DRIVE,
        TileKind::DiskIo => icons::SWAP_VERT,
        TileKind::Network => icons::LAN,
        TileKind::NowPlaying => icons::MUSIC_NOTE,
        TileKind::Power => icons::POWER_SETTINGS_NEW,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (u32, u32) = (12, 8);

    #[test]
    fn moving_onto_a_widget_makes_it_step_aside() {
        let before = grid::defaults();
        let after = changed(&before, 0, ROOM, |tile| tile.column = 2).expect("there is room");
        assert_eq!((after[0].column, after[0].row), (2, 0));
        assert!(grid::is_settled(&after, ROOM.0, ROOM.1));
        // Memory was there; everything else stays
        assert_ne!(after[1], before[1]);
        assert_eq!(after[2..], before[2..]);
    }

    #[test]
    fn moving_past_the_edge_stops_at_it() {
        let after = changed(&grid::defaults(), 0, ROOM, |tile| (tile.column, tile.row) = (11, 7)).expect("there is room");
        assert_eq!((after[0].column, after[0].row), (10, 6));
    }

    #[test]
    fn growing_keeps_widgets_apart_or_does_nothing() {
        let grown = changed(&grid::defaults(), 0, ROOM, |tile| tile.size = TileSize::Large).expect("there is room");
        assert!(grid::is_settled(&grown, ROOM.0, ROOM.1));
        // six medium tiles fill a 4 by 6 grid
        assert_eq!(changed(&grid::defaults(), 0, (4, 6), |tile| tile.size = TileSize::Large), None);
    }

    #[test]
    fn a_widget_that_is_gone_changes_nothing() {
        assert_eq!(changed(&grid::defaults(), 9, ROOM, |tile| tile.column = 0), None);
    }
}
