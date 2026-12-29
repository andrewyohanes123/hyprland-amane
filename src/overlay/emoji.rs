//! The emoji picker: search, category tabs with a Recent tab, and a grid of color
//! emoji. Picking one types it into the app that had focus.

use std::sync::Mutex;

use amane::{
    Center, Color, Column, Full, Image, Key, Padding, Parent, Rectangle, Row, ScrollArea, Service,
    Shadow, TextInput, Widget, children,
};

use crate::services::emoji::{self, EmojiEntry, EmojiImages, GROUPS};
use crate::settings::Settings;
use crate::theme::{Colors, alpha, icons};
use crate::ui;

const WIDTH: f32 = 580.0;
const CELL: f32 = 48.0;
const GRID_HEIGHT: f32 = 336.0;
const INPUT: &str = "emoji:query";
/// One scroll position per tab, so switching tabs starts at the top.
const GRIDS: [&str; 11] = [
    "emoji:grid:0", "emoji:grid:1", "emoji:grid:2", "emoji:grid:3", "emoji:grid:4", "emoji:grid:5",
    "emoji:grid:6", "emoji:grid:7", "emoji:grid:8", "emoji:grid:9", "emoji:grid:search",
];

#[derive(Clone)]
struct State {
    query: String,
    /// 0 is Recent, then the Unicode groups in order.
    tab: usize,
    selected: usize,
}

impl Default for State {
    fn default() -> Self {
        Self { query: String::new(), tab: 1, selected: 0 }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> State {
    STATE.lock().ok().and_then(|state| state.clone()).unwrap_or_default()
}

fn update(edit: impl FnOnce(&mut State)) {
    if let Ok(mut state) = STATE.lock() {
        edit(state.get_or_insert_with(State::default));
    }
}

pub fn reset() {
    let has_recent = !Settings::read().recent_emoji.is_empty();
    update(|state| {
        *state = State::default();
        if has_recent {
            state.tab = 0;
        }
    });
    TextInput::set_text(INPUT, "");
}

fn per_line() -> usize {
    ((WIDTH - 24.0) / CELL).floor() as usize
}

fn shown(current: &State) -> Vec<&'static EmojiEntry> {
    let unsupported = EmojiImages::read().unsupported.clone();
    let list: Vec<&'static EmojiEntry> = if !current.query.trim().is_empty() {
        emoji::search(&current.query).into_iter().take(240).collect()
    } else if current.tab == 0 {
        Settings::read().recent_emoji.iter().filter_map(|item| emoji::by_emoji(item)).collect()
    } else {
        let group = GROUPS[current.tab - 1].0;
        emoji::all().iter().filter(|entry| entry.group == group).collect()
    };
    list.into_iter().filter(|entry| !unsupported.contains(entry.emoji)).collect()
}

pub fn key(key: Key) {
    let current = state();
    let count = shown(&current).len();
    let line = per_line();
    match key {
        Key::Tab => update(|state| {
            state.tab = (current.tab + 1) % (GROUPS.len() + 1);
            state.selected = 0;
        }),
        Key::Right if count > 0 => update(|state| state.selected = (current.selected + 1).min(count - 1)),
        Key::Left => update(|state| state.selected = current.selected.saturating_sub(1)),
        Key::Down if count > 0 => update(|state| state.selected = (current.selected + line).min(count - 1)),
        Key::Up => update(|state| state.selected = current.selected.saturating_sub(line)),
        _ => {}
    }
}

fn picture(entry: &EmojiEntry, size: f32) -> Box<dyn Widget> {
    match EmojiImages::read().images.get(entry.emoji) {
        Some(path) => Box::new(
            Rectangle::new().width(size).height(size).fill(Image::contain(path.clone()).thumbnail((size * 2.0) as u32, (size * 2.0) as u32)),
        ),
        // drawn in one color until the image is ready
        None => Box::new(Rectangle::new().width(size).height(size).align_child(Center, Center).child(ui::text(entry.emoji, size * 0.8, Color::WHITE))),
    }
}

pub fn view(t: &Colors, width: f32, height: f32) -> Vec<Box<dyn Widget>> {
    let current = state();
    let list = shown(&current);
    let selected = current.selected.min(list.len().saturating_sub(1));
    let searching = !current.query.trim().is_empty();

    let x = ((width - WIDTH) / 2.0).max(0.0);
    let y = (height * 0.18).max(40.0);

    let submit: Vec<&'static str> = list.iter().map(|entry| entry.emoji).collect();
    let search = crate::ui::glass::surface(Rectangle::new().width(WIDTH).height(56.0).radius(Full), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container_high)
            .border(1.0, alpha(t.outline_variant, 0.7))
            .shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 10.0).opacity(0.4))
    })
        .padding(Padding { top: 0.0, right: 20.0, bottom: 0.0, left: 20.0 })
        .align_child(amane::Start, Center)
        .on_click(|_| {})
        .child(
            Row::new(children![
                ui::icon(icons::MOOD, 24.0, t.on_surface_variant),
                TextInput::new(INPUT)
                    .placeholder("Search emoji")
                    .size(19.0)
                    .color(t.on_surface)
                    .width(Parent)
                    .focused()
                    .on_change(|text| update(|state| {
                        state.query = text;
                        state.selected = 0;
                    }))
                    .on_submit(move |_| {
                        let index = state().selected.min(submit.len().saturating_sub(1));
                        if let Some(chosen) = submit.get(index) {
                            emoji::insert(chosen);
                        }
                    }),
            ])
            .gap(12.0)
            .align(Center)
            .width(Parent),
        )
        .translate(x, y);

    let inner = WIDTH - 24.0;

    // tabs: Recent, then one per group
    let mut tabs: Vec<Box<dyn Widget>> = Vec::new();
    let tab_icons: Vec<(char, &str)> = std::iter::once((icons::HISTORY, "Recent")).chain(GROUPS.iter().map(|(_, icon, label)| (*icon, *label))).collect();
    for (index, (codepoint, _)) in tab_icons.iter().enumerate() {
        let active = !searching && index == current.tab;
        let (fill, content) = if active { (t.secondary_container, t.on_secondary_container) } else { (Color::TRANSPARENT, t.on_surface_variant) };
        tabs.push(Box::new(ui::icon_button(&format!("emoji:tab:{index}"), *codepoint, 40.0, fill, content, move |_| {
            update(|state| {
                state.tab = index;
                state.selected = 0;
            })
        })));
    }
    let tabs = Row::new(tabs).gap(((inner - 40.0 * tab_icons.len() as f32) / (tab_icons.len() as f32 - 1.0)).max(2.0)).align(Center);

    // the grid
    let cells: Vec<Box<dyn Widget>> = list
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let chosen = index == selected;
            let picked = entry.emoji;
            let rect = Rectangle::new()
                .width(CELL)
                .height(CELL)
                .radius(14.0)
                .align_child(Center, Center)
                .on_hover(move |inside| {
                    if inside {
                        update(|state| state.selected = index);
                    }
                })
                .on_click(move |_| emoji::insert(picked))
                .child(Row::new(vec![picture(entry, 32.0)]));
            let fill = if chosen { t.secondary_container } else { Color::TRANSPARENT };
            Box::new(rect.fill(fill).cursor(amane::Pointer)) as Box<dyn Widget>
        })
        .collect();

    let empty = cells.is_empty();
    let grid = ui::wrap(cells, per_line(), 0.0);
    let grid_id = if searching { GRIDS[10] } else { GRIDS[current.tab.min(9)] };
    let grid: Box<dyn Widget> = if empty {
        let message = if searching { "No emoji match" } else { "Emoji you pick show up here" };
        Box::new(Rectangle::new().width(inner).height(GRID_HEIGHT).align_child(Center, Center).child(ui::text(message, 14.0, t.on_surface_variant)))
    } else {
        Box::new(ScrollArea::new(grid_id, grid).width(inner).height(GRID_HEIGHT))
    };

    // the footer names the emoji under the pointer or the selection
    let footer: Box<dyn Widget> = match list.get(selected) {
        Some(entry) => Box::new(
            Row::new(vec![
                picture(entry, 28.0),
                Box::new(ui::strong(entry.name, 14.0, t.on_surface).elide()),
                Box::new(ui::grow()),
                Box::new(ui::text("Enter types it · Tab switches category", 12.0, t.on_surface_variant)),
            ])
            .gap(10.0)
            .align(Center)
            .width(inner),
        ),
        None => Box::new(ui::space(inner, 28.0)),
    };

    let body = Column::new(vec![
        Box::new(tabs),
        Box::new(Rectangle::new().width(inner).height(1.0).fill(t.outline_variant)),
        grid,
        Box::new(Rectangle::new().width(inner).height(1.0).fill(t.outline_variant)),
        footer,
    ])
    .gap(8.0)
    .width(inner);
    let panel_height = ui::height_of(&body) + 24.0;

    let panel = crate::ui::glass::surface(Rectangle::new().width(WIDTH).height(panel_height).radius(26.0), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container)
            .border(1.0, alpha(t.outline_variant, 0.5))
            .shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 10.0).opacity(0.4))
    })
        .padding(12.0)
        .on_click(|_| {})
        .child(body)
        .translate(x, y + 56.0 + 12.0);

    vec![Box::new(search), Box::new(panel)]
}
