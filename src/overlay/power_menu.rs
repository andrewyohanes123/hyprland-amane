//! The power card, under the bar's power button: the performance mode, reboot and
//! shut down. Lock, log out, suspend and hibernate stay in the session dialog.
//!
//! Reboot and shut down take two clicks, here and on the desktop's power tile: the
//! first one only asks, and the question lapses after a few seconds, so a stray click
//! can't end the session.

use std::thread;
use std::time::{Duration, Instant};

use amane::{Center, Column, Rectangle, Row, Service, Widget, children};

use super::power::{POWEROFF, REBOOT};
use crate::services::ui_state::Ui;
use crate::theme::{Colors, icons};
use crate::ui;

const WIDTH: f32 = 400.0;
const INNER: f32 = WIDTH - ui::CARD_PADDING * 2.0;
const GAP: f32 = 10.0;

/// Icon, label and logind command.
pub const ACTIONS: [(char, &str, &str); 2] = [
    (icons::RESTART_ALT, "Reboot", REBOOT),
    (icons::POWER_SETTINGS_NEW, "Shut down", POWEROFF),
];

/// How long a first click waits for the second.
const PATIENCE: Duration = Duration::from_secs(5);
/// The card's name for [`Armed`]; desktop tiles use their own.
const CARD: &str = "card";

/// The action that was clicked once and waits for the second click: where it was
/// clicked, which one, and when. A service, so the question also leaves the screen
/// when it lapses.
#[derive(Debug, Default)]
pub struct Armed {
    waiting: Option<(String, usize, Instant)>,
}

impl Service for Armed {
    fn new() -> Self {
        Self::default()
    }

    // changes only through clicks
    fn listen() {}
}

impl Armed {
    /// The action waiting for its second click in this place.
    pub fn at(place: &str) -> Option<usize> {
        Armed::read().waiting.as_ref().filter(|(at, _, since)| at == place && since.elapsed() < PATIENCE).map(|(_, index, _)| *index)
    }

    fn clear() {
        if Armed::read().waiting.is_some() {
            Armed::write().waiting = None;
        }
    }
}

/// Forgets a first click, when the card opens or closes.
pub fn reset() {
    Armed::clear();
}

/// A click on an action: the first arms it (and disarms any other), the second
/// returns the command to run.
fn click(place: &str, index: usize) -> Option<&'static str> {
    if Armed::at(place) == Some(index) {
        Armed::clear();
        return ACTIONS.get(index).map(|(_, _, command)| *command);
    }

    let now = Instant::now();
    Armed::write().waiting = Some((place.to_string(), index, now));
    thread::spawn(move || {
        thread::sleep(PATIENCE);
        let same = Armed::read().waiting.as_ref().is_some_and(|(_, _, since)| *since == now);
        if same {
            Armed::write().waiting = None;
        }
    });
    None
}

/// Clicks an action, and runs it on the second click.
pub fn press(place: &str, index: usize) {
    if let Some(command) = click(place, index) {
        Ui::close();
        amane::spawn(command);
    }
}

pub fn card(t: &Colors) -> Rectangle {
    let armed = Armed::at(CARD);

    let width = (INNER - GAP) / ACTIONS.len() as f32;
    let buttons: Vec<Box<dyn Widget>> = ACTIONS
        .iter()
        .enumerate()
        .map(|(index, (codepoint, label, _))| {
            let asking = armed == Some(index);
            let (fill, content) = if asking { (t.error_container, t.on_error_container) } else { (t.surface_container_high, t.on_surface) };
            let label = if asking { "Click to confirm" } else { *label };
            let button = Rectangle::new()
                .width(width)
                .height(56.0)
                .radius(18.0)
                .align_child(Center, Center)
                .on_click(move |_| press(CARD, index))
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
        assert_eq!(click(CARD, 0), None);
        assert_eq!(click(CARD, 0), Some("loginctl reboot"));
        // asked and answered: the next click asks again
        assert_eq!(click(CARD, 0), None);
        // the other action asks for itself, and disarms the first
        assert_eq!(click(CARD, 1), None);
        assert_eq!(click(CARD, 0), None);
        assert_eq!(click(CARD, 1), None);
        assert_eq!(click(CARD, 1), Some("loginctl poweroff"));
        // a click in one place doesn't answer the question asked in another
        assert_eq!(click(CARD, 1), None);
        assert_eq!(click("tile:DP-1", 1), None);
        assert_eq!(click(CARD, 1), None);
        // closing the card forgets the first click
        reset();
        assert_eq!(click(CARD, 1), None);
        // and so does waiting too long
        let long_ago = Instant::now().checked_sub(PATIENCE).expect("the clock started a while ago");
        Armed::write().waiting = Some((CARD.to_string(), 1, long_ago));
        assert_eq!(Armed::at(CARD), None);
        assert_eq!(click(CARD, 1), None);
        reset();
    }
}
