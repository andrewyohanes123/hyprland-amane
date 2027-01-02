//! One full-screen overlay window per monitor draws every popup, panel and
//! overlay (bar cards, notification center, launcher, clipboard, emoji, power).
//!
//! It's only visible while `Ui::open` names its monitor. Bar cards sit under the bar
//! (`Zone::Respect` keeps the window out of the bar's reserved strip), full-screen
//! overlays cover everything. A click on the backdrop or Escape closes whatever is open.

pub mod battery;
mod bluetooth;
mod calendar;
mod clipboard;
mod emoji;
mod launcher;
mod media;
mod network;
pub mod power;
pub mod power_menu;
mod sound;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use amane::{
    Animation, Easing, Full, Key, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Widget,
    Zone, children, window_size,
};

use crate::bar::Anchor;
use crate::services::notif::NotificationState;
use crate::services::ui_state::{Open, Panel, Ui};
use crate::theme::{Colors, Theme, alpha};
use crate::ui;

/// Gap between the bar and a card hanging from it.
const DROP: f32 = 6.0;

static ANCHORS: Mutex<Option<HashMap<String, Anchor>>> = Mutex::new(None);

pub fn set_anchor(monitor: &str, anchor: Anchor) {
    if let Ok(mut anchors) = ANCHORS.lock() {
        anchors.get_or_insert_with(HashMap::new).insert(monitor.to_string(), anchor);
    }
}

fn anchor(monitor: &str) -> Anchor {
    ANCHORS
        .lock()
        .ok()
        .and_then(|anchors| anchors.as_ref()?.get(monitor).copied())
        .unwrap_or(Anchor::Center)
}

/// Called from input handlers after anything opens or closes, to reset per-open
/// state like search text and to mark notifications read.
pub fn changed(before: Option<&Open>, after: Option<&Open>) {
    let was = |panel: &Panel| before.is_some_and(|open| &open.panel == panel);
    let is = |panel: &Panel| after.is_some_and(|open| &open.panel == panel);

    if is(&Panel::Power) && !was(&Panel::Power) {
        power::reset();
    }
    // also when it moves to another monitor, which must not keep a first click
    if is(&Panel::PowerMenu) || was(&Panel::PowerMenu) {
        power_menu::reset();
    }
    if let Some(open) = after.filter(|open| open.panel == Panel::PowerMenu) {
        // the button is the bar's last island, so a keybind can open the card under it too
        set_anchor(&open.monitor, Anchor::Right(crate::bar::BarMetrics::current().start()));
    }
    if is(&Panel::Launcher) != was(&Panel::Launcher) {
        launcher::reset();
    }
    if is(&Panel::Clipboard) != was(&Panel::Clipboard) {
        clipboard::reset();
    }
    if is(&Panel::Emoji) != was(&Panel::Emoji) {
        emoji::reset();
    }
    if was(&Panel::Notifications) || is(&Panel::Notifications) {
        NotificationState::mark_read();
    }
}

/// How far a popup slides down as it opens (the notification sidebar slides in from
/// the right instead). The fade starts at `FADE_FROM`, so the slide is what the eye follows.
const SLIDE: f32 = 42.0;
const FADE_FROM: f32 = 0.35;
const OPEN_TIME: Duration = Duration::from_millis(280);
const CLOSE_TIME: Duration = Duration::from_millis(170);

/// What a monitor's overlay shows, and how far into opening (1) or closing (0) it is.
struct Motion {
    shown: Option<Panel>,
    /// A panel that was closed and is still sliding away.
    leaving: Option<Panel>,
    progress: Animation<f32>,
    /// Whether the opening has started. A window that was hidden only gets its size
    /// from Hyprland a moment after it is asked to show; starting the clock before
    /// that would lose the first part of the slide.
    started: bool,
}

thread_local! {
    static MOTIONS: RefCell<HashMap<String, Motion>> = RefCell::new(HashMap::new());
}

/// Until when popups close at once instead of sliding away, see `close_now`.
static INSTANT_CLOSE: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Closes whatever is open without the slide-out, for locking the screen: a popup
/// still sliding away keeps the keyboard, which must not outlive the lock.
pub fn close_now() {
    if let Ok(mut until) = INSTANT_CLOSE.lock() {
        *until = Some(std::time::Instant::now() + Duration::from_millis(500));
    }
    Ui::close();
}

fn closing_instantly() -> bool {
    INSTANT_CLOSE
        .lock()
        .ok()
        .and_then(|until| *until)
        .is_some_and(|until| std::time::Instant::now() < until)
}

/// The panel to draw and its progress, starting an open or close animation on changes.
fn motion(key: &str, open: Option<&Panel>) -> (Option<Panel>, f32) {
    // 0 until the compositor has sized the window
    let ready = window_size().0 > 1.0;

    MOTIONS.with_borrow_mut(|motions| {
        let motion = motions.entry(key.to_string()).or_insert_with(|| Motion {
            shown: None,
            leaving: None,
            progress: Animation::new(0.0),
            started: false,
        });

        if motion.shown.as_ref() != open {
            match open {
                Some(panel) => {
                    motion.shown = Some(panel.clone());
                    motion.leaving = None;
                    motion.progress = Animation::new(0.0).duration(OPEN_TIME).easing(Easing::Out);
                    motion.started = false;
                }
                None if closing_instantly() => {
                    motion.shown = None;
                    motion.leaving = None;
                    motion.progress = Animation::new(0.0);
                    motion.started = true;
                }
                None => {
                    let now = motion.progress.value();
                    motion.leaving = motion.shown.take();
                    motion.progress = Animation::new(now).duration(CLOSE_TIME).easing(Easing::InOut);
                    motion.progress.to(0.0);
                    motion.started = true;
                }
            }
        }

        if motion.shown.is_some() && !motion.started && ready {
            motion.progress = Animation::new(0.0).duration(OPEN_TIME).easing(Easing::Out);
            motion.progress.to(1.0);
            motion.started = true;
        }

        let progress = motion.progress.value();
        if motion.leaving.is_some() && progress <= 0.001 {
            motion.leaving = None;
        }
        (motion.shown.clone().or_else(|| motion.leaving.clone()), progress)
    })
}

/// How dark the screen gets behind the launcher, clipboard, emoji picker and power dialog.
const SCRIM: f32 = 0.18;

/// Room around a card's window for its shadow.
const SHADOW_SIDE: f32 = 28.0;
const SHADOW_BELOW: f32 = 36.0;
/// Between the notification sidebar and the screen's right edge.
const SIDEBAR_GAP: f32 = 8.0;

/// The full-screen overlay: launcher, clipboard, emoji, power and the lock preview.
/// While a card is open it is the card's backdrop instead: transparent, still, one
/// layer below the card, and a click on it closes the card.
pub fn view(monitor: &Monitor) -> LayerWindow {
    let open = Ui::read().open_on(&monitor.name).cloned();
    let t = Theme::read().c;

    let full = open.clone().filter(Panel::is_fullscreen);
    let card_open = open.as_ref().is_some_and(|panel| !panel.is_fullscreen());

    let (drawn, progress) = motion(&format!("full:{}", monitor.name), full.as_ref());
    let closing = drawn.is_some() && full.is_none();
    let backdrop_only = drawn.is_none() && card_open;
    let visible = drawn.is_some() || backdrop_only;

    let (mut width, mut height) = window_size();
    if width <= 0.0 || height <= 0.0 {
        width = monitor.width as f32;
        height = monitor.height as f32;
    }

    // the scrim fades through its color: an opacity group the size of the screen
    // would cost a full-screen blend every animation frame; it stays under Hyprland's
    // ignore_alpha for the overlay (0.2), or the whole screen would blur as it fades in
    let backdrop_fill = if drawn.is_some() { alpha(t.scrim, SCRIM * progress) } else { amane::Color::TRANSPARENT };
    let mut backdrop = Rectangle::new().width(Parent).height(Parent).fill(backdrop_fill);
    if open.is_some() {
        backdrop = backdrop.on_click(|_| Ui::close());
    }

    let mut layers = children![backdrop];
    if let Some(content) = drawn.as_ref().and_then(|panel| place(panel, &t, &monitor.name, width, height, progress)) {
        layers.push(content);
    }

    let name = monitor.name.clone();

    let window = LayerWindow::new()
        .width(Full)
        .height(Full)
        // a card's backdrop sits a layer below the card's own window
        .layer(if backdrop_only { Layer::Top } else { Layer::Overlay })
        .space(if backdrop_only { Zone::Respect } else { Zone::Ignore })
        /*
         * keeps the keyboard until it hides, even while sliding away: Hyprland gives
         * focus back to the window under the pointer when a layer that has the
         * keyboard unmaps, but not when it let go of the keyboard earlier
         */
        .keyboard(if drawn.is_some() { Keyboard::Exclusive } else { Keyboard::None })
        .namespace("hs-overlay")
        .visible(visible)
        .on_key(move |key| on_key(key, &name))
        .child(Stack::new(layers).width(Parent).height(Parent));

    // while sliding away, the pointer already reaches the windows underneath
    if closing { window.click_through() } else { window }
}

/// A card hanging from the bar (calendar, media, sound, network, bluetooth, battery,
/// power, tray menus, notification center) in a window only as big as the card: animating
/// it redraws far fewer pixels than a full-screen window would. Cards slide down from
/// under the bar; the notification center slides in from the right edge.
pub fn card_view(monitor: &Monitor) -> LayerWindow {
    let open = Ui::read().open_on(&monitor.name).cloned().filter(|panel| !panel.is_fullscreen());
    let t = Theme::read().c;

    let (drawn, progress) = motion(&format!("card:{}", monitor.name), open.as_ref());
    let closing = drawn.is_some() && open.is_none();

    let screen_width = monitor.width as f32;
    let free_height = monitor.height as f32 - crate::bar::BarMetrics::current().window;
    let card = drawn.as_ref().and_then(|panel| card_for(panel, &t, free_height - DROP - 8.0));

    let name = monitor.name.clone();
    let window = match (&drawn, card) {
        (Some(Panel::Notifications), Some(card)) => {
            let (card_width, card_height) = ui::measure(&card);
            let (card_width, card_height) = (card_width.unwrap_or(420.0), card_height.unwrap_or(400.0));

            /*
             * slides in from past the screen's right edge, which is the window's, and
             * back out the same way; no fade, as it comes from off-screen anyway and an
             * opacity group this tall would cost every frame
             */
            let shift = (1.0 - progress) * (card_width + SIDEBAR_GAP);
            let content = card.translate(SHADOW_SIDE + shift, 0.0);

            LayerWindow::new()
                .width(card_width + SHADOW_SIDE + SIDEBAR_GAP)
                .height(card_height + SHADOW_BELOW)
                .align_vertical(amane::Vertical::Top)
                .align_horizontal(amane::Horizontal::Right)
                .margin(amane::Margin { top: DROP as i32, right: 0, bottom: 0, left: 0 })
                .layer(Layer::Overlay)
                .space(Zone::Respect)
                .keyboard(Keyboard::Exclusive)
                .namespace("hs-overlay")
                .visible(true)
                .on_key(move |key| on_key(key, &name))
                .child(Stack::new(vec![Box::new(content)]).width(Parent).height(Parent))
        }
        (Some(_), Some(card)) => {
            let (card_width, card_height) = ui::measure(&card);
            let (card_width, card_height) = (card_width.unwrap_or(360.0), card_height.unwrap_or(400.0));

            let x = match anchor(&monitor.name) {
                Anchor::Left(left) => left,
                Anchor::Right(right) => screen_width - right - card_width,
                Anchor::Center => (screen_width - card_width) / 2.0,
            };
            let x = x.clamp(8.0, (screen_width - card_width - 8.0).max(8.0));

            // slides down from under the bar: the window's top edge clips it on the way
            let opacity = FADE_FROM + (1.0 - FADE_FROM) * progress;
            let lift = -(1.0 - progress) * SLIDE;
            let content = card.opacity(opacity).translate(SHADOW_SIDE, lift);

            LayerWindow::new()
                .width(card_width + SHADOW_SIDE * 2.0)
                .height(card_height + SHADOW_BELOW)
                .align_vertical(amane::Vertical::Top)
                .align_horizontal(amane::Horizontal::Left)
                .margin(amane::Margin { top: DROP as i32, right: 0, bottom: 0, left: (x - SHADOW_SIDE).max(0.0) as i32 })
                .layer(Layer::Overlay)
                .space(Zone::Respect)
                .keyboard(Keyboard::Exclusive)
                .namespace("hs-overlay")
                .visible(true)
                .on_key(move |key| on_key(key, &name))
                .child(Stack::new(vec![Box::new(content)]).width(Parent).height(Parent))
        }
        _ => LayerWindow::new().width(1.0).height(1.0).namespace("hs-overlay").visible(false).child(ui::space(1.0, 1.0)),
    };

    if closing { window.click_through() } else { window }
}

/// The card for a panel that hangs from the bar.
fn card_for(panel: &Panel, t: &Colors, sidebar_height: f32) -> Option<Rectangle> {
    Some(match panel {
        Panel::Calendar => calendar::card(t),
        Panel::Media => media::card(t)?,
        Panel::Bluetooth => bluetooth::card(t),
        Panel::Sound => sound::card(t),
        Panel::Network => network::card(t),
        Panel::Battery => battery::card(t),
        Panel::PowerMenu => power_menu::card(t),
        Panel::TrayMenu(_) => crate::tray::menu::card(t),
        Panel::Notifications => crate::notifications::center(t, sidebar_height),
        _ => return None,
    })
}

/// Builds a full-screen panel, `progress` of the way through opening. They only
/// slide: an opacity group over the whole screen would cost every frame.
fn place(panel: &Panel, t: &Colors, monitor: &str, width: f32, height: f32, progress: f32) -> Option<Box<dyn Widget>> {
    let opacity = FADE_FROM + (1.0 - FADE_FROM) * progress;
    let lift = -(1.0 - progress) * SLIDE;

    let slide_all = |layers: Vec<Box<dyn Widget>>, lift: f32| -> Option<Box<dyn Widget>> {
        Some(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .translate(0.0, lift)
                .child(Stack::new(layers).width(Parent).height(Parent)),
        ))
    };

    match panel {
        Panel::Power => slide_all(vec![Box::new(power::view(t, width, height).opacity(opacity))], lift / 2.0),
        Panel::Launcher => slide_all(launcher::view(t, width, height), lift),
        Panel::Clipboard => slide_all(clipboard::view(t, width, height), lift),
        Panel::Emoji => slide_all(emoji::view(t, width, height), lift),
        Panel::LockPreview => Some(Box::new(crate::lock::preview(monitor))),
        _ => None,
    }
}

fn on_key(key: Key, monitor: &str) {
    let panel = Ui::read().open_on(monitor).cloned();
    let Some(panel) = panel else {
        return;
    };

    if key == Key::Escape {
        Ui::close();
        return;
    }

    match panel {
        Panel::Power => power::key(key),
        Panel::Launcher => launcher::key(key),
        Panel::Clipboard => clipboard::key(key),
        Panel::Emoji => emoji::key(key),
        Panel::LockPreview => crate::lock::key(key, monitor),
        _ => {}
    }
}
