//! Desktop tiles: CPU, memory, disk usage, disk I/O, network, now playing and power on
//! a Metro-style grid, one grid per monitor, under every window. Right-click a tile to
//! resize or remove it, drag it to move it; the layout is saved per monitor. Only the
//! tiles take the pointer, the rest of the desktop stays click-through.
//!
//! A drag stays inside this window until the button is let go: the tile follows the
//! pointer, the others make room in a preview, and the layout is saved once, on the
//! drop. amane finds the dragged tile again in each new frame by its place in the
//! frame's list of hit areas, so every frame starts with one invisible hit rectangle
//! per tile, in layout order; what the tiles show (however many rectangles that
//! takes) comes after them.
//!
//! Hyprland takes the pointer away from a layer that resizes under it, which ends the
//! drag, so the window never resizes while a tile is held: it grows to the whole grid
//! once, as the tile lifts, and takes the pointer everywhere until the tile lands.

pub mod editor;
pub mod grid;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use amane::{
    Animation, Arc, Button, Canvas, Cap, Center, Circle, Color, Column, Easing, Image, InputArea, Layer,
    LayerWindow, Link, Monitor, Network, Padding, Parent, Path, Point, Rectangle, Row, Service, Shadow, Shape,
    Stack, Text, Widget, Zone, children, shapes,
};

use crate::overlay::{battery, power_menu};
use crate::services::now_playing::NowPlaying;
use crate::services::power::Power;
use crate::services::sysstats::{SysStats, bytes};
use crate::services::thermal;
use crate::services::ui_state::{Panel, Ui};
use crate::settings::{DesktopPart, Part, Settings, TileConfig, TileKind, TileSize};
use crate::theme::{Colors, Theme, alpha, icons};
use crate::ui;

/// The tile being dragged.
struct Drag {
    monitor: String,
    index: usize,
    /// Where on the tile it was picked up.
    grab: Point,
    /// The tile's top-left corner when it was picked up, and now.
    origin: (f32, f32),
    live: (f32, f32),
    /// Past a few pixels; until then the press is a click and nothing lifts.
    moved: bool,
    /// The layout as it would be if the tile were let go here.
    preview: Vec<TileConfig>,
}

static DRAG: Mutex<Option<Drag>> = Mutex::new(None);
/// The tile whose menu is open: monitor and tile index.
static MENU: Mutex<Option<(String, usize)>> = Mutex::new(None);
/// Set when a drag ends: the release that ends it must not also press a button inside
/// the tile, since Now Playing's controls travel with it.
static DRAG_ENDED: AtomicBool = AtomicBool::new(false);
/// Each monitor's grid in cells, as its last frame measured it, for placing new tiles.
static CAPACITY: Mutex<BTreeMap<String, (u32, u32)>> = Mutex::new(BTreeMap::new());

/// How far the pointer moves before a press becomes a drag.
const LIFT: f32 = 4.0;
/// How long a tile takes to glide to a new cell.
const GLIDE: Duration = Duration::from_millis(180);
/// Room for the tiles' shadows.
const SHADOW: f32 = 28.0;

struct Glide {
    x: Animation<f32>,
    y: Animation<f32>,
    /// Where the glide started and where it goes, and when it arrives: the window
    /// covers the whole path at once instead of following the tile frame by frame.
    from: (f32, f32),
    target: (f32, f32),
    until: Instant,
}

thread_local! {
    static GLIDES: RefCell<HashMap<(String, usize), Glide>> = RefCell::new(HashMap::new());
}

/// One monitor's grid: its size in cells and in pixels.
#[derive(Clone, Copy)]
struct Grid {
    columns: u32,
    rows: u32,
    width: f32,
    height: f32,
}

fn menu() -> Option<(String, usize)> {
    MENU.lock().ok().and_then(|menu| menu.clone())
}

fn set_menu(value: Option<(String, usize)>) {
    if let Ok(mut menu) = MENU.lock() {
        *menu = value;
    }
}

fn layout(monitor: &str) -> Vec<TileConfig> {
    Part::<DesktopPart>::read().0.tiles.get(monitor).cloned().unwrap_or_else(grid::defaults)
}

fn capacity(monitor: &str) -> (u32, u32) {
    CAPACITY.lock().ok().and_then(|capacity| capacity.get(monitor).copied()).unwrap_or((20, 10))
}

/// Every monitor the tiles know: those with a saved layout and those drawn since start.
fn monitors() -> BTreeSet<String> {
    let mut names: BTreeSet<String> = Part::<DesktopPart>::read().0.tiles.keys().cloned().collect();
    if let Ok(capacity) = CAPACITY.lock() {
        names.extend(capacity.keys().cloned());
    }
    names
}

/// Changes one monitor's layout and settles overlaps around the changed tile.
fn edit(monitor: &str, index: usize, columns: u32, rows: u32, change: impl FnOnce(&mut TileConfig) + 'static) {
    let monitor = monitor.to_string();
    let mut tiles = layout(&monitor);
    let Some(tile) = tiles.get_mut(index) else {
        return;
    };
    change(tile);
    grid::resolve(&mut tiles, index, columns, rows);
    if tiles == layout(&monitor) {
        return;
    }
    Settings::change(move |settings| {
        settings.tiles.insert(monitor, tiles);
    });
}

/// Whether any monitor shows a tile of this kind.
pub fn shows(kind: TileKind) -> bool {
    monitors().iter().any(|monitor| layout(monitor).iter().any(|tile| tile.kind == kind))
}

/// A medium tile of this kind (small if that's all that fits) in the first free cell.
fn new_tile(tiles: &[TileConfig], kind: TileKind, columns: u32, rows: u32) -> Option<TileConfig> {
    [TileSize::Medium, TileSize::Small]
        .into_iter()
        .find_map(|size| grid::first_free(tiles, size, columns, rows).map(|(column, row)| TileConfig { kind, size, column, row }))
}

/// Puts a medium tile of this kind (small if that's all that fits) on every monitor
/// that doesn't have one yet, in the first free cell.
pub fn add_tile(kind: TileKind) -> String {
    let mut layouts = BTreeMap::new();
    let mut full = Vec::new();
    for monitor in monitors() {
        let mut tiles = layout(&monitor);
        if tiles.iter().any(|tile| tile.kind == kind) {
            continue;
        }
        let (columns, rows) = capacity(&monitor);
        match new_tile(&tiles, kind, columns, rows) {
            Some(tile) => {
                tiles.push(tile);
                layouts.insert(monitor, tiles);
            }
            None => full.push(monitor),
        }
    }
    let added = !layouts.is_empty();
    if added {
        Settings::change(move |settings| settings.tiles.extend(layouts));
    }
    match (added, full.is_empty()) {
        (_, false) => format!("no room on {}", full.join(", ")),
        (true, true) => String::from("ok"),
        (false, true) => String::from("already shown"),
    }
}

/// Takes every tile of this kind off every monitor.
pub fn remove_tile(kind: TileKind) -> String {
    let mut layouts = BTreeMap::new();
    for monitor in monitors() {
        let mut tiles = layout(&monitor);
        let before = tiles.len();
        tiles.retain(|tile| tile.kind != kind);
        if tiles.len() != before {
            layouts.insert(monitor, tiles);
        }
    }
    if layouts.is_empty() {
        return String::from("not shown");
    }
    set_menu(None);
    Settings::change(move |settings| settings.tiles.extend(layouts));
    String::from("ok")
}

/// `tile add|remove <kind>`.
pub fn ipc(arguments: &[String]) -> String {
    let usage = || String::from("usage: tile <add|remove> <cpu|memory|disk|diskio|network|nowplaying|power>");
    let Some(kind) = arguments.get(1).and_then(|name| TileKind::parse(name)) else {
        return usage();
    };
    match arguments.first().map(String::as_str) {
        Some("add") => add_tile(kind),
        Some("remove") => remove_tile(kind),
        _ => usage(),
    }
}

/// A move of the pointer while a tile is held; amane reports the press as the first.
/// `drawn` is where the tile's hit area was in the frame that made this handler, and
/// `point` is the pointer on that area.
fn dragged(monitor: &str, index: usize, drawn: (f32, f32), point: Point, area: Grid) {
    let Ok(mut held) = DRAG.lock() else {
        return;
    };

    let ongoing = held.as_ref().is_some_and(|drag| drag.monitor == monitor && drag.index == index);
    if !ongoing {
        DRAG_ENDED.store(false, Ordering::Relaxed);
        *held = Some(Drag {
            monitor: monitor.to_string(),
            index,
            grab: point,
            origin: drawn,
            live: drawn,
            moved: false,
            preview: layout(monitor),
        });
        return;
    }

    let drag = held.as_mut().expect("checked above");
    let Some(tile) = drag.preview.get(index).copied() else {
        return;
    };
    let (width, height) = grid::size(tile.size);
    let x = (drawn.0 + point.x - drag.grab.x).clamp(0.0, (area.width - width).max(0.0));
    let y = (drawn.1 + point.y - drag.grab.y).clamp(0.0, (area.height - height).max(0.0));
    drag.live = (x, y);

    if !drag.moved && ((x - drag.origin.0).abs() > LIFT || (y - drag.origin.1).abs() > LIFT) {
        drag.moved = true;
        set_menu(None);
    }
    if !drag.moved {
        return;
    }

    // the preview starts over from the saved layout, so tiles pushed aside go back
    // once the dragged one moves on
    let (column, row) = grid::snap(x, y);
    if (tile.column, tile.row) != (column, row) {
        let mut preview = layout(monitor);
        if let Some(moving) = preview.get_mut(index) {
            moving.column = column;
            moving.row = row;
        }
        grid::resolve(&mut preview, index, area.columns, area.rows);
        drag.preview = preview;
    }
}

/// The button was let go (or the pointer left the window): the preview becomes the layout.
fn drag_ended(monitor: &str, index: usize) {
    let Some(drag) = DRAG.lock().ok().and_then(|mut held| held.take()) else {
        return;
    };
    if drag.monitor != monitor || drag.index != index || !drag.moved {
        return;
    }
    DRAG_ENDED.store(true, Ordering::Relaxed);
    if drag.preview != layout(monitor) {
        let (monitor, tiles) = (monitor.to_string(), drag.preview);
        Settings::change(move |settings| {
            settings.tiles.insert(monitor, tiles);
        });
    }
}

/// A click handler for a button inside a tile, which ignores the release ending a drag.
fn control(action: impl Fn() + 'static) -> impl Fn(Button) + 'static {
    move |button| {
        if button == Button::Left && !DRAG_ENDED.swap(false, Ordering::Relaxed) {
            action();
        }
    }
}

/// Where a tile is drawn (gliding toward `target`, or right on it while it's held),
/// and the farthest corner its glide reaches, which the window has to cover.
fn glide(monitor: &str, index: usize, target: (f32, f32), held: bool) -> ((f32, f32), (f32, f32)) {
    GLIDES.with_borrow_mut(|glides| {
        let key = (monitor.to_string(), index);
        match glides.get_mut(&key) {
            Some(glide) if !held => {
                if glide.target != target {
                    glide.from = (glide.x.value(), glide.y.value());
                    glide.target = target;
                    glide.until = Instant::now() + GLIDE;
                    glide.x.to(target.0);
                    glide.y.to(target.1);
                }
                let shown = (glide.x.value(), glide.y.value());
                let reach = if Instant::now() < glide.until { (glide.from.0.max(target.0), glide.from.1.max(target.1)) } else { target };
                (shown, reach)
            }
            _ => {
                let at = |value: f32| Animation::new(value).duration(GLIDE).easing(Easing::Out);
                glides.insert(key, Glide { x: at(target.0), y: at(target.1), from: target, target, until: Instant::now() });
                (target, target)
            }
        }
    })
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let t = Theme::read().c;
    let stats = SysStats::read().clone();

    // the grid spans the monitor below the bar, but the window only covers the tiles:
    // the stats redraw every second, and a full-screen window would repaint the
    // whole screen each time
    let width = monitor.width as f32;
    let height = monitor.height as f32 - crate::bar::BarMetrics::current().window;
    let (columns, rows) = grid::capacity(width, height);
    let area = Grid { columns, rows, width, height };
    if let Ok(mut capacity) = CAPACITY.lock() {
        capacity.insert(monitor.name.clone(), (columns, rows));
    }

    let saved = layout(&monitor.name);
    // copied out, so no lock is held while the tiles are built
    let drag = DRAG.lock().ok().and_then(|held| {
        held.as_ref()
            .filter(|drag| drag.monitor == monitor.name && drag.moved && drag.preview.len() == saved.len())
            .map(|drag| (drag.index, drag.live, drag.preview.clone()))
    });
    let held = drag.as_ref().map(|(index, live, _)| (*index, *live));
    let tiles = drag.as_ref().map_or_else(|| saved.clone(), |(_, _, preview)| preview.clone());
    let open_menu = menu().filter(|(name, _)| *name == monitor.name).map(|(_, index)| index);

    let mut hits: Vec<Box<dyn Widget>> = Vec::new();
    // every tile's glass before any tile's content: each glass splits the drawing,
    // and content in between would cost a pass over the whole window per tile
    let mut glasses: Vec<Box<dyn Widget>> = Vec::new();
    let mut visuals: Vec<Box<dyn Widget>> = Vec::new();
    let mut lifted: Vec<Box<dyn Widget>> = Vec::new();
    let mut areas: Vec<InputArea> = Vec::new();
    let mut extent: (f32, f32) = (1.0, 1.0);

    for (index, tile) in tiles.iter().enumerate() {
        let cell = grid::position(tile.column, tile.row);
        let (w, h) = grid::size(tile.size);
        let live = held.filter(|(held, _)| *held == index).map(|(_, live)| live);
        let at = live.unwrap_or(cell);
        let (shown, reach) = glide(&monitor.name, index, at, live.is_some());

        areas.push(InputArea { x: at.0 as i32, y: at.1 as i32, width: w as i32, height: h as i32 });
        extent = (extent.0.max(reach.0 + w), extent.1.max(reach.1 + h));

        let (name, drag_name, end_name) = (monitor.name.clone(), monitor.name.clone(), monitor.name.clone());
        hits.push(Box::new(
            Rectangle::new()
                .width(w)
                .height(h)
                .cursor(if live.is_some() { amane::Grabbing } else { amane::Grab })
                .on_click(move |button| {
                    if button == Button::Right {
                        set_menu(Some((name.clone(), index)));
                    } else {
                        set_menu(None);
                    }
                })
                .on_drag(move |point| dragged(&drag_name, index, at, point, area))
                .on_drag_end(move || drag_ended(&end_name, index))
                .translate(at.0, at.1),
        ));

        let Frame { glass, body } = frame(&t, tile, &stats, monitor, live.is_some(), shown);
        let glass = glass.map(|glass| Box::new(glass.translate(shown.0, shown.1)) as Box<dyn Widget>);
        let body = body.translate(shown.0, shown.1);
        if live.is_some() {
            // where it will land, under the tile that's held
            visuals.push(Box::new(
                Rectangle::new()
                    .width(w)
                    .height(h)
                    .radius(radius(tile.size))
                    .fill(alpha(t.primary, 0.10))
                    .border(2.0, alpha(t.primary, 0.45))
                    .translate(cell.0, cell.1),
            ));
            lifted.extend(glass);
            lifted.push(Box::new(body));
        } else {
            glasses.extend(glass);
            visuals.push(Box::new(body));
        }
    }

    let mut layers = hits;
    layers.extend(glasses);
    layers.extend(visuals);
    layers.extend(lifted);

    if let Some(index) = open_menu
        && let Some(tile) = tiles.get(index)
    {
        let (x, y) = grid::position(tile.column, tile.row);
        let (tile_width, _) = grid::size(tile.size);
        let menu = tile_menu(&t, &monitor.name, index, tile.size, columns, rows);
        let (menu_width, menu_height) = ui::measure(&menu);
        let (menu_width, menu_height) = (menu_width.unwrap_or(200.0), menu_height.unwrap_or(200.0));
        // to the right of the tile, or to its left near the screen edge
        let menu_x = if x + tile_width + 8.0 + menu_width < width { x + tile_width + 8.0 } else { (x - menu_width - 8.0).max(0.0) };
        let menu_y = y.min((height - menu_height).max(0.0));
        areas.push(InputArea { x: menu_x as i32, y: menu_y as i32, width: menu_width as i32, height: menu_height as i32 });
        extent = (extent.0.max(menu_x + menu_width), extent.1.max(menu_y + menu_height));
        layers.push(Box::new(menu.translate(menu_x, menu_y)));
    }

    // while a tile is held the window spans the whole grid and takes the pointer
    // everywhere, so it never resizes under the pointer mid-drag
    let (window_width, window_height) = if held.is_some() {
        areas = vec![InputArea { x: 0, y: 0, width: width as i32, height: height as i32 }];
        (width, height)
    } else {
        ((extent.0 + SHADOW).min(width), (extent.1 + SHADOW).min(height))
    };

    LayerWindow::new()
        .width(window_width)
        .height(window_height)
        .align_vertical(amane::Vertical::Top)
        .align_horizontal(amane::Horizontal::Left)
        .layer(layer())
        .space(Zone::Respect)
        .namespace("hs-desktop")
        .visible(Part::<DesktopPart>::read().0.shown)
        .input_region(areas)
        .child(Stack::new(layers).width(Parent).height(Parent))
}

/// Under windows; `HS_TILES_ON_TOP=1` lifts the tiles above them, for screenshots.
fn layer() -> Layer {
    if std::env::var_os("HS_TILES_ON_TOP").is_some() { Layer::Overlay } else { Layer::Bottom }
}

fn menu_item(t: &Colors, key: String, (codepoint, color): (char, Color), label: &str, trailing: Option<String>, on_click: impl Fn(Button) + 'static) -> Rectangle {
    let inner = 188.0;
    let mut parts = children![ui::icon(codepoint, 18.0, color), ui::text(label, 14.0, t.on_surface)];
    if let Some(trailing) = trailing {
        parts.push(Box::new(ui::grow()));
        parts.push(Box::new(ui::text(trailing, 12.0, t.on_surface_variant)));
    }
    let rect = Rectangle::new()
        .width(inner)
        .height(38.0)
        .radius(10.0)
        .padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 })
        .align_child(amane::Start, Center)
        .on_click(on_click)
        .child(Row::new(parts).gap(12.0).align(Center).width(Parent));
    ui::interactive(rect, &key, Color::TRANSPARENT, t.on_surface)
}

fn tile_menu(t: &Colors, monitor: &str, index: usize, current: TileSize, columns: u32, rows: u32) -> Rectangle {
    let width = 200.0;
    let inner = width - 12.0;
    let divider = || Box::new(Rectangle::new().width(inner).height(9.0).align_child(Center, Center).child(Rectangle::new().width(inner - 16.0).height(1.0).fill(t.outline_variant))) as Box<dyn Widget>;
    let mut items: Vec<Box<dyn Widget>> = vec![Box::new(
        Rectangle::new().width(inner).height(30.0).padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 }).align_child(amane::Start, Center).child(ui::section("Tile size", t)),
    )];

    for size in TileSize::ALL {
        let chosen = size == current;
        let (cells_x, cells_y) = size.cells();
        let monitor = monitor.to_string();
        let shape = if size == TileSize::Wide { icons::CROP_LANDSCAPE } else { icons::CROP_SQUARE };
        let icon = if chosen { (icons::CHECK, t.primary) } else { (shape, t.on_surface_variant) };
        items.push(Box::new(menu_item(t, format!("tile:size:{index}:{size:?}"), icon, size.label(), Some(format!("{cells_x}×{cells_y}")), move |_| {
            edit(&monitor, index, columns, rows, move |tile| tile.size = size);
            set_menu(None);
        })));
    }

    items.push(divider());
    let monitor_remove = monitor.to_string();
    items.push(Box::new(menu_item(t, format!("tile:remove:{index}"), (icons::DELETE, t.on_surface_variant), "Remove tile", None, move |_| {
        let monitor = monitor_remove.clone();
        let mut tiles = layout(&monitor);
        if index < tiles.len() {
            tiles.remove(index);
            Settings::change(move |settings| {
                settings.tiles.insert(monitor, tiles);
            });
        }
        set_menu(None);
    })));
    let monitor_reset = monitor.to_string();
    items.push(Box::new(menu_item(t, format!("tile:reset:{index}"), (icons::GRID_VIEW, t.on_surface_variant), "Reset layout", None, move |_| {
        let monitor = monitor_reset.clone();
        Settings::change(move |settings| {
            settings.tiles.remove(&monitor);
        });
        set_menu(None);
    })));

    let column = Column::new(items).gap(2.0).width(inner);
    let height = ui::height_of(&column) + 12.0;
    let rect = Rectangle::new().width(width).height(height).radius(16.0);
    ui::glass::surface(rect, t, ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container_high)
            .border(1.0, alpha(t.outline_variant, 0.6))
            .shadow(Shadow::drop(t.shadow).blur(18.0).offset(0.0, 6.0).opacity(0.35))
    })
        .padding(6.0)
        .on_hover(|inside| {
            if !inside {
                set_menu(None);
            }
        })
        .child(column)
}

fn radius(size: TileSize) -> f32 {
    if size == TileSize::Small { 20.0 } else { 28.0 }
}

/// A tile as drawn: in the glass style its glass over the wallpaper behind it apart
/// from what it shows, so every tile's glass can go down before any content.
struct Frame {
    glass: Option<Rectangle>,
    body: Rectangle,
}

/// The tile surface with its content for its kind and size; a held tile casts a
/// deeper shadow, as if lifted off the desktop. In the glass style it is glass over
/// the wallpaper behind it, `at` being where it is drawn in the window.
fn frame(t: &Colors, tile: &TileConfig, stats: &SysStats, monitor: &Monitor, held: bool, at: (f32, f32)) -> Frame {
    let (width, height) = grid::size(tile.size);
    let small = tile.size == TileSize::Small;
    let padding = if small { 8.0 } else { 16.0 };
    let inner = (width - padding * 2.0, height - padding * 2.0);

    let content: Box<dyn Widget> = match tile.kind {
        TileKind::Cpu => cpu(t, tile.size, stats, inner),
        TileKind::Memory => memory(t, tile.size, stats, inner),
        TileKind::Disk => disk(t, tile.size, stats, inner),
        TileKind::DiskIo => disk_io(t, tile.size, stats, inner),
        TileKind::Network => network(t, tile.size, stats, inner),
        TileKind::NowPlaying => now_playing(t, tile.size, &monitor.name, inner),
        TileKind::Power => power(t, tile.size, &monitor.name, inner),
    };

    if t.look.glass() {
        // the window starts under the bar, so the wallpaper behind sits that much lower
        let origin = (at.0, at.1 + crate::bar::BarMetrics::current().window);
        let glass = if held {
            ui::glass::material(t, ui::glass::Kind::Bar).shadow_shape(22.0, 12.0).shadow_scale(1.6)
        } else {
            ui::glass::material(t, ui::glass::Kind::Bar).shadow_shape(14.0, 4.0)
        };
        let surface = Rectangle::new().width(width).height(height).radius(radius(tile.size)).glass(glass);
        let corner = amane::Radius::Fixed(radius(tile.size));
        let layers = ui::glass::on_wallpaper(monitor, origin, width, height, corner, surface);

        let mut body = Rectangle::new().width(width).height(height).radius(radius(tile.size));
        if held {
            body = body.border(1.5, alpha(t.primary, 0.6));
        }
        return Frame {
            glass: Some(Rectangle::new().width(width).height(height).child(layers)),
            body: body.padding(padding).child(Row::new(vec![content])),
        };
    }

    let shadow = if held {
        Shadow::drop(t.shadow).blur(26.0).offset(0.0, 12.0).opacity(0.4)
    } else {
        Shadow::drop(t.shadow).blur(18.0).offset(0.0, 4.0).opacity(0.25)
    };

    let body = Rectangle::new()
        .width(width)
        .height(height)
        .radius(radius(tile.size))
        .fill(t.surface_container)
        .border(1.0, alpha(if held { t.primary } else { t.outline_variant }, 0.45))
        .shadow(shadow)
        .padding(padding)
        .child(Row::new(vec![content]));
    Frame { glass: None, body }
}

fn header(t: &Colors, codepoint: char, label: &str, value: String, width: f32) -> Row {
    header_tinted(t, codepoint, label, value, t.on_surface, width)
}

fn header_tinted(t: &Colors, codepoint: char, label: &str, value: String, value_color: Color, width: f32) -> Row {
    Row::new(children![
        ui::icon(codepoint, 18.0, t.primary),
        ui::strong(label, 13.0, t.on_surface_variant),
        ui::grow(),
        ui::strong(value, 13.0, value_color),
    ])
    .gap(8.0)
    .align(Center)
    .width(width)
}

/// A line of text that fits its width, cut short with an ellipsis.
fn line(text: Text, width: f32, height: f32) -> Rectangle {
    Rectangle::new().width(width).height(height).align_child(amane::Start, Center).child(text.elide())
}

/// At most `limit` characters, the rest replaced by an ellipsis.
fn short(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(limit.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A progress ring with text in the middle.
fn ring(t: &Colors, value: f32, size: f32, thickness: f32, label: String, label_size: f32) -> Stack {
    let center = size / 2.0;
    let radius = center - thickness / 2.0;
    let value = value.clamp(0.0, 1.0);
    let color = if value > 0.9 { t.error } else { t.primary };

    let mut drawn = shapes![Circle::new().center(center, center).radius(radius).stroke(thickness, t.secondary_container)];
    if value > 0.005 {
        drawn.push(Box::new(Arc::new().center(center, center).radius(radius).start(0.0).sweep(360.0 * value).stroke(thickness, color).cap(Cap::Round)));
    }

    Stack::new(children![
        Canvas::new().width(size).height(size).shapes(drawn),
        Rectangle::new().width(size).height(size).align_child(Center, Center).child(ui::strong(label, label_size, t.on_surface)),
    ])
    .width(size)
    .height(size)
}

/// A filled line graph of values between 0 and 1, newest on the right.
fn graph(values: &[f32], width: f32, height: f32, color: Color) -> Canvas {
    let count = crate::services::sysstats::HISTORY.max(2);
    let step = width / (count - 1) as f32;
    let start = width - step * (values.len().saturating_sub(1)) as f32;
    let point = |index: usize, value: f32| (start + index as f32 * step, height - value.clamp(0.0, 1.0) * (height - 2.0) - 1.0);

    let mut drawn: Vec<Box<dyn Shape>> = Vec::new();
    if values.len() >= 2 {
        let mut line = Path::new();
        let mut area = Path::new().move_to(start, height);
        for (index, value) in values.iter().enumerate() {
            let (x, y) = point(index, *value);
            line = if index == 0 { line.move_to(x, y) } else { line.line_to(x, y) };
            area = area.line_to(x, y);
        }
        area = area.line_to(width, height).close();
        drawn.push(Box::new(area.fill(alpha(color, 0.18))));
        drawn.push(Box::new(line.stroke(2.0, color).cap(Cap::Round)));
    }
    Canvas::new().width(width).height(height).shapes(drawn)
}

fn percent(value: f32) -> String {
    format!("{}%", (value * 100.0).round() as u32)
}

fn cpu(t: &Colors, size: TileSize, stats: &SysStats, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let history: Vec<f32> = stats.cpu_history.iter().copied().collect();
    let cores = format!("{} cores", stats.cores.len());
    let temp_color = if stats.cpu_temp.is_some_and(|celsius| celsius >= thermal::HOT) { t.error } else { t.on_surface };
    match size {
        TileSize::Small => Box::new(ring(t, stats.cpu, width, 6.0, percent(stats.cpu), 13.0)),
        TileSize::Medium => {
            // a medium header only has room for one of the two
            let value = stats.cpu_temp.map_or(cores, |celsius| format!("{celsius:.0}°C"));
            Box::new(
                Column::new(children![
                    header_tinted(t, icons::DEVELOPER_BOARD, "CPU", value, temp_color, width),
                    Rectangle::new().width(width).height(height - 26.0).align_child(Center, Center).child(ring(t, stats.cpu, 92.0, 10.0, percent(stats.cpu), 20.0)),
                ])
                .gap(4.0),
            )
        }
        TileSize::Wide | TileSize::Large => {
            let value = stats.cpu_temp.map_or(cores.clone(), |celsius| format!("{celsius:.0}°C · {cores}"));
            let header = header_tinted(t, icons::DEVELOPER_BOARD, "CPU", value, temp_color, width);
            let load_color = if stats.cpu > 0.9 { t.error } else { t.on_surface };
            let parts: Vec<Box<dyn Widget>> = if size == TileSize::Wide {
                // the load beside the last minute and a half of it, the cores underneath
                let strip = 10.0;
                let graph_height = height - 36.0 - strip;
                let number = 72.0;
                let load = Rectangle::new().width(number).height(graph_height).align_child(amane::Start, Center).child(
                    Column::new(children![ui::strong(percent(stats.cpu), 30.0, load_color), ui::text("load", 11.0, t.on_surface_variant)]).gap(0.0),
                );
                children![
                    header,
                    Row::new(children![load, graph(&history, width - number, graph_height, t.primary)]).align(Center),
                    core_strip(t, &stats.cores, width, strip),
                ]
            } else {
                let (strip, number) = (14.0, 48.0);
                let graph_height = (height - 20.0 - number - strip - 24.0).max(20.0);
                let load = Row::new(children![
                    ui::strong(percent(stats.cpu), 40.0, load_color),
                    ui::text("load · last 90 s", 12.0, t.on_surface_variant),
                ])
                .gap(10.0)
                .align(Center)
                .height(number);
                children![header, load, graph(&history, width, graph_height, t.primary), core_strip(t, &stats.cores, width, strip)]
            };
            Box::new(Column::new(parts).gap(8.0))
        }
    }
}

/// One pill per core that glows from faint to the accent color with its load, red
/// when it is nearly full; past 24 cores they wrap into two rows.
fn core_strip(t: &Colors, cores: &[f32], width: f32, height: f32) -> Column {
    let rows = if cores.len() > 24 { 2 } else { 1 };
    let per_row = cores.len().div_ceil(rows).max(1);
    let gap = if per_row > 16 { 2.0 } else { 4.0 };
    let cell_width = ((width - gap * (per_row - 1) as f32) / per_row as f32).max(2.0);
    let cell_height = (height - gap * (rows - 1) as f32) / rows as f32;
    let lines: Vec<Box<dyn Widget>> = cores
        .chunks(per_row)
        .map(|line| {
            let cells: Vec<Box<dyn Widget>> = line
                .iter()
                .map(|usage| {
                    let usage = usage.clamp(0.0, 1.0);
                    let color = if usage > 0.9 { t.error } else { alpha(t.primary, 0.15 + 0.85 * usage) };
                    Box::new(Rectangle::new().width(cell_width).height(cell_height).radius(cell_width.min(cell_height) / 2.0).fill(color)) as Box<dyn Widget>
                })
                .collect();
            Box::new(Row::new(cells).gap(gap)) as Box<dyn Widget>
        })
        .collect();
    Column::new(lines).gap(gap)
}

fn memory(t: &Colors, size: TileSize, stats: &SysStats, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let fraction = stats.memory_fraction();
    let detail = format!("{} / {}", bytes(stats.memory_used as f64), bytes(stats.memory_total as f64));
    match size {
        TileSize::Small => Box::new(ring(t, fraction, width, 6.0, percent(fraction), 13.0)),
        TileSize::Medium => Box::new(
            Column::new(children![
                header(t, icons::MEMORY, "RAM", String::new(), width),
                Rectangle::new().width(width).height(height - 26.0 - 20.0).align_child(Center, Center).child(ring(t, fraction, 84.0, 10.0, percent(fraction), 19.0)),
                Rectangle::new().width(width).height(16.0).align_child(Center, Center).child(ui::text(detail, 12.0, t.on_surface_variant)),
            ])
            .gap(2.0),
        ),
        TileSize::Wide | TileSize::Large => {
            let history: Vec<f32> = stats.memory_history.iter().copied().collect();
            let ring_size = if size == TileSize::Large { 120.0 } else { 104.0 };
            let side_width = width - ring_size - 16.0;
            let swap_fraction = if stats.swap_total == 0 { 0.0 } else { stats.swap_used as f32 / stats.swap_total as f32 };
            let mut side: Vec<Box<dyn Widget>> = vec![
                Box::new(ui::strong(detail, 15.0, t.on_surface)),
                Box::new(ui::text(format!("{} available", bytes(stats.memory_total.saturating_sub(stats.memory_used) as f64)), 12.0, t.on_surface_variant)),
            ];
            if stats.swap_total > 0 {
                side.push(Box::new(ui::space(1.0, 4.0)));
                side.push(Box::new(ui::text(format!("Swap {} / {}", bytes(stats.swap_used as f64), bytes(stats.swap_total as f64)), 12.0, t.on_surface_variant)));
                side.push(Box::new(ui::progress(side_width, 6.0, swap_fraction, t.tertiary, t.secondary_container)));
            }
            let top = Row::new(vec![
                Box::new(ring(t, fraction, ring_size, 11.0, percent(fraction), 22.0)) as Box<dyn Widget>,
                Box::new(Column::new(side).gap(4.0).width(side_width)),
            ])
            .gap(16.0)
            .align(Center);
            let mut parts: Vec<Box<dyn Widget>> = vec![Box::new(header(t, icons::MEMORY, "RAM", String::new(), width)), Box::new(top)];
            if size == TileSize::Large {
                let graph_height = height - 26.0 - ring_size - 24.0;
                parts.push(Box::new(graph(&history, width, graph_height.max(20.0), t.primary)));
            }
            Box::new(Column::new(parts).gap(8.0))
        }
    }
}

fn disk(t: &Colors, size: TileSize, stats: &SysStats, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let Some(root) = stats.mounts.first() else {
        return Box::new(ui::text("Reading disks…", 12.0, t.on_surface_variant));
    };
    match size {
        TileSize::Small => Box::new(ring(t, root.fraction(), width, 6.0, percent(root.fraction()), 13.0)),
        TileSize::Medium => Box::new(
            Column::new(children![
                header(t, icons::HARD_DRIVE, "Disk", root.path.clone(), width),
                Rectangle::new().width(width).height(height - 26.0 - 20.0).align_child(Center, Center).child(ring(t, root.fraction(), 84.0, 10.0, percent(root.fraction()), 19.0)),
                Rectangle::new().width(width).height(16.0).align_child(Center, Center).child(ui::text(format!("{} free", bytes(root.total.saturating_sub(root.used) as f64)), 12.0, t.on_surface_variant)),
            ])
            .gap(2.0),
        ),
        TileSize::Wide | TileSize::Large => {
            let mut rows: Vec<Box<dyn Widget>> = vec![Box::new(header(t, icons::HARD_DRIVE, "Disks", format!("{} mounted", stats.mounts.len()), width))];
            let limit = if size == TileSize::Large { 6 } else { 2 };
            for mount in stats.mounts.iter().take(limit) {
                rows.push(Box::new(
                    Row::new(children![
                        ui::strong(mount.path.clone(), 13.0, t.on_surface).elide(),
                        ui::text(format!("{} / {}", bytes(mount.used as f64), bytes(mount.total as f64)), 12.0, t.on_surface_variant),
                    ])
                    .gap(8.0)
                    .width(width),
                ));
                let color = if mount.fraction() > 0.9 { t.error } else { t.primary };
                rows.push(Box::new(ui::progress(width, 10.0, mount.fraction(), color, t.secondary_container)));
            }
            Box::new(Column::new(rows).gap(8.0))
        }
    }
}

/// Two rates that flow in opposite directions, like disk reads and writes or network
/// downloads and uploads.
struct Flow<'a> {
    icons: (char, char),
    labels: (&'static str, &'static str),
    /// Bytes per second.
    rates: (f64, f64),
    histories: (&'a VecDeque<f64>, &'a VecDeque<f64>),
    /// The lowest top of the graphs' scale, so a quiet link doesn't fill them with noise.
    floor: f64,
}

impl Flow<'_> {
    /// Both directions share one scale, so their graphs compare honestly.
    fn peak(&self) -> f64 {
        self.histories.0.iter().chain(self.histories.1.iter()).fold(self.floor, |peak, value| peak.max(*value))
    }
}

fn flow_small(t: &Colors, flow: &Flow) -> Box<dyn Widget> {
    Box::new(
        Column::new(children![
            Row::new(children![ui::icon(flow.icons.0, 14.0, t.primary), ui::strong(bytes(flow.rates.0), 11.0, t.on_surface)]).gap(2.0).align(Center),
            Row::new(children![ui::icon(flow.icons.1, 14.0, t.tertiary), ui::strong(bytes(flow.rates.1), 11.0, t.on_surface)]).gap(2.0).align(Center),
        ])
        .gap(6.0),
    )
}

/// A header, both rates, their graphs and an optional footer of a known height.
fn throughput(t: &Colors, size: TileSize, header: Row, flow: &Flow, (width, height): (f32, f32), footer: Option<(Box<dyn Widget>, f32)>) -> Box<dyn Widget> {
    let peak = flow.peak();
    let normalize = |values: &VecDeque<f64>| values.iter().map(|value| (*value / peak) as f32).collect::<Vec<f32>>();
    let (first, second) = (normalize(flow.histories.0), normalize(flow.histories.1));

    let rate = |codepoint: char, label: &str, value: f64, color: Color, text_size: f32| {
        Row::new(children![
            ui::icon(codepoint, text_size + 2.0, color),
            Column::new(children![ui::text(label, 11.0, t.on_surface_variant), ui::strong(format!("{}/s", bytes(value)), text_size, t.on_surface)]).gap(0.0),
        ])
        .gap(6.0)
        .align(Center)
    };

    // a medium tile is too narrow for both rates side by side, so they stack
    let compact = |codepoint: char, label: &str, value: f64, color: Color| {
        Row::new(children![
            ui::icon(codepoint, 15.0, color),
            ui::strong(format!("{}/s", bytes(value)), 13.0, t.on_surface),
            ui::grow(),
            ui::text(label, 11.0, t.on_surface_variant),
        ])
        .gap(4.0)
        .align(Center)
        .width(width)
    };
    let rates: Box<dyn Widget> = if size == TileSize::Medium {
        Box::new(
            Column::new(children![
                compact(flow.icons.0, flow.labels.0, flow.rates.0, t.primary),
                compact(flow.icons.1, flow.labels.1, flow.rates.1, t.tertiary),
            ])
            .gap(4.0),
        )
    } else {
        Box::new(
            Row::new(children![
                rate(flow.icons.0, flow.labels.0, flow.rates.0, t.primary, 17.0),
                ui::grow(),
                rate(flow.icons.1, flow.labels.1, flow.rates.1, t.tertiary, 17.0),
            ])
            .width(width)
            .align(Center),
        )
    };

    let footer_height = footer.as_ref().map_or(0.0, |(_, height)| height + 8.0);
    let graph_height = (height - 26.0 - 40.0 - 16.0 - footer_height).max(20.0);
    let graphs = Stack::new(children![graph(&first, width, graph_height, t.primary), graph(&second, width, graph_height, t.tertiary)]).width(width).height(graph_height);

    let mut parts: Vec<Box<dyn Widget>> = vec![Box::new(header), rates, Box::new(graphs)];
    if let Some((footer, _)) = footer {
        parts.push(footer);
    }
    Box::new(Column::new(parts).gap(8.0))
}

fn disk_io(t: &Colors, size: TileSize, stats: &SysStats, inner: (f32, f32)) -> Box<dyn Widget> {
    let flow = Flow {
        icons: (icons::ARROW_DOWNWARD, icons::ARROW_UPWARD),
        labels: ("Read", "Write"),
        rates: (stats.read_rate, stats.write_rate),
        histories: (&stats.read_history, &stats.write_history),
        floor: 1_000_000.0,
    };
    if size == TileSize::Small {
        return flow_small(t, &flow);
    }
    let header = header(t, icons::SWAP_VERT, "Disk I/O", format!("peak {}/s", bytes(flow.peak())), inner.0);
    throughput(t, size, header, &flow, inner, None)
}

fn network(t: &Colors, size: TileSize, stats: &SysStats, inner: (f32, f32)) -> Box<dyn Widget> {
    let (codepoint, name, wifi_strength) = {
        let network = Network::read();
        let codepoint = icons::network(network.link(), network.strength(), network.wifi_enabled());
        let (name, strength) = match network.link() {
            Link::Wifi => (if network.ssid().is_empty() { String::from("Wi-Fi") } else { network.ssid().to_string() }, Some(network.strength())),
            Link::Wired => (String::from("Wired"), None),
            Link::Other => (if stats.interface.is_empty() { String::from("Connected") } else { stats.interface.clone() }, None),
            Link::Offline => (String::from("Offline"), None),
        };
        (codepoint, name, strength)
    };

    let flow = Flow {
        icons: (icons::DOWNLOAD, icons::UPLOAD),
        labels: ("Down", "Up"),
        rates: (stats.down_rate, stats.up_rate),
        histories: (&stats.down_history, &stats.up_history),
        // a megabit per second
        floor: 125_000.0,
    };
    if size == TileSize::Small {
        return flow_small(t, &flow);
    }

    let (width, _) = inner;
    let header = if size == TileSize::Medium {
        header(t, codepoint, &short(&name, 13), String::new(), width)
    } else {
        header(t, codepoint, &short(&name, 22), format!("peak {}/s", bytes(flow.peak())), width)
    };

    let footer = (size == TileSize::Large).then(|| {
        let mut rows: Vec<Box<dyn Widget>> = Vec::new();
        let place = match (&stats.address, stats.interface.is_empty()) {
            (Some(address), false) => format!("{} · {address}", stats.interface),
            (None, false) => stats.interface.clone(),
            _ => String::from("No connection"),
        };
        rows.push(Box::new(line(ui::text(place, 12.0, t.on_surface_variant), width, 16.0)));
        if let Some(strength) = wifi_strength {
            rows.push(Box::new(
                Row::new(children![
                    ui::text(format!("Signal {strength}%"), 12.0, t.on_surface_variant),
                    ui::grow(),
                    ui::progress(width * 0.55, 6.0, f32::from(strength) / 100.0, t.primary, t.secondary_container),
                ])
                .align(Center)
                .width(width),
            ));
        }
        let height = rows.len() as f32 * 16.0 + (rows.len().saturating_sub(1)) as f32 * 6.0;
        (Box::new(Column::new(rows).gap(6.0)) as Box<dyn Widget>, height)
    });

    throughput(t, size, header, &flow, inner, footer)
}

fn clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn cover(t: &Colors, art: &Option<PathBuf>, size: f32, radius: f32) -> Rectangle {
    let square = Rectangle::new().width(size).height(size).radius(radius);
    match art {
        // drawn at twice the size, sharp on scaled monitors
        Some(path) => square.fill(Image::cover(path.clone()).thumbnail((size * 2.0) as u32, (size * 2.0) as u32)),
        None => square.fill(t.secondary_container).align_child(Center, Center).child(ui::icon(icons::MUSIC_NOTE, size * 0.45, t.on_secondary_container)),
    }
}

/// What's playing: Spotify if it's open, otherwise whichever player is active.
fn now_playing(t: &Colors, size: TileSize, monitor: &str, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let playing = NowPlaying::read().clone();
    let small = size == TileSize::Small;

    if !playing.active {
        let mut parts = children![Rectangle::new().width(width).height(40.0).align_child(Center, Center).child(ui::icon(icons::MUSIC_NOTE, if small { 28.0 } else { 36.0 }, t.on_surface_variant))];
        if !small {
            parts.push(Box::new(Rectangle::new().width(width).height(18.0).align_child(Center, Center).child(ui::text("Nothing playing", 13.0, t.on_surface_variant))));
        }
        return Box::new(Rectangle::new().width(width).height(height).align_child(Center, Center).child(Column::new(parts).gap(4.0)));
    }

    let key = |name: &str| format!("tile:np:{monitor}:{name}");
    let play_icon = if playing.playing { icons::PAUSE } else { icons::PLAY_ARROW };
    let fraction = if playing.length.is_zero() { 0.0 } else { (playing.position.as_secs_f32() / playing.length.as_secs_f32()).clamp(0.0, 1.0) };
    let title = if playing.title.is_empty() { playing.identity.clone() } else { playing.title.clone() };
    let play = |size: f32| ui::icon_button(&key("play"), play_icon, size, t.primary_container, t.on_primary_container, control(NowPlaying::play_pause));
    let previous = |size: f32| ui::icon_button(&key("prev"), icons::SKIP_PREVIOUS, size, Color::TRANSPARENT, t.on_surface, control(NowPlaying::previous));
    let next = |size: f32| ui::icon_button(&key("next"), icons::SKIP_NEXT, size, Color::TRANSPARENT, t.on_surface, control(NowPlaying::next));

    match size {
        TileSize::Small => Box::new(
            Stack::new(children![
                cover(t, &playing.art, width, 14.0),
                Rectangle::new()
                    .width(width)
                    .height(height)
                    .align_child(Center, Center)
                    .child(ui::icon_button(&key("play"), play_icon, 34.0, alpha(Color::BLACK, 0.45), Color::WHITE, control(NowPlaying::play_pause))),
            ])
            .width(width)
            .height(height),
        ),
        TileSize::Medium => Box::new(
            Column::new(children![
                Row::new(children![cover(t, &playing.art, 64.0, 14.0), ui::grow(), play(44.0)]).align(Center).width(width),
                line(ui::strong(title, 14.0, t.on_surface), width, 18.0),
                line(ui::text(playing.artist.clone(), 12.0, t.on_surface_variant), width, 16.0),
                ui::progress(width, 4.0, fraction, t.primary, t.secondary_container),
            ])
            .gap(6.0),
        ),
        TileSize::Wide => {
            let side = width - height - 16.0;
            let details = Column::new(children![
                line(ui::text(playing.identity.clone(), 11.0, t.primary), side, 14.0),
                line(ui::strong(title, 15.0, t.on_surface), side, 20.0),
                line(ui::text(playing.artist.clone(), 12.0, t.on_surface_variant), side, 16.0),
                ui::progress(side, 4.0, fraction, t.primary, t.secondary_container),
                Rectangle::new().width(side).height(44.0).align_child(Center, Center).child(Row::new(children![previous(36.0), play(44.0), next(36.0)]).gap(6.0).align(Center)),
            ])
            .gap(5.0)
            .width(side);
            Box::new(Row::new(children![cover(t, &playing.art, height, 18.0), details]).gap(16.0).align(Center))
        }
        TileSize::Large => {
            let art = 140.0;
            let side = width - art - 16.0;
            let mut details = children![
                line(ui::text(playing.identity.clone(), 12.0, t.primary), side, 16.0),
                line(ui::strong(title, 17.0, t.on_surface), side, 24.0),
                line(ui::text(playing.artist.clone(), 13.0, t.on_surface_variant), side, 18.0),
            ];
            if !playing.album.is_empty() {
                details.push(Box::new(line(ui::text(playing.album.clone(), 12.0, t.outline), side, 16.0)));
            }
            let top = Row::new(vec![Box::new(cover(t, &playing.art, art, 20.0)) as Box<dyn Widget>, Box::new(Column::new(details).gap(4.0).width(side))]).gap(16.0).align(Center);

            let times = Row::new(children![
                ui::text(clock(playing.position), 12.0, t.on_surface_variant),
                ui::grow(),
                ui::text(clock(playing.length), 12.0, t.on_surface_variant),
            ])
            .width(width);

            let mut buttons: Vec<Box<dyn Widget>> = Vec::new();
            if playing.can_shuffle {
                let color = if playing.shuffle { t.primary } else { t.on_surface_variant };
                buttons.push(Box::new(ui::icon_button(&key("shuffle"), icons::SHUFFLE, 40.0, Color::TRANSPARENT, color, control(NowPlaying::toggle_shuffle))));
            }
            buttons.push(Box::new(previous(44.0)));
            buttons.push(Box::new(play(56.0)));
            buttons.push(Box::new(next(44.0)));
            if playing.can_loop {
                let (codepoint, color) = match playing.loop_status.as_str() {
                    "Track" => (icons::REPEAT_ONE, t.primary),
                    "Playlist" => (icons::REPEAT, t.primary),
                    _ => (icons::REPEAT, t.on_surface_variant),
                };
                buttons.push(Box::new(ui::icon_button(&key("loop"), codepoint, 40.0, Color::TRANSPARENT, color, control(NowPlaying::cycle_loop))));
            }

            Box::new(
                Column::new(children![
                    top,
                    Column::new(children![ui::progress(width, 6.0, fraction, t.primary, t.secondary_container), times]).gap(4.0),
                    Rectangle::new().width(width).height(56.0).align_child(Center, Center).child(Row::new(buttons).gap(10.0).align(Center)),
                ])
                .gap(12.0),
            )
        }
    }
}

/// A button in the power tile: an icon, and a label where there is room for one.
fn power_button(key: &str, (codepoint, label): (char, Option<&str>), (width, height): (f32, f32), (fill, content): (Color, Color), action: impl Fn() + 'static) -> Rectangle {
    let mut parts = children![ui::icon(codepoint, 20.0, content)];
    if let Some(label) = label {
        parts.push(Box::new(ui::strong(label, 13.0, content)));
    }
    let rect = Rectangle::new()
        .width(width)
        .height(height)
        .radius((height / 2.0).min(20.0))
        .align_child(Center, Center)
        .on_click(control(action))
        .child(Row::new(parts).gap(8.0).align(Center));
    ui::interactive(rect, key, fill, content)
}

/// The performance mode, reboot and shut down, which ask for a second click. A small
/// tile only has room for a button that opens the power card.
fn power(t: &Colors, size: TileSize, monitor: &str, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let place = format!("tile:power:{monitor}");
    if size == TileSize::Small {
        let monitor = monitor.to_string();
        let open = control(move || Ui::toggle(Panel::PowerMenu, &monitor));
        return Box::new(ui::icon_button(&place, icons::POWER_SETTINGS_NEW, width, Color::TRANSPARENT, t.primary, open));
    }

    let medium = size == TileSize::Medium;
    let large = size == TileSize::Large;
    let gap = 8.0;
    let armed = power_menu::Armed::at(&place);
    let power = Power::read().clone();
    let modes = battery::modes(&power);

    // a medium tile's buttons have no labels, so its header asks the question
    let label = match armed {
        Some(index) if medium => format!("{}?", power_menu::ACTIONS[index].1),
        _ => String::from("Power"),
    };
    let mode = modes.iter().find(|(name, _, _)| *name == power.profile).map_or("", |(_, _, label)| *label);
    let header = header(t, icons::POWER_SETTINGS_NEW, &label, if medium { String::new() } else { mode.to_string() }, width);

    let (mode_height, action_height) = if large { (52.0, 64.0) } else { (40.0, 44.0) };
    let modes: Box<dyn Widget> = if power.profiles_available {
        let count = modes.len().max(1) as f32;
        let mode_width = if large { width } else { (width - gap * (count - 1.0)) / count };
        let buttons: Vec<Box<dyn Widget>> = modes
            .into_iter()
            .map(|(name, codepoint, label)| {
                let colors = if name == power.profile { (t.secondary_container, t.on_secondary_container) } else { (t.surface_container_high, t.on_surface) };
                let button = power_button(&format!("{place}:{name}"), (codepoint, large.then_some(label)), (mode_width, mode_height), colors, move || Power::set_profile(name));
                Box::new(button) as Box<dyn Widget>
            })
            .collect();
        if large { Box::new(Column::new(buttons).gap(gap)) } else { Box::new(Row::new(buttons).gap(gap)) }
    } else {
        let hint = if medium { "No power modes" } else { "power-profiles-daemon isn't running" };
        Box::new(line(ui::text(hint, 12.0, t.on_surface_variant), width, mode_height))
    };

    let action_width = (width - gap) / 2.0;
    let actions: Vec<Box<dyn Widget>> = power_menu::ACTIONS
        .iter()
        .enumerate()
        .map(|(index, (codepoint, label, _))| {
            let asking = armed == Some(index);
            let colors = if asking { (t.error_container, t.on_error_container) } else { (t.surface_container_high, t.on_surface) };
            let label = if asking { "Confirm?" } else { *label };
            let at = place.clone();
            let button = power_button(&format!("{place}:{index}"), (*codepoint, (!medium).then_some(label)), (action_width, action_height), colors, move || power_menu::press(&at, index));
            Box::new(button) as Box<dyn Widget>
        })
        .collect();

    let body = Column::new(vec![Box::new(header) as Box<dyn Widget>, modes, Box::new(Row::new(actions).gap(gap))]).gap(10.0);
    Box::new(Rectangle::new().width(width).height(height).align_child(Center, Center).child(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_long_names() {
        assert_eq!(short("home", 13), "home");
        assert_eq!(short("A very long network name", 10), "A very lo…");
    }
}
