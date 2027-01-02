//! The power card, under the bar's power button: the performance mode, reboot and
//! shut down. Lock, log out, suspend and hibernate stay in the session dialog.
//!
//! Reboot and shut down take two clicks: the first one only asks, so a stray click on
//! the bar can't end the session.

use std::sync::atomic::{AtomicUsize, Ordering};

use amane::{Center, Column, Rectangle, Row, Widget, children};

use super::power::{POWEROFF, REBOOT};
use crate::services::ui_state::Ui;
use crate::theme::{Colors, icons};
use crate::ui;

const WIDTH: f32 = 400.0;
const INNER: f32 = WIDTH - ui::CARD_PADDING * 2.0;
const GAP: f32 = 10.0;

/// Icon, label and logind command.
const ACTIONS: [(char, &str, &str); 2] = [
    (icons::RESTART_ALT, "Reboot", REBOOT),
    (icons::POWER_SETTINGS_NEW, "Shut down", POWEROFF),
];

const NONE: usize = usize::MAX;
/// The action that was clicked once and waits for the second click.
static ARMED: AtomicUsize = AtomicUsize::new(NONE);

/// Forgets a first click, when the card opens or closes.
pub fn reset() {
    ARMED.store(NONE, Ordering::Relaxed);
}

/// A click on an action: the first arms it (and disarms the other), the second
/// returns the command to run.
fn click(index: usize) -> Option<&'static str> {
    if ARMED.swap(index, Ordering::Relaxed) != index {
        return None;
    }
    reset();
    ACTIONS.get(index).map(|(_, _, command)| *command)
}

pub fn card(t: &Colors) -> Rectangle {
    let armed = ARMED.load(Ordering::Relaxed);

    let width = (INNER - GAP) / ACTIONS.len() as f32;
    let buttons: Vec<Box<dyn Widget>> = ACTIONS
        .iter()
        .enumerate()
        .map(|(index, (codepoint, label, _))| {
            let asking = index == armed;
            let (fill, content) = if asking { (t.error_container, t.on_error_container) } else { (t.surface_container_high, t.on_surface) };
            let label = if asking { "Click to confirm" } else { *label };
            let button = Rectangle::new()
                .width(width)
                .height(56.0)
                .radius(18.0)
                .align_child(Center, Center)
                .on_click(move |_| {
                    if let Some(command) = click(index) {
                        Ui::close();
                        amane::spawn(command);
                    }
                })
                .child(Row::new(children![ui::icon(*codepoint, 22.0, content), ui::strong(label, 14.0, content)]).gap(8.0).align(Center));
            Box::new(ui::interactive(button, &format!("power-menu:{index}"), fill, content)) as Box<dyn Widget>
        })
        .collect();

    let title = Row::new(children![
        ui::icon(icons::POWER_SETTINGS_NEW, 24.0, t.primary),
        ui::strong("Power", 18.0, t.on_surface),
    ])
    .gap(10.0)
    .align(Center);

    let body: Vec<Box<dyn Widget>> = vec![
        Box::new(title),
        Box::new(ui::section("Performance", t)),
        super::battery::mode_switcher(t, "power-menu:profile", INNER),
        Box::new(ui::section("Session", t)),
        Box::new(Row::new(buttons).gap(GAP)),
    ];

    ui::card(t, WIDTH, Column::new(body).gap(12.0).width(INNER))
}

#[cfg(test)]
mod tests {
    use super::*;

    // one test, because the armed action is shared
    #[test]
    fn actions_need_a_second_click() {
        reset();
        assert_eq!(click(0), None);
        assert_eq!(click(0), Some("loginctl reboot"));
        // asked and answered: the next click asks again
        assert_eq!(click(0), None);
        // the other action asks for itself, and disarms the first
        assert_eq!(click(1), None);
        assert_eq!(click(0), None);
        assert_eq!(click(1), None);
        assert_eq!(click(1), Some("loginctl poweroff"));
        // closing the card forgets the first click
        assert_eq!(click(1), None);
        reset();
        assert_eq!(click(1), None);
        reset();
    }
}
