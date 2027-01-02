//! The top bar, one per monitor: workspaces, the app on this monitor and what's
//! playing (Spotify first) on the left, the clock in the middle, tray and status indicators on the right.
//!
//! Every size comes from [`BarMetrics`], built from the spacing setting; the bar is
//! either docked along the top edge or floating with a gap around it. Over a
//! fullscreen app, which covers it, [`peek`] slides a copy down from the top edge.

mod left;
pub mod peek;
mod right;

use amane::{
    Center, Color, Full, Layer, LayerWindow, Monitor, Padding, Parent, Rectangle, Row, Service, Shadow, Stack,
    Vertical, Widget, Zone, children,
};

use crate::services::clock::{CalendarPage, Clock};
use crate::services::ui_state::{Panel, Ui};
use crate::settings::{BarItem, BarPart, BarSettings, Part};
use crate::theme::{Colors, Theme, alpha};
use crate::ui;
use crate::ui::glass::Kind;

/// Sizes of everything in the bar, from the spacing setting `s` (4 to 20).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarMetrics {
    pub floating: bool,
    pub spacing: f32,
    /// Height of each rounded group of items.
    pub island: f32,
    /// Height of the visible bar.
    pub bar: f32,
    /// Between islands.
    pub gap: f32,
    /// Inside an island, left and right of its content.
    pub pad: f32,
    /// Between the bar's ends and the first and last island.
    pub edge: f32,
    /// Between items inside one island.
    pub inner_gap: f32,
    /// Gap above and beside a floating bar.
    pub inset: f32,
    /// Smaller gap below a floating bar, between it and the windows.
    pub inset_bottom: f32,
    /// Inside a floating section, between its rounded edge and its islands.
    pub section_pad: f32,
    /// Height of the bar's window, which other windows stay out of.
    pub window: f32,
}

impl BarMetrics {
    pub fn from(bar: &BarSettings) -> Self {
        let s = bar.spacing;
        let floating = bar.floating;
        let island = (30.0 + 0.6 * s).round();
        let bar = island + s;
        let inset = if floating { s } else { 0.0 };
        let inset_bottom = if floating { (s * 0.4).round().max(3.0) } else { 0.0 };
        Self {
            floating,
            spacing: s,
            island,
            bar,
            gap: s,
            pad: s + 4.0,
            edge: s + 2.0,
            inner_gap: (0.6 * s).round(),
            inset,
            inset_bottom,
            section_pad: ((bar - island) / 2.0).round(),
            window: bar + inset + inset_bottom,
        }
    }

    pub fn current() -> Self {
        Self::from(&Part::<BarPart>::read().0.bar)
    }

    /// Where the first island starts, from the monitor's edge.
    pub fn start(&self) -> f32 {
        if self.floating { self.inset + self.section_pad } else { self.edge }
    }
}

/// Where a popup should hang from, measured while laying out the bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Anchor {
    /// Left edge of the popup, from the monitor's left edge.
    Left(f32),
    /// Right edge of the popup, from the monitor's right edge.
    Right(f32),
    Center,
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let t = Theme::read().c;
    let m = BarMetrics::current();

    LayerWindow::new()
        .width(Full)
        .height(m.window)
        .align_vertical(Vertical::Top)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("hs-bar")
        .child(content(&t, &m, monitor))
}

/// Everything the bar draws, filling its window: docked or floating, with the gap
/// around a floating bar. The peek window over fullscreen apps draws it too.
fn content(t: &Colors, m: &BarMetrics, monitor: &Monitor) -> Rectangle {
    let bar = Part::<BarPart>::read().0.bar.clone();
    let left = left::islands(t, m, &bar, monitor);
    let right = right::islands(t, m, &bar, monitor);
    let clock = bar.shows(BarItem::Clock).then(|| clock(t, m, &monitor.name));
    let row = |islands: Vec<Box<dyn Widget>>| Row::new(islands).gap(m.gap).align(Center);

    let content: Box<dyn Widget> = if m.floating {
        // three floating islands: left, center and right, each on its own surface,
        // or none when every item in it is switched off
        let side = |islands: Vec<Box<dyn Widget>>| if islands.is_empty() { ui::space(0.0, m.bar) } else { section(t, m, row(islands)) };
        let sides = Row::new(children![side(left), ui::grow(), side(right)]).width(Parent).align(Center);
        let mut layers = children![sides];
        if let Some(clock) = clock {
            let middle = Rectangle::new().width(Parent).height(m.bar).align_child(Center, Center);
            layers.push(Box::new(middle.child(section(t, m, clock))));
        }
        Box::new(Stack::new(layers).width(Parent).height(m.bar))
    } else {
        let sides = Row::new(children![row(left), ui::grow(), row(right)]).width(Parent).align(Center);
        let mut layers = children![Rectangle::new().width(Parent).height(Parent).align_child(Center, Center).child(sides)];
        if let Some(clock) = clock {
            layers.push(Box::new(Rectangle::new().width(Parent).height(Parent).align_child(Center, Center).child(clock)));
        }
        let content = Stack::new(layers).width(Parent).height(Parent);
        let bar = Rectangle::new()
            .width(Parent)
            .height(m.bar)
            .padding(Padding { top: 0.0, right: m.edge, bottom: 0.0, left: m.edge })
            .align_child(Center, Center)
            .child(content);
        if t.look.glass() {
            // runs past the screen's top and sides, so only its lower edge catches the light
            let glass = glass(t).bleed(40.0, 40.0, 0.0, 40.0).shadow(0.0);
            Box::new(bar.glass(glass))
        } else {
            Box::new(bar.fill(t.surface))
        }
    };

    Rectangle::new()
        .width(Parent)
        .height(Parent)
        .padding(Padding { top: m.inset, right: m.inset, bottom: m.inset_bottom, left: m.inset })
        .child(Row::new(vec![content]).width(Parent))
}

/// The bar's glass: no copy of what is behind it, which a client can't read when it
/// is other apps, so Hyprland's blur of the `hs-bar` layer shows through instead.
fn glass(t: &Colors) -> amane::Glass {
    ui::glass::material(t, Kind::Bar).backdrop(false)
}

/// One floating section of the bar: a rounded surface around a group of islands, a
/// capsule of glass in the glass style.
fn section(t: &Colors, m: &BarMetrics, child: impl Widget + 'static) -> Rectangle {
    let width = ui::width_of(&child) + m.section_pad * 2.0;
    let rect = Rectangle::new().width(width).height(m.bar).radius(Full).align_child(Center, Center).child(child);

    if t.look.glass() {
        // the window leaves only a few pixels under the bar for its shadow
        return rect.glass(glass(t).shadow_shape(m.inset_bottom + 2.0, 1.0));
    }
    rect.fill(t.surface)
        .border(1.0, alpha(t.outline_variant, 0.45))
        .shadow(Shadow::drop(t.shadow).blur(m.inset_bottom + 3.0).offset(0.0, 1.0).opacity(0.3))
}

/// The resting fill of an island: none on glass, where the bar's glass is the surface.
pub fn island_fill(t: &Colors) -> Color {
    if t.look.glass() { Color::TRANSPARENT } else { t.surface_container }
}

/// A rounded group of bar items on a raised surface, `pad` wide on each side.
pub fn island_with(t: &Colors, m: &BarMetrics, child: impl Widget + 'static, pad: f32) -> Rectangle {
    let width = ui::width_of(&child) + pad * 2.0;
    Rectangle::new()
        .width(width)
        .height(m.island)
        .radius(Full)
        .fill(island_fill(t))
        .align_child(Center, Center)
        .child(child)
}

pub fn island(t: &Colors, m: &BarMetrics, child: impl Widget + 'static) -> Rectangle {
    island_with(t, m, child, m.pad)
}

/// Opens or closes a popup from the bar on this monitor.
pub fn toggle(panel: Panel, monitor: &str, anchor: Anchor) {
    if panel == Panel::Calendar {
        CalendarPage::reset();
    }
    crate::overlay::set_anchor(monitor, anchor);
    Ui::toggle(panel, monitor);
}

fn clock(t: &Colors, m: &BarMetrics, monitor: &str) -> Rectangle {
    let now = Clock::read().now;
    let open = Ui::read().is_open(&Panel::Calendar, monitor);

    let content = Row::new(children![
        ui::text(now.format("%a, %-d %b").to_string(), 14.0, t.on_surface_variant),
        Rectangle::new().width(4.0).height(4.0).radius(Full).fill(t.outline),
        ui::strong(now.format("%H:%M").to_string(), 15.0, t.on_surface),
    ])
    .gap(m.inner_gap + 4.0)
    .align(Center);

    let key = format!("bar:clock:{monitor}");
    let monitor = monitor.to_string();
    let fill = if open { t.secondary_container } else { island_fill(t) };
    let rect = island(t, m, content).on_click(move |_| toggle(Panel::Calendar, &monitor, Anchor::Center));
    ui::interactive(rect, &key, fill, t.on_surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(spacing: f32, floating: bool) -> BarMetrics {
        BarMetrics::from(&BarSettings { spacing, floating, ..BarSettings::default() })
    }

    #[test]
    fn spacing_scales_everything() {
        let compact = with(4.0, false);
        let roomy = with(20.0, false);
        assert!(compact.island < roomy.island && compact.bar < roomy.bar && compact.pad < roomy.pad);
        // the default is roomier than the first version's fixed 34 px islands
        assert!(with(10.0, false).island >= 36.0);
        assert_eq!(compact.window, compact.bar);
    }

    #[test]
    fn floating_keeps_a_smaller_gap_below() {
        let docked = with(10.0, false);
        let floating = with(10.0, true);
        assert_eq!(floating.bar, docked.bar);
        assert_eq!(floating.inset, 10.0);
        assert!(floating.inset_bottom < floating.inset && floating.inset_bottom >= 3.0);
        assert_eq!(floating.window, docked.bar + floating.inset + floating.inset_bottom);
        // the first island sits inside its section, which sits inside the gap
        assert_eq!(floating.start(), floating.inset + floating.section_pad);
    }
}
