//! The sound card: output and input volume, device choice, and per-app volume.

use amane::{Audio, Center, Column, Rectangle, Row, ScrollArea, Service, Widget, children};

use crate::services::audio_devices::{AudioDevices, Device};
use crate::theme::{Colors, icons};
use crate::ui::{self, ListRow};

const WIDTH: f32 = 400.0;
const INNER: f32 = WIDTH - ui::CARD_PADDING * 2.0;

pub fn card(t: &Colors) -> Rectangle {
    let audio = Audio::read();
    let (volume, muted, mic, mic_muted) =
        (audio.volume(), audio.muted(), audio.microphone_volume(), audio.microphone_muted());
    drop(audio);

    let devices = AudioDevices::read().clone();

    let mut body: Vec<Box<dyn Widget>> = Vec::new();
    body.push(Box::new(
        Row::new(children![
            ui::icon(icons::VOLUME_UP, 24.0, t.primary),
            ui::strong("Sound", 18.0, t.on_surface),
        ])
        .gap(10.0)
        .align(Center),
    ));

    body.push(Box::new(ui::section("Output", t)));
    let output_icon = if muted { icons::VOLUME_OFF } else { icons::VOLUME_UP };
    body.push(Box::new(volume_row(t, "sound:out", output_icon, muted, volume, Audio::toggle_mute, |value| {
        Audio::set_volume((value * 100.0).round() as u8)
    })));
    for device in &devices.outputs {
        body.push(Box::new(device_row(t, device, true)));
    }

    body.push(Box::new(ui::section("Input", t)));
    let input_icon = if mic_muted { icons::MIC_OFF } else { icons::MIC };
    body.push(Box::new(volume_row(t, "sound:in", input_icon, mic_muted, mic, Audio::toggle_microphone_mute, |value| {
        Audio::set_microphone_volume((value * 100.0).round() as u8)
    })));
    for device in &devices.inputs {
        body.push(Box::new(device_row(t, device, false)));
    }

    if !devices.streams.is_empty() {
        body.push(Box::new(ui::section("Apps", t)));
        for stream in &devices.streams {
            let index = stream.index;
            let label = if stream.title.is_empty() || stream.title == stream.app {
                stream.app.clone()
            } else {
                format!("{} · {}", stream.app, stream.title)
            };
            body.push(Box::new(ui::text(label, 13.0, t.on_surface_variant).elide()));
            let icon = if stream.muted { icons::VOLUME_OFF } else { icons::GRAPHIC_EQ };
            body.push(Box::new(volume_row(
                t,
                &format!("sound:stream:{index}"),
                icon,
                stream.muted,
                stream.volume,
                move || AudioDevices::toggle_stream_mute(index),
                move |value| AudioDevices::set_stream_volume(index, (value * 100.0).round() as u8),
            )));
        }
    }

    let column = Column::new(body).gap(10.0).width(INNER);
    let height = ui::height_of(&column);
    if height > 620.0 {
        let scroll = ScrollArea::new("sound:scroll", column).width(INNER).height(620.0);
        ui::card_sized(t, WIDTH, 620.0 + ui::CARD_PADDING * 2.0, scroll)
    } else {
        ui::card(t, WIDTH, column)
    }
}

fn volume_row(
    t: &Colors,
    key: &str,
    icon: char,
    muted: bool,
    volume: u8,
    toggle: impl Fn() + 'static,
    set: impl Fn(f32) + Clone + 'static,
) -> Row {
    let (fill, content) = if muted { (t.error_container, t.on_error_container) } else { (t.secondary_container, t.on_secondary_container) };
    let slider_width = INNER - 40.0 - 48.0 - 24.0;
    Row::new(children![
        ui::icon_button(key, icon, 40.0, fill, content, move |_| toggle()),
        ui::slider(slider_width, 16.0, f32::from(volume) / 100.0, t, set),
        Rectangle::new()
            .width(48.0)
            .height(20.0)
            .align_child(amane::End, Center)
            .child(ui::strong(format!("{volume}%"), 13.0, t.on_surface_variant)),
    ])
    .gap(12.0)
    .align(Center)
    .width(INNER)
}

fn device_row(t: &Colors, device: &Device, output: bool) -> Rectangle {
    let name = device.name.clone();
    let leading = if output {
        if device.description.to_lowercase().contains("hdmi") { icons::TV } else if device.icon.contains("headset") { icons::HEADPHONES } else { icons::SPEAKER }
    } else {
        icons::MIC_EXTERNAL_ON
    };
    let trailing: Option<Box<dyn Widget>> = device
        .is_default
        .then(|| Box::new(ui::icon(icons::CHECK, 20.0, t.on_secondary_container)) as Box<dyn Widget>);
    ListRow {
        key: format!("sound:device:{name}"),
        width: INNER,
        leading: Some(leading),
        title: &device.description,
        subtitle: None,
        selected: device.is_default,
    }
    .build(t, trailing, move |_| {
        if output {
            AudioDevices::set_default_output(&name);
        } else {
            AudioDevices::set_default_input(&name);
        }
    })
}
