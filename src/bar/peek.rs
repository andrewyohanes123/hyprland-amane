//! The bar over a fullscreen app.
//!
//! Hyprland draws a fullscreen window over the bar's layer. While a monitor shows
//! one, this second window waits on the overlay layer as a thin transparent strip
//! along the top edge. When the pointer touches it, the window grows to the bar's
//! height and the bar slides down over the app; shortly after the pointer leaves
//! (and no card hangs from the bar), it slides back up and the strip waits again.
//!
//! It is registered before the overlay windows, so cards and the notification
//! sidebar, which share the overlay layer, stay above it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use amane::{
    Animation, Easing, Full, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Vertical, Zone,
    window_size,
};

use super::{BarMetrics, content};
use crate::services::hypr::Hypr;
use crate::services::ui_state::{Panel, Ui};
use crate::settings::{BarPart, Part};
use crate::theme::Theme;
use crate::ui;

/// Height of the strip that waits for the pointer at the top edge.
const STRIP: f32 = 2.0;
/// How long the bar stays after the pointer leaves it.
const HIDE_DELAY: Duration = Duration::from_millis(400);
const SHOW_TIME: Duration = Duration::from_millis(260);
const HIDE_TIME: Duration = Duration::from_millis(180);

/// Which monitors have the pointer on their peek window. Only the peek windows read
/// it, so a change redraws nothing else.
#[derive(Debug, Default)]
pub struct Peek {
    hovered: HashSet<String>,
}

impl Service for Peek {
    fn new() -> Self {
        Self::default()
    }

    // changes only through the pointer
    fn listen() {}
}

/// Per monitor, counts the pointer's comings and goings, so a delayed hide can tell
/// whether the pointer came back in the meantime.
static TOKENS: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Default::default);

fn bump(monitor: &str) -> u64 {
    let mut tokens = TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
    let token = tokens.entry(monitor.to_string()).or_default();
    *token += 1;
    *token
}

/// The window's hover handler: shows the bar at once, hides it `HIDE_DELAY` after
/// the pointer leaves unless it comes back first.
fn track(monitor: String) -> impl Fn(bool) + 'static {
    move |inside| {
        let token = bump(&monitor);
        if inside {
            if !Peek::read().hovered.contains(&monitor) {
                Peek::write().hovered.insert(monitor.clone());
            }
            return;
        }

        let monitor = monitor.clone();
        thread::spawn(move || {
            thread::sleep(HIDE_DELAY);
            // held while hiding, so a pointer coming back in waits and then shows the bar again
            let tokens = TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
            if tokens.get(&monitor) == Some(&token) && Peek::read().hovered.contains(&monitor) {
                Peek::write().hovered.remove(&monitor);
            }
        });
    }
}

/// How far the bar has slid down on one monitor.
struct Reveal {
    wanted: bool,
    progress: Animation<f32>,
    /// Whether the slide down has started. The window grows from the strip when the
    /// bar is wanted, and only gets its new size from Hyprland a moment later;
    /// starting the clock before that would lose the first part of the slide.
    started: bool,
}

thread_local! {
    static REVEALS: RefCell<HashMap<String, Reveal>> = RefCell::new(HashMap::new());
}

/// The bar's progress from hidden (0) to shown (1), starting a slide on changes.
fn reveal(monitor: &str, wanted: bool, ready: bool) -> f32 {
    REVEALS.with_borrow_mut(|reveals| {
        let reveal = reveals.entry(monitor.to_string()).or_insert_with(|| Reveal {
            wanted: false,
            progress: Animation::new(0.0),
            started: true,
        });

        if reveal.wanted != wanted {
            reveal.wanted = wanted;
            if wanted {
                reveal.started = false;
            } else {
                let now = reveal.progress.value();
                reveal.progress = Animation::new(now).duration(HIDE_TIME).easing(Easing::InOut);
                reveal.progress.to(0.0);
                reveal.started = true;
            }
        }

        if reveal.wanted && !reveal.started && ready {
            // from wherever a slide away left it
            let now = reveal.progress.value();
            reveal.progress = Animation::new(now).duration(SHOW_TIME).easing(Easing::Out);
            reveal.progress.to(1.0);
            reveal.started = true;
        }

        reveal.progress.value()
    })
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let m = BarMetrics::current();
    let enabled = Part::<BarPart>::read().0.bar.peek_fullscreen;
    let fullscreen = enabled && Hypr::read().fullscreen.contains(&monitor.name);
    let open = Ui::read().open_on(&monitor.name).cloned();
    let hovered = Peek::read().hovered.contains(&monitor.name);

    // the launcher, power dialog and the like cover the whole screen anyway
    let covered = open.as_ref().is_some_and(Panel::is_fullscreen);
    // a card opened from the bar keeps it, so the pointer can move down onto the card
    let card_open = open.is_some() && !covered;

    if !fullscreen || covered {
        REVEALS.with_borrow_mut(|reveals| reveals.remove(&monitor.name));
        return window(STRIP).visible(false).child(ui::space(1.0, 1.0));
    }

    let wanted = hovered || card_open;
    let ready = window_size().1 >= m.window - 0.5;
    let progress = reveal(&monitor.name, wanted, ready);
    let tall = wanted || progress > 0.001;

    // the same rectangle takes the pointer as strip and as bar, so hover tracking
    // carries over while the window grows
    let mut root = Rectangle::new().width(Parent).height(Parent).on_hover(track(monitor.name.clone()));
    if tall {
        let t = Theme::read().c;
        // slides down from above: the window's top edge clips it on the way
        root = root.child(content(&t, &m, monitor).translate(0.0, -(1.0 - progress) * m.window));
    }

    window(if tall { m.window } else { STRIP }).child(root)
}

/// Above everything, over the bar's reserved strip, never taking the keyboard.
fn window(height: f32) -> LayerWindow {
    LayerWindow::new()
        .width(Full)
        .height(height)
        .anchor_vertical(Vertical::Top)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .keyboard(Keyboard::None)
        // shares the bar's Hyprland rules, like blur
        .namespace("hs-bar")
}
