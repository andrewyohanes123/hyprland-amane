//! Who is signed in: the picture and name the bar chip, the session dialog, the
//! lock screen and the settings window show. Both can be set in the settings;
//! otherwise they come from the system.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use amane::{Center, Full, Image, Rectangle, Shadow, Weight};

use crate::settings::{ProfileSettings, home};
use crate::theme::Colors;
use crate::ui;

/// The login name.
pub fn username() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| std::env::var("USER").unwrap_or_else(|_| String::from("user")))
}

/// The full name in the passwd file, or else the login name.
pub fn system_name(passwd: &str, user: &str) -> String {
    passwd
        .lines()
        .find(|line| line.split(':').next() == Some(user))
        .and_then(|line| line.split(':').nth(4))
        .and_then(|gecos| gecos.split(',').next())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(String::from)
        .unwrap_or_else(|| user.to_string())
}

fn system_name_cached() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| system_name(&fs::read_to_string("/etc/passwd").unwrap_or_default(), username()))
}

/// The name to greet with: the one set in the settings, or the system's.
pub fn display_name(profile: &ProfileSettings) -> String {
    profile
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(String::from)
        .unwrap_or_else(|| system_name_cached().to_string())
}

/// Whether amane can draw this file as a picture.
pub fn is_picture(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
}

/// The chosen picture if it can be shown, otherwise the system's (`~/.face`, AccountsService).
pub fn picture(profile: &ProfileSettings) -> Option<PathBuf> {
    let chosen = profile.picture.as_deref().map(PathBuf::from).filter(|path| is_picture(path));
    chosen.or_else(|| {
        [
            home().join(".face"),
            home().join(".face.icon"),
            PathBuf::from(format!("/var/lib/AccountsService/icons/{}", username())),
        ]
        .into_iter()
        // these often have no extension, so only their existence is checked
        .find(|path| path.is_file())
    })
}

/// A round profile picture, or the name's initial on the theme's accent.
pub fn avatar(t: &Colors, profile: &ProfileSettings, size: f32) -> Rectangle {
    match picture(profile) {
        Some(path) => Rectangle::new()
            .width(size)
            .height(size)
            .radius(Full)
            .fill(Image::cover(path).thumbnail((size * 2.0) as u32, (size * 2.0) as u32)),
        None => {
            let initial = display_name(profile).chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            Rectangle::new()
                .width(size)
                .height(size)
                .radius(Full)
                .fill(t.primary_container)
                .align_child(Center, Center)
                .child(ui::text(initial, size * 0.42, t.on_primary_container).weight(Weight::Medium))
        }
    }
}

/// The same with a soft shadow, for large avatars on top of a picture.
pub fn raised_avatar(t: &Colors, profile: &ProfileSettings, size: f32) -> Rectangle {
    avatar(t, profile, size).shadow(Shadow::drop(t.shadow).blur(30.0).offset(0.0, 8.0).opacity(0.35))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_gecos_or_the_login() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\nada:x:1000:1000:Ada Lovelace,,,:/home/ada:/bin/zsh\nbob:x:1001:1001::/home/bob:/bin/sh\n";
        assert_eq!(system_name(passwd, "ada"), "Ada Lovelace");
        assert_eq!(system_name(passwd, "bob"), "bob");
        assert_eq!(system_name(passwd, "nobody"), "nobody");
    }

    #[test]
    fn a_set_name_wins_unless_blank() {
        let named = ProfileSettings { name: Some(String::from("  Yohanes ")), picture: None };
        assert_eq!(display_name(&named), "Yohanes");
        let blank = ProfileSettings { name: Some(String::from("   ")), picture: None };
        assert_eq!(display_name(&blank), system_name_cached());
    }

    #[test]
    fn only_readable_pictures_are_used() {
        assert!(!is_picture(Path::new("/nonexistent/face.png")));
        assert!(!is_picture(Path::new("/etc/passwd")));
        let missing = ProfileSettings { picture: Some(String::from("/nonexistent/face.png")), name: None };
        // a missing choice falls back to the system's picture, if there is one
        assert_ne!(picture(&missing), Some(PathBuf::from("/nonexistent/face.png")));
    }
}
