use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::services::worker;
use crate::{Argument, Bus, Service};

const BACKLIGHTS: &str = "/sys/class/backlight";

const LOGIND: &str = "org.freedesktop.login1";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION: &str = "org.freedesktop.login1.Session";

/// the screen's backlight, read twice a second
#[derive(Default)]
pub struct Brightness {
    // none on a desktop monitor without a backlight
    path: Option<PathBuf>,

    // 0 to 100
    percent: u8,
}

/*
 * polled, because the kernel doesn't announce a change to the
 * backlight file; half a second keeps brightness keys feeling live
 */
impl Service for Brightness {
    fn new() -> Self {
        let mut brightness = Self {
            path: find(),
            ..Self::default()
        };

        brightness.update();

        brightness
    }

    fn interval() -> Duration {
        Duration::from_millis(500)
    }

    fn update(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };

        let current = read(path, "brightness");
        let highest = read(path, "max_brightness");

        if highest == 0 {
            return false;
        }

        let before = self.percent;

        self.percent = to_percent(current, highest);

        self.percent != before
    }
}

impl Brightness {
    /// false when no screen has a backlight, like on most desktops
    pub fn present(&self) -> bool {
        self.path.is_some()
    }

    /// how bright it is, 0 to 100
    pub fn percent(&self) -> u8 {
        self.percent
    }

    /// sets how bright the screen is, 1 to 100
    ///
    /// 0 is treated as 1, so the screen never goes black
    /*
     * the backlight file belongs to root, so logind writes it for us;
     * it allows that for whoever sits at the machine, with no password
     */
    pub fn set(percent: u8) {
        worker::run(move || write_level(percent));
    }
}

fn write_level(percent: u8) {
    let Some(path) = Brightness::read().path.clone() else {
        return;
    };

    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };

    let highest = read(&path, "max_brightness");

    // never 0, a black screen is hard to undo without seeing it
    let level = to_level(percent.clamp(1, 100), highest) as u32;

    let arguments = [
        Argument::from("backlight"),
        Argument::from(name),
        Argument::from(level),
    ];

    Bus::system().call(LOGIND, SESSION_PATH, SESSION, "SetBrightness", &arguments);

    Brightness::write().update();
}

/*
 * hyprland-shell patch: both ways round to the nearest step instead of down,
 * or a level set to 55 % would read back as 54 %
 */
fn to_percent(level: u64, highest: u64) -> u8 {
    ((level * 100 + highest / 2) / highest) as u8
}

fn to_level(percent: u8, highest: u64) -> u64 {
    // a coarse backlight's lowest step is still never 0
    ((highest * u64::from(percent) + 50) / 100).max(1)
}

// the first backlight the kernel lists, a laptop usually has exactly one
fn find() -> Option<PathBuf> {
    let mut entries = fs::read_dir(BACKLIGHTS).ok()?.flatten();

    let first = entries.next()?;

    Some(first.path())
}

fn read(folder: &Path, name: &str) -> u64 {
    let text = fs::read_to_string(folder.join(name)).unwrap_or_default();

    text.trim().parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_level_reads_back_the_same() {
        for highest in [100, 255, 937, 65535] {
            for percent in 1..=100 {
                assert_eq!(to_percent(to_level(percent, highest), highest), percent);
            }
        }
    }

    #[test]
    fn never_goes_black() {
        assert_eq!(to_level(1, 7), 1);
    }
}
