//! Power profiles (power-profiles-daemon) and battery time estimates (UPower).

use std::thread;
use std::time::Duration;

use amane::{Argument, Bus, Service};

const PPD: &str = "net.hadess.PowerProfiles";
const PPD_PATH: &str = "/net/hadess/PowerProfiles";
const UPOWER: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const UPOWER_DEVICE: &str = "org.freedesktop.UPower.Device";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Power {
    /// False when power-profiles-daemon isn't running.
    pub profiles_available: bool,
    /// "power-saver", "balanced" or "performance".
    pub profile: String,
    pub profiles: Vec<String>,
    pub time_to_empty: Option<Duration>,
    pub time_to_full: Option<Duration>,
    /// Watts going in or out, as UPower reports it.
    pub energy_rate: f64,
}

impl Power {
    fn query() -> Self {
        let system = Bus::system();

        let profile = system.property(PPD, PPD_PATH, PPD, "ActiveProfile").text().to_string();
        let profiles = system
            .property(PPD, PPD_PATH, PPD, "Profiles")
            .list()
            .iter()
            .map(|entry| entry.get("Profile").text().to_string())
            .filter(|name| !name.is_empty())
            .collect();

        let seconds = |name: &str| {
            let value = system.property(UPOWER, DISPLAY_DEVICE, UPOWER_DEVICE, name).number();
            (value > 0.0).then(|| Duration::from_secs(value as u64))
        };

        Self {
            profiles_available: !profile.is_empty(),
            profile,
            profiles,
            time_to_empty: seconds("TimeToEmpty"),
            time_to_full: seconds("TimeToFull"),
            energy_rate: system.property(UPOWER, DISPLAY_DEVICE, UPOWER_DEVICE, "EnergyRate").number(),
        }
    }

    pub fn set_profile(profile: &str) {
        Power::write().profile = profile.to_string();
        let profile = profile.to_string();
        thread::spawn(move || {
            Bus::system().set_property(PPD, PPD_PATH, PPD, "ActiveProfile", Argument::from(profile));
        });
    }
}

impl Service for Power {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let next = Self::query();
            if *Power::read() != next {
                *Power::write() = next;
            }
            thread::sleep(Duration::from_secs(5));
        }
    }
}

pub fn describe(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    match (hours, minutes) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}
