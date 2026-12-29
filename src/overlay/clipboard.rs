//! Clipboard history: a search pill and the cliphist entries under it. Picking an
//! entry puts it back on the clipboard.

use std::sync::Mutex;

use amane::{
    Center, Color, Column, Full, Image, Key, Padding, Parent, Rectangle, Row, ScrollArea, Service,
    Shadow, TextInput, Widget, children,
};

use crate::services::clipboard::{ClipEntry, Clipboard};
use crate::services::ui_state::Ui;
use crate::theme::{Colors, alpha, icons};
use crate::ui;

const WIDTH: f32 = 640.0;
const MAX_LIST: f32 = 520.0;
const SHOWN: usize = 80;
const INPUT: &str = "clipboard:query";

#[derive(Default, Clone)]
struct State {
    query: String,
    selected: usize,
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

fn filtered(query: &str) -> Vec<ClipEntry> {
    let query = query.trim().to_lowercase();
    Clipboard::read()
        .entries
        .iter()
        .filter(|entry| {
            query.is_empty()
                || entry.preview.to_lowercase().contains(&query)
                || (entry.image.is_some() && "image".contains(&query))
        })
        .take(SHOWN)
        .cloned()
        .collect()
}

fn pick(entry: &ClipEntry) {
    Clipboard::copy(entry.id);
    Ui::close();
}

pub fn key(key: Key) {
    let current = state();
    let count = filtered(&current.query).len();
    if count == 0 {
        return;
    }
    match key {
        Key::Down => update(|state| state.selected = (current.selected + 1).min(count - 1)),
        Key::Up => update(|state| state.selected = current.selected.saturating_sub(1)),
        _ => {}
    }
}

pub fn view(t: &Colors, width: f32, height: f32) -> Vec<Box<dyn Widget>> {
    let current = state();
    let list = filtered(&current.query);
    let selected = current.selected.min(list.len().saturating_sub(1));
    let loaded = Clipboard::read().loaded;

    let x = ((width - WIDTH) / 2.0).max(0.0);
    let y = (height * 0.18).max(40.0);

    let submit = list.clone();
    let search = crate::ui::glass::surface(Rectangle::new().width(WIDTH).height(56.0).radius(Full), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container_high)
            .border(1.0, alpha(t.outline_variant, 0.7))
            .shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 10.0).opacity(0.4))
    })
        .padding(Padding { top: 0.0, right: 8.0, bottom: 0.0, left: 20.0 })
        .align_child(amane::Start, Center)
        .on_click(|_| {})
        .child(
            Row::new(children![
                ui::icon(icons::CONTENT_PASTE, 24.0, t.on_surface_variant),
                TextInput::new(INPUT)
                    .placeholder("Search clipboard history")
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
                        if let Some(entry) = submit.get(index) {
                            pick(entry);
                        }
                    }),
                ui::pill_button("clipboard:wipe", Some(icons::DELETE_SWEEP), "Clear", 40.0, Color::TRANSPARENT, t.error, |_| Clipboard::wipe()),
            ])
            .gap(12.0)
            .align(Center)
            .width(Parent),
        )
        .translate(x, y);

    let inner = WIDTH - 20.0;
    let mut rows: Vec<Box<dyn Widget>> = Vec::new();
    if list.is_empty() {
        let message = if !loaded {
            "Reading clipboard history…"
        } else if current.query.is_empty() {
            "Clipboard history is empty"
        } else {
            "Nothing matches"
        };
        rows.push(Box::new(Rectangle::new().width(inner).height(48.0).padding(14.0).align_child(amane::Start, Center).child(ui::text(message, 14.0, t.on_surface_variant))));
    }

    for (index, entry) in list.iter().enumerate() {
        rows.push(Box::new(row(t, entry, index == selected, inner)));
    }

    let column = Column::new(rows).gap(2.0).width(inner);
    let list_height = ui::height_of(&column).min(MAX_LIST);
    let body: Box<dyn Widget> = Box::new(ScrollArea::new("clipboard:list", column).width(inner).height(list_height));

    let panel = crate::ui::glass::surface(Rectangle::new().width(WIDTH).height(list_height + 20.0).radius(26.0), t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container)
            .border(1.0, alpha(t.outline_variant, 0.5))
            .shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 10.0).opacity(0.4))
    })
        .padding(10.0)
        .on_click(|_| {})
        .child(Row::new(vec![body]))
        .translate(x, y + 56.0 + 12.0);

    vec![Box::new(search), Box::new(panel)]
}

fn row(t: &Colors, entry: &ClipEntry, chosen: bool, width: f32) -> Rectangle {
    let (fill, content, faded) = if chosen {
        (t.primary_container, t.on_primary_container, t.on_primary_container)
    } else {
        (Color::TRANSPARENT, t.on_surface, t.on_surface_variant)
    };

    let removed = entry.clone();
    let delete = ui::icon_button(&format!("clipboard:delete:{}", entry.id), icons::DELETE, 34.0, Color::TRANSPARENT, faded, move |_| {
        Clipboard::delete(&removed)
    });

    let (height, body): (f32, Box<dyn Widget>) = match &entry.image {
        Some((format, size)) => {
            let preview: Box<dyn Widget> = match &entry.thumbnail {
                Some(path) => Box::new(
                    Rectangle::new()
                        .width(112.0)
                        .height(68.0)
                        .radius(10.0)
                        .fill(t.surface_container_highest)
                        .clip()
                        .child(Rectangle::new().width(112.0).height(68.0).fill(Image::contain(path.clone()).thumbnail(224, 136))),
                ),
                None => Box::new(ui::icon(icons::IMAGE, 28.0, faded)),
            };
            let label = Column::new(children![
                ui::strong("Image", 14.0, content),
                ui::text(format!("{} · {}", format.to_uppercase(), size), 12.0, faded),
            ])
            .gap(2.0)
            .width(Parent);
            (84.0, Box::new(Row::new(vec![preview, Box::new(label)]).gap(14.0).align(Center).width(Parent)))
        }
        None => {
            let first_line = entry.preview.lines().next().unwrap_or_default().trim().to_string();
            (
                46.0,
                Box::new(
                    Row::new(children![ui::icon(icons::TEXT_FIELDS, 18.0, faded), ui::text(first_line, 14.0, content).elide()])
                        .gap(12.0)
                        .align(Center)
                        .width(Parent),
                ),
            )
        }
    };

    let picked = entry.clone();
    let rect = Rectangle::new()
        .width(width)
        .height(height)
        .radius(14.0)
        .padding(Padding { top: 0.0, right: 6.0, bottom: 0.0, left: 12.0 })
        .align_child(amane::Start, Center)
        .on_click(move |_| pick(&picked))
        .child(Row::new(vec![body, Box::new(delete)]).gap(8.0).align(Center).width(Parent));
    ui::interactive(rect, &format!("clipboard:row:{}", entry.id), fill, content)
}
