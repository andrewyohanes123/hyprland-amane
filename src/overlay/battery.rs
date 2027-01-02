//! The battery card: charge, time left, and the power mode.

use amane::{Battery, Center, Column, Rectangle, Row, Service, Widget, children};

use crate::services::power::{Power, describe};
use crate::theme::{Colors, icons};
use crate::ui;

const WIDTH: f32 = 360.0;
const INNER: f32 = WIDTH - ui::CARD_PADDING * 2.0;

const PROFILES: [(&str, char, &str); 3] = [
    ("power-saver", icons::ENERGY_SAVINGS_LEAF, "Saver"),
    ("balanced", icons::BALANCE, "Balanced"),
    ("performance", icons::SPEED, "Performance"),
];

pub fn card(t: &Colors) -> Rectangle {
    let battery = Battery::read();
    let (present, percent, charging, full) = (battery.present(), battery.percent(), battery.charging(), battery.full());
    drop(battery);
    let power = Power::read().clone();

    let mut body: Vec<Box<dyn Widget>> = Vec::new();

    if present {
        let state = if full && !charging {
            String::from("Plugged in, fully charged")
        } else if charging {
            match power.time_to_full {
                Some(time) => format!("Charging · full in {}", describe(time)),
                None => String::from("Charging"),
            }
        } else {
            match power.time_to_empty {
                Some(time) => format!("On battery · {} left", describe(time)),
                None => String::from("On battery"),
            }
        };

        let bar_color = if percent <= 15 && !charging { t.error } else { t.primary };
        let icon = if charging { icons::BATTERY_CHARGING_FULL } else { icons::BATTERY_FULL };

        body.push(Box::new(
            Row::new(children![
                Rectangle::new()
                    .width(56.0)
                    .height(56.0)
                    .radius(18.0)
                    .fill(t.primary_container)
                    .align_child(Center, Center)
                    .child(ui::icon(icon, 32.0, t.on_primary_container)),
                Column::new(children![
                    ui::strong(format!("{percent}%"), 30.0, t.on_surface),
                    ui::text(state, 13.0, t.on_surface_variant),
                ])
                .gap(2.0),
            ])
            .gap(16.0)
            .align(Center),
        ));
        body.push(Box::new(ui::progress(INNER, 10.0, f32::from(percent) / 100.0, bar_color, t.surface_container_highest)));
        if power.energy_rate > 0.1 {
            body.push(Box::new(ui::text(format!("{:.1} W", power.energy_rate), 12.0, t.on_surface_variant)));
        }
    } else {
        body.push(Box::new(ui::strong("No battery", 18.0, t.on_surface)));
    }

    body.push(Box::new(ui::section("Power mode", t)));
    body.push(mode_switcher(t, "battery:profile", INNER));

    ui::card(t, WIDTH, Column::new(body).gap(12.0).width(INNER))
}

/// The modes this computer offers: profile name, icon and label.
pub fn modes(power: &Power) -> Vec<(&'static str, char, &'static str)> {
    PROFILES
        .iter()
        .copied()
        .filter(|(name, _, _)| power.profiles.is_empty() || power.profiles.iter().any(|profile| profile == name))
        .collect()
}

/// The power mode as a segmented button, or a hint when there is no daemon to ask.
/// The power card shows it too, for computers without a battery.
pub fn mode_switcher(t: &Colors, key: &str, width: f32) -> Box<dyn Widget> {
    let power = Power::read().clone();
    if !power.profiles_available {
        return Box::new(
            ui::text(
                "power-profiles-daemon isn't running. Install and enable it to switch power modes.",
                13.0,
                t.on_surface_variant,
            )
            .wrap()
            .max_lines(3),
        );
    }

    let options = modes(&power);
    let selected = options.iter().position(|(name, _, _)| *name == power.profile).unwrap_or(0);
    let labels: Vec<(Option<char>, &str)> = options.iter().map(|(_, icon, label)| (Some(*icon), *label)).collect();
    let names: Vec<String> = options.iter().map(|(name, _, _)| name.to_string()).collect();
    Box::new(ui::segmented(key, &labels, selected, width, t, move |index| {
        if let Some(name) = names.get(index) {
            Power::set_profile(name);
        }
    }))
}
