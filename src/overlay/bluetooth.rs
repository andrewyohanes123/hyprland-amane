//! The Bluetooth card: power, scanning, devices, and pairing requests.

use amane::{
    Bluetooth, BluetoothDevice, Center, Color, Column, Parent, Rectangle, Row, ScrollArea, Service,
    TextInput, Widget, children,
};

use crate::services::bt_agent::{BtAgent, Reply, RequestKind};
use crate::theme::{Colors, icons};
use crate::ui::{self, ListRow};

const WIDTH: f32 = 380.0;
const INNER: f32 = WIDTH - ui::CARD_PADDING * 2.0;

pub fn card(t: &Colors) -> Rectangle {
    let bluetooth = Bluetooth::read();
    let powered = bluetooth.powered();
    let scanning = bluetooth.scanning();
    let available = bluetooth.available();

    let mut body: Vec<Box<dyn Widget>> = Vec::new();

    body.push(Box::new(
        Row::new(children![
            ui::icon(icons::BLUETOOTH, 24.0, t.primary),
            ui::strong("Bluetooth", 18.0, t.on_surface),
            ui::grow(),
            ui::switch("bt:power", powered, t, Bluetooth::set_powered),
        ])
        .gap(10.0)
        .align(Center)
        .width(INNER),
    ));

    if let Some(request) = BtAgent::read().request.clone() {
        body.push(Box::new(request_banner(t, &request.device, &request.kind)));
    }

    if !available {
        body.push(Box::new(ui::text("No Bluetooth adapter found, or bluetoothd isn't running.", 13.0, t.on_surface_variant).wrap().max_lines(2)));
        return ui::card(t, WIDTH, Column::new(body).gap(12.0));
    }

    if !powered {
        body.push(Box::new(ui::text("Bluetooth is off.", 13.0, t.on_surface_variant)));
        return ui::card(t, WIDTH, Column::new(body).gap(12.0));
    }

    let connected: Vec<&BluetoothDevice> = bluetooth.devices().iter().filter(|device| device.connected()).collect();
    let paired: Vec<&BluetoothDevice> =
        bluetooth.devices().iter().filter(|device| device.paired() && !device.connected()).collect();
    let found: Vec<&BluetoothDevice> = bluetooth
        .devices()
        .iter()
        .filter(|device| !device.paired() && !device.name().is_empty())
        .collect();

    let mut list: Vec<Box<dyn Widget>> = Vec::new();
    for (title, devices) in [("Connected", &connected), ("Paired", &paired), ("Available", &found)] {
        if devices.is_empty() {
            continue;
        }
        list.push(Box::new(ui::section(title, t)));
        for device in devices.iter() {
            list.push(Box::new(device_row(t, device)));
        }
    }
    if list.is_empty() {
        list.push(Box::new(ui::text("No devices yet. Scan to find nearby devices.", 13.0, t.on_surface_variant)));
    }

    let list = Column::new(list).gap(4.0).width(INNER);
    let list_height = ui::height_of(&list);
    if list_height > 360.0 {
        body.push(Box::new(ScrollArea::new("bt:list", list).width(INNER).height(360.0)));
    } else {
        body.push(Box::new(list));
    }

    let (scan_icon, scan_label) = if scanning { (icons::PROGRESS_ACTIVITY, "Stop scanning") } else { (icons::BLUETOOTH_SEARCHING, "Scan") };
    body.push(Box::new(
        Row::new(children![
            ui::grow(),
            ui::pill_button("bt:scan", Some(scan_icon), scan_label, 40.0, t.secondary_container, t.on_secondary_container, move |_| {
                if scanning { Bluetooth::stop_scan() } else { Bluetooth::start_scan() }
            }),
        ])
        .width(INNER),
    ));

    ui::card(t, WIDTH, Column::new(body).gap(12.0))
}

fn device_icon(icon: &str) -> char {
    match icon {
        name if name.contains("headset") || name.contains("headphones") => icons::HEADPHONES,
        name if name.contains("audio") => icons::SPEAKER,
        name if name.contains("mouse") => icons::MOUSE,
        name if name.contains("keyboard") => icons::KEYBOARD,
        name if name.contains("phone") => icons::SMARTPHONE,
        name if name.contains("computer") => icons::COMPUTER,
        name if name.contains("video") || name.contains("display") => icons::TV,
        name if name.contains("watch") => icons::WATCH,
        _ => icons::DEVICES,
    }
}

fn device_row(t: &Colors, device: &BluetoothDevice) -> Rectangle {
    let path = device.path().to_string();
    let connected = device.connected();
    let paired = device.paired();

    let mut status = if connected {
        String::from("Connected")
    } else if paired {
        String::from("Paired")
    } else {
        String::from("Not paired")
    };
    if let Some(battery) = device.battery() {
        status.push_str(&format!(" · {battery}% battery"));
    }

    let mut trailing: Vec<Box<dyn Widget>> = Vec::new();
    if paired {
        let forget = path.clone();
        trailing.push(Box::new(ui::icon_button(
            &format!("bt:forget:{path}"),
            icons::DELETE,
            34.0,
            Color::TRANSPARENT,
            t.on_surface_variant,
            move |_| Bluetooth::forget(&forget),
        )));
    }
    let (label, fill, content) = if connected {
        ("Disconnect", Color::TRANSPARENT, t.primary)
    } else if paired {
        ("Connect", t.primary, t.on_primary)
    } else {
        ("Pair", t.primary, t.on_primary)
    };
    let action = path.clone();
    let button = ui::pill_button(&format!("bt:action:{path}"), None, label, 32.0, fill, content, move |_| {
        if connected {
            Bluetooth::disconnect(&action);
        } else if paired {
            Bluetooth::connect(&action);
        } else {
            Bluetooth::pair(&action);
        }
    });
    let button = if connected { button.border(1.0, t.outline) } else { button };
    trailing.push(Box::new(button));

    ListRow {
        key: format!("bt:row:{path}"),
        width: INNER,
        leading: Some(device_icon(device.icon())),
        title: device.name(),
        subtitle: Some(status),
        selected: connected,
    }
    .build(t, Some(Box::new(Row::new(trailing).gap(4.0).align(Center))), |_| {})
}

fn request_banner(t: &Colors, device: &str, kind: &RequestKind) -> Rectangle {
    let (message, code, needs_text, needs_answer) = match kind {
        RequestKind::Confirm(passkey) => (format!("Does {device} show this code?"), Some(format!("{passkey:06}")), false, true),
        RequestKind::Authorize => (format!("Allow {device} to pair?"), None, false, true),
        RequestKind::AuthorizeService(_) => (format!("Allow {device} to connect?"), None, false, true),
        RequestKind::PinCode => (format!("Enter the PIN for {device}"), None, true, true),
        RequestKind::Passkey => (format!("Enter the passkey for {device}"), None, true, true),
        RequestKind::ShowPin(pin) => (format!("Type this PIN on {device}, then press Enter there"), Some(pin.clone()), false, false),
        RequestKind::ShowPasskey(passkey) => {
            (format!("Type this code on {device}, then press Enter there"), Some(format!("{passkey:06}")), false, false)
        }
    };

    let inner = INNER - 32.0;
    let mut parts: Vec<Box<dyn Widget>> = vec![Box::new(
        ui::strong(message, 14.0, t.on_tertiary_container).wrap().max_lines(2),
    )];

    if let Some(code) = code {
        parts.push(Box::new(ui::strong(code, 30.0, t.on_tertiary_container)));
    }

    if needs_text {
        parts.push(Box::new(
            Rectangle::new()
                .width(inner)
                .height(40.0)
                .radius(12.0)
                .fill(t.surface_container_highest)
                .padding(10.0)
                .child(
                    TextInput::new("bt:pin")
                        .placeholder("PIN or passkey")
                        .size(15.0)
                        .color(t.on_surface)
                        .width(Parent)
                        .focused()
                        .on_submit(|text| BtAgent::answer(Reply::Text(text))),
                ),
        ));
    }

    let mut buttons: Vec<Box<dyn Widget>> = vec![Box::new(ui::grow())];
    if needs_answer {
        buttons.push(Box::new(ui::pill_button("bt:reject", None, "Reject", 36.0, Color::TRANSPARENT, t.on_tertiary_container, |_| {
            BtAgent::answer(Reply::Reject)
        })));
        if !needs_text {
            buttons.push(Box::new(ui::pill_button("bt:accept", Some(icons::CHECK), "Accept", 36.0, t.tertiary, t.on_tertiary, |_| {
                BtAgent::answer(Reply::Accept)
            })));
        }
    } else {
        buttons.push(Box::new(ui::pill_button("bt:done", None, "Done", 36.0, t.tertiary, t.on_tertiary, |_| {
            BtAgent::answer(Reply::Accept)
        })));
    }
    parts.push(Box::new(Row::new(buttons).gap(8.0).width(inner)));

    let column = Column::new(parts).gap(10.0).width(inner);
    let height = ui::height_of(&column) + 32.0;
    Rectangle::new()
        .width(INNER)
        .height(height)
        .radius(18.0)
        .fill(t.tertiary_container)
        .padding(16.0)
        .child(column)
}
