//! The wallpaper, drawn by the shell on the background layer of every monitor
//! (replacing hyprpaper). A new image crossfades in, and the color theme follows
//! the global image through amane's Palette.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use amane::{
    Animation, Easing, Full, Image, Layer, LayerWindow, Monitor, Palette, Parent, Rectangle,
    Service, Stack, Widget, Zone,
};

use crate::settings::{Part, Settings, WallpaperFit, WallpaperSettings};

/// The image a monitor shows: its own, or else the global one.
pub fn path_for(settings: &WallpaperSettings, monitor: &str) -> Option<String> {
    settings.per_monitor.get(monitor).cloned().or_else(|| settings.path.clone())
}

pub fn global() -> Option<PathBuf> {
    Settings::read().wallpaper.path.as_ref().map(PathBuf::from)
}

/// Makes the color theme follow this image. Reading a large image takes a moment,
/// so it happens off the drawing thread.
pub fn follow(path: Option<String>) {
    let Some(path) = path else {
        return;
    };
    thread::spawn(move || Palette::write().open(&path, 16));
}

/// At startup: takes over hyprpaper's image the first time, then follows the wallpaper.
pub fn init() {
    let current = Settings::read().wallpaper.path.clone();
    match current {
        Some(path) => follow(Some(path)),
        None => {
            if let Some(found) = crate::theme::find_hyprpaper_wallpaper() {
                let found = found.to_string_lossy().into_owned();
                Settings::change(move |settings| settings.wallpaper.path = Some(found));
            }
        }
    }
}

/// Sets the wallpaper for every monitor, or for one.
pub fn set(path: &str, monitor: Option<&str>) {
    let path = path.to_string();
    let monitor = monitor.map(String::from);
    Settings::change(move |settings| match monitor {
        Some(monitor) => {
            settings.wallpaper.per_monitor.insert(monitor, path);
        }
        None => settings.wallpaper.path = Some(path),
    });
}

pub fn fill(path: &str, fit: WallpaperFit) -> Image {
    match fit {
        WallpaperFit::Cover => Image::cover(path),
        WallpaperFit::Contain => Image::contain(path),
        WallpaperFit::Stretch => Image::stretch(path),
    }
}

struct Fade {
    current: Option<String>,
    previous: Option<String>,
    progress: Animation<f32>,
}

thread_local! {
    static FADES: RefCell<HashMap<String, Fade>> = RefCell::new(HashMap::new());
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    // only the wallpaper part of the settings: other changes don't redraw a full screen
    let (path, fit) = {
        let part = Part::<WallpaperSettings>::read();
        (path_for(&part.0, &monitor.name), part.0.fit)
    };

    // a new image fades in over the old one
    let (current, previous, progress) = FADES.with_borrow_mut(|fades| {
        let fade = fades.entry(monitor.name.clone()).or_insert_with(|| Fade {
            current: path.clone(),
            previous: None,
            progress: Animation::new(1.0),
        });
        if fade.current != path {
            fade.previous = fade.current.take();
            fade.current = path.clone();
            fade.progress = Animation::new(0.0).duration(Duration::from_millis(500)).easing(Easing::InOut);
            fade.progress.to(1.0);
        }
        let progress = fade.progress.value();
        if progress >= 1.0 {
            fade.previous = None;
        }
        (fade.current.clone(), fade.previous.clone(), progress)
    });

    let solid = amane::Color::BLACK;
    let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(Rectangle::new().width(Parent).height(Parent).fill(solid))];
    if let Some(previous) = previous {
        layers.push(Box::new(Rectangle::new().width(Parent).height(Parent).fill(fill(&previous, fit))));
    }
    if let Some(current) = current {
        layers.push(Box::new(Rectangle::new().width(Parent).height(Parent).fill(fill(&current, fit)).opacity(progress)));
    }

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Background)
        .space(Zone::Ignore)
        .namespace("hs-wallpaper")
        .click_through()
        .child(Stack::new(layers).width(Parent).height(Parent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_override_wins() {
        let mut settings = WallpaperSettings { path: Some(String::from("/all.jpg")), ..WallpaperSettings::default() };
        assert_eq!(path_for(&settings, "eDP-1").as_deref(), Some("/all.jpg"));
        settings.per_monitor.insert(String::from("eDP-1"), String::from("/laptop.png"));
        assert_eq!(path_for(&settings, "eDP-1").as_deref(), Some("/laptop.png"));
        assert_eq!(path_for(&settings, "HDMI-A-1").as_deref(), Some("/all.jpg"));
    }
}
