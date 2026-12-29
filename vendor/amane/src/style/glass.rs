use crate::Color;

/*
 * hyprland-shell patch: liquid glass, after rust-glass's Material
 * (https://github.com/MasterKPG/rust-glass, MIT, see LICENSE-rust-glass)
 *
 * the surface is flat in the middle and curves down near its outline; light
 * through the curve bends towards the middle, so the edge shows what is behind
 * from further inside. Lengths are in logical pixels. Start from a preset and
 * change what you need.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    // how far the curved edge bends what is behind towards the middle, and how wide that edge is
    pub(crate) refraction: f32,
    pub(crate) depth: f32,

    // a bend the other way, in a thin ring right at the outline
    pub(crate) outer_refraction: f32,
    pub(crate) outer_depth: f32,

    // separation of colors at the edge, as a part of the bend
    pub(crate) dispersion: f32,

    pub(crate) blur: f32,

    // the range what is behind is squeezed into, darkest and brightest, on light and on dark glass
    pub(crate) light_range: (f32, f32),
    pub(crate) dark_range: (f32, f32),

    pub(crate) saturation: f32,

    // the bright edge that catches the light, its width, and the part of it that shows all around
    pub(crate) rim: f32,
    pub(crate) rim_width: f32,
    pub(crate) rim_base: f32,

    // the thin dark line just inside the outline
    pub(crate) dark_edge: f32,

    // light from around the glass spilling onto its edge
    pub(crate) light_spill: f32,

    // glow on the side away from the light, shade on the side facing it
    pub(crate) inner_glow: f32,
    pub(crate) inner_shadow: f32,

    pub(crate) shadow: f32,
    pub(crate) shadow_radius: f32,
    pub(crate) shadow_y: f32,

    // how much of the light through the glass colors its shadow, 0 is grey
    pub(crate) shadow_tint: f32,

    // how much the strength setting changes this glass; 0 for glass that must stay clear
    pub(crate) tint_response: f32,

    // 0 is light glass with dark text on it, 1 dark glass with light text
    pub(crate) darkness: f32,

    // from clear (0) over the preset's own look (0.35) to frosted (1)
    pub(crate) strength: f32,

    // colored glass, the alpha is how strong the color is
    pub(crate) tint: Color,

    // an even brightening, for hover and press
    pub(crate) brightness: f32,

    // false when the window has drawn nothing behind the glass, which skips copying it
    pub(crate) backdrop: bool,

    // how far the shape runs past the rectangle, top, right, bottom, left
    pub(crate) bleed: [f32; 4],

    // where the light comes from, in radians clockwise from straight above
    pub(crate) light: f32,
}

// the strength at which a preset looks as designed
pub(crate) const PRESET_STRENGTH: f32 = 0.35;

impl Glass {
    // controls and bars, readable over anything
    pub const fn regular() -> Self {
        Self {
            refraction: 17.0,
            depth: 13.0,
            outer_refraction: 3.0,
            outer_depth: 4.0,
            dispersion: 0.10,
            blur: 4.2,
            light_range: (0.62, 1.0),
            // hyprland-shell patch: darker than rust-glass's (0.06, 0.52)
            dark_range: (0.02, 0.36),
            saturation: 1.45,
            rim: 0.75,
            rim_width: 0.8,
            rim_base: 0.34,
            dark_edge: 0.22,
            light_spill: 0.18,
            inner_glow: 0.16,
            inner_shadow: 0.05,
            shadow: 0.16,
            shadow_radius: 16.0,
            shadow_y: 6.0,
            shadow_tint: 0.35,
            tint_response: 1.0,
            darkness: 0.0,
            strength: PRESET_STRENGTH,
            tint: Color::TRANSPARENT,
            brightness: 0.0,
            backdrop: true,
            bleed: [0.0; 4],
            light: -0.3,
        }
    }

    // clear glass that stays see-through, for controls over pictures
    pub const fn clear() -> Self {
        let regular = Self::regular();

        Self {
            refraction: 24.0,
            depth: 18.0,
            outer_refraction: 4.0,
            outer_depth: 4.0,
            dispersion: 0.20,
            blur: 0.5,
            light_range: (0.10, 1.0),
            dark_range: (0.04, 0.92),
            saturation: 1.25,
            rim: 0.85,
            inner_glow: 0.12,
            inner_shadow: 0.07,
            ..regular
        }
    }

    // menus, sheets, windows and panels: thicker, with a deeper shadow and softer light
    pub const fn thick() -> Self {
        let regular = Self::regular();

        Self {
            refraction: 34.0,
            depth: 26.0,
            outer_refraction: 4.0,
            outer_depth: 5.0,
            dispersion: 0.10,
            blur: 11.0,
            light_range: (0.68, 1.0),
            // hyprland-shell patch: darker than rust-glass's (0.09, 0.44)
            dark_range: (0.02, 0.30),
            saturation: 1.6,
            shadow: 0.26,
            shadow_radius: 34.0,
            shadow_y: 14.0,
            light_spill: 0.26,
            inner_glow: 0.10,
            ..regular
        }
    }

    // a clear lens, like the thumb of a switch or slider
    pub const fn lens() -> Self {
        let regular = Self::regular();

        Self {
            refraction: 20.0,
            depth: 9.4,
            outer_refraction: 6.0,
            outer_depth: 1.6,
            dispersion: 0.17,
            blur: 0.0,
            light_range: (0.15, 1.0),
            dark_range: (0.06, 1.0),
            saturation: 1.06,
            rim: 1.0,
            rim_width: 0.75,
            rim_base: 0.06,
            dark_edge: 0.92,
            light_spill: 0.0,
            inner_glow: 0.20,
            inner_shadow: 0.09,
            shadow: 0.17,
            shadow_radius: 9.0,
            shadow_y: 5.0,
            shadow_tint: 0.95,
            tint_response: 0.0,
            ..regular
        }
    }

    pub fn dark(mut self, dark: bool) -> Self {
        self.darkness = if dark { 1.0 } else { 0.0 };

        self
    }

    // from clear (0) over the preset's own look (0.35) to frosted (1)
    pub fn strength(mut self, strength: f32) -> Self {
        self.strength = strength.clamp(0.0, 1.0);

        self
    }

    pub fn tint(mut self, color: impl Into<Color>) -> Self {
        self.tint = color.into();

        self
    }

    pub fn brightness(mut self, amount: f32) -> Self {
        self.brightness = amount.clamp(0.0, 1.0);

        self
    }

    // false when nothing is drawn behind the glass in this window, which saves a copy of it
    pub fn backdrop(mut self, backdrop: bool) -> Self {
        self.backdrop = backdrop;

        self
    }

    // the shape runs this far past the rectangle on each side, so those edges never show
    pub fn bleed(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.bleed = [top, right, bottom, left];

        self
    }

    pub fn shadow(mut self, opacity: f32) -> Self {
        self.shadow = opacity.max(0.0);

        self
    }

    // how soft the shadow is and how far it falls, for glass with little room around it
    pub fn shadow_shape(mut self, radius: f32, y: f32) -> Self {
        self.shadow_radius = radius.max(0.0);
        self.shadow_y = y;

        self
    }

    pub fn shadow_scale(mut self, scale: f32) -> Self {
        self.shadow *= scale.max(0.0);

        self
    }

    pub fn blur(mut self, radius: f32) -> Self {
        self.blur = radius.max(0.0);

        self
    }

    pub fn refraction(mut self, amount: f32, depth: f32) -> Self {
        self.refraction = amount.max(0.0);
        self.depth = depth.max(0.1);

        self
    }

    pub fn rim(mut self, strength: f32) -> Self {
        self.rim = strength.max(0.0);

        self
    }

    pub fn dispersion(mut self, amount: f32) -> Self {
        self.dispersion = amount.max(0.0);

        self
    }

    // radians clockwise from straight above
    pub fn light(mut self, angle: f32) -> Self {
        self.light = angle;

        self
    }
}

impl Default for Glass {
    fn default() -> Self {
        Self::regular()
    }
}
