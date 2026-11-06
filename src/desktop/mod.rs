//! Desktop tiles: CPU, memory, disk usage and disk I/O on a Metro-style grid, one
//! grid per monitor, under every window. Right-click a tile to resize it, drag it
//! to move it; the layout is saved per monitor. Only the tiles take the pointer,
//! the rest of the desktop stays click-through.

pub mod grid;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use amane::{
    Arc, Button, Canvas, Cap, Center, Circle, Color, Column, InputArea, Layer, LayerWindow,
    Monitor, Padding, Parent, Path, Point, Rectangle, Row, Service, Shadow, Shape, Stack, Widget,
    Zone, children, shapes,
};

use crate::services::sysstats::{SysStats, bytes};
use crate::settings::{DesktopPart, Part, Settings, TileConfig, TileKind, TileSize};
use crate::theme::{Colors, Theme, alpha, icons};
use crate::ui;

struct Drag {
    monitor: String,
    index: usize,
    grab: (f32, f32),
    last: Instant,
}

static DRAG: Mutex<Option<Drag>> = Mutex::new(None);
/// The tile whose resize menu is open: monitor and tile index.
static MENU: Mutex<Option<(String, usize)>> = Mutex::new(None);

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

#[allow(clippy::too_many_arguments)]
fn dragged(monitor: &str, index: usize, tile_x: f32, tile_y: f32, point: Point, columns: u32, rows: u32) {
    let now = Instant::now();
    let grab = {
        let Ok(mut drag) = DRAG.lock() else {
            return;
        };
        // amane reports no release, so a pause longer than this starts a new drag;
        // the tile follows the pointer, so starting over mid-drag changes nothing
        let fresh = drag
            .as_ref()
            .is_none_or(|drag| drag.monitor != monitor || drag.index != index || now.duration_since(drag.last) > Duration::from_millis(400));
        if fresh {
            *drag = Some(Drag { monitor: monitor.to_string(), index, grab: (point.x, point.y), last: now });
            return;
        }
        let current = drag.as_mut().expect("checked above");
        current.last = now;
        current.grab
    };

    let (column, row) = grid::snap(tile_x + point.x - grab.0, tile_y + point.y - grab.1);
    let current = layout(monitor).get(index).map(|tile| (tile.column, tile.row));
    if current != Some((column, row)) {
        edit(monitor, index, columns, rows, move |tile| {
            tile.column = column;
            tile.row = row;
        });
    }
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
    let mut extent: (f32, f32) = (1.0, 1.0);

    let tiles = layout(&monitor.name);
    let open_menu = menu().filter(|(name, _)| *name == monitor.name).map(|(_, index)| index);

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();
    let mut areas: Vec<InputArea> = Vec::new();

    for (index, tile) in tiles.iter().enumerate() {
        let (x, y) = grid::position(tile.column, tile.row);
        let (w, h) = grid::size(tile.size);
        areas.push(InputArea { x: x as i32, y: y as i32, width: w as i32, height: h as i32 });
        extent = (extent.0.max(x + w), extent.1.max(y + h));

        let name = monitor.name.clone();
        let drag_name = monitor.name.clone();
        let frame = frame(&t, tile, &stats)
            .cursor(amane::Grab)
            .on_click(move |button| {
                if button == Button::Right {
                    set_menu(Some((name.clone(), index)));
                } else {
                    set_menu(None);
                }
            })
            .on_drag(move |point| dragged(&drag_name, index, x, y, point, columns, rows))
            .translate(x, y);
        layers.push(Box::new(frame));
    }

    if let Some(index) = open_menu
        && let Some(tile) = tiles.get(index) {
            let (x, y) = grid::position(tile.column, tile.row);
            let (tile_width, _) = grid::size(tile.size);
            let menu = size_menu(&t, &monitor.name, index, tile.size, columns, rows);
            let (menu_width, menu_height) = ui::measure(&menu);
            let (menu_width, menu_height) = (menu_width.unwrap_or(200.0), menu_height.unwrap_or(200.0));
            // to the right of the tile, or to its left near the screen edge
            let menu_x = if x + tile_width + 8.0 + menu_width < width { x + tile_width + 8.0 } else { (x - menu_width - 8.0).max(0.0) };
            let menu_y = y.min((height - menu_height).max(0.0));
            areas.push(InputArea { x: menu_x as i32, y: menu_y as i32, width: menu_width as i32, height: menu_height as i32 });
            extent = (extent.0.max(menu_x + menu_width), extent.1.max(menu_y + menu_height));
            layers.push(Box::new(menu.translate(menu_x, menu_y)));
        }

    // room for the tiles' shadows
    let shadow = 28.0;
    LayerWindow::new()
        .width((extent.0 + shadow).min(width))
        .height((extent.1 + shadow).min(height))
        .anchor_vertical(amane::Vertical::Top)
        .anchor_horizontal(amane::Horizontal::Left)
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

fn size_menu(t: &Colors, monitor: &str, index: usize, current: TileSize, columns: u32, rows: u32) -> Rectangle {
    let width = 200.0;
    let inner = width - 12.0;
    let mut items: Vec<Box<dyn Widget>> = vec![Box::new(
        Rectangle::new().width(inner).height(30.0).padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 }).align_child(amane::Start, Center).child(ui::section("Tile size", t)),
    )];

    for size in TileSize::ALL {
        let chosen = size == current;
        let (cells_x, cells_y) = size.cells();
        let monitor = monitor.to_string();
        let shape = match size {
            TileSize::Small => icons::CROP_SQUARE,
            TileSize::Medium => icons::CROP_SQUARE,
            TileSize::Wide => icons::CROP_LANDSCAPE,
            TileSize::Large => icons::CROP_SQUARE,
        };
        let rect = Rectangle::new()
            .width(inner)
            .height(38.0)
            .radius(10.0)
            .padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 })
            .align_child(amane::Start, Center)
            .on_click(move |_| {
                edit(&monitor, index, columns, rows, move |tile| tile.size = size);
                set_menu(None);
            })
            .child(
                Row::new(children![
                    ui::icon(if chosen { icons::CHECK } else { shape }, 18.0, if chosen { t.primary } else { t.on_surface_variant }),
                    ui::text(size.label(), 14.0, t.on_surface),
                    ui::grow(),
                    ui::text(format!("{cells_x}×{cells_y}"), 12.0, t.on_surface_variant),
                ])
                .gap(12.0)
                .align(Center)
                .width(Parent),
            );
        items.push(Box::new(ui::interactive(rect, &format!("tile:size:{index}:{size:?}"), Color::TRANSPARENT, t.on_surface)));
    }

    let monitor_reset = monitor.to_string();
    let reset = Rectangle::new()
        .width(inner)
        .height(38.0)
        .radius(10.0)
        .padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 })
        .align_child(amane::Start, Center)
        .on_click(move |_| {
            let monitor = monitor_reset.clone();
            Settings::change(move |settings| {
                settings.tiles.remove(&monitor);
            });
            set_menu(None);
        })
        .child(Row::new(children![ui::icon(icons::GRID_VIEW, 18.0, t.on_surface_variant), ui::text("Reset layout", 14.0, t.on_surface)]).gap(12.0).align(Center));
    items.push(Box::new(Rectangle::new().width(inner).height(9.0).align_child(Center, Center).child(Rectangle::new().width(inner - 16.0).height(1.0).fill(t.outline_variant))));
    items.push(Box::new(ui::interactive(reset, &format!("tile:reset:{index}"), Color::TRANSPARENT, t.on_surface)));

    let column = Column::new(items).gap(2.0).width(inner);
    let height = ui::height_of(&column) + 12.0;
    Rectangle::new()
        .width(width)
        .height(height)
        .radius(16.0)
        .fill(t.surface_container_high)
        .border(1.0, alpha(t.outline_variant, 0.6))
        .shadow(Shadow::drop(t.shadow).blur(18.0).offset(0.0, 6.0).opacity(0.35))
        .padding(6.0)
        .on_hover(|inside| {
            if !inside {
                set_menu(None);
            }
        })
        .child(column)
}

/// The tile surface with its content for its kind and size.
fn frame(t: &Colors, tile: &TileConfig, stats: &SysStats) -> Rectangle {
    let (width, height) = grid::size(tile.size);
    let small = tile.size == TileSize::Small;
    let padding = if small { 8.0 } else { 16.0 };
    let inner = (width - padding * 2.0, height - padding * 2.0);

    let content: Box<dyn Widget> = match tile.kind {
        TileKind::Cpu => cpu(t, tile.size, stats, inner),
        TileKind::Memory => memory(t, tile.size, stats, inner),
        TileKind::Disk => disk(t, tile.size, stats, inner),
        TileKind::DiskIo => disk_io(t, tile.size, stats, inner),
    };

    Rectangle::new()
        .width(width)
        .height(height)
        .radius(if small { 20.0 } else { 28.0 })
        .fill(t.surface_container)
        .border(1.0, alpha(t.outline_variant, 0.45))
        .shadow(Shadow::drop(t.shadow).blur(18.0).offset(0.0, 4.0).opacity(0.25))
        .padding(padding)
        .child(Row::new(vec![content]))
}

fn header(t: &Colors, codepoint: char, label: &str, value: String, width: f32) -> Row {
    Row::new(children![
        ui::icon(codepoint, 18.0, t.primary),
        ui::strong(label, 13.0, t.on_surface_variant),
        ui::grow(),
        ui::strong(value, 13.0, t.on_surface),
    ])
    .gap(8.0)
    .align(Center)
    .width(width)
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
    match size {
        TileSize::Small => Box::new(ring(t, stats.cpu, width, 6.0, percent(stats.cpu), 13.0)),
        TileSize::Medium => Box::new(
            Column::new(children![
                header(t, icons::DEVELOPER_BOARD, "CPU", format!("{} cores", stats.cores.len()), width),
                Rectangle::new().width(width).height(height - 26.0).align_child(Center, Center).child(ring(t, stats.cpu, 92.0, 10.0, percent(stats.cpu), 20.0)),
            ])
            .gap(4.0),
        ),
        TileSize::Wide | TileSize::Large => {
            let ring_size = if size == TileSize::Large { 120.0 } else { 104.0 };
            let bars_width = width - ring_size - 16.0;
            let bars_height = if size == TileSize::Large { ring_size } else { height - 34.0 };
            let top = Row::new(children![
                ring(t, stats.cpu, ring_size, 11.0, percent(stats.cpu), 22.0),
                core_bars(t, &stats.cores, bars_width, bars_height),
            ])
            .gap(16.0)
            .align(Center);
            let mut parts: Vec<Box<dyn Widget>> = vec![Box::new(header(t, icons::DEVELOPER_BOARD, "CPU", format!("{} cores", stats.cores.len()), width)), Box::new(top)];
            if size == TileSize::Large {
                let graph_height = height - 26.0 - ring_size - 24.0;
                parts.push(Box::new(graph(&history, width, graph_height.max(20.0), t.primary)));
            }
            Box::new(Column::new(parts).gap(8.0))
        }
    }
}

/// One vertical bar per core.
fn core_bars(t: &Colors, cores: &[f32], width: f32, height: f32) -> Row {
    let count = cores.len().max(1) as f32;
    let gap = if count > 16.0 { 2.0 } else { 4.0 };
    let bar = ((width - gap * (count - 1.0)) / count).max(2.0);
    let bars: Vec<Box<dyn Widget>> = cores
        .iter()
        .map(|usage| {
            let filled = (height * usage.clamp(0.0, 1.0)).max(bar.min(4.0));
            let color = if *usage > 0.9 { t.error } else { t.primary };
            Box::new(
                Rectangle::new()
                    .width(bar)
                    .height(height)
                    .radius(bar.min(6.0) / 2.0)
                    .fill(t.secondary_container)
                    .align_child(Center, amane::End)
                    .child(Rectangle::new().width(bar).height(filled).radius(bar.min(6.0) / 2.0).fill(color)),
            ) as Box<dyn Widget>
        })
        .collect();
    Row::new(bars).gap(gap)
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

fn disk_io(t: &Colors, size: TileSize, stats: &SysStats, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let read = format!("{}/s", bytes(stats.read_rate));
    let write = format!("{}/s", bytes(stats.write_rate));

    let rate = |codepoint: char, label: &str, value: String, color: Color, text_size: f32| {
        Row::new(children![
            ui::icon(codepoint, text_size + 2.0, color),
            Column::new(children![ui::text(label, 11.0, t.on_surface_variant), ui::strong(value, text_size, t.on_surface)]).gap(0.0),
        ])
        .gap(6.0)
        .align(Center)
    };

    if size == TileSize::Small {
        return Box::new(
            Column::new(children![
                Row::new(children![ui::icon(icons::ARROW_DOWNWARD, 14.0, t.primary), ui::strong(bytes(stats.read_rate), 11.0, t.on_surface)]).gap(2.0).align(Center),
                Row::new(children![ui::icon(icons::ARROW_UPWARD, 14.0, t.tertiary), ui::strong(bytes(stats.write_rate), 11.0, t.on_surface)]).gap(2.0).align(Center),
            ])
            .gap(6.0),
        );
    }

    // both directions share one scale, so their graphs compare honestly
    let peak = stats.read_history.iter().chain(stats.write_history.iter()).fold(1_000_000.0_f64, |peak, value| peak.max(*value));
    let normalize = |values: &std::collections::VecDeque<f64>| values.iter().map(|value| (*value / peak) as f32).collect::<Vec<f32>>();
    let reads = normalize(&stats.read_history);
    let writes = normalize(&stats.write_history);

    let rates_size = if size == TileSize::Medium { 14.0 } else { 17.0 };
    let rates = Row::new(children![
        rate(icons::ARROW_DOWNWARD, "Read", read, t.primary, rates_size),
        ui::grow(),
        rate(icons::ARROW_UPWARD, "Write", write, t.tertiary, rates_size),
    ])
    .width(width)
    .align(Center);

    let graph_height = (height - 26.0 - 40.0 - 16.0).max(20.0);
    let graphs = Stack::new(children![graph(&reads, width, graph_height, t.primary), graph(&writes, width, graph_height, t.tertiary)]).width(width).height(graph_height);

    Box::new(
        Column::new(children![
            header(t, icons::SWAP_VERT, "Disk I/O", format!("peak {}/s", bytes(peak)), width),
            rates,
            graphs,
        ])
        .gap(8.0),
    )
}
