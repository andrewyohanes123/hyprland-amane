//! Material 3 building blocks shared by every window: icons, buttons, sliders,
//! switches, chips, cards and list rows.
//!
//! amane rebuilds widgets every frame, so these are plain functions that return
//! widgets. Hover state lives in [`hover`], a static only touched on the drawing
//! thread: a hover handler redraws just the window it happened in.

pub mod hover;
pub mod schemes;

use amane::{
    Align, Button, Center, Color, Column, Full, Padding, Parent, Point, Pointer, Rectangle, Row,
    Scroll, Shadow, Size, Stack, Text, Weight, Widget, children,
};

use crate::theme::{Colors, ICON_FONT, alpha, icons};

pub const CARD_RADIUS: f32 = 24.0;
pub const CARD_PADDING: f32 = 16.0;

/// The fixed size a widget measures to, or `None` when it fills its parent.
pub fn measure(widget: &dyn Widget) -> (Option<f32>, Option<f32>) {
    let fixed = |size: Size| match size {
        Size::Fixed(pixels) => Some(pixels),
        Size::Parent => None,
    };
    (fixed(widget.width()), fixed(widget.height()))
}

pub fn width_of(widget: &dyn Widget) -> f32 {
    measure(widget).0.unwrap_or(0.0)
}

pub fn height_of(widget: &dyn Widget) -> f32 {
    measure(widget).1.unwrap_or(0.0)
}

pub fn text(content: impl Into<String>, size: f32, color: Color) -> Text {
    Text::new(content).size(size).color(color)
}

pub fn strong(content: impl Into<String>, size: f32, color: Color) -> Text {
    Text::new(content).size(size).color(color).weight(Weight::Medium)
}

/// Text centered in `width`, cut off with "…" only when it doesn't fit.
pub fn centered_text(content: impl Into<String>, size: f32, color: Color, width: f32) -> Rectangle {
    let content = content.into();
    let probe = text(content.clone(), size, color);
    let fits = width_of(&probe) <= width;
    let line = if fits { probe } else { text(content, size, color).elide() };
    Rectangle::new().width(width).height(size * 1.4).align_child(Center, Center).child(line)
}

/// An icon centered in a `size` square, so icons of different shapes line up.
pub fn icon(codepoint: char, size: f32, color: Color) -> Rectangle {
    Rectangle::new()
        .width(size)
        .height(size)
        .align_child(Center, Center)
        .child(
            Text::new(codepoint.to_string())
                .font(ICON_FONT)
                .size(size)
                .color(color)
                .tight(),
        )
}

pub fn space(width: f32, height: f32) -> Rectangle {
    Rectangle::new().width(width).height(height)
}

/// Takes all the free width in a row.
pub fn grow() -> Rectangle {
    Rectangle::new().width(Parent).height(1.0)
}

/// A rectangle sized to its child plus padding, with the child centered.
pub fn fit(child: impl Widget + 'static, pad_x: f32, pad_y: f32) -> Rectangle {
    let (width, height) = measure(&child);
    Rectangle::new()
        .width(width.unwrap_or(0.0) + pad_x * 2.0)
        .height(height.unwrap_or(0.0) + pad_y * 2.0)
        .align_child(Center, Center)
        .child(child)
}

/// Gives a rectangle Material's hover state layer, a hand cursor and hover tracking.
pub fn interactive(rect: Rectangle, key: &str, fill: Color, content: Color) -> Rectangle {
    let fill = if hover::is(key) { state_layer(fill, content, 0.08) } else { fill };
    rect.fill(fill).cursor(Pointer).on_hover(hover::track(key))
}

/// `content` laid over `fill` at `amount`; a transparent fill becomes a faint tint.
pub fn state_layer(fill: Color, content: Color, amount: f32) -> Color {
    if fill.alpha() == 0 {
        return alpha(content, amount);
    }
    Colors::layer(fill, content, amount)
}

/// A round icon button, the most common control in the shell.
pub fn icon_button(
    key: &str,
    codepoint: char,
    size: f32,
    fill: Color,
    content: Color,
    on_click: impl Fn(Button) + 'static,
) -> Rectangle {
    let rect = Rectangle::new()
        .width(size)
        .height(size)
        .radius(Full)
        .align_child(Center, Center)
        .on_click(on_click)
        .child(icon(codepoint, size * 0.55, content));
    interactive(rect, key, fill, content)
}

/// A pill button with an optional leading icon and a label.
pub fn pill_button(
    key: &str,
    leading: Option<char>,
    label: &str,
    height: f32,
    fill: Color,
    content: Color,
    on_click: impl Fn(Button) + 'static,
) -> Rectangle {
    let mut parts: Vec<Box<dyn Widget>> = Vec::new();
    if let Some(codepoint) = leading {
        parts.push(Box::new(icon(codepoint, 18.0, content)));
    }
    parts.push(Box::new(strong(label, 14.0, content)));

    let row = Row::new(parts).gap(8.0).align(Center);
    let width = width_of(&row) + height;

    let rect = Rectangle::new()
        .width(width)
        .height(height)
        .radius(Full)
        .align_child(Center, Center)
        .on_click(on_click)
        .child(row);
    interactive(rect, key, fill, content)
}

/// A Material filter/selection chip.
pub fn chip(
    key: &str,
    label: &str,
    selected: bool,
    t: &Colors,
    on_click: impl Fn(Button) + 'static,
) -> Rectangle {
    let (fill, content) = if selected {
        (t.secondary_container, t.on_secondary_container)
    } else {
        (Color::TRANSPARENT, t.on_surface_variant)
    };

    let mut parts: Vec<Box<dyn Widget>> = Vec::new();
    if selected {
        parts.push(Box::new(icon(icons::CHECK, 16.0, content)));
    }
    parts.push(Box::new(strong(label, 13.0, content)));
    let row = Row::new(parts).gap(6.0).align(Center);
    let width = width_of(&row) + 24.0;

    let rect = Rectangle::new()
        .width(width)
        .height(32.0)
        .radius(8.0)
        .align_child(Center, Center)
        .on_click(on_click)
        .child(row);
    let rect = if selected { rect } else { rect.border(1.0, t.outline_variant) };
    interactive(rect, key, fill, content)
}

/// A segmented button row: one segment selected, rounded only at the ends.
pub fn segmented(
    key: &str,
    options: &[(Option<char>, &str)],
    selected: usize,
    width: f32,
    t: &Colors,
    on_select: impl Fn(usize) + Clone + 'static,
) -> Row {
    let count = options.len().max(1);
    let segment = width / count as f32;

    let mut parts: Vec<Box<dyn Widget>> = Vec::new();
    for (index, (leading, label)) in options.iter().enumerate() {
        let chosen = index == selected;
        let (fill, content) = if chosen {
            (t.secondary_container, t.on_secondary_container)
        } else {
            (Color::TRANSPARENT, t.on_surface)
        };

        let mut inner: Vec<Box<dyn Widget>> = Vec::new();
        if chosen {
            inner.push(Box::new(icon(icons::CHECK, 16.0, content)));
        } else if let Some(codepoint) = leading {
            inner.push(Box::new(icon(*codepoint, 16.0, content)));
        }
        inner.push(Box::new(strong(*label, 13.0, content)));

        let mut rect = Rectangle::new()
            .width(segment)
            .height(40.0)
            .border(1.0, t.outline)
            .align_child(Center, Center)
            .child(Row::new(inner).gap(6.0).align(Center));

        if index == 0 {
            rect = rect.radius_top_left(20.0).radius_bottom_left(20.0);
        }
        if index + 1 == count {
            rect = rect.radius_top_right(20.0).radius_bottom_right(20.0);
        }

        let select = on_select.clone();
        let rect = rect.on_click(move |_| select(index));
        parts.push(Box::new(interactive(rect, &format!("{key}:{index}"), fill, content)));
    }

    Row::new(parts)
}

/// A Material 3 switch, 52 by 32.
pub fn switch(key: &str, on: bool, t: &Colors, on_toggle: impl Fn(bool) + 'static) -> Rectangle {
    let (track, border, thumb, thumb_size) = if on {
        (t.primary, t.primary, t.on_primary, 24.0)
    } else {
        (t.surface_container_highest, t.outline, t.outline, 16.0)
    };
    let thumb_size = if hover::is(key) && !on { 20.0 } else { thumb_size };

    let x = if on { 52.0 - 4.0 - thumb_size } else { (32.0 - thumb_size) / 2.0 };
    let y = (32.0 - thumb_size) / 2.0;

    let knob = Rectangle::new()
        .width(thumb_size)
        .height(thumb_size)
        .radius(Full)
        .fill(thumb)
        .translate(x, y);

    Rectangle::new()
        .width(52.0)
        .height(32.0)
        .radius(Full)
        .fill(track)
        .border(2.0, border)
        .cursor(Pointer)
        .on_hover(hover::track(key))
        .on_click(move |_| on_toggle(!on))
        .child(Stack::new(children![knob]).width(52.0).height(32.0))
}

/// A thick Material 3 slider. `value` and the reported value are 0 to 1.
pub fn slider(
    width: f32,
    height: f32,
    value: f32,
    t: &Colors,
    on_change: impl Fn(f32) + Clone + 'static,
) -> Rectangle {
    let value = value.clamp(0.0, 1.0);
    let handle_gap = 4.0;
    let handle = 4.0;

    let active_width = ((width - handle) * value).max(0.0);
    let inactive_x = active_width + handle + handle_gap;

    let active = Rectangle::new()
        .width(active_width.max(height * 0.5))
        .height(height)
        .radius_top_left(height / 2.0)
        .radius_bottom_left(height / 2.0)
        .radius_top_right(4.0)
        .radius_bottom_right(4.0)
        .fill(t.primary);

    let knob = Rectangle::new()
        .width(handle)
        .height(height + 12.0)
        .radius(Full)
        .fill(t.primary)
        .translate((active_width + handle_gap / 2.0 - handle / 2.0).max(0.0), -6.0);

    let inactive = Rectangle::new()
        .width((width - inactive_x).max(0.0))
        .height(height)
        .radius_top_left(4.0)
        .radius_bottom_left(4.0)
        .radius_top_right(height / 2.0)
        .radius_bottom_right(height / 2.0)
        .fill(t.secondary_container)
        .translate(inactive_x.min(width), 0.0);

    let drag = on_change.clone();
    let scroll = on_change;

    Rectangle::new()
        .width(width)
        .height(height + 12.0)
        .padding(Padding { top: 6.0, right: 0.0, bottom: 6.0, left: 0.0 })
        .cursor(Pointer)
        .on_drag(move |point: Point| drag((point.x / width).clamp(0.0, 1.0)))
        .on_scroll(move |step: Scroll| scroll((value - step.y * 0.05).clamp(0.0, 1.0)))
        .child(Stack::new(children![inactive, active, knob]).width(width).height(height))
}

/// A progress bar without input, for battery, disk and the media position.
pub fn progress(width: f32, height: f32, value: f32, fill: Color, track: Color) -> Rectangle {
    let value = value.clamp(0.0, 1.0);
    Rectangle::new()
        .width(width)
        .height(height)
        .radius(Full)
        .fill(track)
        .clip()
        .child(
            Rectangle::new()
                .width((width * value).max(if value > 0.0 { height } else { 0.0 }))
                .height(height)
                .radius(Full)
                .fill(fill),
        )
}

/// A popup surface: rounded, elevated, and it swallows clicks so the backdrop
/// behind it doesn't close it.
pub fn card(t: &Colors, width: f32, child: impl Widget + 'static) -> Rectangle {
    let height = height_of(&child) + CARD_PADDING * 2.0;
    card_sized(t, width, height, child)
}

pub fn card_sized(t: &Colors, width: f32, height: f32, child: impl Widget + 'static) -> Rectangle {
    Rectangle::new()
        .width(width)
        .height(height)
        .radius(CARD_RADIUS)
        .fill(t.surface_container)
        .border(1.0, alpha(t.outline_variant, 0.5))
        .shadow(Shadow::drop(t.shadow).blur(24.0).offset(0.0, 6.0).opacity(0.35))
        .padding(CARD_PADDING)
        .on_click(|_| {})
        .child(child)
}

/// A small header above a group of controls.
pub fn section(label: &str, t: &Colors) -> Text {
    strong(label, 13.0, t.primary)
}

/// A list row: leading icon, title, optional subtitle, and an optional trailing widget.
pub struct ListRow<'a> {
    pub key: String,
    pub width: f32,
    pub leading: Option<char>,
    pub title: &'a str,
    pub subtitle: Option<String>,
    pub selected: bool,
}

impl ListRow<'_> {
    pub fn build(
        self,
        t: &Colors,
        trailing: Option<Box<dyn Widget>>,
        on_click: impl Fn(Button) + 'static,
    ) -> Rectangle {
        let (fill, content) = if self.selected {
            (t.secondary_container, t.on_secondary_container)
        } else {
            (Color::TRANSPARENT, t.on_surface)
        };

        let mut texts = children![strong(self.title, 14.0, content).elide()];
        if let Some(subtitle) = &self.subtitle {
            let faded = if self.selected { content } else { t.on_surface_variant };
            texts.push(Box::new(text(subtitle.clone(), 12.0, faded).elide()));
        }
        let height = if self.subtitle.is_some() { 56.0 } else { 44.0 };

        let mut parts: Vec<Box<dyn Widget>> = Vec::new();
        if let Some(codepoint) = self.leading {
            parts.push(Box::new(icon(codepoint, 22.0, content)));
        }
        parts.push(Box::new(Column::new(texts).gap(2.0).width(Parent)));
        if let Some(trailing) = trailing {
            parts.push(trailing);
        }

        let rect = Rectangle::new()
            .width(self.width)
            .height(height)
            .radius(16.0)
            .padding(Padding { top: 0.0, right: 12.0, bottom: 0.0, left: 12.0 })
            .align_child(Align::Start, Center)
            .on_click(on_click)
            .child(Row::new(parts).gap(12.0).align(Center).width(Parent));
        interactive(rect, &self.key, fill, content)
    }
}

/// A plain row of `count` boxed widgets of fixed `width`, wrapped into lines.
pub fn wrap(items: Vec<Box<dyn Widget>>, per_line: usize, gap: f32) -> Column {
    let per_line = per_line.max(1);
    let mut lines: Vec<Box<dyn Widget>> = Vec::new();
    let mut current: Vec<Box<dyn Widget>> = Vec::new();

    for item in items {
        current.push(item);
        if current.len() == per_line {
            lines.push(Box::new(Row::new(std::mem::take(&mut current)).gap(gap)));
        }
    }
    if !current.is_empty() {
        lines.push(Box::new(Row::new(current).gap(gap)));
    }

    Column::new(lines).gap(gap)
}
