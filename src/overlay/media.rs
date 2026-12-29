//! The now playing card (Spotify first, then any player): cover over a blurred copy
//! of itself, seek bar and controls.

use std::time::Duration;

use amane::{
    Center, Color, Column, Image, Padding, Parent, Rectangle, Row, Service, Shadow, Stack,
    Widget, children,
};

use crate::services::now_playing::NowPlaying;
use crate::theme::{Colors, alpha, icons};
use crate::ui;

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 236.0;

pub fn card(t: &Colors) -> Option<Rectangle> {
    let spotify = NowPlaying::read().clone();
    if !spotify.active {
        return None;
    }

    let inner = WIDTH - 32.0;

    let cover: Box<dyn Widget> = match &spotify.art {
        Some(path) => Box::new(
            Rectangle::new()
                .width(104.0)
                .height(104.0)
                .radius(18.0)
                .fill(Image::cover(path.clone()).thumbnail(256, 256))
                .shadow(Shadow::drop(t.shadow).blur(16.0).offset(0.0, 4.0).opacity(0.4)),
        ),
        None => Box::new(
            Rectangle::new()
                .width(104.0)
                .height(104.0)
                .radius(18.0)
                .fill(t.secondary_container)
                .align_child(Center, Center)
                .child(ui::icon(icons::MUSIC_NOTE, 48.0, t.on_secondary_container)),
        ),
    };

    let mut details = children![
        ui::text(spotify.identity.clone(), 12.0, t.primary).elide(),
        ui::strong(spotify.title.clone(), 18.0, t.on_surface).elide(),
        ui::text(spotify.artist.clone(), 14.0, t.on_surface_variant).elide(),
    ];
    if !spotify.album.is_empty() {
        details.push(Box::new(ui::text(spotify.album.clone(), 12.0, t.outline).elide()));
    }

    let top = Row::new(vec![cover, Box::new(Column::new(details).gap(4.0).width(Parent))])
    .gap(16.0)
    .align(Center)
    .width(inner);

    let fraction = if spotify.length.is_zero() {
        0.0
    } else {
        spotify.position.as_secs_f32() / spotify.length.as_secs_f32()
    };

    let seek = ui::slider(inner, 8.0, fraction, t, NowPlaying::seek);
    let times = Row::new(children![
        ui::text(clock(spotify.position), 12.0, t.on_surface_variant),
        ui::grow(),
        ui::text(clock(spotify.length), 12.0, t.on_surface_variant),
    ])
    .width(inner);

    let shuffle_color = if spotify.shuffle { t.primary } else { t.on_surface_variant };
    let (loop_icon, loop_color) = match spotify.loop_status.as_str() {
        "Track" => (icons::REPEAT_ONE, t.primary),
        "Playlist" => (icons::REPEAT, t.primary),
        _ => (icons::REPEAT, t.on_surface_variant),
    };

    let play = if spotify.playing { icons::PAUSE } else { icons::PLAY_ARROW };
    let play_button = {
        let rect = Rectangle::new()
            .width(64.0)
            .height(48.0)
            .radius(if spotify.playing { 16.0 } else { 24.0 })
            .align_child(Center, Center)
            .on_click(|_| NowPlaying::play_pause())
            .child(ui::icon(play, 28.0, t.on_primary_container));
        ui::interactive(rect, "media:play", t.primary_container, t.on_primary_container)
    };

    let mut buttons: Vec<Box<dyn Widget>> = Vec::new();
    if spotify.can_shuffle {
        buttons.push(Box::new(ui::icon_button("media:shuffle", icons::SHUFFLE, 40.0, Color::TRANSPARENT, shuffle_color, |_| {
            NowPlaying::toggle_shuffle()
        })));
    }
    buttons.push(Box::new(ui::icon_button("media:prev", icons::SKIP_PREVIOUS, 44.0, Color::TRANSPARENT, t.on_surface, |_| {
        NowPlaying::previous()
    })));
    buttons.push(Box::new(play_button));
    buttons.push(Box::new(ui::icon_button("media:next", icons::SKIP_NEXT, 44.0, Color::TRANSPARENT, t.on_surface, |_| {
        NowPlaying::next()
    })));
    if spotify.can_loop {
        buttons.push(Box::new(ui::icon_button("media:loop", loop_icon, 40.0, Color::TRANSPARENT, loop_color, |_| NowPlaying::cycle_loop())));
    }
    let controls = Row::new(buttons).gap(12.0).align(Center);

    let body = Column::new(children![
        top,
        Column::new(children![seek, times]).gap(0.0),
        Rectangle::new().width(inner).height(48.0).align_child(Center, Center).child(controls),
    ])
    .gap(10.0);

    let content = Rectangle::new().width(Parent).height(Parent).padding(Padding::from(16.0)).child(body);

    // on glass: the blurred cover lies under the glass, which bends it
    if t.look.glass() {
        let mut layers: Vec<Box<dyn Widget>> = Vec::new();
        let mut glass = ui::glass::material(t, ui::glass::Kind::Panel);
        match &spotify.art {
            Some(path) => layers.push(Box::new(
                Rectangle::new()
                    .width(WIDTH)
                    .height(HEIGHT)
                    .radius(ui::CARD_RADIUS)
                    .fill(Image::cover(path.clone()).thumbnail(160, 160).blurred(24)),
            )),
            None => glass = glass.backdrop(false),
        }
        layers.push(Box::new(
            Rectangle::new().width(WIDTH).height(HEIGHT).radius(ui::CARD_RADIUS).glass(glass).child(content),
        ));
        return Some(
            Rectangle::new()
                .width(WIDTH)
                .height(HEIGHT)
                .on_click(|_| {})
                .child(Stack::new(layers).width(WIDTH).height(HEIGHT)),
        );
    }

    // the cover, blurred and darkened, behind everything
    let backdrop: Box<dyn Widget> = match &spotify.art {
        Some(path) => Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(Image::cover(path.clone()).thumbnail(160, 160).blurred(24))
                .child(Rectangle::new().width(Parent).height(Parent).fill(crate::theme::fade(t.surface_container, 0.78))),
        ),
        None => Box::new(Rectangle::new().width(Parent).height(Parent).fill(t.surface_container)),
    };

    Some(
        Rectangle::new()
            .width(WIDTH)
            .height(HEIGHT)
            .radius(ui::CARD_RADIUS)
            .fill(t.surface_container)
            .border(1.0, alpha(t.outline_variant, 0.5))
            .shadow(Shadow::drop(t.shadow).blur(24.0).offset(0.0, 6.0).opacity(0.35))
            .clip()
            .on_click(|_| {})
            .child(Stack::new(vec![backdrop, Box::new(content)])
            .width(WIDTH)
            .height(HEIGHT)),
    )
}

fn clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
