//! Liquid glass surfaces, or the Material ones when that style is chosen.
//!
//! A window can only bend what it drew itself. Popups, menus and toasts float over
//! app windows, so their glass lies over nothing and the compositor's blur shows
//! through it. The bar and the desktop tiles always sit on the wallpaper, so they
//! first draw the part of it behind them, which their glass then bends.

use amane::{Color, Glass, Monitor, Radius, Rectangle, Service, Stack, Widget};

use crate::settings::{Part, WallpaperFit, WallpaperSettings};
use crate::theme::Colors;
use crate::wallpaper;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Regular glass on the wallpaper: the bar and the desktop tiles.
    Bar,
    /// Thick glass over something its window drew, like the lock screen's wallpaper.
    Sheet,
    /// Thick glass over app windows: popups, menus, toasts and the settings window.
    Panel,
    /// A clear lens, the thumb of a switch or slider.
    Knob,
}

/// The glass for a kind of surface, light or dark and as frosted as the theme says.
pub fn material(t: &Colors, kind: Kind) -> Glass {
    let glass = match kind {
        Kind::Bar => Glass::regular(),
        Kind::Sheet => Glass::thick(),
        // popups sit in windows with about 30 px around them for a shadow
        Kind::Panel => Glass::thick().shadow_shape(20.0, 8.0),
        Kind::Knob => Glass::lens(),
    };
    glass.dark(t.look.dark).strength(t.look.strength).backdrop(kind != Kind::Panel)
}

/// A surface in the current style: glass, or else `material` applied to it
/// (the Material fill, border and shadow it had before glass).
pub fn surface(rect: Rectangle, t: &Colors, kind: Kind, material: impl FnOnce(Rectangle) -> Rectangle) -> Rectangle {
    if t.look.glass() { rect.glass(self::material(t, kind)) } else { material(rect) }
}

/// `glass` laid over the part of the monitor's wallpaper it covers, `origin` being its
/// top left from the monitor's top left. Without a wallpaper it is just the glass.
pub fn on_wallpaper(
    monitor: &Monitor,
    origin: (f32, f32),
    width: f32,
    height: f32,
    radius: Radius,
    glass: Rectangle,
) -> Stack {
    let mut layers: Vec<Box<dyn Widget>> = Vec::new();
    if let Some(behind) = wallpaper_behind(monitor, origin, width, height, radius) {
        layers.push(Box::new(behind));
    }
    layers.push(Box::new(glass));
    Stack::new(layers).width(width).height(height)
}

/// The wallpaper as the monitor shows it, cut to a `width` by `height` shape at `origin`.
fn wallpaper_behind(monitor: &Monitor, origin: (f32, f32), width: f32, height: f32, radius: Radius) -> Option<Rectangle> {
    let (path, fit) = {
        let part = Part::<WallpaperSettings>::read();
        (wallpaper::path_for(&part.0, &monitor.name)?, part.0.fit)
    };

    // a small copy, the size the monitor shows it at, shared by the bar and the tiles
    let image = wallpaper::fill(&path, fit).thumbnail(monitor.width, monitor.height);

    let picture = Rectangle::new()
        .width(monitor.width as f32)
        .height(monitor.height as f32)
        .fill(image)
        .translate(-origin.0, -origin.1);

    // the wallpaper window shows black where a fitted image leaves room
    let under = if fit == WallpaperFit::Contain { Color::BLACK } else { Color::TRANSPARENT };

    Some(Rectangle::new().width(width).height(height).radius(radius).fill(under).clip().child(picture))
}
