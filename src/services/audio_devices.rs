//! Output and input devices and per-app streams, through `pactl` (PipeWire's pulse
//! server). amane's `Audio` covers the default devices' volume and mute; this adds
//! picking the default device and a volume slider per playing app.

use std::thread;
use std::time::Duration;

use amane::Service;
use serde_json::Value;

use crate::services::apps_index::shell_quote;

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub volume: u8,
    pub muted: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub index: u32,
    pub app: String,
    pub title: String,
    pub icon: Option<String>,
    pub volume: u8,
    pub muted: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct AudioDevices {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub streams: Vec<Stream>,
}

impl AudioDevices {
    fn query() -> Self {
        let default_sink = amane::output("pactl get-default-sink");
        let default_source = amane::output("pactl get-default-source");

        let outputs = devices(&amane::output("pactl -f json list sinks"), &default_sink);
        // monitors of outputs are listed as sources too, but nobody records from them on purpose
        let inputs = devices(&amane::output("pactl -f json list sources"), &default_source)
            .into_iter()
            .filter(|device| !device.name.ends_with(".monitor"))
            .collect();
        let streams = streams(&amane::output("pactl -f json list sink-inputs"));

        Self { outputs, inputs, streams }
    }

    pub fn set_default_output(name: &str) {
        run(format!("pactl set-default-sink {}", shell_quote(name)));
    }

    pub fn set_default_input(name: &str) {
        run(format!("pactl set-default-source {}", shell_quote(name)));
    }

    pub fn set_stream_volume(index: u32, volume: u8) {
        if let Some(stream) = AudioDevices::write().streams.iter_mut().find(|stream| stream.index == index) {
            stream.volume = volume;
        }
        run(format!("pactl set-sink-input-volume {index} {volume}%"));
    }

    pub fn toggle_stream_mute(index: u32) {
        run(format!("pactl set-sink-input-mute {index} toggle"));
    }
}

fn run(command: String) {
    amane::spawn(&command);
}

fn percent(volume: &Value) -> u8 {
    let Some(channels) = volume.as_object() else {
        return 0;
    };
    let values: Vec<f64> = channels
        .values()
        .filter_map(|channel| channel["value_percent"].as_str())
        .filter_map(|text| text.trim_end_matches('%').trim().parse().ok())
        .collect();
    if values.is_empty() {
        return 0;
    }
    (values.iter().sum::<f64>() / values.len() as f64).round().clamp(0.0, 255.0) as u8
}

pub fn devices(json: &str, default: &str) -> Vec<Device> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    list.iter()
        .map(|device| {
            let name = device["name"].as_str().unwrap_or_default().to_string();
            Device {
                is_default: name == default,
                description: device["description"].as_str().unwrap_or(&name).to_string(),
                icon: device["properties"]["device.icon_name"].as_str().unwrap_or_default().to_string(),
                volume: percent(&device["volume"]),
                muted: device["mute"].as_bool().unwrap_or(false),
                name,
            }
        })
        .collect()
}

pub fn streams(json: &str) -> Vec<Stream> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|stream| {
            let properties = &stream["properties"];
            let app = properties["application.name"]
                .as_str()
                .or(properties["application.process.binary"].as_str())?
                .to_string();
            Some(Stream {
                index: stream["index"].as_u64()? as u32,
                title: properties["media.name"].as_str().unwrap_or_default().to_string(),
                icon: properties["application.icon_name"].as_str().map(String::from),
                volume: percent(&stream["volume"]),
                muted: stream["mute"].as_bool().unwrap_or(false),
                app,
            })
        })
        .collect()
}

impl Service for AudioDevices {
    // empty until the service thread has asked pactl, so a view never waits on it
    fn new() -> Self {
        Self::default()
    }

    // `pactl subscribe` prints a line per change; changes come in bursts, so they're batched
    fn listen() {
        loop {
            // also after the sound server was gone, as it reports no change for coming back
            let next = Self::query();
            if *AudioDevices::read() != next {
                *AudioDevices::write() = next;
            }

            let (sender, receiver) = std::sync::mpsc::channel::<()>();
            thread::spawn(move || {
                for line in amane::lines("pactl subscribe") {
                    if (line.contains("sink") || line.contains("source") || line.contains("server"))
                        && sender.send(()).is_err() {
                            return;
                        }
                }
            });

            while receiver.recv().is_ok() {
                thread::sleep(Duration::from_millis(120));
                while receiver.try_recv().is_ok() {}

                let next = Self::query();
                if *AudioDevices::read() != next {
                    *AudioDevices::write() = next;
                }
            }

            // pactl exited, probably because the sound server restarted
            thread::sleep(Duration::from_secs(3));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_devices_and_streams() {
        let sinks = r#"[{"index":62,"name":"alsa_output.analog","description":"Speakers","mute":false,
            "volume":{"front-left":{"value_percent":"55%"},"front-right":{"value_percent":"57%"}},
            "properties":{"device.icon_name":"audio-card-analog"}}]"#;
        let list = devices(sinks, "alsa_output.analog");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].volume, 56);
        assert!(list[0].is_default);

        let inputs = r#"[{"index":7,"sink":62,"mute":true,"volume":{"mono":{"value_percent":"30%"}},
            "properties":{"application.name":"Spotify","media.name":"Song","application.icon_name":"spotify"}}]"#;
        let streams = streams(inputs);
        assert_eq!(streams[0].app, "Spotify");
        assert_eq!(streams[0].volume, 30);
        assert!(streams[0].muted);
    }
}
