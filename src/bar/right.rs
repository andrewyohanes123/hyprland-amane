//! Right side of the bar: tray, CPU temperature, status indicators, notifications,
//! the profile and power.

use amane::{
    Audio, Battery, Bluetooth, Button, Center, Color, Full, Monitor, Network, Notifications,
    Rectangle, Row, Scroll, Service, Stack, Widget, children,
};

use super::{Anchor, BarMetrics, island_with, toggle};
use crate::services::notif::NotificationState;
use crate::services::thermal::{self, CpuTemp};
use crate::services::ui_state::{Panel, Ui};
use crate::settings::{BarItem, BarPart, BarSettings, Part, Settings};
use crate::theme::{Colors, icons};
use crate::ui;

/// Right-side islands, laid out right to left so each popup knows its distance
/// from the monitor's right edge.
pub fn islands(t: &Colors, m: &BarMetrics, bar: &BarSettings, monitor: &Monitor) -> Vec<Box<dyn Widget>> {
    let mut reversed: Vec<Box<dyn Widget>> = Vec::new();
    let mut right = m.start();
    let mut add = |island: Rectangle, right: &mut f32| {
        *right += ui::width_of(&island) + m.gap;
        reversed.push(Box::new(island));
    };

    if bar.shows(BarItem::Power) {
        add(power(t, m, monitor, right), &mut right);
    }
    if bar.shows(BarItem::Profile) {
        add(profile(t, m, monitor), &mut right);
    }
    if bar.shows(BarItem::Notifications) {
        add(notifications(t, m, monitor, right), &mut right);
    }
    if let Some(status) = status(t, m, bar, monitor, right) {
        add(status, &mut right);
    }
    if bar.shows(BarItem::Temperature)
        && let Some(temperature) = temperature(t, m)
    {
        add(temperature, &mut right);
    }
    if bar.shows(BarItem::Tray)
        && let Some(tray) = crate::tray::bar_island(t, m, monitor, right)
    {
        add(tray, &mut right);
    }

    reversed.reverse();
    reversed
}

/// The power button: opens the card with the performance mode, reboot and shut down.
fn power(t: &Colors, m: &BarMetrics, monitor: &Monitor, right: f32) -> Rectangle {
    let open = Ui::read().is_open(&Panel::PowerMenu, &monitor.name);
    let (fill, content) = if open { (t.secondary_container, t.on_secondary_container) } else { (super::island_fill(t), t.on_surface) };

    let key = format!("bar:power-menu:{}", monitor.name);
    let monitor = monitor.name.clone();
    let rect = Rectangle::new()
        .width(m.island)
        .height(m.island)
        .radius(Full)
        .align_child(Center, Center)
        .on_click(move |_| toggle(Panel::PowerMenu, &monitor, Anchor::Right(right)))
        .child(ui::icon(icons::POWER_SETTINGS_NEW, 20.0, content));
    ui::interactive(rect, &key, fill, t.on_surface)
}

/// Who is signed in: picture, name and login name. Opens the session dialog (lock,
/// log out, suspend, hibernate, reboot, shut down).
fn profile(t: &Colors, m: &BarMetrics, monitor: &Monitor) -> Rectangle {
    let profile = Part::<BarPart>::read().0.profile.clone();
    let open = Ui::read().is_open(&Panel::Power, &monitor.name);

    let picture = m.island - 8.0;
    let name = crate::profile::display_name(&profile);
    let login = format!("@{}", crate::profile::username());
    let (heading, detail) = if open { (t.on_secondary_container, t.on_secondary_container) } else { (t.on_surface, t.on_surface_variant) };

    let content = Row::new(vec![
        Box::new(crate::profile::avatar(t, &profile, picture)) as Box<dyn Widget>,
        Box::new(super::left::two_lines(&name, &login, heading, detail)),
        Box::new(ui::space((m.pad - 4.0).max(4.0), 1.0)),
    ])
    .gap(m.inner_gap + 2.0)
    .align(Center);

    let monitor = monitor.name.clone();
    let key = format!("bar:power:{monitor}");
    // the picture sits close to the island's rounded end
    let rect = island_with(t, m, content, (m.island - picture) / 2.0).on_click(move |_| Ui::toggle(Panel::Power, &monitor));
    let fill = if open { t.secondary_container } else { super::island_fill(t) };
    ui::interactive(rect, &key, fill, t.on_surface)
}

/// The CPU's temperature, red once it runs hot; nothing without a sensor. It reads
/// whole degrees only, so the bar redraws when the number changes, not every poll.
fn temperature(t: &Colors, m: &BarMetrics) -> Option<Rectangle> {
    let celsius = CpuTemp::read().celsius?;
    let color = if f32::from(celsius) >= thermal::HOT { t.error } else { t.on_surface };
    let content = Row::new(children![
        ui::icon(icons::THERMOSTAT, 18.0, color),
        ui::strong(format!("{celsius}°"), 12.0, color),
    ])
    .gap(2.0)
    .align(Center);
    Some(super::island(t, m, content))
}

fn notifications(t: &Colors, m: &BarMetrics, monitor: &Monitor, right: f32) -> Rectangle {
    let count = Notifications::read().list().len();
    let unread = NotificationState::read().unread;
    let dnd = Part::<BarPart>::read().0.do_not_disturb;
    let open = Ui::read().is_open(&Panel::Notifications, &monitor.name);

    let codepoint = if dnd {
        icons::NOTIFICATIONS_OFF
    } else if unread > 0 {
        icons::NOTIFICATIONS_ACTIVE
    } else {
        icons::NOTIFICATIONS
    };

    let mut layers = children![
        Rectangle::new()
            .width(m.island)
            .height(m.island)
            .align_child(Center, Center)
            .child(ui::icon(codepoint, 20.0, if open { t.on_secondary_container } else { t.on_surface })),
    ];

    if count > 0 && !dnd {
        let label = if count > 9 { String::from("9+") } else { count.to_string() };
        let badge = ui::fit(ui::strong(label, 10.0, t.on_error), 4.0, 1.0);
        let width = ui::width_of(&badge).max(16.0);
        layers.push(Box::new(
            Rectangle::new()
                .width(width)
                .height(16.0)
                .radius(Full)
                .fill(t.error)
                .align_child(Center, Center)
                .child(ui::strong(if count > 9 { String::from("9+") } else { count.to_string() }, 10.0, t.on_error))
                .translate(m.island - width + 2.0, 0.0),
        ));
    }

    let fill = if open { t.secondary_container } else { super::island_fill(t) };
    let key = format!("bar:notif:{}", monitor.name);
    let monitor = monitor.name.clone();
    let rect = Rectangle::new()
        .width(m.island)
        .height(m.island)
        .radius(Full)
        .on_click(move |button| match button {
            Button::Middle => Settings::change(|settings| settings.do_not_disturb = !settings.do_not_disturb),
            _ => toggle(Panel::Notifications, &monitor, Anchor::Right(right)),
        })
        .child(Stack::new(layers).width(m.island).height(m.island));
    ui::interactive(rect, &key, fill, t.on_surface)
}

/// Bluetooth, sound, network and battery, each its own button inside one island;
/// nothing when all of them are switched off.
fn status(t: &Colors, m: &BarMetrics, bar: &BarSettings, monitor: &Monitor, right: f32) -> Option<Rectangle> {
    let name = monitor.name.clone();
    let ui_state = Ui::read();
    let open = |panel: &Panel| ui_state.is_open(panel, &name);

    // laid out left to right, but anchors are measured from the right edge
    struct Item {
        panel: Panel,
        content: Box<dyn Widget>,
        width: f32,
        scroll: Option<fn(Scroll)>,
        middle: Option<fn()>,
    }

    let mut items: Vec<Item> = Vec::new();

    let bluetooth = Bluetooth::read();
    if bar.shows(BarItem::Bluetooth) && bluetooth.available() {
        let connected = bluetooth.devices().iter().find(|device| device.connected());
        let codepoint = if !bluetooth.powered() {
            icons::BLUETOOTH_DISABLED
        } else if connected.is_some() {
            icons::BLUETOOTH_CONNECTED
        } else {
            icons::BLUETOOTH
        };
        let color = if open(&Panel::Bluetooth) { t.on_secondary_container } else { t.on_surface };
        let mut parts = children![ui::icon(codepoint, 19.0, color)];
        if let Some(battery) = connected.and_then(|device| device.battery()) {
            parts.push(Box::new(ui::text(format!("{battery}%"), 12.0, color)));
        }
        let content = Row::new(parts).gap(2.0).align(Center);
        let width = ui::width_of(&content);
        items.push(Item { panel: Panel::Bluetooth, content: Box::new(content), width, scroll: None, middle: None });
    }
    drop(bluetooth);

    if bar.shows(BarItem::Sound) {
        let audio = Audio::read();
        let codepoint = icons::volume(audio.muted(), audio.volume());
        drop(audio);
        let color = if open(&Panel::Sound) { t.on_secondary_container } else { t.on_surface };
        items.push(Item {
            panel: Panel::Sound,
            content: Box::new(ui::icon(codepoint, 19.0, color)),
            width: 19.0,
            scroll: Some(|scroll| {
                let current = i32::from(Audio::read().volume());
                let step = if scroll.y < 0.0 { 5 } else { -5 };
                Audio::set_volume((current + step).clamp(0, 100) as u8);
            }),
            middle: Some(Audio::toggle_mute),
        });
    }

    if bar.shows(BarItem::Network) {
        let network = Network::read();
        let codepoint = icons::network(network.link(), network.strength(), network.wifi_enabled());
        drop(network);
        let color = if open(&Panel::Network) { t.on_secondary_container } else { t.on_surface };
        items.push(Item {
            panel: Panel::Network,
            content: Box::new(ui::icon(codepoint, 19.0, color)),
            width: 19.0,
            scroll: None,
            middle: None,
        });
    }

    let battery = Battery::read();
    if bar.shows(BarItem::Battery) && battery.present() {
        let percent = battery.percent();
        let charging = battery.charging() || battery.full();
        let color = if open(&Panel::Battery) {
            t.on_secondary_container
        } else if percent <= 15 && !charging {
            t.error
        } else {
            t.on_surface
        };
        let codepoint = if charging { icons::BATTERY_CHARGING_FULL } else { battery_icon(percent) };
        let content = Row::new(children![
            ui::icon(codepoint, 19.0, color),
            ui::strong(format!("{percent}%"), 12.0, color),
        ])
        .gap(1.0)
        .align(Center);
        let width = ui::width_of(&content);
        items.push(Item { panel: Panel::Battery, content: Box::new(content), width, scroll: None, middle: None });
    }
    drop(battery);

    if items.is_empty() {
        return None;
    }

    // every item's button is 30 tall with 6 on each side of its content
    let pad = m.inner_gap.max(6.0);
    let total: f32 = items.iter().map(|item| item.width + pad * 2.0).sum::<f32>();

    let mut offset_from_right = right + 3.0;
    let mut built: Vec<(f32, Box<dyn Widget>)> = Vec::new();
    for item in items.into_iter().rev() {
        let width = item.width + pad * 2.0;
        let anchor = Anchor::Right(offset_from_right);
        offset_from_right += width;

        let panel = item.panel.clone();
        let selected = ui_state.is_open(&panel, &name);
        let key = format!("bar:status:{name}:{panel:?}");
        let monitor = name.clone();
        let scroll = item.scroll;
        let middle = item.middle;

        let mut rect = Rectangle::new()
            .width(width)
            .height(m.island - 6.0)
            .radius(Full)
            .align_child(Center, Center)
            .on_click(move |button| match (button, middle) {
                (Button::Middle, Some(middle)) => middle(),
                _ => toggle(panel.clone(), &monitor, anchor),
            })
            .child(Row::new(vec![item.content]));
        if let Some(scroll) = scroll {
            rect = rect.on_scroll(scroll);
        }
        let fill = if selected { t.secondary_container } else { Color::TRANSPARENT };
        built.push((width, Box::new(ui::interactive(rect, &key, fill, t.on_surface))));
    }
    built.reverse();

    let _ = total;
    let row = Row::new(built.into_iter().map(|(_, widget)| widget).collect()).align(Center);
    Some(island_with(t, m, row, 3.0))
}

fn battery_icon(percent: u8) -> char {
    match percent {
        0..=7 => icons::BATTERY_0_BAR,
        8..=21 => icons::BATTERY_1_BAR,
        22..=35 => icons::BATTERY_2_BAR,
        36..=50 => icons::BATTERY_3_BAR,
        51..=64 => icons::BATTERY_4_BAR,
        65..=78 => icons::BATTERY_5_BAR,
        79..=92 => icons::BATTERY_6_BAR,
        _ => icons::BATTERY_FULL,
    }
}
