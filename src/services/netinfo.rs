//! Network adapters, their addresses and on/off control, through `nmcli`.
//! amane's `Network` covers Wi-Fi networks; this covers every adapter.
//! It only polls while the network card is open, so it costs nothing otherwise.

use std::thread;
use std::time::Duration;

use amane::Service;

use crate::services::apps_index::shell_quote;
use crate::services::ui_state::{Panel, Ui};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Adapter {
    pub device: String,
    /// "ethernet", "wifi", "tun", "wireguard", ...
    pub kind: String,
    /// "connected", "disconnected", "unavailable", "connecting (...)", ...
    pub state: String,
    pub connection: String,
    pub mac: String,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub gateway: String,
    pub dns: Vec<String>,
}

impl Adapter {
    pub fn connected(&self) -> bool {
        self.state.starts_with("connected")
    }

    /// Adapters NetworkManager manages itself can be switched on and off from the shell.
    pub fn switchable(&self) -> bool {
        !self.state.contains("externally") && !self.state.starts_with("unmanaged")
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct NetInfo {
    pub adapters: Vec<Adapter>,
    /// Which adapter's details are expanded in the card.
    pub expanded: Option<String>,
    pub radios_off: bool,
    /// Why there are no adapters to show, when nmcli can't say.
    pub problem: Option<&'static str>,
}

impl NetInfo {
    fn query(expanded: Option<String>) -> Self {
        let mut adapters = parse_status(&amane::output("nmcli -t -f DEVICE,TYPE,STATE,CONNECTION device status"));
        adapters.retain(|adapter| adapter.kind != "loopback" && adapter.kind != "wifi-p2p");

        for adapter in &mut adapters {
            let details = amane::output(&format!(
                "nmcli -t -f GENERAL.HWADDR,IP4.ADDRESS,IP4.GATEWAY,IP4.DNS,IP6.ADDRESS device show {}",
                shell_quote(&adapter.device)
            ));
            apply_details(adapter, &details);
        }

        let radios = amane::output("nmcli -t radio all");
        let radios_off = !radios.is_empty() && !radios.contains("enabled");

        let problem = adapters.is_empty().then(|| {
            if amane::output("command -v nmcli").is_empty() {
                "nmcli is missing. Install networkmanager to see and switch adapters."
            } else if amane::output("nmcli -t -f RUNNING general") != "running" {
                "NetworkManager isn't running. Start NetworkManager.service to see adapters."
            } else {
                "No network adapters found."
            }
        });

        Self { adapters, expanded, radios_off, problem }
    }

    pub fn toggle_expanded(device: &str) {
        let mut info = NetInfo::write();
        info.expanded = if info.expanded.as_deref() == Some(device) { None } else { Some(device.to_string()) };
    }

    pub fn set_adapter(device: &str, on: bool) {
        let verb = if on { "connect" } else { "disconnect" };
        amane::spawn(&format!("nmcli device {verb} {}", shell_quote(device)));
    }

    /// Airplane mode: every radio NetworkManager knows (Wi-Fi, WWAN) plus Bluetooth.
    pub fn set_airplane(on: bool) {
        let state = if on { "off" } else { "on" };
        amane::spawn(&format!("nmcli radio all {state}"));
        amane::Bluetooth::set_powered(!on);
        NetInfo::write().radios_off = on;
    }
}

/// `nmcli -t` escapes colons inside values with a backslash.
fn split_terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    fields.last_mut().expect("one field").push(next);
                }
            }
            ':' => fields.push(String::new()),
            _ => fields.last_mut().expect("one field").push(c),
        }
    }
    fields
}

pub fn parse_status(text: &str) -> Vec<Adapter> {
    text.lines()
        .filter_map(|line| {
            let fields = split_terse(line);
            if fields.len() < 4 {
                return None;
            }
            Some(Adapter {
                device: fields[0].clone(),
                kind: fields[1].clone(),
                state: fields[2].clone(),
                connection: fields[3].clone(),
                ..Adapter::default()
            })
        })
        .collect()
}

pub fn apply_details(adapter: &mut Adapter, text: &str) {
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.replace("\\:", ":");
        if value.is_empty() || value == "--" {
            continue;
        }
        let key = key.split('[').next().unwrap_or(key);
        match key {
            "GENERAL.HWADDR" => adapter.mac = value,
            "IP4.ADDRESS" => adapter.ipv4.push(value),
            "IP4.GATEWAY" => adapter.gateway = value,
            "IP4.DNS" => adapter.dns.push(value),
            "IP6.ADDRESS" => adapter.ipv6.push(value),
            _ => {}
        }
    }
}

impl Service for NetInfo {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let open = Ui::read().open.as_ref().is_some_and(|open| open.panel == Panel::Network);
            if open {
                let expanded = NetInfo::read().expanded.clone();
                let next = Self::query(expanded);
                let changed = {
                    let current = NetInfo::read();
                    current.adapters != next.adapters || current.radios_off != next.radios_off || current.problem != next.problem
                };
                if changed {
                    let mut info = NetInfo::write();
                    info.adapters = next.adapters;
                    info.radios_off = next.radios_off;
                    info.problem = next.problem;
                }
            }
            thread::sleep(Duration::from_millis(if open { 1500 } else { 500 }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_status_and_details() {
        let status = "enp4s0:ethernet:connected:Wired connection 1\nwlan0:wifi:disconnected:\nlo:loopback:connected (externally):lo\n";
        let mut adapters = parse_status(status);
        assert_eq!(adapters.len(), 3);
        assert!(adapters[0].connected());
        assert!(!adapters[2].switchable());

        let details = "GENERAL.HWADDR:00\\:E0\\:4C\\:73\\:72\\:B4\nIP4.ADDRESS[1]:10.10.101.34/22\nIP4.GATEWAY:10.10.100.1\nIP4.DNS[1]:8.8.8.8\nIP4.DNS[2]:1.1.1.1\nIP6.ADDRESS[1]:fe80::1/64\n";
        apply_details(&mut adapters[0], details);
        assert_eq!(adapters[0].mac, "00:E0:4C:73:72:B4");
        assert_eq!(adapters[0].ipv4, vec!["10.10.101.34/22"]);
        assert_eq!(adapters[0].dns.len(), 2);
        assert_eq!(adapters[0].ipv6, vec!["fe80::1/64"]);
    }

    #[test]
    fn unescapes_colons() {
        assert_eq!(split_terse(r"a\:b:c"), vec!["a:b", "c"]);
    }
}
