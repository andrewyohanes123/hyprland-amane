//! Notification toasts (top right of the focused monitor) and the notification
//! center sidebar with quick toggles, volume and brightness, and the color-scheme switcher.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use amane::{
    Audio, Bluetooth, Brightness, Button, Center, Color, Column, Full, Horizontal, Image, InputArea, Layer, LayerWindow, Margin,
    Monitor, Network, Notification, Notifications, Parent, Rectangle, Row, ScrollArea, Service,
    Shadow, Text, Urgency, Vertical, Widget, Zone, children,
};

use crate::services::apps_index::AppIndex;
use crate::services::hypr::Hypr;
use crate::services::notif::{NotificationState, ago, plain};
use crate::services::ui_state::{Panel, Ui};
use crate::settings::Settings;
use crate::theme::{Colors, Theme, alpha, icons};
use crate::ui;

const TOAST_WIDTH: f32 = 400.0;
const TOAST_PADDING: f32 = 12.0;
const TOAST_GAP: f32 = 8.0;

/// Whether the pointer is over the toasts, so their disappearing can hand focus back.
static POINTER_ON_TOASTS: AtomicBool = AtomicBool::new(false);
const MAX_TOASTS: usize = 4;
pub const CENTER_WIDTH: f32 = 420.0;

/// The toast column, shown on the focused monitor while there are fresh notifications.
pub fn toasts(monitor: &Monitor) -> LayerWindow {
    let t = Theme::read().c;

    let ids = NotificationState::read().toasts.clone();
    let focused = Hypr::read().focused_monitor == monitor.name;
    let center_open = Ui::read().open.as_ref().is_some_and(|open| open.panel == Panel::Notifications);

    let notifications = Notifications::read();
    let shown: Vec<&Notification> = ids
        .iter()
        .rev()
        .take(MAX_TOASTS)
        .filter_map(|id| notifications.list().iter().find(|notification| notification.id() == *id))
        .collect();

    let now = SystemTime::now();
    let ids: Vec<u32> = shown.iter().map(|notification| notification.id()).collect();

    // only the toasts themselves take the pointer, not the space around and between them
    let mut areas: Vec<InputArea> = Vec::new();
    let mut top = TOAST_PADDING;
    let cards: Vec<Box<dyn Widget>> = shown
        .iter()
        .map(|notification| {
            // each new toast slides in from past the screen's right edge, which is the window's
            let progress = arrival(notification.id());
            let card = card(&t, notification, TOAST_WIDTH, true, now);
            let card_height = ui::height_of(&card);
            areas.push(InputArea { x: TOAST_PADDING as i32, y: top as i32, width: TOAST_WIDTH as i32, height: card_height.ceil() as i32 });
            top += card_height + TOAST_GAP;
            Box::new(card.translate((1.0 - progress) * (TOAST_WIDTH + TOAST_PADDING), 0.0)) as Box<dyn Widget>
        })
        .collect();
    ARRIVALS.with_borrow_mut(|arrivals| arrivals.retain(|id, _| ids.contains(id)));

    let column = Column::new(cards).gap(TOAST_GAP);
    let height = ui::height_of(&column).max(1.0);
    let visible = focused && !center_open && !shown.is_empty();
    drop(notifications);

    // toasts that vanish from under a still pointer leave Hyprland's focus behind;
    // ask it to focus whatever window is under the pointer now
    let was_visible = TOASTS_SHOWN.with_borrow_mut(|shown| shown.insert(monitor.name.clone(), visible).unwrap_or(false));
    if was_visible && !visible && POINTER_ON_TOASTS.swap(false, Ordering::Relaxed) {
        crate::services::hypr::refocus_under_cursor();
    }

    LayerWindow::new()
        .width(TOAST_WIDTH + 24.0)
        .height(height + 24.0)
        .align_vertical(Vertical::Top)
        .align_horizontal(Horizontal::Right)
        .margin(Margin { top: 0, right: 0, bottom: 0, left: 0 })
        .layer(Layer::Overlay)
        .space(Zone::Respect)
        .namespace("hs-toasts")
        .visible(visible)
        .input_region(areas)
        .child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .padding(TOAST_PADDING)
                .on_hover(|inside| POINTER_ON_TOASTS.store(inside, Ordering::Relaxed))
                .child(column),
        )
}

thread_local! {
    static TOASTS_SHOWN: std::cell::RefCell<std::collections::HashMap<String, bool>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static ARRIVALS: std::cell::RefCell<std::collections::HashMap<u32, amane::Animation<f32>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// How far a toast is into sliding in, from 0 to 1.
fn arrival(id: u32) -> f32 {
    ARRIVALS.with_borrow_mut(|arrivals| {
        arrivals
            .entry(id)
            .or_insert_with(|| {
                let mut animation = amane::Animation::new(0.0)
                    .duration(std::time::Duration::from_millis(300))
                    .easing(amane::Easing::Out);
                animation.to(1.0);
                animation
            })
            .value()
    })
}

/// The icon to show for a notification: its image, its icon, or its app's icon.
fn icon_for(notification: &Notification) -> Option<PathBuf> {
    let file = |text: &str| {
        let path = PathBuf::from(text.strip_prefix("file://").unwrap_or(text));
        (path.is_absolute() && path.is_file()).then_some(path)
    };

    if let Some(path) = file(notification.image()) {
        return Some(path);
    }
    if let Some(path) = file(notification.icon()) {
        return Some(path);
    }

    let index = AppIndex::read();
    let by_icon = (!notification.icon().is_empty())
        .then(|| index.entries.iter().find(|entry| entry.icon.as_deref() == Some(notification.icon())))
        .flatten();
    by_icon
        .or_else(|| index.for_class(notification.app_name()))
        .and_then(|entry| entry.icon_path.clone())
}

/// One notification. Toasts get a shadow and retire instead of dismissing on close.
fn card(t: &Colors, notification: &Notification, width: f32, toast: bool, now: SystemTime) -> Rectangle {
    let id = notification.id();
    let critical = notification.urgency() == Urgency::Critical;
    let (fill, title_color, body_color) = if critical {
        (t.error_container, t.on_error_container, t.on_error_container)
    } else if toast && t.look.glass() {
        // the toast's own glass is its surface
        (amane::Color::TRANSPARENT, t.on_surface, t.on_surface_variant)
    } else if toast {
        (t.surface_container_high, t.on_surface, t.on_surface_variant)
    } else {
        (t.surface_container_highest, t.on_surface, t.on_surface_variant)
    };

    let inner = width - 28.0;
    let text_width = inner - 44.0;

    let leading: Box<dyn Widget> = match icon_for(notification) {
        Some(path) => Box::new(
            Rectangle::new()
                .width(36.0)
                .height(36.0)
                .radius(Full)
                .fill(Image::cover(path).thumbnail(72, 72)),
        ),
        None => Box::new(
            Rectangle::new()
                .width(36.0)
                .height(36.0)
                .radius(Full)
                .fill(t.secondary_container)
                .align_child(Center, Center)
                .child(ui::icon(icons::NOTIFICATIONS, 20.0, t.on_secondary_container)),
        ),
    };

    let app = if notification.app_name().is_empty() { "Notification" } else { notification.app_name() };
    let header = Row::new(children![
        ui::text(format!("{app} · {}", ago(notification.received(), now)), 12.0, body_color).elide(),
        ui::icon_button(&format!("notif:close:{id}:{toast}"), icons::CLOSE, 28.0, Color::TRANSPARENT, body_color, move |_| {
            if toast {
                NotificationState::retire(id);
            } else {
                Notifications::dismiss(id);
            }
        }),
    ])
    .align(Center)
    .width(text_width);

    let mut texts: Vec<Box<dyn Widget>> = vec![
        Box::new(header),
        Box::new(Rectangle::new().width(text_width).height(20.0).child(ui::strong(notification.summary(), 14.0, title_color).elide())),
    ];

    let body = plain(notification.body());
    if !body.trim().is_empty() {
        let lines = if toast { 3 } else { 4 };
        let probe: Text = ui::text(body.clone(), 13.0, body_color).wrap().max_lines(lines);
        let height = probe.height_in(text_width).max(18.0);
        texts.push(Box::new(Rectangle::new().width(text_width).height(height).child(probe)));
    }

    let actions: Vec<Box<dyn Widget>> = notification
        .actions()
        .iter()
        .filter(|action| action.key() != "default")
        .take(3)
        .map(|action| {
            let key = action.key().to_string();
            Box::new(ui::pill_button(
                &format!("notif:action:{id}:{key}:{toast}"),
                None,
                action.label(),
                32.0,
                t.secondary_container,
                t.on_secondary_container,
                move |_| Notifications::invoke(id, &key),
            )) as Box<dyn Widget>
        })
        .collect();
    if !actions.is_empty() {
        texts.push(Box::new(Row::new(actions).gap(6.0)));
    }

    let column = Column::new(texts).gap(4.0).width(text_width);
    let content = Row::new(vec![leading, Box::new(column)]).gap(8.0);
    let height = ui::height_of(&content) + 24.0;

    let rect = Rectangle::new()
        .width(width)
        .height(height)
        .radius(20.0)
        .fill(fill)
        .padding(amane::Padding { top: 12.0, right: 8.0, bottom: 12.0, left: 14.0 })
        .cursor(amane::Pointer)
        .on_click(move |button| {
            if button == Button::Left {
                Notifications::click(id);
            }
        })
        .child(content);

    if !toast {
        return rect;
    }
    if t.look.glass() {
        // the toasts' window leaves 12 px around them for a shadow
        return rect.glass(ui::glass::material(t, ui::glass::Kind::Panel).shadow_shape(8.0, 3.0));
    }
    rect.shadow(Shadow::drop(t.shadow).blur(16.0).offset(0.0, 4.0).opacity(0.35))
        .border(1.0, alpha(t.outline_variant, 0.6))
}

/// The notification center: quick toggles, volume and brightness, the color scheme, and every notification.
pub fn center(t: &Colors, height: f32) -> Rectangle {
    let inner = CENTER_WIDTH - ui::CARD_PADDING * 2.0;

    let mut body: Vec<Box<dyn Widget>> = Vec::new();
    body.push(Box::new(quick_toggles(t, inner)));
    body.push(Box::new(levels(t, inner)));
    body.push(Box::new(crate::ui::schemes::picker(t, inner)));

    let notifications = Notifications::read();
    let running = notifications.running();
    let count = notifications.list().len();

    body.push(Box::new(
        Row::new(children![
            ui::strong("Notifications", 16.0, t.on_surface),
            ui::text(if count > 0 { format!("  {count}") } else { String::new() }, 14.0, t.on_surface_variant),
            ui::grow(),
            ui::icon_button("notif:settings", icons::SETTINGS, 34.0, Color::TRANSPARENT, t.on_surface_variant, |_| {
                Ui::close();
                crate::settings_window::open();
            }),
            ui::pill_button("notif:clear", Some(icons::CLEAR_ALL), "Clear all", 34.0, Color::TRANSPARENT, t.primary, |_| {
                Notifications::clear()
            }),
        ])
        .align(Center)
        .width(inner),
    ));

    let now = SystemTime::now();
    let mut list: Vec<Box<dyn Widget>> = Vec::new();

    if !running {
        list.push(Box::new(
            ui::text(
                "Another notification daemon (like swaync, dunst or mako) is running, so notifications go there.",
                13.0,
                t.on_surface_variant,
            )
            .wrap()
            .max_lines(3),
        ));
    } else if count == 0 {
        list.push(Box::new(
            Column::new(children![
                ui::space(1.0, 40.0),
                Rectangle::new().width(inner).height(56.0).align_child(Center, Center).child(ui::icon(icons::NOTIFICATIONS, 48.0, t.outline_variant)),
                Rectangle::new().width(inner).height(24.0).align_child(Center, Center).child(ui::text("You're all caught up", 14.0, t.on_surface_variant)),
            ])
            .gap(8.0),
        ));
    } else {
        // newest app first, each app's notifications newest first
        let mut groups: BTreeMap<String, Vec<&Notification>> = BTreeMap::new();
        for notification in notifications.list() {
            groups.entry(notification.app_name().to_string()).or_default().push(notification);
        }
        let mut groups: Vec<(String, Vec<&Notification>)> = groups.into_iter().collect();
        groups.sort_by_key(|(_, items)| std::cmp::Reverse(items.iter().map(|item| item.received()).max()));

        for (app, items) in groups {
            let ids: Vec<u32> = items.iter().map(|item| item.id()).collect();
            let label = if app.is_empty() { String::from("Other") } else { app.clone() };
            list.push(Box::new(
                Row::new(children![
                    ui::strong(label, 13.0, t.primary),
                    ui::grow(),
                    ui::icon_button(&format!("notif:group:{app}"), icons::CLOSE, 26.0, Color::TRANSPARENT, t.on_surface_variant, move |_| {
                        for id in &ids {
                            Notifications::dismiss(*id);
                        }
                    }),
                ])
                .align(Center)
                .width(inner),
            ));
            for notification in items.iter().rev() {
                list.push(Box::new(card(t, notification, inner, false, now)));
            }
        }
    }
    drop(notifications);

    body.push(Box::new(ScrollArea::new("notif:list", Column::new(list).gap(8.0).width(inner)).width(inner).height(Parent)));

    let rect = Rectangle::new().width(CENTER_WIDTH).height(height).radius(ui::CARD_RADIUS);
    ui::glass::surface(rect, t, ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container_low)
            .border(1.0, alpha(t.outline_variant, 0.5))
            .shadow(Shadow::drop(t.shadow).blur(24.0).offset(0.0, 6.0).opacity(0.35))
    })
        .padding(ui::CARD_PADDING)
        .on_click(|_| {})
        .child(Column::new(body).gap(16.0).width(inner).height(Parent))
}

/// The output's volume and, on a screen with a backlight, its brightness.
fn levels(t: &Colors, inner: f32) -> Column {
    let audio = Audio::read();
    let (volume, muted) = (audio.volume(), audio.muted());
    drop(audio);

    let mut rows: Vec<Box<dyn Widget>> = vec![Box::new(ui::volume_row(
        t,
        inner,
        "notif:volume",
        icons::volume(muted, volume),
        muted,
        volume,
        Audio::toggle_mute,
        |value| Audio::set_volume((value * 100.0).round() as u8),
    ))];

    let brightness = Brightness::read();
    let backlight = brightness.present().then(|| brightness.percent());
    drop(brightness);

    if let Some(percent) = backlight {
        let icon = Rectangle::new()
            .width(ui::LEVEL_ICON)
            .height(ui::LEVEL_ICON)
            .radius(Full)
            .fill(t.secondary_container)
            .align_child(Center, Center)
            .child(ui::icon(icons::BRIGHTNESS, 22.0, t.on_secondary_container));
        // amane keeps it at 1 % or more, so the screen never goes black
        rows.push(Box::new(ui::level_row(t, inner, icon, percent, |value| Brightness::set((value * 100.0).round() as u8))));
    }

    Column::new(rows).gap(8.0)
}

fn quick_toggles(t: &Colors, inner: f32) -> Column {
    let wifi = Network::read().wifi_enabled();
    let bluetooth = Bluetooth::read().powered();
    let settings = Settings::read();
    let (dnd, dark) = (settings.do_not_disturb, settings.dark);
    drop(settings);

    let tile = |key: &str, icon: char, label: &str, state: &str, on: bool, action: Box<dyn Fn()>| {
        let (fill, content, sub) = if on {
            (t.primary, t.on_primary, t.on_primary)
        } else {
            (t.surface_container_high, t.on_surface, t.on_surface_variant)
        };
        let width = (inner - 8.0) / 2.0;
        let rect = Rectangle::new()
            .width(width)
            .height(60.0)
            .radius(if on { 18.0 } else { 30.0 })
            .padding(amane::Padding { top: 0.0, right: 12.0, bottom: 0.0, left: 14.0 })
            .align_child(amane::Start, Center)
            .on_click(move |_| action())
            .child(
                Row::new(children![
                    ui::icon(icon, 22.0, content),
                    Column::new(children![ui::strong(label, 14.0, content), ui::text(state, 12.0, sub)]).gap(1.0),
                ])
                .gap(12.0)
                .align(Center),
            );
        ui::interactive(rect, key, fill, content)
    };

    Column::new(children![
        Row::new(children![
            tile("qt:wifi", if wifi { icons::WIFI } else { icons::WIFI_OFF }, "Wi-Fi", if wifi { "On" } else { "Off" }, wifi, Box::new(move || {
                Network::set_wifi(!wifi)
            })),
            tile(
                "qt:bt",
                if bluetooth { icons::BLUETOOTH } else { icons::BLUETOOTH_DISABLED },
                "Bluetooth",
                if bluetooth { "On" } else { "Off" },
                bluetooth,
                Box::new(move || Bluetooth::set_powered(!bluetooth)),
            ),
        ])
        .gap(8.0),
        Row::new(children![
            tile(
                "qt:dnd",
                if dnd { icons::DO_NOT_DISTURB_ON } else { icons::NOTIFICATIONS },
                "Do not disturb",
                if dnd { "On" } else { "Off" },
                dnd,
                Box::new(|| Settings::change(|settings| settings.do_not_disturb = !settings.do_not_disturb)),
            ),
            tile(
                "qt:dark",
                if dark { icons::DARK_MODE } else { icons::LIGHT_MODE },
                "Dark mode",
                if dark { "On" } else { "Off" },
                dark,
                Box::new(|| Settings::change(|settings| settings.dark = !settings.dark)),
            ),
        ])
        .gap(8.0),
    ])
    .gap(8.0)
}
