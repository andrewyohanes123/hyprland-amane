//! The network card: every adapter with an on/off switch and its addresses,
//! airplane mode, and Wi-Fi networks with a password field for new ones.

use std::sync::Mutex;

use amane::{
    Center, Color, Column, Full, Network, Parent, Rectangle, Row, ScrollArea, Service,
    TextInput, Widget, children,
};

use crate::services::netinfo::{Adapter, NetInfo};
use crate::theme::{Colors, icons};
use crate::ui::{self, ListRow};

const WIDTH: f32 = 420.0;
const INNER: f32 = WIDTH - ui::CARD_PADDING * 2.0;
const MAX_BODY: f32 = 640.0;

/// The secured network a password is being typed for. Only touched by this
/// window's own handlers, so a static redraws exactly the window that changed it.
static PASSWORD_FOR: Mutex<Option<String>> = Mutex::new(None);
static PASSWORD_TEXT: Mutex<String> = Mutex::new(String::new());

fn join(ssid: &str, password: &str) {
    set_password_for(None);
    Network::connect(ssid, Some(password));
    TextInput::set_text("net:password", "");
    if let Ok(mut text) = PASSWORD_TEXT.lock() {
        text.clear();
    }
}

fn password_for() -> Option<String> {
    PASSWORD_FOR.lock().ok().and_then(|ssid| ssid.clone())
}

fn set_password_for(ssid: Option<String>) {
    if let Ok(mut current) = PASSWORD_FOR.lock() {
        *current = ssid;
    }
}

pub fn card(t: &Colors) -> Rectangle {
    let info = NetInfo::read().clone();
    let network = Network::read();

    let mut body: Vec<Box<dyn Widget>> = Vec::new();

    let airplane = info.radios_off;
    let (plane_fill, plane_content) = if airplane { (t.primary, t.on_primary) } else { (t.surface_container_highest, t.on_surface_variant) };
    body.push(Box::new(
        Row::new(children![
            ui::icon(icons::LAN, 24.0, t.primary),
            ui::strong("Network", 18.0, t.on_surface),
            ui::grow(),
            ui::icon_button("net:airplane", icons::AIRPLANEMODE_ACTIVE, 40.0, plane_fill, plane_content, move |_| {
                NetInfo::set_airplane(!airplane)
            }),
        ])
        .gap(10.0)
        .align(Center)
        .width(INNER),
    ));

    body.push(Box::new(ui::section("Adapters", t)));
    if info.adapters.is_empty() {
        body.push(Box::new(ui::text(info.problem.unwrap_or("Reading adapters…"), 13.0, t.on_surface_variant).wrap().max_lines(3)));
    }
    for adapter in &info.adapters {
        body.push(Box::new(adapter_row(t, adapter, info.expanded.as_deref() == Some(adapter.device.as_str()))));
        if info.expanded.as_deref() == Some(adapter.device.as_str()) {
            body.push(Box::new(details(t, adapter)));
        }
    }

    let has_wifi = info.adapters.iter().any(|adapter| adapter.kind == "wifi");
    if has_wifi {
        let enabled = network.wifi_enabled();
        body.push(Box::new(
            Row::new(children![
                ui::section("Wi-Fi", t),
                ui::grow(),
                ui::switch("net:wifi", enabled, t, Network::set_wifi),
            ])
            .align(Center)
            .width(INNER),
        ));

        if enabled {
            let mut points: Vec<_> = network.access_points().to_vec();
            points.sort_by(|a, b| b.active().cmp(&a.active()).then(b.strength().cmp(&a.strength())));
            points.dedup_by(|a, b| a.ssid() == b.ssid());

            if points.is_empty() {
                body.push(Box::new(ui::text("No networks found yet.", 13.0, t.on_surface_variant)));
            }
            let typing = password_for();
            for point in points.iter().filter(|point| !point.ssid().is_empty()).take(14) {
                let ssid = point.ssid().to_string();
                let strength = match point.strength() {
                    0..=25 => icons::NETWORK_WIFI_1_BAR,
                    26..=50 => icons::NETWORK_WIFI_2_BAR,
                    51..=75 => icons::NETWORK_WIFI_3_BAR,
                    _ => icons::SIGNAL_WIFI_4_BAR,
                };
                let subtitle = if point.active() {
                    if network.connecting() { "Connecting…" } else { "Connected" }
                } else if point.saved() {
                    "Saved"
                } else if point.secured() {
                    "Secured"
                } else {
                    "Open"
                };
                let trailing: Option<Box<dyn Widget>> = if point.active() {
                    Some(Box::new(ui::pill_button(&format!("net:leave:{ssid}"), None, "Disconnect", 32.0, Color::TRANSPARENT, t.primary, |_| {
                        Network::disconnect()
                    })))
                } else if point.secured() && !point.saved() {
                    Some(Box::new(ui::icon(icons::LOCK, 18.0, t.on_surface_variant)))
                } else {
                    None
                };

                let saved = point.saved();
                let secured = point.secured();
                let join = ssid.clone();
                body.push(Box::new(
                    ListRow {
                        key: format!("net:ap:{ssid}"),
                        width: INNER,
                        leading: Some(strength),
                        title: &ssid,
                        subtitle: Some(subtitle.to_string()),
                        selected: point.active(),
                    }
                    .build(t, trailing, move |_| {
                        if secured && !saved {
                            set_password_for(Some(join.clone()));
                        } else {
                            set_password_for(None);
                            Network::connect(&join, None);
                        }
                    }),
                ));

                if typing.as_deref() == Some(ssid.as_str()) {
                    body.push(Box::new(password_field(t, &ssid)));
                }
            }
        }
    }

    drop(network);

    body.push(Box::new(
        Row::new(children![
            ui::pill_button("net:scan", Some(icons::REFRESH), "Scan", 40.0, t.secondary_container, t.on_secondary_container, |_| {
                Network::scan()
            }),
            ui::grow(),
            ui::pill_button("net:settings", Some(icons::SETTINGS), "Settings", 40.0, Color::TRANSPARENT, t.primary, |_| {
                crate::services::apps_index::launch("nm-connection-editor", false);
                crate::services::ui_state::Ui::close();
            }),
        ])
        .align(Center)
        .width(INNER),
    ));

    let column = Column::new(body).gap(8.0).width(INNER);
    let height = ui::height_of(&column);
    if height > MAX_BODY {
        ui::card_sized(t, WIDTH, MAX_BODY + ui::CARD_PADDING * 2.0, ScrollArea::new("net:scroll", column).width(INNER).height(MAX_BODY))
    } else {
        ui::card(t, WIDTH, column)
    }
}

fn adapter_row(t: &Colors, adapter: &Adapter, expanded: bool) -> Rectangle {
    let leading = match adapter.kind.as_str() {
        "wifi" => icons::WIFI,
        "ethernet" => icons::SETTINGS_ETHERNET,
        "tun" | "wireguard" | "vpn" => icons::VPN_KEY,
        "gsm" | "cdma" => icons::CELL_TOWER,
        "bridge" => icons::ROUTER,
        _ => icons::LAN,
    };

    let address = adapter.ipv4.first().cloned().unwrap_or_default();
    let mut subtitle = adapter.state.clone();
    if !adapter.connection.is_empty() && adapter.connection != adapter.device {
        subtitle = format!("{} · {}", adapter.connection, subtitle);
    }
    if !address.is_empty() {
        subtitle = format!("{address} · {subtitle}");
    }

    let device = adapter.device.clone();
    let mut trailing: Vec<Box<dyn Widget>> = vec![Box::new(ui::icon(
        if expanded { icons::EXPAND_LESS } else { icons::EXPAND_MORE },
        20.0,
        t.on_surface_variant,
    ))];
    if adapter.switchable() {
        let toggled = device.clone();
        trailing.push(Box::new(ui::switch(&format!("net:dev:{device}"), adapter.connected(), t, move |on| {
            NetInfo::set_adapter(&toggled, on)
        })));
    }

    ListRow {
        key: format!("net:adapter:{device}"),
        width: INNER,
        leading: Some(leading),
        title: &adapter.device,
        subtitle: Some(subtitle),
        selected: adapter.connected(),
    }
    .build(t, Some(Box::new(Row::new(trailing).gap(8.0).align(Center))), move |_| NetInfo::toggle_expanded(&device))
}

fn details(t: &Colors, adapter: &Adapter) -> Rectangle {
    let mut lines: Vec<(&str, String)> = Vec::new();
    for address in &adapter.ipv4 {
        lines.push(("IPv4", address.clone()));
    }
    if !adapter.gateway.is_empty() {
        lines.push(("Gateway", adapter.gateway.clone()));
    }
    for address in &adapter.ipv6 {
        lines.push(("IPv6", address.clone()));
    }
    if !adapter.dns.is_empty() {
        lines.push(("DNS", adapter.dns.join(", ")));
    }
    if !adapter.mac.is_empty() {
        lines.push(("MAC", adapter.mac.clone()));
    }
    if lines.is_empty() {
        lines.push(("", String::from("No addresses")));
    }

    let inner = INNER - 24.0;
    let rows: Vec<Box<dyn Widget>> = lines
        .into_iter()
        .map(|(label, value)| {
            let copy = value.split('/').next().unwrap_or(&value).to_string();
            let key = format!("net:copy:{}:{label}:{value}", adapter.device);
            let rect = Rectangle::new()
                .width(inner)
                .height(28.0)
                .radius(8.0)
                .on_click(move |_| amane::spawn(&format!("wl-copy -- {}", crate::services::apps_index::shell_quote(&copy))))
                .child(
                    Row::new(children![
                        Rectangle::new().width(72.0).height(20.0).align_child(amane::Start, Center).child(ui::text(label, 12.0, t.on_surface_variant)),
                        ui::strong(value, 13.0, t.on_surface).elide(),
                    ])
                    .align(Center)
                    .width(Parent),
                );
            Box::new(ui::interactive(rect, &key, Color::TRANSPARENT, t.on_surface)) as Box<dyn Widget>
        })
        .collect();

    let column = Column::new(rows).gap(2.0).width(inner);
    let height = ui::height_of(&column) + 20.0;
    Rectangle::new()
        .width(INNER)
        .height(height)
        .radius(16.0)
        .fill(crate::theme::fade(t.surface_container_highest, 0.6))
        .padding(10.0)
        .child(column)
}

fn password_field(t: &Colors, ssid: &str) -> Row {
    let target = ssid.to_string();
    let submit = ssid.to_string();
    Row::new(children![
        Rectangle::new()
            .width(INNER - 56.0)
            .height(44.0)
            .radius(Full)
            .fill(t.surface_container_highest)
            .padding(amane::Padding { top: 12.0, right: 16.0, bottom: 12.0, left: 16.0 })
            .child(
                TextInput::new("net:password")
                    .placeholder(format!("Password for {ssid}"))
                    .password()
                    .focused()
                    .size(15.0)
                    .color(t.on_surface)
                    .width(Parent)
                    .on_change(|text| {
                        if let Ok(mut current) = PASSWORD_TEXT.lock() {
                            *current = text;
                        }
                    })
                    .on_submit(move |password| join(&submit, &password)),
            ),
        ui::icon_button("net:join", icons::ARROW_UPWARD, 44.0, t.primary, t.on_primary, move |_| {
            let password = PASSWORD_TEXT.lock().map(|text| text.clone()).unwrap_or_default();
            join(&target, &password);
        }),
    ])
    .gap(8.0)
    .align(Center)
}
