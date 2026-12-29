//! The app launcher, laid out like macOS Spotlight: a wide search pill in the upper
//! third, pinned apps under it while nothing is typed, ranked results while typing.
//! Apps' desktop actions (like Firefox's private window) show under the selected
//! result and in the right-click menu, which also pins and unpins.

use std::sync::Mutex;

use amane::{
    Button, Center, Color, Column, Full, Image, Key, Padding, Parent, Rectangle, Row, Service,
    Shadow, TextInput, Widget, children,
};

use crate::services::apps_index::{AppIndex, Entry};
use crate::services::ui_state::Ui;
use crate::settings::Settings;
use crate::theme::{Colors, alpha, icons};
use crate::ui;

const WIDTH: f32 = 680.0;
const SEARCH_HEIGHT: f32 = 60.0;
const MAX_RESULTS: usize = 8;
const ROW: f32 = 52.0;
const ACTION_ROW: f32 = 36.0;
const INPUT: &str = "launcher:query";

#[derive(Default, Clone)]
struct State {
    query: String,
    selected: usize,
    /// Which of the selected app's actions is highlighted, if any.
    action: Option<usize>,
    /// The right-click menu: app id and where it opens.
    menu: Option<(String, f32, f32)>,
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
    update(|state| *state = State::default());
    TextInput::set_text(INPUT, "");
}

/// What the list shows right now: matches while typing, pins otherwise.
fn results(query: &str) -> Vec<Entry> {
    let pins = Settings::read().pins.clone();
    let index = AppIndex::read();
    if query.trim().is_empty() {
        return pins.iter().filter_map(|id| index.by_id(id).cloned()).collect();
    }
    index.search(query, &pins).into_iter().take(MAX_RESULTS).cloned().collect()
}

fn launch(entry: &Entry, action: Option<usize>) {
    Ui::close();
    match action {
        Some(index) => entry.launch_action(index),
        None => entry.launch(),
    }
    reset();
}

fn toggle_pin(id: &str) {
    let id = id.to_string();
    Settings::change(move |settings| {
        if let Some(position) = settings.pins.iter().position(|pin| *pin == id) {
            settings.pins.remove(position);
        } else {
            settings.pins.push(id);
        }
    });
}

pub fn key(key: Key) {
    let current = state();
    let list = results(&current.query);
    if list.is_empty() {
        return;
    }
    let selected = current.selected.min(list.len() - 1);
    let actions = list[selected].actions.len();

    match key {
        Key::Down => update(|state| {
            state.selected = (selected + 1) % list.len();
            state.action = None;
            state.menu = None;
        }),
        Key::Up => update(|state| {
            state.selected = (selected + list.len() - 1) % list.len();
            state.action = None;
            state.menu = None;
        }),
        // Tab walks through the selected app's actions, then back to the app
        Key::Tab => update(|state| {
            state.action = match state.action {
                None if actions > 0 => Some(0),
                Some(index) if index + 1 < actions => Some(index + 1),
                _ => None,
            };
        }),
        Key::Right if current.query.is_empty() => update(|state| state.selected = (selected + 1) % list.len()),
        Key::Left if current.query.is_empty() => update(|state| state.selected = (selected + list.len() - 1) % list.len()),
        Key::Enter => launch(&list[selected], current.action),
        _ => {}
    }
}

pub fn view(t: &Colors, width: f32, height: f32) -> Vec<Box<dyn Widget>> {
    let current = state();
    let list = results(&current.query);
    let selected = current.selected.min(list.len().saturating_sub(1));
    let pins = Settings::read().pins.clone();

    let x = ((width - WIDTH) / 2.0).max(0.0);
    let y = (height * 0.2).max(40.0);

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();

    // the search pill
    let submit_list = list.clone();
    let submit_action = current.action;
    let search = crate::ui::glass::surface(Rectangle::new().width(WIDTH).height(SEARCH_HEIGHT).radius(Full), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container_high)
            .border(1.0, alpha(t.outline_variant, 0.7))
            .shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 10.0).opacity(0.4))
    })
        .padding(Padding { top: 0.0, right: 22.0, bottom: 0.0, left: 20.0 })
        .align_child(amane::Start, Center)
        .on_click(|_| {})
        .child(
            Row::new(children![
                ui::icon(icons::SEARCH, 26.0, t.on_surface_variant),
                TextInput::new(INPUT)
                    .placeholder("Search apps")
                    .size(22.0)
                    .color(t.on_surface)
                    .width(Parent)
                    .focused()
                    .on_change(|text| {
                        update(|state| {
                            state.query = text;
                            state.selected = 0;
                            state.action = None;
                            state.menu = None;
                        })
                    })
                    .on_submit(move |_| {
                        let index = state().selected.min(submit_list.len().saturating_sub(1));
                        if let Some(entry) = submit_list.get(index) {
                            launch(entry, submit_action);
                        }
                    }),
            ])
            .gap(14.0)
            .align(Center)
            .width(Parent),
        )
        .translate(x, y);
    layers.push(Box::new(search));

    let below = y + SEARCH_HEIGHT + 12.0;

    if current.query.trim().is_empty() {
        layers.push(Box::new(pinned(t, &list, selected, x, below).translate(x, below)));
    } else {
        layers.push(Box::new(result_list(t, &list, selected, current.action, &pins, x, below).translate(x, below)));
    }

    if let Some((id, menu_x, menu_y)) = &current.menu
        && let Some(entry) = AppIndex::read().by_id(id).cloned() {
            layers.push(Box::new(context_menu(t, &entry, pins.contains(id)).translate(*menu_x, *menu_y)));
        }

    layers
}

fn app_icon(entry: &Entry, size: f32, t: &Colors) -> Box<dyn Widget> {
    match &entry.icon_path {
        Some(path) => Box::new(
            Rectangle::new()
                .width(size)
                .height(size)
                .fill(Image::contain(path.clone()).thumbnail((size * 2.0) as u32, (size * 2.0) as u32)),
        ),
        None => Box::new(
            Rectangle::new()
                .width(size)
                .height(size)
                .radius(size * 0.3)
                .fill(t.secondary_container)
                .align_child(Center, Center)
                .child(ui::icon(icons::APPS, size * 0.6, t.on_secondary_container)),
        ),
    }
}

fn panel(t: &Colors, height: f32, child: impl Widget + 'static) -> Rectangle {
    crate::ui::glass::surface(Rectangle::new().width(WIDTH).height(height).radius(28.0), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container)
            .border(1.0, alpha(t.outline_variant, 0.5))
            .shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 10.0).opacity(0.4))
    })
        .padding(10.0)
        .on_click(|_| update(|state| state.menu = None))
        .child(child)
}

fn pinned(t: &Colors, list: &[Entry], selected: usize, x: f32, top: f32) -> Rectangle {
    if list.is_empty() {
        let hint = Column::new(children![
            ui::strong("No pinned apps yet", 15.0, t.on_surface),
            ui::text("Type to search, then right-click an app to pin it here.", 13.0, t.on_surface_variant),
        ])
        .gap(4.0);
        return panel(t, 84.0, Rectangle::new().width(Parent).height(Parent).padding(14.0).child(hint));
    }

    let tile = 100.0;
    let per_line = ((WIDTH - 20.0) / tile).floor().max(1.0) as usize;
    let tiles: Vec<Box<dyn Widget>> = list
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let chosen = index == selected;
            let launched = entry.clone();
            let id = entry.id.clone();
            let column = (index % per_line) as f32;
            let line = (index / per_line) as f32;
            let rect = Rectangle::new()
                .width(tile)
                .height(104.0)
                .radius(20.0)
                .align_child(Center, Center)
                .on_click(move |button| match button {
                    // the menu opens under the tile that was right-clicked
                    Button::Right => update(|state| {
                        state.selected = index;
                        state.menu = Some((id.clone(), x + 10.0 + column * tile + tile / 2.0, top + 10.0 + (line + 1.0) * 104.0 - 8.0));
                    }),
                    _ => launch(&launched, None),
                })
                .child(
                    Column::new(vec![
                        Box::new(Rectangle::new().width(tile).height(56.0).align_child(Center, Center).child(Row::new(vec![app_icon(entry, 48.0, t)]))),
                        Box::new(ui::centered_text(entry.name.clone(), 12.0, t.on_surface, tile - 12.0)),
                    ])
                    .gap(4.0),
                );
            let fill = if chosen { t.secondary_container } else { Color::TRANSPARENT };
            Box::new(ui::interactive(rect, &format!("launcher:pin:{}", entry.id), fill, t.on_surface)) as Box<dyn Widget>
        })
        .collect();

    let grid = ui::wrap(tiles, per_line, 0.0);
    let height = ui::height_of(&grid) + 20.0;
    panel(t, height, grid)
}

#[allow(clippy::too_many_arguments)]
fn result_list(t: &Colors, list: &[Entry], selected: usize, action: Option<usize>, pins: &[String], x: f32, top: f32) -> Rectangle {
    if list.is_empty() {
        return panel(
            t,
            64.0,
            Rectangle::new().width(Parent).height(Parent).padding(14.0).align_child(amane::Start, Center).child(ui::text("No matching apps", 14.0, t.on_surface_variant)),
        );
    }

    let inner = WIDTH - 20.0;
    let mut rows: Vec<Box<dyn Widget>> = Vec::new();
    let mut y = top + 10.0;

    for (index, entry) in list.iter().enumerate() {
        let chosen = index == selected;
        let (fill, content, faded) = if chosen && action.is_none() {
            (t.primary_container, t.on_primary_container, t.on_primary_container)
        } else if chosen {
            (t.surface_container_highest, t.on_surface, t.on_surface_variant)
        } else {
            (Color::TRANSPARENT, t.on_surface, t.on_surface_variant)
        };

        let description = entry.generic_name.clone().or_else(|| entry.comment.clone()).unwrap_or_default();
        let mut texts: Vec<Box<dyn Widget>> = vec![Box::new(ui::strong(entry.name.clone(), 15.0, content).elide())];
        if !description.is_empty() {
            texts.push(Box::new(ui::text(description, 12.0, faded).elide()));
        }

        let mut trailing: Vec<Box<dyn Widget>> = Vec::new();
        if pins.contains(&entry.id) {
            trailing.push(Box::new(ui::icon(icons::KEEP, 16.0, faded)));
        }
        if chosen && action.is_none() {
            trailing.push(Box::new(ui::icon(icons::KEYBOARD_RETURN, 18.0, faded)));
        }

        let launched = entry.clone();
        let id = entry.id.clone();
        let row_y = y;
        let rect = Rectangle::new()
            .width(inner)
            .height(ROW)
            .radius(16.0)
            .padding(Padding { top: 0.0, right: 14.0, bottom: 0.0, left: 10.0 })
            .align_child(amane::Start, Center)
            .on_click(move |button| match button {
                Button::Right => update(|state| {
                    state.selected = index;
                    state.menu = Some((id.clone(), x + inner - 260.0, row_y + ROW - 6.0));
                }),
                _ => launch(&launched, None),
            })
            .child(
                Row::new(vec![
                    app_icon(entry, 34.0, t),
                    Box::new(Column::new(texts).gap(2.0).width(Parent)),
                    Box::new(Row::new(trailing).gap(8.0).align(Center)),
                ])
                .gap(14.0)
                .align(Center)
                .width(Parent),
            );
        rows.push(Box::new(ui::interactive(rect, &format!("launcher:row:{}", entry.id), fill, content)));
        y += ROW + 2.0;

        // the selected app's actions, indented under it
        if chosen {
            for (action_index, desktop_action) in entry.actions.iter().enumerate() {
                let picked = action == Some(action_index);
                let (fill, content) = if picked { (t.primary_container, t.on_primary_container) } else { (Color::TRANSPARENT, t.on_surface_variant) };
                let launched = entry.clone();
                let rect = Rectangle::new()
                    .width(inner)
                    .height(ACTION_ROW)
                    .radius(12.0)
                    .padding(Padding { top: 0.0, right: 14.0, bottom: 0.0, left: 58.0 })
                    .align_child(amane::Start, Center)
                    .on_click(move |_| launch(&launched, Some(action_index)))
                    .child(
                        Row::new(children![
                            ui::icon(icons::CHEVRON_RIGHT, 16.0, content),
                            ui::text(desktop_action.name.clone(), 13.0, content).elide(),
                        ])
                        .gap(8.0)
                        .align(Center)
                        .width(Parent),
                    );
                rows.push(Box::new(ui::interactive(rect, &format!("launcher:action:{}:{action_index}", entry.id), fill, content)));
                y += ACTION_ROW + 2.0;
            }
        }
    }

    let column = Column::new(rows).gap(2.0).width(inner);
    let height = ui::height_of(&column) + 20.0;
    panel(t, height, column)
}

fn context_menu(t: &Colors, entry: &Entry, pinned: bool) -> Rectangle {
    let width = 260.0;
    let inner = width - 12.0;
    let mut rows: Vec<Box<dyn Widget>> = Vec::new();

    let item = |key: String, icon: char, label: String, action: Box<dyn Fn()>| {
        let rect = Rectangle::new()
            .width(inner)
            .height(38.0)
            .radius(10.0)
            .padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 })
            .align_child(amane::Start, Center)
            .on_click(move |_| action())
            .child(Row::new(children![ui::icon(icon, 18.0, t.on_surface_variant), ui::text(label, 14.0, t.on_surface).elide()]).gap(12.0).align(Center).width(Parent));
        Box::new(ui::interactive(rect, &key, Color::TRANSPARENT, t.on_surface)) as Box<dyn Widget>
    };

    let launched = entry.clone();
    rows.push(item(format!("launcher:menu:open:{}", entry.id), icons::OPEN_IN_NEW, String::from("Open"), Box::new(move || launch(&launched, None))));

    let id = entry.id.clone();
    let (pin_icon, pin_label) = if pinned { (icons::KEEP_OFF, "Unpin") } else { (icons::KEEP, "Pin") };
    rows.push(item(
        format!("launcher:menu:pin:{}", entry.id),
        pin_icon,
        String::from(pin_label),
        Box::new(move || {
            toggle_pin(&id);
            update(|state| state.menu = None);
        }),
    ));

    if !entry.actions.is_empty() {
        rows.push(Box::new(Rectangle::new().width(inner).height(9.0).align_child(Center, Center).child(Rectangle::new().width(inner - 16.0).height(1.0).fill(t.outline_variant))));
        for (index, desktop_action) in entry.actions.iter().enumerate() {
            let launched = entry.clone();
            rows.push(item(
                format!("launcher:menu:action:{}:{index}", entry.id),
                icons::CHEVRON_RIGHT,
                desktop_action.name.clone(),
                Box::new(move || launch(&launched, Some(index))),
            ));
        }
    }

    let column = Column::new(rows).gap(2.0).width(inner);
    let height = ui::height_of(&column) + 12.0;
    crate::ui::glass::surface(Rectangle::new().width(width).height(height).radius(16.0), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container_high)
            .border(1.0, alpha(t.outline_variant, 0.6))
            .shadow(Shadow::drop(t.shadow).blur(20.0).offset(0.0, 6.0).opacity(0.4))
    })
        .padding(6.0)
        .on_click(|_| {})
        .child(column)
}
