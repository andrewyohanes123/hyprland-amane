//! A Material You desktop shell for Hyprland, built on amane.

mod bar;
mod desktop;
mod ipc;
mod lock;
mod notifications;
mod overlay;
mod profile;
mod services;
mod settings;
mod settings_window;
mod theme;
mod tray;
mod ui;
mod wallpaper;

use amane::{App, Service};

use crate::services::ui_state::{Panel, Ui};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    if arguments.first().map(String::as_str) == Some("msg") {
        std::process::exit(ipc::call(&arguments[1..]));
    }

    wallpaper::init();

    // services that should be ready before anything shows them
    start::<services::bt_agent::BtAgent>();
    start::<services::audio_devices::AudioDevices>();
    start::<services::apps_index::AppIndex>();
    start::<services::notif::NotificationState>();
    start::<tray::Tray>();
    start::<services::clipboard::Clipboard>();
    start::<services::emoji::EmojiImages>();
    start::<services::sysstats::SysStats>();
    start::<lock::UnlockWatch>();

    App::new()
        .font(theme::TEXT_FONT)
        .ipc("toggle", toggle)
        .ipc("launcher", |_| Ui::toggle_focused(Panel::Launcher))
        .ipc("clipboard", |_| Ui::toggle_focused(Panel::Clipboard))
        .ipc("emoji", |_| Ui::toggle_focused(Panel::Emoji))
        .ipc("power", |_| Ui::toggle_focused(Panel::Power))
        .ipc("notifications", |_| Ui::toggle_focused(Panel::Notifications))
        .ipc("close", |_| {
            Ui::close();
            String::from("closed")
        })
        .ipc("theme", ipc::theme)
        .ipc("settings", |arguments| {
            match arguments.first().map(String::as_str) {
                Some("close") => {
                    amane::close_window("settings");
                    return String::from("closed");
                }
                Some(page) => settings_window::open_on(page),
                None => settings_window::open(),
            }
            String::from("opened")
        })
        .ipc("lock", |_| {
            lock::lock();
            String::from("locked")
        })
        .ipc("lock-preview", |arguments| {
            lock::reset(arguments.first().map(String::as_str));
            Ui::toggle_focused(Panel::LockPreview)
        })
        .ipc("config", |arguments| match (arguments.first(), arguments.get(1)) {
            (Some(key), Some(value)) => match settings::Settings::set(key, value) {
                Ok(()) => String::from("ok"),
                Err(message) => message,
            },
            _ => String::from("usage: config <key> <value>"),
        })
        .ipc("tile", desktop::ipc)
        .ipc("wallpaper", |arguments| {
            let Some(path) = arguments.first() else {
                return String::from("usage: wallpaper <path> [monitor]");
            };
            if !std::path::Path::new(path).is_file() {
                return format!("no such file: {path}");
            }
            wallpaper::set(path, arguments.get(1).map(String::as_str));
            String::from("ok")
        })
        .ipc("tray-menu", |arguments| {
            let index: usize = arguments.first().and_then(|text| text.parse().ok()).unwrap_or(0);
            let Some(item) = tray::Tray::read().items.get(index).cloned() else {
                return String::from("no such tray item");
            };
            if item.menu.is_none() {
                return String::from("that item has no menu");
            }
            tray::menu::open(&item);
            Ui::toggle_focused(Panel::TrayMenu(item.key.clone()))
        })
        .ipc("tray", |_| {
            let items = tray::Tray::read().items.clone();
            items
                .iter()
                .map(|item| format!("{} | {} | menu={} | icon={}", item.key, item.title, item.menu.is_some(), item.icon.as_ref().map(|path| path.display().to_string()).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .window_per_monitor(wallpaper::view)
        .window_per_monitor(desktop::view)
        .window_per_monitor(bar::view)
        // before the overlay windows, so cards and the notification sidebar stay above it
        .window_per_monitor(bar::peek::view)
        .window_per_monitor(overlay::view)
        .window_per_monitor(overlay::card_view)
        .window_per_monitor(notifications::toasts)
        .lock(lock::view)
        .run();
}

/// `msg toggle <panel>`: opens any panel on the focused monitor.
fn toggle(arguments: &[String]) -> String {
    let Some(panel) = arguments.first().and_then(|name| Panel::parse(name)) else {
        return String::from(
            "usage: toggle <media|calendar|bluetooth|sound|network|battery|powermenu|notifications|power|launcher|clipboard|emoji>",
        );
    };
    Ui::toggle_focused(panel)
}

/// Starts a service's thread now instead of on its first read in a view.
fn start<S: Service>() {
    drop(S::read());
}
