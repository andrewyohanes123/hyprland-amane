//! Material You colors for the whole shell, generated with material-color-utilities.
//!
//! The seed is either the wallpaper's accent (through amane's `Palette`, which re-reads
//! the image when it changes) or a preset color. Every view reads `Theme`, so a new
//! scheme recolors every window at once.
//!
//! In the glass style the surfaces, text and outlines turn neutral, black on light
//! glass and white on dark, and only the accents keep the scheme's colors.

pub mod icons;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use amane::{Blend, Color, Palette, Service};
use material_colors::color::Rgb;
use material_colors::dynamic_color::Variant;
use material_colors::scheme::Scheme;
use material_colors::theme::ThemeBuilder;

use crate::settings::{SchemeVariant, Settings, Style, ThemeSource};

pub const ICON_FONT: &str = "Material Symbols Rounded";
pub const TEXT_FONT: &str = "Rubik";

/// Preset seeds shown as swatches in the color-scheme switcher.
pub const PRESETS: [(u32, &str); 8] = [
    (0x6750a4, "Lavender"),
    (0x0061a4, "Ocean"),
    (0x006a6a, "Teal"),
    (0x386a20, "Forest"),
    (0x8b5000, "Amber"),
    (0xb3261e, "Crimson"),
    (0x9c4146, "Rose"),
    (0x5b5f72, "Slate"),
];

/// Used before the wallpaper is read, or when there is no wallpaper.
const FALLBACK_SEED: u32 = 0x6750a4;

/// The Material 3 color roles the shell uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub tertiary_container: Color,
    pub on_tertiary_container: Color,
    pub error: Color,
    pub on_error: Color,
    pub error_container: Color,
    pub on_error_container: Color,
    pub surface: Color,
    pub surface_dim: Color,
    pub surface_bright: Color,
    pub surface_container_lowest: Color,
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub surface_container_high: Color,
    pub surface_container_highest: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
    pub outline_variant: Color,
    pub inverse_surface: Color,
    pub inverse_on_surface: Color,
    pub shadow: Color,
    pub scrim: Color,
    /// How surfaces are drawn with these colors.
    pub look: Look,
}

/// The style the colors were made for, and what glass needs to match them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub style: Style,
    pub dark: bool,
    /// Glass from clear (0) over its designed look (0.35) to frosted (1).
    pub strength: f32,
}

impl Look {
    pub fn glass(&self) -> bool {
        self.style == Style::Glass
    }
}

impl Colors {
    fn from_scheme(scheme: &Scheme, dark: bool) -> Self {
        Self {
            primary: color(scheme.primary),
            on_primary: color(scheme.on_primary),
            primary_container: color(scheme.primary_container),
            on_primary_container: color(scheme.on_primary_container),
            secondary: color(scheme.secondary),
            on_secondary: color(scheme.on_secondary),
            secondary_container: color(scheme.secondary_container),
            on_secondary_container: color(scheme.on_secondary_container),
            tertiary: color(scheme.tertiary),
            on_tertiary: color(scheme.on_tertiary),
            tertiary_container: color(scheme.tertiary_container),
            on_tertiary_container: color(scheme.on_tertiary_container),
            error: color(scheme.error),
            on_error: color(scheme.on_error),
            error_container: color(scheme.error_container),
            on_error_container: color(scheme.on_error_container),
            surface: color(scheme.surface),
            surface_dim: color(scheme.surface_dim),
            surface_bright: color(scheme.surface_bright),
            surface_container_lowest: color(scheme.surface_container_lowest),
            surface_container_low: color(scheme.surface_container_low),
            surface_container: color(scheme.surface_container),
            surface_container_high: color(scheme.surface_container_high),
            surface_container_highest: color(scheme.surface_container_highest),
            on_surface: color(scheme.on_surface),
            on_surface_variant: color(scheme.on_surface_variant),
            outline: color(scheme.outline),
            outline_variant: color(scheme.outline_variant),
            inverse_surface: color(scheme.inverse_surface),
            inverse_on_surface: color(scheme.inverse_on_surface),
            shadow: color(scheme.shadow),
            scrim: color(scheme.scrim),
            look: Look { style: Style::Material, dark, strength: 1.0 },
        }
    }

    /*
     * neutral glass: surfaces become faint platters of black on light glass and
     * white on dark (the glass itself draws the panel), text near black or near
     * white, outlines thin separators; accents keep the scheme's colors
     */
    fn glass(mut self, strength: f32) -> Self {
        let dark = self.look.dark;
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        let tone = |light: f32, dark_amount: f32| alpha(ink, if dark { dark_amount } else { light });

        self.surface = tone(0.03, 0.05);
        self.surface_dim = tone(0.03, 0.05);
        self.surface_bright = tone(0.03, 0.05);
        self.surface_container_lowest = tone(0.03, 0.05);
        self.surface_container_low = tone(0.05, 0.07);
        self.surface_container = tone(0.07, 0.10);
        self.surface_container_high = tone(0.09, 0.12);
        self.surface_container_highest = tone(0.11, 0.14);

        self.on_surface = if dark { Color::rgb(252, 252, 252) } else { Color::rgb(10, 10, 10) };
        self.on_surface_variant = tone(0.58, 0.68);
        self.outline = tone(0.30, 0.36);
        self.outline_variant = tone(0.10, 0.14);

        self.look = Look { style: Style::Glass, dark, strength: strength.clamp(0.0, 1.0) };
        self
    }

    /// The Material "state layer": `base` with `content` laid over it at `amount` opacity.
    /// Keeps `base`'s own alpha, so a hover tint on a see-through surface stays see-through.
    pub fn layer(base: Color, content: Color, amount: f32) -> Color {
        let mixed = Color::blend(base, content, amount);
        Color::rgba(mixed.red(), mixed.green(), mixed.blue(), base.alpha())
    }

    /// Makes every surface role see-through by `opacity`; text and accents stay solid.
    fn with_opacity(mut self, opacity: f32) -> Self {
        for surface in [
            &mut self.surface,
            &mut self.surface_dim,
            &mut self.surface_bright,
            &mut self.surface_container_lowest,
            &mut self.surface_container_low,
            &mut self.surface_container,
            &mut self.surface_container_high,
            &mut self.surface_container_highest,
        ] {
            *surface = alpha(*surface, opacity);
        }
        self
    }
}

/// Makes a color more see-through on top of the alpha it already has.
pub fn fade(color: Color, amount: f32) -> Color {
    alpha(color, f32::from(color.alpha()) / 255.0 * amount)
}

pub fn alpha(color: Color, alpha: f32) -> Color {
    Color::rgba(color.red(), color.green(), color.blue(), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn color(rgb: Rgb) -> Color {
    Color::rgb(rgb.red, rgb.green, rgb.blue)
}

pub fn to_u32(color: Color) -> u32 {
    (u32::from(color.red()) << 16) | (u32::from(color.green()) << 8) | u32::from(color.blue())
}

pub fn from_u32(value: u32) -> Color {
    Color::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn variant(variant: SchemeVariant) -> Variant {
    match variant {
        SchemeVariant::TonalSpot => Variant::TonalSpot,
        SchemeVariant::Vibrant => Variant::Vibrant,
        SchemeVariant::Expressive => Variant::Expressive,
        SchemeVariant::Fidelity => Variant::Fidelity,
        SchemeVariant::Content => Variant::Content,
        SchemeVariant::Neutral => Variant::Neutral,
        SchemeVariant::Monochrome => Variant::Monochrome,
        SchemeVariant::Rainbow => Variant::Rainbow,
        SchemeVariant::FruitSalad => Variant::FruitSalad,
    }
}

pub fn generate(seed: u32, scheme: SchemeVariant, dark: bool) -> Colors {
    let theme = ThemeBuilder::with_source(Rgb::from_u32(seed))
        .variant(variant(scheme))
        .build();

    if dark {
        Colors::from_scheme(&theme.schemes.dark, true)
    } else {
        Colors::from_scheme(&theme.schemes.light, false)
    }
}

/// The glass strength for the transparency setting (0.4 to 1): the most see-through is clear glass.
pub fn glass_strength(opacity: f32) -> f32 {
    ((opacity - 0.4) / 0.6).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    seed: u32,
    variant: SchemeVariant,
    dark: bool,
    style: Style,
    /// Whole percent, so keys compare exactly.
    opacity: u8,
}

pub struct Theme {
    pub c: Colors,
    key: Key,
}

impl Theme {
    fn current_key() -> Key {
        let (source, scheme, dark, style, opacity, has_wallpaper) = {
            let settings = Settings::read();
            (
                settings.theme_source,
                settings.variant,
                settings.dark,
                settings.style,
                settings.opacity,
                settings.wallpaper.path.is_some(),
            )
        };

        let seed = match source {
            ThemeSource::Seed(seed) => seed,
            ThemeSource::Wallpaper if has_wallpaper => wallpaper_seed(),
            ThemeSource::Wallpaper => FALLBACK_SEED,
        };

        Key { seed, variant: scheme, dark, style, opacity: (opacity * 100.0).round() as u8 }
    }

    fn from_key(key: Key) -> Self {
        let opacity = f32::from(key.opacity) / 100.0;
        let colors = generate(key.seed, key.variant, key.dark);
        let colors = match key.style {
            Style::Material => colors.with_opacity(opacity),
            Style::Glass => colors.glass(glass_strength(opacity)),
        };
        Self { c: colors, key }
    }

    /// Rebuilds the colors right away, after a settings change.
    pub fn refresh() {
        let key = Self::current_key();

        if Self::read().key == key {
            return;
        }

        *Self::write() = Self::from_key(key);
    }
}

impl Service for Theme {
    fn new() -> Self {
        Self::from_key(Self::current_key())
    }

    // follows the wallpaper: Palette re-reads the image on its own when the file changes
    fn interval() -> Duration {
        Duration::from_secs(1)
    }

    fn update(&mut self) -> bool {
        let key = Self::current_key();

        if key == self.key {
            return false;
        }

        *self = Self::from_key(key);

        true
    }
}

/// The seed from the wallpaper's colors, which `wallpaper::follow` keeps Palette reading.
fn wallpaper_seed() -> u32 {
    let palette = Palette::read();

    // a nearly grey accent makes a dull scheme, the most common color is then a better seed
    let accent = palette.accent();
    let chosen = if saturation(accent) < 0.12 { palette.dominant() } else { accent };

    to_u32(chosen)
}

fn saturation(color: Color) -> f32 {
    let r = f32::from(color.red()) / 255.0;
    let g = f32::from(color.green()) / 255.0;
    let b = f32::from(color.blue()) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);

    if max <= 0.0 { 0.0 } else { (max - min) / max }
}

/// Reads the wallpaper path from hyprpaper's config: the block syntax (`path = ...`)
/// and the older `wallpaper = monitor, path` line are both understood.
pub fn find_hyprpaper_wallpaper() -> Option<PathBuf> {
    let config = crate::settings::home().join(".config/hypr/hyprpaper.conf");
    let text = fs::read_to_string(config).ok()?;
    parse_hyprpaper(&text).into_iter().find(|path| path.is_file())
}

fn parse_hyprpaper(text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();

    for line in text.lines() {
        let line = line.trim();

        if line.starts_with('#') {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        let value = value.trim();

        let path = match key.trim() {
            "path" => value,
            "wallpaper" => match value.split_once(',') {
                Some((_, path)) => path.trim(),
                None => continue,
            },
            _ => continue,
        };

        if !path.is_empty() {
            found.push(expand_home(path));
        }
    }

    found
}

fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => crate::settings::home().join(rest),
        None => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color.red()) + 0.7152 * channel(color.green()) + 0.0722 * channel(color.blue())
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let (light, dark) = {
            let (x, y) = (luminance(a), luminance(b));
            if x > y { (x, y) } else { (y, x) }
        };
        (light + 0.05) / (dark + 0.05)
    }

    #[test]
    fn every_variant_keeps_text_readable() {
        for (seed, _) in PRESETS {
            for scheme in SchemeVariant::ALL {
                for dark in [true, false] {
                    let c = generate(seed, scheme, dark);
                    assert!(contrast(c.on_surface, c.surface) >= 4.5, "{seed:x} {scheme:?} {dark}");
                    assert!(contrast(c.on_primary, c.primary) >= 3.0, "{seed:x} {scheme:?} {dark}");
                    assert!(
                        contrast(c.on_primary_container, c.primary_container) >= 4.5,
                        "{seed:x} {scheme:?} {dark}"
                    );
                }
            }
        }
    }

    #[test]
    fn opacity_reaches_surfaces_only() {
        let c = generate(0x6750a4, SchemeVariant::TonalSpot, true).with_opacity(0.5);
        assert_eq!(c.surface.alpha(), 128);
        assert_eq!(c.surface_container_highest.alpha(), 128);
        assert_eq!(c.on_surface.alpha(), 255);
        assert_eq!(c.primary.alpha(), 255);
        // a hover tint keeps the surface see-through
        assert_eq!(Colors::layer(c.surface, c.on_surface, 0.08).alpha(), 128);
    }

    // straight color `top` laid over an opaque `bottom`
    fn over(top: Color, bottom: Color) -> Color {
        Color::blend(bottom, Color::rgb(top.red(), top.green(), top.blue()), f32::from(top.alpha()) / 255.0)
    }

    /// The glass face over a backdrop of `gray`, as glass.wgsl veils it at the designed strength.
    fn glass_body(dark: bool, gray: f32) -> Color {
        let (veil_gray, veil) = if dark { (0.03, 0.66) } else { (1.0, 0.62) };
        let value = ((veil_gray * veil + gray * (1.0 - veil)) * 255.0).round() as u8;
        Color::rgb(value, value, value)
    }

    #[test]
    fn glass_text_stays_readable_on_light_and_dark_glass() {
        for dark in [false, true] {
            let c = generate(0x6750a4, SchemeVariant::Vibrant, dark).glass(0.35);
            assert!(c.look.glass() && c.look.dark == dark);
            // over a mid-gray backdrop, on the glass and on its strongest platter
            for body in [glass_body(dark, 0.5), over(c.surface_container_highest, glass_body(dark, 0.5))] {
                assert!(contrast(c.on_surface, body) >= 4.5, "{dark} primary");
                assert!(contrast(over(c.on_surface_variant, body), body) >= 3.0, "{dark} secondary");
            }
            // and over the darkest or brightest backdrop the glass faces
            let worst = glass_body(dark, if dark { 1.0 } else { 0.0 });
            assert!(contrast(c.on_surface, worst) >= 3.0, "{dark} worst");
        }
    }

    #[test]
    fn glass_keeps_accents_and_neutralizes_surfaces() {
        let material = generate(0x0061a4, SchemeVariant::TonalSpot, true);
        let glass = material.glass(0.5);
        assert_eq!(glass.primary, material.primary);
        assert_eq!(glass.secondary_container, material.secondary_container);
        // white platters on dark glass, faint enough to see the glass through
        assert_eq!((glass.surface_container.red(), glass.surface_container.green()), (255, 255));
        assert!(glass.surface_container.alpha() < 40);
        assert!(glass.surface_container_low.alpha() < glass.surface_container_highest.alpha());
        assert_eq!(glass.look.strength, 0.5);
        assert_eq!(glass_strength(0.4), 0.0);
        assert_eq!(glass_strength(1.0), 1.0);
    }

    #[test]
    fn dark_schemes_have_dark_surfaces() {
        let dark = generate(0x0061a4, SchemeVariant::TonalSpot, true);
        let light = generate(0x0061a4, SchemeVariant::TonalSpot, false);
        assert!(luminance(dark.surface) < 0.05);
        assert!(luminance(light.surface) > 0.8);
    }

    #[test]
    fn reads_both_hyprpaper_syntaxes() {
        let text = "# preload = /a.jpg\nwallpaper {\n  monitor =\n  path = /pics/wall.jpg\n}\nwallpaper = DP-1, /pics/other.png\n";
        assert_eq!(
            parse_hyprpaper(text),
            vec![PathBuf::from("/pics/wall.jpg"), PathBuf::from("/pics/other.png")]
        );
    }
}
