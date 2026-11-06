//! The color-scheme picker shared by the notification center and the settings window.

use amane::{Center, Color, Column, Full, Image, Rectangle, Row, Service, Widget, children};

use crate::settings::{SchemeVariant, Settings, ThemeSource};
use crate::theme::{self, Colors, PRESETS, alpha, icons};
use crate::ui;

/// Wallpaper and preset swatches, variant chips, and the light/dark switch.
pub fn picker(t: &Colors, inner: f32) -> Column {
    picker_with(t, inner, true)
}

/// The same, optionally without its own "Color scheme" header.
pub fn picker_with(t: &Colors, inner: f32, header: bool) -> Column {
    let settings = Settings::read();
    let (source, variant, dark) = (settings.theme_source, settings.variant, settings.dark);
    drop(settings);

    // the wallpaper first, then the preset seeds
    let mut swatches: Vec<Box<dyn Widget>> = Vec::new();
    let wallpaper_selected = source == ThemeSource::Wallpaper;
    let wallpaper_fill: amane::Fill = match crate::wallpaper::global() {
        Some(path) => Image::cover(path).thumbnail(80, 80).into(),
        None => t.surface_container_highest.into(),
    };
    swatches.push(Box::new(swatch(t, "scheme:wallpaper", wallpaper_fill, wallpaper_selected, Some(icons::WALLPAPER), || {
        Settings::change(|settings| settings.theme_source = ThemeSource::Wallpaper)
    })));
    for (seed, name) in PRESETS {
        let selected = source == ThemeSource::Seed(seed);
        swatches.push(Box::new(swatch(t, &format!("scheme:{name}"), theme::from_u32(seed).into(), selected, None, move || {
            Settings::change(|settings| settings.theme_source = ThemeSource::Seed(seed))
        })));
    }

    // variant chips flow into as many lines as they need
    let mut lines: Vec<Box<dyn Widget>> = Vec::new();
    let mut line: Vec<Box<dyn Widget>> = Vec::new();
    let mut used = 0.0;
    for option in SchemeVariant::ALL {
        let chip = ui::chip(&format!("variant:{option:?}"), option.label(), option == variant, t, move |_| {
            Settings::change(|settings| settings.variant = option)
        });
        let width = ui::width_of(&chip);
        if used + width > inner && !line.is_empty() {
            lines.push(Box::new(Row::new(std::mem::take(&mut line)).gap(6.0)));
            used = 0.0;
        }
        used += width + 6.0;
        line.push(Box::new(chip));
    }
    if !line.is_empty() {
        lines.push(Box::new(Row::new(line).gap(6.0)));
    }

    let mode = ui::segmented(
        "scheme:mode",
        &[(Some(icons::LIGHT_MODE), "Light"), (Some(icons::DARK_MODE), "Dark")],
        usize::from(dark),
        inner,
        t,
        |index| Settings::change(|settings| settings.dark = index == 1),
    );

    let mut parts: Vec<Box<dyn Widget>> = Vec::new();
    if header {
        parts.push(Box::new(Row::new(children![ui::icon(icons::PALETTE, 18.0, t.primary), ui::section("Color scheme", t)]).gap(8.0).align(Center)));
    }
    parts.push(Box::new(Row::new(swatches).gap(4.0).align(Center)));
    parts.push(Box::new(Column::new(lines).gap(6.0)));
    parts.push(Box::new(mode));
    Column::new(parts).gap(10.0)
}

fn swatch(
    t: &Colors,
    key: &str,
    fill: amane::Fill,
    selected: bool,
    icon: Option<char>,
    action: impl Fn() + 'static,
) -> Rectangle {
    let size = 30.0;
    let mut inner = Rectangle::new().width(size).height(size).radius(Full).fill(fill).align_child(Center, Center);
    if let Some(codepoint) = icon {
        inner = inner.child(
            Rectangle::new()
                .width(18.0)
                .height(18.0)
                .radius(Full)
                .fill(alpha(t.scrim, 0.45))
                .align_child(Center, Center)
                .child(ui::icon(codepoint, 14.0, Color::WHITE)),
        );
    }
    let ring = if selected { t.primary } else if ui::hover::is(key) { t.outline } else { Color::TRANSPARENT };
    Rectangle::new()
        .width(size + 8.0)
        .height(size + 8.0)
        .radius(Full)
        .border(2.5, ring)
        .align_child(Center, Center)
        .cursor(amane::Pointer)
        .on_hover(ui::hover::track(key))
        .on_click(move |_| action())
        .child(inner)
}
