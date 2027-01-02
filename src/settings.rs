//! Everything the user can change from the shell, saved as JSON so it survives restarts.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;
use serde::{Deserialize, Serialize};

/// Where the Material You seed color comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", content = "seed")]
pub enum ThemeSource {
    #[default]
    Wallpaper,
    Seed(u32),
}

/// How the shell's surfaces are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Style {
    /// Liquid glass: bends, blurs and lights what is behind it, in neutral colors.
    #[default]
    Glass,
    /// Material You: solid surfaces tinted by the color scheme.
    Material,
}

impl Style {
    pub const ALL: [Style; 2] = [Style::Glass, Style::Material];

    pub fn label(self) -> &'static str {
        match self {
            Style::Glass => "Glass",
            Style::Material => "Material",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.label().eq_ignore_ascii_case(text.trim()))
    }
}

/// The Material 3 dynamic scheme variants offered in the switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SchemeVariant {
    #[default]
    TonalSpot,
    Vibrant,
    Expressive,
    Fidelity,
    Content,
    Neutral,
    Monochrome,
    Rainbow,
    FruitSalad,
}

impl SchemeVariant {
    pub const ALL: [SchemeVariant; 9] = [
        SchemeVariant::TonalSpot,
        SchemeVariant::Vibrant,
        SchemeVariant::Expressive,
        SchemeVariant::Fidelity,
        SchemeVariant::Content,
        SchemeVariant::Neutral,
        SchemeVariant::Monochrome,
        SchemeVariant::Rainbow,
        SchemeVariant::FruitSalad,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SchemeVariant::TonalSpot => "Tonal spot",
            SchemeVariant::Vibrant => "Vibrant",
            SchemeVariant::Expressive => "Expressive",
            SchemeVariant::Fidelity => "Fidelity",
            SchemeVariant::Content => "Content",
            SchemeVariant::Neutral => "Neutral",
            SchemeVariant::Monochrome => "Monochrome",
            SchemeVariant::Rainbow => "Rainbow",
            SchemeVariant::FruitSalad => "Fruit salad",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let wanted = text.to_lowercase().replace(['-', '_', ' '], "");
        Self::ALL
            .into_iter()
            .find(|variant| variant.label().to_lowercase().replace(' ', "") == wanted)
    }
}

/// Metro-style tile sizes, in grid cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TileSize {
    Small,
    #[default]
    Medium,
    Wide,
    Large,
}

impl TileSize {
    pub const ALL: [TileSize; 4] = [TileSize::Small, TileSize::Medium, TileSize::Wide, TileSize::Large];

    /// Width and height in grid cells.
    pub fn cells(self) -> (u32, u32) {
        match self {
            TileSize::Small => (1, 1),
            TileSize::Medium => (2, 2),
            TileSize::Wide => (4, 2),
            TileSize::Large => (4, 4),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TileSize::Small => "Small",
            TileSize::Medium => "Medium",
            TileSize::Wide => "Wide",
            TileSize::Large => "Large",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileKind {
    Cpu,
    Memory,
    Disk,
    DiskIo,
    Network,
    NowPlaying,
    Power,
}

impl TileKind {
    pub const ALL: [TileKind; 7] =
        [TileKind::Cpu, TileKind::Memory, TileKind::Disk, TileKind::DiskIo, TileKind::Network, TileKind::NowPlaying, TileKind::Power];

    pub fn label(self) -> &'static str {
        match self {
            TileKind::Cpu => "CPU",
            TileKind::Memory => "Memory",
            TileKind::Disk => "Disk usage",
            TileKind::DiskIo => "Disk I/O",
            TileKind::Network => "Network",
            TileKind::NowPlaying => "Now playing",
            TileKind::Power => "Power",
        }
    }

    /// `cpu`, `memory`, `disk`, `diskio`, `network`, `nowplaying`, `power`; also the labels.
    pub fn parse(text: &str) -> Option<Self> {
        let wanted = text.to_lowercase().replace(['-', '_', ' ', '/'], "");
        Self::ALL.into_iter().find(|kind| {
            format!("{kind:?}").to_lowercase() == wanted || kind.label().to_lowercase().replace([' ', '/'], "") == wanted
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileConfig {
    pub kind: TileKind,
    pub size: TileSize,
    /// Top-left grid cell.
    pub column: u32,
    pub row: u32,
}

/// How the wallpaper fills a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WallpaperFit {
    /// Fills the monitor, cutting off what doesn't fit.
    #[default]
    Cover,
    /// Shows the whole image, with bars where it doesn't fill.
    Contain,
    /// Fills the monitor, squashed to fit.
    Stretch,
}

impl WallpaperFit {
    pub const ALL: [WallpaperFit; 3] = [WallpaperFit::Cover, WallpaperFit::Contain, WallpaperFit::Stretch];

    pub fn label(self) -> &'static str {
        match self {
            WallpaperFit::Cover => "Fill",
            WallpaperFit::Contain => "Fit",
            WallpaperFit::Stretch => "Stretch",
        }
    }
}

/// Everything the bar can show, each of which can be switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BarItem {
    Workspaces,
    App,
    Media,
    Clock,
    Tray,
    Temperature,
    Bluetooth,
    Sound,
    Network,
    Battery,
    Notifications,
    Profile,
    Power,
}

impl BarItem {
    pub const LEFT: [BarItem; 3] = [BarItem::Workspaces, BarItem::App, BarItem::Media];
    pub const MIDDLE: [BarItem; 1] = [BarItem::Clock];
    /// From left to right, as the bar shows them.
    pub const RIGHT: [BarItem; 9] = [
        BarItem::Tray,
        BarItem::Temperature,
        BarItem::Bluetooth,
        BarItem::Sound,
        BarItem::Network,
        BarItem::Battery,
        BarItem::Notifications,
        BarItem::Profile,
        BarItem::Power,
    ];

    pub fn all() -> impl Iterator<Item = BarItem> {
        Self::LEFT.into_iter().chain(Self::MIDDLE).chain(Self::RIGHT)
    }

    pub fn label(self) -> &'static str {
        match self {
            BarItem::Workspaces => "Workspaces",
            BarItem::App => "Current app",
            BarItem::Media => "Now playing",
            BarItem::Clock => "Date and time",
            BarItem::Tray => "Tray",
            BarItem::Temperature => "CPU temperature",
            BarItem::Bluetooth => "Bluetooth",
            BarItem::Sound => "Sound",
            BarItem::Network => "Network",
            BarItem::Battery => "Battery",
            BarItem::Notifications => "Notifications",
            BarItem::Profile => "Profile",
            BarItem::Power => "Power",
        }
    }

    /// Its name in `config bar.<name>`: `workspaces`, `app`, `media`, and so on.
    pub fn parse(text: &str) -> Option<Self> {
        Self::all().find(|item| format!("{item:?}").eq_ignore_ascii_case(text))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarSettings {
    /// A rounded bar with a gap around it, instead of a strip along the top edge.
    pub floating: bool,
    /// Space between and inside the bar's items, 4 to 20.
    pub spacing: f32,
    /// Slide the bar down over a fullscreen app when the pointer touches the top edge.
    pub peek_fullscreen: bool,
    /// The items switched off. Stored this way around, an item added by a later
    /// version shows up by itself.
    #[serde(deserialize_with = "readable_items")]
    pub hidden: BTreeSet<BarItem>,
}

impl BarSettings {
    pub fn shows(&self, item: BarItem) -> bool {
        !self.hidden.contains(&item)
    }

    pub fn show(&mut self, item: BarItem, shown: bool) {
        if shown {
            self.hidden.remove(&item);
        } else {
            self.hidden.insert(item);
        }
    }
}

impl Default for BarSettings {
    fn default() -> Self {
        Self { floating: false, spacing: 10.0, peek_fullscreen: true, hidden: BTreeSet::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperSettings {
    /// The image every monitor shows, unless it has its own.
    pub path: Option<String>,
    /// Images for single monitors, by monitor name.
    pub per_monitor: BTreeMap<String, String>,
    pub fit: WallpaperFit,
    /// Where the settings window looks for images.
    pub folder: String,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            path: None,
            per_monitor: BTreeMap::new(),
            fit: WallpaperFit::Cover,
            folder: home().join("Pictures").to_string_lossy().into_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockSettings {
    pub show_media: bool,
    pub clock_24h: bool,
    /// The lock screen's own image; `None` uses the desktop wallpaper.
    pub wallpaper: Option<String>,
}

impl Default for LockSettings {
    fn default() -> Self {
        Self { show_media: true, clock_24h: true, wallpaper: None }
    }
}

/// Who the shell greets: a picture and a name, both optional.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProfileSettings {
    /// A PNG or JPEG; without one the system's (~/.face) or an initial is shown.
    pub picture: Option<String>,
    /// Shown instead of the full name from the system.
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme_source: ThemeSource,
    pub variant: SchemeVariant,
    pub dark: bool,
    pub style: Style,
    /// How opaque every surface is, 0.4 to 1; in the glass style, from clear to frosted glass.
    pub opacity: f32,
    pub do_not_disturb: bool,
    pub profile: ProfileSettings,
    pub bar: BarSettings,
    pub wallpaper: WallpaperSettings,
    pub lock: LockSettings,
    pub desktop_tiles: bool,
    /// Desktop file ids of pinned launcher apps, in order.
    pub pins: Vec<String>,
    /// Tile layouts per monitor name.
    #[serde(deserialize_with = "readable_tiles")]
    pub tiles: BTreeMap<String, Vec<TileConfig>>,
    /// Most recently used emoji first.
    pub recent_emoji: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_source: ThemeSource::Wallpaper,
            variant: SchemeVariant::TonalSpot,
            dark: true,
            style: Style::Glass,
            opacity: 0.94,
            do_not_disturb: false,
            profile: ProfileSettings::default(),
            bar: BarSettings::default(),
            wallpaper: WallpaperSettings::default(),
            lock: LockSettings::default(),
            desktop_tiles: true,
            pins: Vec::new(),
            tiles: BTreeMap::new(),
            recent_emoji: Vec::new(),
        }
    }
}

/// Keeps the tiles this version can read, so a tile kind added by a newer build
/// drops only that tile instead of failing the whole settings file.
fn readable_tiles<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, Vec<TileConfig>>, D::Error> {
    let raw = BTreeMap::<String, Vec<serde_json::Value>>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|(monitor, tiles)| (monitor, tiles.into_iter().filter_map(|tile| serde_json::from_value(tile).ok()).collect()))
        .collect())
}

/// Skips items only a newer build knows, which would otherwise reset the whole bar.
fn readable_items<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<BTreeSet<BarItem>, D::Error> {
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect())
}

/// Reads a settings file. A value this version can't read resets only its own
/// setting, not every setting; the error says what didn't read cleanly.
fn parse(text: &str) -> (Settings, Option<serde_json::Error>) {
    let error = match serde_json::from_str(text) {
        Ok(settings) => return (settings, None),
        Err(error) => error,
    };
    let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(text) else {
        return (Settings::default(), Some(error));
    };
    // every field has a default, so each one can be tried on its own
    let readable: serde_json::Map<String, serde_json::Value> = fields
        .into_iter()
        .filter(|(key, value)| {
            let alone = serde_json::Map::from_iter([(key.clone(), value.clone())]);
            serde_json::from_value::<Settings>(serde_json::Value::Object(alone)).is_ok()
        })
        .collect();
    let settings = serde_json::from_value(serde_json::Value::Object(readable)).unwrap_or_default();
    (settings, Some(error))
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"));
    base.join("hyprland-shell")
}

pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache"));
    base.join("hyprland-shell")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// Part of the settings as a Service of its own, so a window that shows only that
/// part isn't redrawn by every other setting. Reading `Settings` itself redraws a
/// window on any change, which is costly for full-screen windows like the wallpaper.
pub struct Part<T>(pub T);

pub trait SettingsPart: Clone + PartialEq + Send + Sync + Sized + 'static {
    fn take(settings: &Settings) -> Self;
}

impl<T: SettingsPart> Service for Part<T> {
    fn new() -> Self {
        Part(T::take(&Settings::read()))
    }

    fn interval() -> Duration {
        Duration::from_secs(3600)
    }
}

fn sync<T: SettingsPart>(settings: &Settings) {
    let next = T::take(settings);
    if Part::<T>::read().0 != next {
        Part::<T>::write().0 = next;
    }
}

fn sync_parts(settings: &Settings) {
    sync::<WallpaperSettings>(settings);
    sync::<BarPart>(settings);
    sync::<DesktopPart>(settings);
}

impl SettingsPart for WallpaperSettings {
    fn take(settings: &Settings) -> Self {
        settings.wallpaper.clone()
    }
}

/// What the bar shows from the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct BarPart {
    pub bar: BarSettings,
    pub do_not_disturb: bool,
    pub profile: ProfileSettings,
}

impl SettingsPart for BarPart {
    fn take(settings: &Settings) -> Self {
        Self { bar: settings.bar.clone(), do_not_disturb: settings.do_not_disturb, profile: settings.profile.clone() }
    }
}

/// What the desktop tiles show from the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopPart {
    pub shown: bool,
    pub tiles: BTreeMap<String, Vec<TileConfig>>,
}

impl SettingsPart for DesktopPart {
    fn take(settings: &Settings) -> Self {
        Self { shown: settings.desktop_tiles, tiles: settings.tiles.clone() }
    }
}

/// When the last unsaved change happened; the file is written once changes stop.
static UNSAVED: Mutex<Option<Instant>> = Mutex::new(None);
const SAVE_AFTER: Duration = Duration::from_millis(400);

impl Service for Settings {
    fn new() -> Self {
        let path = settings_path();
        let mut settings = match fs::read_to_string(&path) {
            Ok(text) => {
                let (settings, error) = parse(&text);
                if let Some(error) = error {
                    // the next save rewrites the file without what couldn't be read, so keep the original
                    let backup = path.with_extension("json.bak");
                    let _ = fs::write(&backup, &text);
                    eprintln!(
                        "hyprland-shell: some settings in {} can't be read ({error}); the original is kept as {}",
                        path.display(),
                        backup.display()
                    );
                }
                settings
            }
            Err(_) => Settings::default(),
        };
        settings.clamp();
        settings
    }

    // saves a burst of changes (like a slider drag) once, after it ends
    fn listen() {
        loop {
            thread::sleep(Duration::from_millis(150));
            let due = UNSAVED
                .lock()
                .map(|mut unsaved| match *unsaved {
                    Some(changed) if changed.elapsed() >= SAVE_AFTER => {
                        *unsaved = None;
                        true
                    }
                    _ => false,
                })
                .unwrap_or(false);
            if due {
                let snapshot = Settings::read().clone();
                save(&snapshot);
            }
        }
    }
}

impl Settings {
    /// Changes the settings from an input or IPC handler. It applies at once,
    /// reaches the disk shortly after, and re-themes when the colors changed.
    pub fn change(edit: impl FnOnce(&mut Settings)) {
        // edited on a copy first: a change that changes nothing wakes no window
        let mut next = Settings::read().clone();
        edit(&mut next);
        next.clamp();

        if *Settings::read() == next {
            return;
        }
        let before = std::mem::replace(&mut *Settings::write(), next.clone());

        if let Ok(mut unsaved) = UNSAVED.lock() {
            *unsaved = Some(Instant::now());
        }

        sync_parts(&next);

        if before.wallpaper.path != next.wallpaper.path {
            crate::wallpaper::follow(next.wallpaper.path.clone());
        }

        crate::theme::Theme::refresh();
    }

    fn clamp(&mut self) {
        self.opacity = self.opacity.clamp(0.4, 1.0);
        self.bar.spacing = self.bar.spacing.clamp(4.0, 20.0);
    }

    /// `config <key> <value>`, for keybinds and scripts.
    pub fn set(key: &str, value: &str) -> Result<(), String> {
        let flag = || match value {
            "true" | "on" | "yes" | "1" => Ok(true),
            "false" | "off" | "no" | "0" => Ok(false),
            _ => Err(format!("{key} takes true or false")),
        };
        let number = || value.parse::<f32>().map_err(|_| format!("{key} takes a number"));
        match key {
            "bar.floating" => {
                let floating = flag()?;
                Settings::change(|settings| settings.bar.floating = floating);
            }
            "bar.spacing" => {
                let spacing = number()?;
                Settings::change(|settings| settings.bar.spacing = spacing);
            }
            "bar.peek" => {
                let peek = flag()?;
                Settings::change(|settings| settings.bar.peek_fullscreen = peek);
            }
            "opacity" => {
                let opacity = number()?;
                // 70 and 0.7 both mean seventy percent
                let opacity = if opacity > 1.0 { opacity / 100.0 } else { opacity };
                Settings::change(|settings| settings.opacity = opacity);
            }
            "dark" => {
                let dark = flag()?;
                Settings::change(|settings| settings.dark = dark);
            }
            "style" => {
                let style = Style::parse(value).ok_or_else(|| String::from("style takes glass or material"))?;
                Settings::change(|settings| settings.style = style);
            }
            "desktop_tiles" => {
                let shown = flag()?;
                Settings::change(|settings| settings.desktop_tiles = shown);
            }
            "lock.show_media" => {
                let shown = flag()?;
                Settings::change(|settings| settings.lock.show_media = shown);
            }
            "lock.clock_24h" => {
                let hours = flag()?;
                Settings::change(|settings| settings.lock.clock_24h = hours);
            }
            "wallpaper.fit" => {
                let fit = WallpaperFit::ALL
                    .into_iter()
                    .find(|fit| fit.label().eq_ignore_ascii_case(value) || format!("{fit:?}").eq_ignore_ascii_case(value))
                    .ok_or_else(|| String::from("wallpaper.fit takes fill, fit or stretch"))?;
                Settings::change(|settings| settings.wallpaper.fit = fit);
            }
            _ => {
                if let Some(item) = key.strip_prefix("bar.").and_then(BarItem::parse) {
                    let shown = flag()?;
                    Settings::change(|settings| settings.bar.show(item, shown));
                    return Ok(());
                }
                let items: Vec<String> = BarItem::all().map(|item| format!("bar.{item:?}").to_lowercase()).collect();
                return Err(format!(
                    "keys: bar.floating, bar.spacing, bar.peek, {}, opacity, dark, style, desktop_tiles, lock.show_media, lock.clock_24h, wallpaper.fit",
                    items.join(", ")
                ));
            }
        }
        Ok(())
    }
}

fn save(settings: &Settings) {
    let path = settings_path();

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let Ok(text) = serde_json::to_string_pretty(settings) else {
        return;
    };

    // written next to the old file and renamed over it, so a crash never leaves half a file
    let partial = path.with_extension("json.part");
    if fs::write(&partial, text).is_ok() {
        let _ = fs::rename(partial, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_missing_fields() {
        let settings: Settings = serde_json::from_str(r#"{"dark": false}"#).unwrap();
        assert!(!settings.dark);
        assert_eq!(settings.variant, SchemeVariant::TonalSpot);

        let mut changed = settings.clone();
        changed.theme_source = ThemeSource::Seed(0x6750a4);
        let text = serde_json::to_string(&changed).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, changed);
    }

    #[test]
    fn old_files_get_new_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"dark": true, "pins": ["firefox.desktop"]}"#).unwrap();
        assert_eq!(settings.bar, BarSettings::default());
        assert_eq!(settings.profile, ProfileSettings::default());
        assert!(settings.lock.show_media);
        assert!(settings.desktop_tiles);
        assert_eq!(settings.pins, vec![String::from("firefox.desktop")]);

        let mut wild: Settings = serde_json::from_str(r#"{"opacity": 0.05, "bar": {"spacing": 99}}"#).unwrap();
        wild.clamp();
        assert_eq!(wild.opacity, 0.4);
        assert_eq!(wild.bar.spacing, 20.0);
    }

    #[test]
    fn unknown_tile_kinds_drop_only_that_tile() {
        let text = r#"{
            "pins": ["firefox.desktop"],
            "profile": {"name": "Me"},
            "tiles": {"DP-1": [
                {"kind": "Cpu", "size": "Small", "column": 0, "row": 0},
                {"kind": "Weather", "size": "Small", "column": 1, "row": 0}
            ]}
        }"#;
        let (settings, error) = parse(text);
        assert!(error.is_none());
        assert_eq!(settings.pins, vec![String::from("firefox.desktop")]);
        assert_eq!(settings.profile.name.as_deref(), Some("Me"));
        let tiles = &settings.tiles["DP-1"];
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].kind, TileKind::Cpu);
    }

    #[test]
    fn a_bad_value_resets_only_its_setting() {
        let text = r#"{"opacity": "x", "dark": false, "pins": ["firefox.desktop"], "profile": {"name": "Me"}}"#;
        let (settings, error) = parse(text);
        assert!(error.is_some());
        assert_eq!(settings.opacity, Settings::default().opacity);
        assert!(!settings.dark);
        assert_eq!(settings.pins, vec![String::from("firefox.desktop")]);
        assert_eq!(settings.profile.name.as_deref(), Some("Me"));

        let (settings, error) = parse("not json");
        assert!(error.is_some());
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn bar_items_show_unless_hidden() {
        // settings from before there were switches show everything
        let (settings, error) = parse(r#"{"bar": {"floating": true}}"#);
        assert!(error.is_none());
        assert!(BarItem::all().all(|item| settings.bar.shows(item)));

        // an unknown item resets neither the others nor the rest of the bar
        let (mut settings, error) = parse(r#"{"bar": {"floating": true, "hidden": ["Sound", "Weather"]}}"#);
        assert!(error.is_none());
        assert!(settings.bar.floating);
        assert_eq!(settings.bar.hidden, BTreeSet::from([BarItem::Sound]));

        settings.bar.show(BarItem::Clock, false);
        settings.bar.show(BarItem::Sound, true);
        let (again, _) = parse(&serde_json::to_string(&settings).unwrap());
        assert!(!again.bar.shows(BarItem::Clock) && again.bar.shows(BarItem::Sound));
    }

    #[test]
    fn parses_bar_items() {
        for item in BarItem::all() {
            assert_eq!(BarItem::parse(&format!("{item:?}").to_lowercase()), Some(item));
        }
        assert_eq!(BarItem::all().count(), 13);
        // these are settings of the bar itself
        for key in ["floating", "spacing", "peek"] {
            assert_eq!(BarItem::parse(key), None);
        }
    }

    #[test]
    fn parses_tile_kinds() {
        assert_eq!(TileKind::parse("nowplaying"), Some(TileKind::NowPlaying));
        assert_eq!(TileKind::parse("now-playing"), Some(TileKind::NowPlaying));
        assert_eq!(TileKind::parse("diskio"), Some(TileKind::DiskIo));
        assert_eq!(TileKind::parse("Disk I/O"), Some(TileKind::DiskIo));
        assert_eq!(TileKind::parse("ram"), None);
        for kind in TileKind::ALL {
            assert_eq!(TileKind::parse(&format!("{kind:?}")), Some(kind));
        }
    }

    #[test]
    fn glass_is_the_style_for_files_from_before_styles() {
        let settings: Settings = serde_json::from_str(r#"{"dark": true, "opacity": 0.53}"#).unwrap();
        assert_eq!(settings.style, Style::Glass);
        assert_eq!(settings.opacity, 0.53);

        let (settings, error) = parse(r#"{"style": "Paper", "dark": false}"#);
        assert!(error.is_some());
        assert_eq!(settings.style, Style::Glass);
        assert!(!settings.dark);

        assert_eq!(Style::parse("material"), Some(Style::Material));
        assert_eq!(Style::parse(" Glass "), Some(Style::Glass));
        assert_eq!(Style::parse("paper"), None);
    }

    #[test]
    fn parses_variant_names() {
        assert_eq!(SchemeVariant::parse("tonal-spot"), Some(SchemeVariant::TonalSpot));
        assert_eq!(SchemeVariant::parse("Fruit Salad"), Some(SchemeVariant::FruitSalad));
        assert_eq!(SchemeVariant::parse("nope"), None);
    }
}
