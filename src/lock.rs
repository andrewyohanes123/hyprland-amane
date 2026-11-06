//! The lock screen, in the style of Windows 11: a big clock over the wallpaper with
//! what's playing, and a sign-in view (blurred wallpaper, avatar, name, password)
//! after any key, click or scroll.
//!
//! The same view runs in two places: as the real session lock (`App::lock`, which
//! checks the password with PAM's `login` policy and unlocks), and as a preview in
//! the overlay window, which checks the password with standalone PAM and never
//! locks or unlocks anything.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Battery, Center, Color, Column, Easing, Full, Gradient, Image, Key, Layer,
    LayerWindow, Link, Lock, Media, Monitor, Network, Padding, Pam, PamConfig, PamResult, Parent,
    Rectangle, Row, Scroll, Service, Shadow, Stack, TextInput, Weight, Widget, children, window_size,
};

use crate::services::clock::Clock;
use crate::services::hypr::Hypr;
use crate::services::media_art;
use crate::services::spotify::Spotify;
use crate::settings::Settings;
use crate::theme::{Colors, Theme, alpha, icons};
use crate::ui;

const INPUT: &str = "lock:password";
/// Back to the clock after this long without input.
const IDLE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Clock,
    SignIn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreviewCheck {
    Idle,
    Checking,
    Accepted,
    Rejected,
}

struct State {
    stage: Stage,
    active: Instant,
    /// The monitor that shows the sign-in controls.
    monitor: String,
    power_menu: bool,
    typed: String,
}

/// The preview's password check, a Service so the overlay redraws when PAM answers.
pub struct PreviewStatus(PreviewCheck);

impl Service for PreviewStatus {
    fn new() -> Self {
        Self(PreviewCheck::Idle)
    }

    fn interval() -> Duration {
        Duration::from_secs(3600)
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<T>(work: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let state = guard.get_or_insert_with(|| State {
        stage: Stage::Clock,
        active: Instant::now(),
        monitor: String::new(),
        power_menu: false,
        typed: String::new(),
    });
    work(state)
}

/// Starts over at the clock, on the monitor that has focus.
pub fn reset(stage_name: Option<&str>) {
    let monitor = Hypr::read().focused_monitor.clone();
    let stage = if stage_name == Some("signin") { Stage::SignIn } else { Stage::Clock };
    with_state(|state| {
        state.stage = stage;
        state.active = Instant::now();
        state.monitor = monitor;
        state.power_menu = false;
        state.typed.clear();
    });
    if PreviewStatus::read().0 != PreviewCheck::Idle {
        PreviewStatus::write().0 = PreviewCheck::Idle;
    }
    TextInput::set_text(INPUT, "");
}

/// Where the unlock watcher is: 0 idle, 1 lock asked for (amane may still report
/// the previous lock as unlocked), 2 locked, waiting for the unlock.
static LOCK_STAGE: AtomicU8 = AtomicU8::new(0);

/// Locks the session for real.
pub fn lock() {
    // nothing of the shell may hold the keyboard through the lock
    crate::overlay::close_now();
    reset(None);
    LOCK_STAGE.store(1, Ordering::Relaxed);
    Lock::start();
}

/// Hands keyboard focus back once the session unlocks.
pub struct UnlockWatch;

impl Service for UnlockWatch {
    fn new() -> Self {
        UnlockWatch
    }

    fn listen() {
        loop {
            thread::sleep(Duration::from_millis(200));
            let stage = LOCK_STAGE.load(Ordering::Relaxed);
            if stage == 0 {
                continue;
            }
            let unlocked = Lock::read().unlocked();
            match (stage, unlocked) {
                // the new lock has started, its unlocked flag is fresh
                (1, false) => LOCK_STAGE.store(2, Ordering::Relaxed),
                (2, true) => {
                    LOCK_STAGE.store(0, Ordering::Relaxed);
                    // let Hyprland finish taking the lock screen down first
                    thread::sleep(Duration::from_millis(150));
                    crate::services::hypr::refocus_after_unlock();
                }
                _ => {}
            }
        }
    }
}

fn sign_in(monitor: &str, seed: Option<char>) {
    with_state(|state| {
        state.stage = Stage::SignIn;
        state.active = Instant::now();
        state.monitor = monitor.to_string();
        state.power_menu = false;
    });
    if let Some(letter) = seed {
        let text = letter.to_string();
        TextInput::set_text(INPUT, &text);
        with_state(|state| state.typed = text);
    }
}

fn back_to_clock() {
    with_state(|state| {
        state.stage = Stage::Clock;
        state.power_menu = false;
        state.typed.clear();
    });
    TextInput::set_text(INPUT, "");
}

/// Keys for the lock view; in the preview, Escape is the overlay's and closes it.
pub fn key(key: Key, monitor: &str) {
    // after the idle timeout the screen already shows the clock again
    let stage = with_state(|state| {
        if state.stage == Stage::SignIn && state.active.elapsed() > IDLE {
            state.stage = Stage::Clock;
        }
        state.active = Instant::now();
        state.stage
    });
    match (stage, key) {
        (Stage::Clock, Key::Character(letter)) => sign_in(monitor, Some(letter)),
        (Stage::Clock, _) => sign_in(monitor, None),
        (Stage::SignIn, Key::Escape) => back_to_clock(),
        _ => {}
    }
}

fn submit(password: String, preview: bool) {
    TextInput::set_text(INPUT, "");
    with_state(|state| {
        state.typed.clear();
        state.active = Instant::now();
    });
    if password.is_empty() {
        return;
    }
    if !preview {
        Lock::unlock(&password);
        return;
    }
    PreviewStatus::write().0 = PreviewCheck::Checking;
    // the preview asks PAM the same question, and only reports the answer
    thread::spawn(move || {
        let accepted = check_password(&password);
        PreviewStatus::write().0 = if accepted { PreviewCheck::Accepted } else { PreviewCheck::Rejected };
    });
}

/// Runs the `login` policy's conversation once and answers every prompt with the password.
fn check_password(password: &str) -> bool {
    if Pam::start(PamConfig::new("login")).is_err() {
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let (prompt, result) = {
            let pam = Pam::read();
            (pam.prompt().map(|prompt| prompt.id()), pam.result().cloned())
        };
        if let Some(result) = result {
            return result == PamResult::Success;
        }
        if let Some(id) = prompt {
            let _ = Pam::respond(id, password);
        }
        thread::sleep(Duration::from_millis(50));
    }
    Pam::abort();
    false
}

thread_local! {
    // sign-in transition per monitor (0 clock, 1 sign-in), and the shake after a wrong password
    static MOTION: RefCell<std::collections::HashMap<String, Animation<f32>>> = RefCell::new(std::collections::HashMap::new());
    static SHAKE: RefCell<(bool, Animation<f32>)> = RefCell::new((false, Animation::new(0.0)));
}

fn transition(monitor: &str, signed_in: bool) -> f32 {
    let target = if signed_in { 1.0 } else { 0.0 };
    MOTION.with_borrow_mut(|motion| {
        let animation = motion
            .entry(monitor.to_string())
            .or_insert_with(|| Animation::new(target).duration(Duration::from_millis(360)).easing(Easing::InOut));
        animation.to(target);
        animation.value()
    })
}

/// A horizontal offset that wobbles for a moment after each failed attempt.
fn shake(failed: bool) -> f32 {
    SHAKE.with_borrow_mut(|(was_failed, animation)| {
        if failed && !*was_failed {
            *animation = Animation::new(1.0).duration(Duration::from_millis(450)).easing(Easing::Linear);
            animation.to(0.0);
        }
        *was_failed = failed;
        let left = animation.value();
        (left * std::f32::consts::PI * 6.0).sin() * 14.0 * left
    })
}

fn wallpaper() -> Option<String> {
    let settings = Settings::read();
    settings.lock.wallpaper.clone().or_else(|| settings.wallpaper.path.clone())
}

/// The real lock screen, on every monitor while the session is locked.
pub fn view(monitor: &Monitor) -> LayerWindow {
    let content = screen(monitor, false);
    let name = monitor.name.clone();
    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .on_key(move |pressed| key(pressed, &name))
        .child(content)
}

/// The preview, drawn inside the overlay window.
pub fn preview(monitor: &str) -> Stack {
    let monitor = Monitor { name: monitor.to_string(), width: 0, height: 0 };
    screen(&monitor, true)
}

fn screen(monitor: &Monitor, preview: bool) -> Stack {
    let t = Theme::read().c;
    let (stage, owner, power_menu, idle) =
        with_state(|state| (state.stage, state.monitor.clone(), state.power_menu, state.active.elapsed() > IDLE));
    let preview_check = if preview { PreviewStatus::read().0.clone() } else { PreviewCheck::Idle };
    // a minute's tick of the clock is enough to notice the idle timeout
    let stage = if stage == Stage::SignIn && idle { Stage::Clock } else { stage };
    let here = owner.is_empty() || owner == monitor.name;
    let signed_in = stage == Stage::SignIn && here;
    let progress = transition(&monitor.name, signed_in);

    let (mut width, mut height) = window_size();
    if width <= 0.0 || height <= 0.0 {
        (width, height) = (monitor.width.max(1280) as f32, monitor.height.max(720) as f32);
    }

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();

    // the wallpaper, sharp, then its blurred copy fading in for sign-in
    let wall = wallpaper();
    match &wall {
        Some(path) => {
            layers.push(Box::new(Rectangle::new().width(Parent).height(Parent).fill(Image::cover(path.as_str()))));
            if progress > 0.0 {
                layers.push(Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(Parent)
                        .fill(Image::cover(path.as_str()).thumbnail(64, 36).blurred(4))
                        .opacity(progress),
                ));
            }
        }
        None => layers.push(Box::new(Rectangle::new().width(Parent).height(Parent).fill(Gradient::linear(160.0, [(0.0, t.primary_container), (1.0, t.tertiary_container)])))),
    }
    layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(Gradient::linear(180.0, [(0.0, Color::rgba(0, 0, 0, 90)), (0.45, Color::rgba(0, 0, 0, 0)), (1.0, Color::rgba(0, 0, 0, 70))]))
            .opacity(1.0 - progress * 0.4),
    ));
    if progress > 0.0 {
        layers.push(Box::new(Rectangle::new().width(Parent).height(Parent).fill(Color::rgba(0, 0, 0, 70)).opacity(progress)));
    }

    // anywhere on the clock opens sign-in
    let clicked = monitor.name.clone();
    let scrolled = monitor.name.clone();
    layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .on_click(move |_| {
                if with_state(|state| state.stage) == Stage::Clock || !with_state(|state| state.monitor == clicked) {
                    sign_in(&clicked, None);
                }
                with_state(|state| state.power_menu = false);
            })
            .on_scroll(move |scroll: Scroll| {
                if scroll.y < 0.0 {
                    sign_in(&scrolled, None);
                }
            }),
    ));

    // the clock rises and fades as sign-in comes in
    if progress < 1.0 {
        let clock_24h = Settings::read().lock.clock_24h;
        let now = Clock::read().now;
        let time = if clock_24h { now.format("%H:%M").to_string() } else { now.format("%-I:%M").to_string() };
        let date = now.format("%A, %B %-d").to_string();
        let time_text = ui::text(time, 132.0, Color::WHITE).weight(Weight::SemiBold);
        let date_text = ui::text(date, 24.0, Color::WHITE).weight(Weight::Medium);
        let block = Column::new(vec![
            Box::new(Rectangle::new().width(width).height(ui::height_of(&time_text)).align_child(Center, Center).child(time_text)) as Box<dyn Widget>,
            Box::new(Rectangle::new().width(width).height(34.0).align_child(Center, Center).child(date_text)),
        ])
        .gap(0.0);
        layers.push(Box::new(
            Rectangle::new()
                .width(width)
                .height(ui::height_of(&block))
                .opacity(1.0 - progress)
                .child(block)
                .translate(0.0, height * 0.11 - progress * 80.0),
        ));
    }

    // what's playing stays at the bottom in both stages, under the password too;
    // the settings guard ends before now_playing reads other services
    let show_media = Settings::read().lock.show_media;
    if show_media && let Some(card) = now_playing(&t, width) {
        layers.push(Box::new(card.translate((width - 440.0) / 2.0, height - 96.0 - 72.0)));
    }

    if progress > 0.0 {
        let failed = !preview && Lock::read().failed();
        let checking = if preview { preview_check == PreviewCheck::Checking } else { Lock::read().checking() };
        let offset = shake(failed || preview_check == PreviewCheck::Rejected);
        let panel = sign_in_panel(&t, preview, checking, failed, &preview_check);
        let panel_width = 360.0;
        let panel_height = ui::height_of(&panel);
        layers.push(Box::new(
            Rectangle::new()
                .width(panel_width)
                .height(panel_height)
                .opacity(progress)
                .child(panel)
                .translate((width - panel_width) / 2.0 + offset, (height - panel_height) / 2.0 - 40.0 + (1.0 - progress) * 30.0),
        ));
    }

    // network and battery, and power options once signing in
    let corner = corner(&t, signed_in, monitor.name.clone());
    let corner_width = ui::width_of(&corner);
    layers.push(Box::new(
        Rectangle::new()
            .width(corner_width)
            .height(40.0)
            .align_child(amane::Start, Center)
            .child(corner)
            .translate(width - corner_width - 32.0, height - 40.0 - 32.0),
    ));
    if power_menu && signed_in {
        let menu = power_menu_card(&t);
        let (menu_width, menu_height) = (ui::width_of(&menu), ui::height_of(&menu));
        layers.push(Box::new(menu.translate(width - menu_width - 32.0, height - 40.0 - 32.0 - menu_height - 10.0)));
    }

    Stack::new(layers).width(Parent).height(Parent)
}

fn sign_in_panel(t: &Colors, preview: bool, checking: bool, failed: bool, preview_check: &PreviewCheck) -> Column {
    let profile = Settings::read().profile.clone();
    let name = crate::profile::display_name(&profile);
    let avatar: Box<dyn Widget> = Box::new(crate::profile::raised_avatar(t, &profile, 184.0));

    let field = Rectangle::new()
        .width(300.0)
        .height(44.0)
        .radius(Full)
        .fill(Color::rgba(255, 255, 255, 38))
        .border(1.0, Color::rgba(255, 255, 255, 90))
        .padding(Padding { top: 0.0, right: 4.0, bottom: 0.0, left: 18.0 })
        .align_child(amane::Start, Center)
        .child(
            Row::new(children![
                TextInput::new(INPUT)
                    .placeholder("Password")
                    .password()
                    .focused()
                    .size(16.0)
                    .color(Color::WHITE)
                    .width(Parent)
                    .on_change(|text| {
                        with_state(|state| {
                            state.typed = text;
                            state.active = Instant::now();
                        })
                    })
                    .on_submit(move |password| submit(password, preview)),
                ui::icon_button("lock:submit", icons::ARROW_UPWARD, 36.0, Color::rgba(255, 255, 255, 50), Color::WHITE, move |_| {
                    let password = with_state(|state| state.typed.clone());
                    submit(password, preview);
                }),
            ])
            .gap(6.0)
            .align(Center)
            .width(Parent),
        );

    let status = match (checking, failed, preview_check) {
        (true, _, _) => String::from("Checking…"),
        (_, true, _) => String::from("The password is incorrect. Try again."),
        (_, _, PreviewCheck::Rejected) => String::from("The password is incorrect. Try again."),
        (_, _, PreviewCheck::Accepted) => String::from("Password accepted (preview)"),
        _ if preview => String::from("Preview: nothing gets locked or unlocked"),
        _ => String::new(),
    };
    let status_color = if failed || *preview_check == PreviewCheck::Rejected { Color::rgba(255, 205, 205, 255) } else { Color::rgba(255, 255, 255, 210) };

    Column::new(vec![
        Box::new(Rectangle::new().width(360.0).height(184.0).align_child(Center, Center).child(Row::new(vec![avatar]))),
        Box::new(Rectangle::new().width(360.0).height(40.0).align_child(Center, Center).child(ui::text(name, 30.0, Color::WHITE).weight(Weight::Medium))),
        Box::new(Rectangle::new().width(360.0).height(44.0).align_child(Center, Center).child(field)),
        Box::new(Rectangle::new().width(360.0).height(36.0).align_child(Center, Center).child(ui::centered_text(status, 13.0, status_color, 360.0))),
    ])
    .gap(16.0)
}

/// What's playing: Spotify if it's open, otherwise whichever player is active.
fn now_playing(t: &Colors, _width: f32) -> Option<Rectangle> {
    let spotify = Spotify::read().clone();
    let (title, artist, art, playing, spotify_open) = if spotify.running {
        (spotify.title.clone(), spotify.artist.clone(), spotify.art.clone(), spotify.playing, true)
    } else {
        let media = Media::read();
        let player = media.active()?;
        if player.title().is_empty() {
            return None;
        }
        (player.title().to_string(), player.artist().to_string(), media_art::ready(player.art_url()), player.playing(), false)
    };

    let cover: Box<dyn Widget> = match art {
        Some(path) => Box::new(Rectangle::new().width(56.0).height(56.0).radius(14.0).fill(Image::cover(path).thumbnail(112, 112))),
        None => Box::new(
            Rectangle::new().width(56.0).height(56.0).radius(14.0).fill(t.secondary_container).align_child(Center, Center).child(ui::icon(icons::MUSIC_NOTE, 28.0, t.on_secondary_container)),
        ),
    };

    let control = |key: &str, codepoint: char, size: f32, action: fn(bool)| {
        ui::icon_button(key, codepoint, size, Color::TRANSPARENT, Color::WHITE, move |_| action(spotify_open))
    };
    let play_pause: fn(bool) = |spotify| if spotify { Spotify::play_pause() } else { Media::play_pause() };
    let previous: fn(bool) = |spotify| if spotify { Spotify::previous() } else { Media::previous() };
    let next: fn(bool) = |spotify| if spotify { Spotify::next() } else { Media::next() };

    let texts = Column::new(children![
        ui::strong(title, 15.0, Color::WHITE).elide(),
        ui::text(artist, 13.0, Color::rgba(255, 255, 255, 200)).elide(),
    ])
    .gap(2.0)
    .width(Parent);

    let row = Row::new(vec![
        cover,
        Box::new(texts),
        Box::new(control("lock:media:prev", icons::SKIP_PREVIOUS, 40.0, previous)),
        Box::new(control("lock:media:play", if playing { icons::PAUSE } else { icons::PLAY_ARROW }, 44.0, play_pause)),
        Box::new(control("lock:media:next", icons::SKIP_NEXT, 40.0, next)),
    ])
    .gap(10.0)
    .align(Center)
    .width(Parent);

    Some(
        Rectangle::new()
            .width(440.0)
            .height(84.0)
            .radius(24.0)
            .fill(alpha(Color::BLACK, 0.35))
            .border(1.0, Color::rgba(255, 255, 255, 40))
            .padding(Padding { top: 14.0, right: 10.0, bottom: 14.0, left: 14.0 })
            .on_click(|_| {})
            .child(row),
    )
}

/// The bottom-right corner: network and battery, plus a power button once signing in.
fn corner(t: &Colors, signed_in: bool, _monitor: String) -> Row {
    let network = Network::read();
    let network_icon = match network.link() {
        Link::Wifi => icons::WIFI,
        Link::Wired => icons::LAN,
        Link::Other => icons::PUBLIC,
        Link::Offline => icons::WIFI_OFF,
    };
    drop(network);

    let mut items: Vec<Box<dyn Widget>> = vec![Box::new(ui::icon(network_icon, 22.0, Color::WHITE))];
    let battery = Battery::read();
    if battery.present() {
        let icon = if battery.charging() { icons::BATTERY_CHARGING_FULL } else { icons::BATTERY_FULL };
        items.push(Box::new(Row::new(children![ui::icon(icon, 22.0, Color::WHITE), ui::strong(format!("{}%", battery.percent()), 13.0, Color::WHITE)]).gap(2.0).align(Center)));
    }
    drop(battery);

    if signed_in {
        items.push(Box::new(ui::icon_button("lock:power", icons::POWER_SETTINGS_NEW, 40.0, Color::rgba(255, 255, 255, 40), Color::WHITE, |_| {
            with_state(|state| state.power_menu = !state.power_menu)
        })));
    }
    let _ = t;
    Row::new(items).gap(18.0).align(Center)
}

fn power_menu_card(t: &Colors) -> Rectangle {
    let item = |key: &str, codepoint: char, label: &str, command: &'static str| {
        let rect = Rectangle::new()
            .width(188.0)
            .height(42.0)
            .radius(12.0)
            .padding(Padding { top: 0.0, right: 12.0, bottom: 0.0, left: 12.0 })
            .align_child(amane::Start, Center)
            .on_click(move |_| amane::spawn(command))
            .child(Row::new(children![ui::icon(codepoint, 20.0, t.on_surface), ui::text(label, 14.0, t.on_surface)]).gap(12.0).align(Center));
        Box::new(ui::interactive(rect, key, Color::TRANSPARENT, t.on_surface)) as Box<dyn Widget>
    };
    let column = Column::new(vec![
        item("lock:sleep", icons::BEDTIME, "Sleep", "systemctl suspend"),
        item("lock:restart", icons::RESTART_ALT, "Restart", "systemctl reboot"),
        item("lock:shutdown", icons::POWER_SETTINGS_NEW, "Shut down", "systemctl poweroff"),
    ])
    .gap(2.0);
    Rectangle::new()
        .width(200.0)
        .height(ui::height_of(&column) + 12.0)
        .radius(16.0)
        .fill(t.surface_container_high)
        .shadow(Shadow::drop(Color::BLACK).blur(20.0).offset(0.0, 6.0).opacity(0.4))
        .padding(6.0)
        .on_click(|_| {})
        .child(column)
}
