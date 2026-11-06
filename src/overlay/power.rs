//! The session dialog: lock, log out, suspend, hibernate, reboot, shut down.

use std::sync::atomic::{AtomicUsize, Ordering};

use amane::{Center, Column, Key, Rectangle, Row, Shadow, Widget, children};

use crate::services::hypr;
use crate::services::ui_state::Ui;
use crate::theme::{Colors, icons};
use crate::ui;

const ACTIONS: [(char, &str); 6] = [
    (icons::LOCK, "Lock"),
    (icons::LOGOUT, "Log out"),
    (icons::BEDTIME, "Suspend"),
    (icons::MODE_NIGHT, "Hibernate"),
    (icons::RESTART_ALT, "Reboot"),
    (icons::POWER_SETTINGS_NEW, "Shut down"),
];

static SELECTED: AtomicUsize = AtomicUsize::new(0);

pub fn reset() {
    SELECTED.store(0, Ordering::Relaxed);
}

fn run(index: usize) {
    Ui::close();
    match index {
        0 => crate::lock::lock(),
        1 => hypr::exit(),
        2 => amane::spawn("systemctl suspend"),
        3 => amane::spawn("systemctl hibernate"),
        4 => amane::spawn("systemctl reboot"),
        5 => amane::spawn("systemctl poweroff"),
        _ => {}
    }
}

pub fn key(key: Key) {
    let count = ACTIONS.len();
    let current = SELECTED.load(Ordering::Relaxed);
    let next = match key {
        Key::Left | Key::Up => (current + count - 1) % count,
        Key::Right | Key::Down | Key::Tab => (current + 1) % count,
        Key::Enter | Key::Space => {
            run(current);
            return;
        }
        Key::Character(c) => {
            // the first letter of each action works as a shortcut
            let wanted = c.to_ascii_lowercase();
            match ACTIONS.iter().position(|(_, label)| label.to_ascii_lowercase().starts_with(wanted)) {
                Some(index) => index,
                None => return,
            }
        }
        _ => return,
    };
    SELECTED.store(next, Ordering::Relaxed);
}

pub fn view(t: &Colors, width: f32, height: f32) -> Rectangle {
    let selected = SELECTED.load(Ordering::Relaxed);

    let buttons: Vec<Box<dyn Widget>> = ACTIONS
        .iter()
        .enumerate()
        .map(|(index, (codepoint, label))| {
            let chosen = index == selected;
            let danger = index >= 4;
            let (fill, content) = match (chosen, danger) {
                (true, true) => (t.error_container, t.on_error_container),
                (true, false) => (t.primary_container, t.on_primary_container),
                _ => (t.surface_container_high, t.on_surface),
            };
            let button = Rectangle::new()
                .width(112.0)
                .height(112.0)
                .radius(if chosen { 36.0 } else { 56.0 })
                .align_child(Center, Center)
                .on_click(move |_| run(index))
                .on_hover(move |inside| {
                    if inside {
                        SELECTED.store(index, Ordering::Relaxed);
                    }
                })
                .child(ui::icon(*codepoint, 40.0, content));
            let button = ui::interactive(button, &format!("power:{index}"), fill, content);
            Box::new(
                Column::new(children![
                    button,
                    Rectangle::new().width(112.0).height(22.0).align_child(Center, Center).child(ui::strong(*label, 14.0, if chosen { t.on_surface } else { t.on_surface_variant })),
                ])
                .gap(10.0),
            ) as Box<dyn Widget>
        })
        .collect();

    let row = Row::new(buttons).gap(20.0);
    let row_width = ui::width_of(&row);

    // who the session belongs to: picture, name and login name
    let profile = <crate::settings::Settings as amane::Service>::read().profile.clone();
    let user = Row::new(children![
        crate::profile::avatar(t, &profile, 64.0),
        Column::new(children![
            ui::strong(crate::profile::display_name(&profile), 24.0, t.on_surface),
            ui::text(format!("@{}", crate::profile::username()), 15.0, t.on_surface_variant),
        ])
        .gap(2.0),
    ])
    .gap(18.0)
    .align(Center);

    let panel = Column::new(children![
        user,
        ui::space(1.0, 4.0),
        ui::text("Arrow keys to choose, Enter to confirm, Esc to cancel", 14.0, t.on_surface_variant),
        ui::space(1.0, 12.0),
        row,
    ])
    .gap(6.0);

    let card_width = row_width + 64.0;
    let card_height = ui::height_of(&panel) + 64.0;

    Rectangle::new()
        .width(card_width)
        .height(card_height)
        .radius(36.0)
        .fill(t.surface_container)
        .shadow(Shadow::drop(t.shadow).blur(40.0).offset(0.0, 12.0).opacity(0.45))
        .padding(32.0)
        .on_click(|_| {})
        .child(panel)
        .translate(((width - card_width) / 2.0).max(0.0), ((height - card_height) / 2.0).max(0.0))
}
