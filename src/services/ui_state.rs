//! Which popup, panel or overlay is open, and on which monitor.
//!
//! Everything that floats above the desktop is drawn by one overlay window per
//! monitor; that window shows itself only when `Ui::open` names its monitor.

use std::time::Duration;

use amane::Service;

use super::hypr::Hypr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Panel {
    Media,
    Calendar,
    Bluetooth,
    Sound,
    Network,
    Battery,
    /// Performance mode, reboot and shut down. `Power` is the full-screen session dialog.
    PowerMenu,
    /// A tray item's menu, by the item's bus address.
    TrayMenu(String),
    Notifications,
    Power,
    Launcher,
    Clipboard,
    Emoji,
    /// The lock screen without locking, for trying it out.
    LockPreview,
}

impl Panel {
    /// Overlays cover the whole screen instead of hanging off the bar.
    pub fn is_fullscreen(&self) -> bool {
        matches!(self, Panel::Power | Panel::Launcher | Panel::Clipboard | Panel::Emoji | Panel::LockPreview)
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "media" | "spotify" => Panel::Media,
            "calendar" => Panel::Calendar,
            "bluetooth" => Panel::Bluetooth,
            "sound" | "audio" => Panel::Sound,
            "network" => Panel::Network,
            "battery" => Panel::Battery,
            "powermenu" | "power-menu" => Panel::PowerMenu,
            "notifications" => Panel::Notifications,
            "power" => Panel::Power,
            "launcher" => Panel::Launcher,
            "clipboard" => Panel::Clipboard,
            "emoji" => Panel::Emoji,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub panel: Panel,
    pub monitor: String,
}

#[derive(Debug, Default)]
pub struct Ui {
    pub open: Option<Open>,
}

impl Service for Ui {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_secs(3600)
    }
}

impl Ui {
    pub fn is_open(&self, panel: &Panel, monitor: &str) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| &open.panel == panel && open.monitor == monitor)
    }

    pub fn open_on(&self, monitor: &str) -> Option<&Panel> {
        self.open.as_ref().filter(|open| open.monitor == monitor).map(|open| &open.panel)
    }

    /// Opens `panel` on `monitor`, or closes it when it is already open there.
    pub fn toggle(panel: Panel, monitor: &str) {
        let mut ui = Ui::write();
        let before = ui.open.clone();
        let already = ui.is_open(&panel, monitor);
        ui.open = if already {
            None
        } else {
            Some(Open { panel, monitor: monitor.to_string() })
        };
        let after = ui.open.clone();
        drop(ui);
        crate::overlay::changed(before.as_ref(), after.as_ref());
    }

    /// The same, on the monitor Hyprland has focused: for keybinds.
    pub fn toggle_focused(panel: Panel) -> String {
        let monitor = Hypr::read().focused_monitor.clone();
        Self::toggle(panel, &monitor);
        let open = Ui::read().is_open_anywhere();
        if open { String::from("opened") } else { String::from("closed") }
    }

    pub fn close() {
        let before = Ui::read().open.clone();
        if before.is_some() {
            Ui::write().open = None;
            crate::overlay::changed(before.as_ref(), None);
        }
    }

    pub fn is_open_anywhere(&self) -> bool {
        self.open.is_some()
    }
}
