//! `hyprland-shell msg <name> [arguments]`: talks to the running shell over amane's
//! IPC socket, so keybinds work without the amane CLI installed.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

use amane::{IpcCall, ipc_socket};

use crate::settings::{SchemeVariant, Settings, ThemeSource};

pub fn call(arguments: &[String]) -> i32 {
    let Some(name) = arguments.first() else {
        eprintln!("usage: hyprland-shell msg <name> [arguments...]");
        return 2;
    };

    if arguments.iter().any(|argument| argument.contains('\n')) {
        eprintln!("arguments can't contain newlines");
        return 2;
    }

    let Ok(mut stream) = UnixStream::connect(ipc_socket()) else {
        eprintln!("hyprland-shell is not running");
        return 1;
    };

    let sent = IpcCall::new(name, &arguments[1..])
        .write(&mut stream)
        .and_then(|_| stream.flush())
        .and_then(|_| stream.shutdown(Shutdown::Write));
    if sent.is_err() {
        eprintln!("the shell closed the connection");
        return 1;
    }

    let mut reply = String::new();
    if stream.read_to_string(&mut reply).is_err() {
        eprintln!("the shell closed the connection");
        return 1;
    }

    println!("{}", reply.trim_end());
    0
}

/// `theme dark|light|toggle`, `theme variant <name>`, `theme seed <#rrggbb>`, `theme wallpaper`.
pub fn theme(arguments: &[String]) -> String {
    let first = arguments.first().map(String::as_str).unwrap_or_default();
    match first {
        "dark" => Settings::change(|settings| settings.dark = true),
        "light" => Settings::change(|settings| settings.dark = false),
        "toggle" => Settings::change(|settings| settings.dark = !settings.dark),
        "wallpaper" => Settings::change(|settings| settings.theme_source = ThemeSource::Wallpaper),
        "variant" => {
            let Some(variant) = arguments.get(1).and_then(|name| SchemeVariant::parse(name)) else {
                return String::from("unknown variant");
            };
            Settings::change(|settings| settings.variant = variant);
        }
        "seed" => {
            let hex = arguments.get(1).map(|hex| hex.trim_start_matches('#')).unwrap_or_default();
            let Ok(seed) = u32::from_str_radix(hex, 16) else {
                return String::from("usage: theme seed #rrggbb");
            };
            Settings::change(|settings| settings.theme_source = ThemeSource::Seed(seed));
        }
        _ => return String::from("usage: theme <dark|light|toggle|wallpaper|variant NAME|seed #RRGGBB>"),
    }
    String::from("ok")
}
