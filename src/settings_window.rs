//! "Shell Settings": a normal app window for every setting the shell has.
//! Changes apply live; the file is saved shortly after the last change.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use amane::{
    Center, Color, Column, Full, Image, Key, Padding, Parent, Rectangle, Row, ScrollArea,
    Service, TextInput, Widget, Window, children, close_window, open_window, window_size,
};

use crate::services::hypr::Hypr;
use crate::services::ui_state::{Panel, Ui};
use crate::services::wallpapers::Wallpapers;
use crate::settings::{BarItem, Settings, Style, ThemeSource, TileKind, WallpaperFit};
use crate::theme::{Colors, Theme, icons};
use crate::ui;
use crate::wallpaper;

const RAIL: f32 = 232.0;
const PAGES: [(char, &str); 6] = [
    (icons::ACCOUNT_CIRCLE, "Profile"),
    (icons::PALETTE, "Appearance"),
    (icons::TUNE, "Bar"),
    (icons::WALLPAPER, "Wallpaper"),
    (icons::LOCK, "Lock screen"),
    (icons::DESKTOP_WINDOWS, "Desktop"),
];
/// One scroll position per page.
const SCROLLS: [&str; 6] =
    ["settings:page:0", "settings:page:1", "settings:page:2", "settings:page:3", "settings:page:4", "settings:page:5"];
/// Thumbnails are decoded from full images, so the grid grows in steps.
const GRID_STEP: usize = 24;

/// The page shown; a Service, so opening on a page also redraws an open window.
struct Page(usize);

impl Service for Page {
    fn new() -> Self {
        Self(0)
    }

    fn interval() -> std::time::Duration {
        std::time::Duration::from_secs(3600)
    }
}
/// Which monitor the wallpaper grid sets; `None` is every monitor.
static TARGET: Mutex<Option<String>> = Mutex::new(None);
static SHOWN: AtomicUsize = AtomicUsize::new(GRID_STEP);
/// Whether the lock screen uses its own image (the grid then picks it).
static LOCK_CUSTOM: AtomicBool = AtomicBool::new(false);
static HEX: Mutex<String> = Mutex::new(String::new());
static NAME: Mutex<String> = Mutex::new(String::new());

pub fn open() {
    LOCK_CUSTOM.store(Settings::read().lock.wallpaper.is_some(), Ordering::Relaxed);
    open_window("settings", view);
}

/// Opens on a page by name ("appearance", "bar", "wallpaper", "lock", "desktop").
pub fn open_on(page: &str) {
    let wanted = page.to_lowercase();
    if let Some(index) = PAGES.iter().position(|(_, label)| label.to_lowercase().starts_with(&wanted)) {
        Page::write().0 = index;
    }
    open();
}

fn target() -> Option<String> {
    TARGET.lock().ok().and_then(|target| target.clone())
}

fn view() -> Window {
    let t = Theme::read().c;
    let page = Page::read().0.min(PAGES.len() - 1);

    let (mut width, mut height) = window_size();
    if width <= 0.0 || height <= 0.0 {
        (width, height) = (920.0, 640.0);
    }
    let content = (width - RAIL - 64.0).clamp(360.0, 860.0);

    let body: Column = match page {
        0 => profile(&t, content),
        1 => appearance(&t, content),
        2 => bar(&t, content),
        3 => wallpapers(&t, content),
        4 => lock_screen(&t, content),
        _ => desktop(&t, content),
    };

    let header = ui::strong(PAGES[page].1, 26.0, t.on_surface);
    let page_column = Column::new(vec![Box::new(header), Box::new(body)]).gap(20.0).width(content);

    // a sheet of glass past every edge, so only its veil shows, or a nearly solid surface
    let background = Rectangle::new().width(Parent).height(Parent);
    let background = if t.look.glass() {
        background.glass(ui::glass::material(&t, ui::glass::Kind::Panel).bleed(40.0, 40.0, 40.0, 40.0).shadow(0.0))
    } else {
        background.fill(Color::rgba(t.surface.red(), t.surface.green(), t.surface.blue(), t.surface.alpha().max(235)))
    };

    Window::new()
        .title("Shell Settings")
        .size(920.0, 640.0)
        .resizable(true)
        .on_key(|key| {
            if key == Key::Escape {
                close_window("settings");
            }
        })
        .child(
            background.child(Row::new(children![
                rail(&t, page, height),
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .padding(Padding { top: 28.0, right: 32.0, bottom: 0.0, left: 32.0 })
                    .child(ScrollArea::new(SCROLLS[page], Column::new(vec![Box::new(page_column), Box::new(ui::space(1.0, 32.0))])).width(Parent).height(Parent)),
            ])),
        )
}

fn rail(t: &Colors, page: usize, height: f32) -> Rectangle {
    let mut items: Vec<Box<dyn Widget>> = vec![Box::new(
        Row::new(children![ui::icon(icons::SETTINGS, 26.0, t.primary), ui::strong("Settings", 18.0, t.on_surface)])
            .gap(12.0)
            .align(Center),
    ), Box::new(ui::space(1.0, 12.0))];

    for (index, (codepoint, label)) in PAGES.iter().enumerate() {
        let chosen = index == page;
        let (fill, content) = if chosen { (t.secondary_container, t.on_secondary_container) } else { (Color::TRANSPARENT, t.on_surface_variant) };
        let rect = Rectangle::new()
            .width(RAIL - 32.0)
            .height(48.0)
            .radius(Full)
            .padding(Padding { top: 0.0, right: 16.0, bottom: 0.0, left: 16.0 })
            .align_child(amane::Start, Center)
            .on_click(move |_| Page::write().0 = index)
            .child(Row::new(children![ui::icon(*codepoint, 22.0, content), ui::strong(*label, 14.0, content)]).gap(14.0).align(Center));
        items.push(Box::new(ui::interactive(rect, &format!("settings:nav:{index}"), fill, content)));
    }

    Rectangle::new()
        .width(RAIL)
        .height(height)
        .fill(t.surface_container_low)
        .padding(Padding { top: 24.0, right: 16.0, bottom: 16.0, left: 16.0 })
        .child(Column::new(items).gap(4.0))
}

/// A titled card holding a group of settings.
pub fn group(t: &Colors, title: &str, width: f32, rows: Vec<Box<dyn Widget>>) -> Rectangle {
    let inner = width - 40.0;
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(ui::section(title, t))];
    children.extend(rows);
    let column = Column::new(children).gap(16.0).width(inner);
    Rectangle::new()
        .width(width)
        .height(ui::height_of(&column) + 40.0)
        .radius(24.0)
        .fill(t.surface_container)
        .padding(20.0)
        .child(column)
}

/// A setting: title and explanation on the left, its control on the right.
fn setting(t: &Colors, title: &str, detail: &str, width: f32, control: Box<dyn Widget>) -> Row {
    let control_width = ui::width_of(control.as_ref());
    let text_width = (width - control_width - 16.0).max(120.0);
    let mut lines: Vec<Box<dyn Widget>> = vec![Box::new(ui::strong(title, 15.0, t.on_surface))];
    if !detail.is_empty() {
        let probe = ui::text(detail, 12.5, t.on_surface_variant).wrap().max_lines(2);
        let height = probe.height_in(text_width);
        lines.push(Box::new(Rectangle::new().width(text_width).height(height).child(probe)));
    }
    Row::new(vec![Box::new(Column::new(lines).gap(3.0).width(text_width)), Box::new(ui::grow()), control]).align(Center).width(width)
}

fn set_name(text: &str) {
    let name = text.trim().to_string();
    Settings::change(move |settings| settings.profile.name = (!name.is_empty()).then_some(name));
    TextInput::set_text("settings:name", "");
    if let Ok(mut typed) = NAME.lock() {
        typed.clear();
    }
}

fn set_picture(path: &str) {
    let path = path.trim().replacen('~', &crate::settings::home().to_string_lossy(), 1);
    if !crate::profile::is_picture(std::path::Path::new(&path)) {
        return;
    }
    Settings::change(move |settings| settings.profile.picture = Some(path));
    TextInput::set_text("settings:picture", "");
}

fn profile(t: &Colors, width: f32) -> Column {
    let inner = width - 40.0;
    let profile = Settings::read().profile.clone();
    let name = crate::profile::display_name(&profile);

    let source = match (&profile.picture, crate::profile::picture(&profile)) {
        (Some(chosen), Some(shown)) if shown.to_string_lossy() == *chosen => chosen.clone(),
        (_, Some(shown)) => format!("From the system: {}", shown.display()),
        (_, None) => String::from("No picture, so your initial is shown"),
    };
    let header = Row::new(vec![
        Box::new(crate::profile::raised_avatar(t, &profile, 112.0)) as Box<dyn Widget>,
        Box::new(
            Column::new(vec![
                Box::new(ui::strong(name.clone(), 26.0, t.on_surface)) as Box<dyn Widget>,
                Box::new(ui::text(format!("@{}", crate::profile::username()), 15.0, t.on_surface_variant)),
                Box::new(ui::space(1.0, 6.0)),
                Box::new(Rectangle::new().width(inner - 112.0 - 24.0).height(18.0).child(ui::text(source, 12.0, t.outline).elide())),
            ])
            .gap(2.0),
        ),
    ])
    .gap(24.0)
    .align(Center);

    let name_field = Rectangle::new()
        .width(220.0)
        .height(40.0)
        .radius(Full)
        .fill(t.surface_container_highest)
        .padding(Padding { top: 10.0, right: 16.0, bottom: 10.0, left: 16.0 })
        .child(
            TextInput::new("settings:name")
                .placeholder(name)
                .size(14.0)
                .color(t.on_surface)
                .width(Parent)
                .on_change(|text| {
                    if let Ok(mut typed) = NAME.lock() {
                        *typed = text;
                    }
                })
                .on_submit(|text| set_name(&text)),
        );
    let name_row = Row::new(children![
        name_field,
        ui::pill_button("settings:name:save", Some(icons::CHECK), "Save", 40.0, t.secondary_container, t.on_secondary_container, |_| {
            let typed = NAME.lock().map(|typed| typed.clone()).unwrap_or_default();
            set_name(&typed);
        }),
    ])
    .gap(8.0)
    .align(Center);

    let path_field = Rectangle::new()
        .width(inner)
        .height(44.0)
        .radius(Full)
        .fill(t.surface_container_highest)
        .padding(Padding { top: 12.0, right: 18.0, bottom: 12.0, left: 18.0 })
        .child(
            Row::new(children![
                ui::icon(icons::ADD_A_PHOTO, 18.0, t.on_surface_variant),
                TextInput::new("settings:picture")
                    .placeholder("Path to a PNG or JPEG picture, then Enter")
                    .size(14.0)
                    .color(t.on_surface)
                    .width(Parent)
                    .on_submit(|text| set_picture(&text)),
            ])
            .gap(10.0)
            .align(Center)
            .width(Parent),
        );

    let mut picture_rows: Vec<Box<dyn Widget>> = vec![
        Box::new(
            ui::text("Shown on the bar, the session dialog and the lock screen. Pick one from your pictures folder, or type a path.", 13.0, t.on_surface_variant)
                .wrap()
                .max_lines(2),
        ),
        Box::new(path_field),
    ];
    if profile.picture.is_some() {
        picture_rows.push(Box::new(ui::pill_button("settings:picture:remove", Some(icons::HIDE_IMAGE), "Remove picture", 40.0, Color::TRANSPARENT, t.error, |_| {
            Settings::change(|settings| settings.profile.picture = None)
        })));
    }
    picture_rows.push(Box::new(image_grid(t, inner, profile.picture.as_deref(), |path| set_picture(&path))));

    Column::new(vec![
        Box::new(group(t, "You", width, vec![
            Box::new(header),
            Box::new(setting(t, "Display name", "Leave it empty to use the name from your system account", inner, Box::new(name_row))),
        ])),
        Box::new(group(t, "Picture", width, picture_rows)),
    ])
    .gap(16.0)
}

fn appearance(t: &Colors, width: f32) -> Column {
    let inner = width - 40.0;
    let settings = Settings::read().clone();

    let hex_field = Rectangle::new()
        .width(150.0)
        .height(40.0)
        .radius(Full)
        .fill(t.surface_container_highest)
        .padding(Padding { top: 10.0, right: 16.0, bottom: 10.0, left: 16.0 })
        .child(
            TextInput::new("settings:hex")
                .placeholder(match settings.theme_source {
                    ThemeSource::Seed(seed) => format!("#{seed:06x}"),
                    ThemeSource::Wallpaper => String::from("#6750a4"),
                })
                .size(14.0)
                .color(t.on_surface)
                .width(Parent)
                .on_change(|text| {
                    if let Ok(mut hex) = HEX.lock() {
                        *hex = text;
                    }
                })
                .on_submit(|text| apply_hex(&text)),
        );
    let custom = Row::new(children![
        hex_field,
        ui::pill_button("settings:hex:apply", Some(icons::CHECK), "Use", 40.0, t.secondary_container, t.on_secondary_container, |_| {
            let text = HEX.lock().map(|hex| hex.clone()).unwrap_or_default();
            apply_hex(&text);
        }),
    ])
    .gap(8.0)
    .align(Center);

    let style = settings.style;
    let styles: Vec<(Option<char>, &str)> = Style::ALL.iter().map(|style| (None, style.label())).collect();
    let chosen = Style::ALL.iter().position(|option| *option == style).unwrap_or(0);
    let style_picker = ui::segmented("settings:style", &styles, chosen, inner, t, |index| {
        Settings::change(|settings| settings.style = Style::ALL[index]);
    });

    let opacity = staged::opacity().unwrap_or(settings.opacity);
    let transparency = Row::new(children![
        ui::slider(inner - 72.0, 16.0, (opacity - 0.4) / 0.6, t, |value| {
            staged::set_opacity(((0.4 + value * 0.6) * 100.0).round() / 100.0);
        }),
        Rectangle::new().width(56.0).height(24.0).align_child(amane::End, Center).child(ui::strong(format!("{}%", (opacity * 100.0).round()), 14.0, t.on_surface)),
    ])
    .gap(16.0)
    .align(Center)
    .width(inner);

    Column::new(vec![
        Box::new(group(t, "Color scheme", width, vec![
            Box::new(ui::schemes::picker_with(t, inner, false)),
            Box::new(setting(t, "Custom color", "Any hex color as the seed for the scheme", inner, Box::new(custom))),
        ])),
        Box::new(group(t, "Style", width, vec![
            Box::new(ui::text("Glass bends and lights what is behind the bar, popups and tiles. Material draws them as solid, tinted surfaces.", 13.0, t.on_surface_variant).wrap().max_lines(2)),
            Box::new(style_picker),
        ])),
        Box::new(group(t, if style == Style::Glass { "Glass" } else { "Transparency" }, width, vec![
            Box::new(ui::text(
                if style == Style::Glass {
                    "From clear glass to frosted glass, for the bar, popups, panels, tiles and the lock screen."
                } else {
                    "How see-through the bar, popups, panels, tiles and the lock screen are."
                },
                13.0,
                t.on_surface_variant,
            )),
            Box::new(transparency),
        ])),
    ])
    .gap(16.0)
}

fn apply_hex(text: &str) {
    let hex = text.trim().trim_start_matches('#');
    let Ok(seed) = u32::from_str_radix(hex, 16) else {
        return;
    };
    if hex.len() != 6 {
        return;
    }
    Settings::change(move |settings| settings.theme_source = ThemeSource::Seed(seed));
    TextInput::set_text("settings:hex", "");
}

/// A switch for each of these bar items.
fn bar_items(t: &Colors, title: &str, width: f32, items: &[BarItem]) -> Rectangle {
    let shown = Settings::read().bar.clone();
    let rows = items
        .iter()
        .map(|&item| {
            let detail = match item {
                BarItem::Workspaces => "The workspaces on that screen; scroll to switch",
                BarItem::App => "The app and window title on that screen",
                BarItem::Media => "Only while a player is open",
                BarItem::Clock => "Opens the calendar",
                BarItem::Tray => "Icons of apps running in the background",
                BarItem::Temperature => "Only when there is a sensor",
                BarItem::Bluetooth => "Only when there is an adapter",
                BarItem::Sound => "Volume and devices; scroll to change the volume",
                BarItem::Network => "Adapters and Wi-Fi",
                BarItem::Battery => "Only on computers with a battery",
                BarItem::Notifications => "Opens the notification center",
                BarItem::Profile => "Your picture and name; opens the session dialog",
                BarItem::Power => "Performance mode, reboot and shut down",
            };
            let switch = ui::switch(&format!("settings:bar:{item:?}"), shown.shows(item), t, move |on| {
                Settings::change(move |settings| settings.bar.show(item, on))
            });
            Box::new(setting(t, item.label(), detail, width - 40.0, Box::new(switch))) as Box<dyn Widget>
        })
        .collect();
    group(t, title, width, rows)
}

fn bar(t: &Colors, width: f32) -> Column {
    let inner = width - 40.0;
    let settings = Settings::read().clone();
    let spacing = staged::spacing().unwrap_or(settings.bar.spacing);

    let slider = Column::new(children![
        ui::slider(inner, 16.0, (spacing - 4.0) / 16.0, t, |value| {
            staged::set_spacing((4.0 + value * 16.0).round());
        }),
        Row::new(children![
            ui::text("Compact", 12.0, t.on_surface_variant),
            ui::grow(),
            ui::strong(format!("{spacing:.0} px"), 12.0, t.on_surface),
            ui::grow(),
            ui::text("Spacious", 12.0, t.on_surface_variant),
        ])
        .width(inner),
    ])
    .gap(6.0);

    Column::new(vec![
        Box::new(group(t, "Style", width, vec![
            Box::new(setting(
                t,
                "Floating bar",
                "A rounded bar with space around it, instead of a strip along the top edge",
                inner,
                Box::new(ui::switch("settings:floating", settings.bar.floating, t, |on| Settings::change(move |settings| settings.bar.floating = on))),
            )),
            Box::new(setting(
                t,
                "Show on hover in fullscreen",
                "Move the pointer to the top edge to see the bar over a fullscreen app",
                inner,
                Box::new(ui::switch("settings:peek", settings.bar.peek_fullscreen, t, |on| {
                    Settings::change(move |settings| settings.bar.peek_fullscreen = on)
                })),
            )),
        ])),
        Box::new(group(t, "Spacing", width, vec![
            Box::new(ui::text("Room between and inside the bar's items. The bar updates when you let go.", 13.0, t.on_surface_variant)),
            Box::new(slider),
        ])),
        Box::new(bar_items(t, "Left side", width, &BarItem::LEFT)),
        Box::new(bar_items(t, "Middle", width, &BarItem::MIDDLE)),
        Box::new(bar_items(t, "Right side", width, &BarItem::RIGHT)),
    ])
    .gap(16.0)
}

/// A grid of the folder's images; `selected` is outlined, `pick` gets the clicked path.
fn image_grid(t: &Colors, width: f32, selected: Option<&str>, pick: impl Fn(String) + Clone + 'static) -> Column {
    let images: Vec<PathBuf> = Wallpapers::read().images.clone();
    let shown = SHOWN.load(Ordering::Relaxed);
    let tile = (172.0, 97.0);
    let gap = 10.0;
    let per_line = ((width + gap) / (tile.0 + gap)).floor().max(1.0) as usize;
    let tile_width = (width - gap * (per_line as f32 - 1.0)) / per_line as f32;
    let tile_height = (tile_width * 9.0 / 16.0).round();

    let cells: Vec<Box<dyn Widget>> = images
        .iter()
        .take(shown)
        .map(|path| {
            let text = path.to_string_lossy().into_owned();
            let chosen = selected == Some(text.as_str());
            let pick = pick.clone();
            let picked = text.clone();
            let ring = if chosen { t.primary } else if ui::hover::is(&format!("settings:img:{text}")) { t.outline } else { Color::TRANSPARENT };
            Box::new(
                Rectangle::new()
                    .width(tile_width)
                    .height(tile_height)
                    .radius(14.0)
                    .fill(t.surface_container_highest)
                    .border(3.0, ring)
                    .padding(3.0)
                    .cursor(amane::Pointer)
                    .on_hover(ui::hover::track(&format!("settings:img:{text}")))
                    .on_click(move |_| pick(picked.clone()))
                    .child(Rectangle::new().width(Parent).height(Parent).radius(11.0).fill(Image::cover(path.clone()).thumbnail(344, 194))),
            ) as Box<dyn Widget>
        })
        .collect();

    let mut parts: Vec<Box<dyn Widget>> = Vec::new();
    if images.is_empty() {
        parts.push(Box::new(ui::text("No PNG or JPEG images in this folder.", 13.0, t.on_surface_variant)));
    } else {
        parts.push(Box::new(ui::wrap(cells, per_line, gap)));
    }
    if images.len() > shown {
        let more = images.len() - shown;
        parts.push(Box::new(ui::pill_button("settings:more", Some(icons::EXPAND_MORE), &format!("Show more ({more})"), 40.0, t.secondary_container, t.on_secondary_container, |_| {
            SHOWN.fetch_add(GRID_STEP, Ordering::Relaxed);
        })));
    }
    Column::new(parts).gap(12.0)
}

fn folder_field(t: &Colors, inner: f32, folder: &str) -> Rectangle {
    Rectangle::new()
        .width(inner)
        .height(44.0)
        .radius(Full)
        .fill(t.surface_container_highest)
        .padding(Padding { top: 12.0, right: 18.0, bottom: 12.0, left: 18.0 })
        .child(
            Row::new(children![
                ui::icon(icons::FOLDER, 18.0, t.on_surface_variant),
                TextInput::new("settings:folder")
                    .placeholder(format!("{folder}  (type a folder and press Enter)"))
                    .size(14.0)
                    .color(t.on_surface)
                    .width(Parent)
                    .on_submit(|text| {
                        let folder = text.trim().replacen('~', &crate::settings::home().to_string_lossy(), 1);
                        if std::path::Path::new(&folder).is_dir() {
                            SHOWN.store(GRID_STEP, Ordering::Relaxed);
                            Settings::change(move |settings| settings.wallpaper.folder = folder);
                            TextInput::set_text("settings:folder", "");
                        }
                    }),
            ])
            .gap(10.0)
            .align(Center)
            .width(Parent),
        )
}

fn wallpapers(t: &Colors, width: f32) -> Column {
    let inner = width - 40.0;
    let settings = Settings::read().clone();
    let monitors = Hypr::read().monitors.clone();
    let target = target();

    let current = match &target {
        Some(monitor) => wallpaper::path_for(&settings.wallpaper, monitor),
        None => settings.wallpaper.path.clone(),
    };

    let preview_height = (inner * 9.0 / 16.0).min(260.0);
    let preview_width = preview_height * 16.0 / 9.0;
    let preview: Box<dyn Widget> = match &current {
        Some(path) => Box::new(
            Rectangle::new()
                .width(preview_width)
                .height(preview_height)
                .radius(20.0)
                .fill(t.surface_container_highest)
                .clip()
                .child(Rectangle::new().width(Parent).height(Parent).fill(wallpaper::fill(path, settings.wallpaper.fit).thumbnail(960, 540))),
        ),
        None => Box::new(
            Rectangle::new()
                .width(preview_width)
                .height(preview_height)
                .radius(20.0)
                .fill(t.surface_container_highest)
                .align_child(Center, Center)
                .child(ui::text("No wallpaper yet. Pick one below.", 14.0, t.on_surface_variant)),
        ),
    };

    // which monitor the grid sets
    let mut targets: Vec<Box<dyn Widget>> = vec![Box::new(ui::chip("settings:target:all", "All monitors", target.is_none(), t, |_| {
        if let Ok(mut target) = TARGET.lock() {
            *target = None;
        }
    }))];
    for monitor in &monitors {
        let name = monitor.clone();
        let own = settings.wallpaper.per_monitor.contains_key(monitor);
        let label = if own { format!("{monitor} •") } else { monitor.clone() };
        targets.push(Box::new(ui::chip(&format!("settings:target:{monitor}"), &label, target.as_deref() == Some(monitor.as_str()), t, move |_| {
            if let Ok(mut target) = TARGET.lock() {
                *target = Some(name.clone());
            }
        })));
    }
    if let Some(monitor) = target.clone().filter(|monitor| settings.wallpaper.per_monitor.contains_key(monitor)) {
        targets.push(Box::new(ui::pill_button("settings:target:clear", Some(icons::CLOSE), "Use the shared wallpaper", 32.0, Color::TRANSPARENT, t.primary, move |_| {
            let monitor = monitor.clone();
            Settings::change(move |settings| {
                settings.wallpaper.per_monitor.remove(&monitor);
            });
        })));
    }

    let fit_index = WallpaperFit::ALL.iter().position(|fit| *fit == settings.wallpaper.fit).unwrap_or(0);
    let fits: Vec<(Option<char>, &str)> = WallpaperFit::ALL.iter().map(|fit| (None, fit.label())).collect();
    let fit = ui::segmented("settings:fit", &fits, fit_index, 300.0, t, |index| {
        let fit = WallpaperFit::ALL[index];
        Settings::change(move |settings| settings.wallpaper.fit = fit);
    });

    let grid_target = target.clone();
    let grid = image_grid(t, inner, current.as_deref(), move |path| wallpaper::set(&path, grid_target.as_deref()));

    Column::new(vec![
        Box::new(group(t, "Current wallpaper", width, vec![
            Box::new(Rectangle::new().width(inner).height(preview_height).align_child(Center, Center).child(Row::new(vec![preview]))),
            Box::new(Row::new(targets).gap(8.0).align(Center)),
            Box::new(setting(t, "Fit", "How the image fills the screen", inner, Box::new(fit))),
        ])),
        Box::new(group(t, "Library", width, vec![Box::new(folder_field(t, inner, &settings.wallpaper.folder)), Box::new(grid)])),
    ])
    .gap(16.0)
}

fn lock_screen(t: &Colors, width: f32) -> Column {
    let inner = width - 40.0;
    let settings = Settings::read().clone();
    let custom = LOCK_CUSTOM.load(Ordering::Relaxed);

    let mut picture: Vec<Box<dyn Widget>> = vec![Box::new(ui::segmented(
        "settings:lockwall",
        &[(Some(icons::WALLPAPER), "Same as desktop"), (Some(icons::IMAGE), "Its own image")],
        usize::from(custom),
        360.0,
        t,
        |index| {
            LOCK_CUSTOM.store(index == 1, Ordering::Relaxed);
            if index == 0 {
                Settings::change(|settings| settings.lock.wallpaper = None);
            }
        },
    ))];
    if custom {
        picture.push(Box::new(image_grid(t, inner, settings.lock.wallpaper.as_deref(), |path| {
            Settings::change(move |settings| settings.lock.wallpaper = Some(path));
        })));
    }

    let buttons = Row::new(children![
        ui::pill_button("settings:lock:preview", Some(icons::OPEN_IN_NEW), "Preview", 40.0, t.secondary_container, t.on_secondary_container, |_| {
            Ui::toggle_focused(Panel::LockPreview);
        }),
        ui::pill_button("settings:lock:now", Some(icons::LOCK), "Lock now", 40.0, t.primary, t.on_primary, |_| crate::lock::lock()),
    ])
    .gap(10.0);

    Column::new(vec![
        Box::new(group(t, "Lock screen", width, vec![
            Box::new(setting(t, "Now playing", "Show the current song with playback controls", inner, Box::new(ui::switch("settings:lock:media", settings.lock.show_media, t, |on| {
                Settings::change(move |settings| settings.lock.show_media = on)
            })))),
            Box::new(setting(t, "24-hour clock", "Show 21:30 instead of 9:30", inner, Box::new(ui::switch("settings:lock:24h", settings.lock.clock_24h, t, |on| {
                Settings::change(move |settings| settings.lock.clock_24h = on)
            })))),
        ])),
        Box::new(group(t, "Background", width, picture)),
        Box::new(group(t, "Try it", width, vec![
            Box::new(ui::text(
                "Preview shows the lock screen without locking, and checks your password without unlocking anything. Before the first real lock, log in on a TTY (Ctrl+Alt+F3) so you can get back in if something goes wrong.",
                13.0,
                t.on_surface_variant,
            ).wrap().max_lines(3)),
            Box::new(buttons),
        ])),
    ])
    .gap(16.0)
}

fn desktop(t: &Colors, width: f32) -> Column {
    let inner = width - 40.0;
    let settings = Settings::read().clone();

    let tiles: Vec<Box<dyn Widget>> = TileKind::ALL
        .into_iter()
        .map(|kind| {
            let detail = match kind {
                TileKind::Cpu => "Usage per core and temperature",
                TileKind::Memory => "RAM and swap in use",
                TileKind::Disk => "Space used on each disk",
                TileKind::DiskIo => "Disk reads and writes per second",
                TileKind::Network => "Connection, download and upload speed",
                TileKind::NowPlaying => "Spotify first, otherwise any open player",
                TileKind::Power => "Performance mode, reboot and shut down",
            };
            let switch = ui::switch(&format!("settings:tile:{kind:?}"), crate::desktop::shows(kind), t, move |on| {
                if on {
                    crate::desktop::add_tile(kind);
                } else {
                    crate::desktop::remove_tile(kind);
                }
            });
            Box::new(setting(t, kind.label(), detail, inner, Box::new(switch))) as Box<dyn Widget>
        })
        .collect();

    Column::new(vec![
        Box::new(group(t, "Desktop tiles", width, vec![
            Box::new(setting(t, "Show tiles", "System and media tiles on the desktop", inner, Box::new(ui::switch("settings:tiles", settings.desktop_tiles, t, |on| {
                Settings::change(move |settings| settings.desktop_tiles = on)
            })))),
            Box::new(setting(
                t,
                "Tile layout",
                "Arrange them below, or right-click and drag them on the desktop",
                inner,
                Box::new(ui::pill_button("settings:tiles:reset", Some(icons::GRID_VIEW), "Reset layout", 40.0, t.secondary_container, t.on_secondary_container, |_| {
                    Settings::change(|settings| settings.tiles.clear())
                })),
            )),
        ])) as Box<dyn Widget>,
        Box::new(crate::desktop::editor::section(t, width)),
        Box::new(group(t, "Tiles", width, tiles)),
    ])
    .gap(16.0)
}

/// Slider values on their way to the settings. Dragging changes these at full speed
/// and only redraws this window; a helper thread hands them to the rest of the shell:
/// opacity a few times a second (every window redraws for it), spacing once the drag
/// pauses (a new bar height makes Hyprland re-tile every window).
mod staged {
    use std::sync::{Mutex, OnceLock};
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::settings::Settings;

    const OPACITY_EVERY: Duration = Duration::from_millis(150);
    const SPACING_AFTER: Duration = Duration::from_millis(350);

    #[derive(Default)]
    struct Staged {
        opacity: Option<(f32, Instant)>,
        spacing: Option<(f32, Instant)>,
        opacity_sent: Option<Instant>,
    }

    static STAGED: Mutex<Option<Staged>> = Mutex::new(None);
    static HELPER: OnceLock<()> = OnceLock::new();

    fn with<T>(work: impl FnOnce(&mut Staged) -> T) -> T {
        let mut guard = STAGED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        work(guard.get_or_insert_with(Staged::default))
    }

    pub fn opacity() -> Option<f32> {
        with(|staged| staged.opacity.map(|(value, _)| value))
    }

    pub fn spacing() -> Option<f32> {
        with(|staged| staged.spacing.map(|(value, _)| value))
    }

    pub fn set_opacity(value: f32) {
        with(|staged| staged.opacity = Some((value, Instant::now())));
        start();
    }

    pub fn set_spacing(value: f32) {
        with(|staged| staged.spacing = Some((value, Instant::now())));
        start();
    }

    fn start() {
        HELPER.get_or_init(|| {
            thread::spawn(|| loop {
                thread::sleep(Duration::from_millis(40));
                let (opacity, spacing) = with(|staged| {
                    let opacity_due = staged.opacity.is_some() && staged.opacity_sent.is_none_or(|sent| sent.elapsed() >= OPACITY_EVERY);
                    let opacity = if opacity_due {
                        staged.opacity_sent = Some(Instant::now());
                        // the last value stays shown until the settings have it
                        let (value, changed) = staged.opacity.expect("checked");
                        if changed.elapsed() >= OPACITY_EVERY {
                            staged.opacity = None;
                        }
                        Some(value)
                    } else {
                        None
                    };
                    let spacing = match staged.spacing {
                        Some((value, changed)) if changed.elapsed() >= SPACING_AFTER => {
                            staged.spacing = None;
                            Some(value)
                        }
                        _ => None,
                    };
                    (opacity, spacing)
                });
                if let Some(value) = opacity {
                    Settings::change(move |settings| settings.opacity = value);
                }
                if let Some(value) = spacing {
                    Settings::change(move |settings| settings.bar.spacing = value);
                }
            });
        });
    }
}
