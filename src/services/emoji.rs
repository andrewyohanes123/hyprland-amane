//! Emoji for the picker: the bundled Unicode list, and color images of each one.
//!
//! amane draws text glyphs in one color, so color emoji are rasterized here with
//! swash from the system's emoji font (Noto Color Emoji's bitmaps) and cached as
//! PNGs. Rendering runs on this service's thread; the picker shows each emoji as
//! soon as its image exists.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use amane::Service;
use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::shape::ShapeContext;

use crate::services::apps_index::shell_quote;
use crate::services::ui_state::Ui;
use crate::settings::{Settings, cache_dir};

const DATA: &str = include_str!("../../assets/emoji.tsv");
const RECENT_LIMIT: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct EmojiEntry {
    pub emoji: &'static str,
    pub group: &'static str,
    pub name: &'static str,
}

/// The picker's tabs: Unicode group, tab icon, label.
pub const GROUPS: [(&str, char, &str); 9] = [
    ("Smileys & Emotion", crate::theme::icons::MOOD, "Smileys"),
    ("People & Body", crate::theme::icons::EMOJI_PEOPLE, "People"),
    ("Animals & Nature", crate::theme::icons::EMOJI_NATURE, "Nature"),
    ("Food & Drink", crate::theme::icons::EMOJI_FOOD_BEVERAGE, "Food"),
    ("Travel & Places", crate::theme::icons::EMOJI_TRANSPORTATION, "Travel"),
    ("Activities", crate::theme::icons::EMOJI_EVENTS, "Activities"),
    ("Objects", crate::theme::icons::EMOJI_OBJECTS, "Objects"),
    ("Symbols", crate::theme::icons::EMOJI_SYMBOLS, "Symbols"),
    ("Flags", crate::theme::icons::EMOJI_FLAGS, "Flags"),
];

pub fn parse(data: &'static str) -> Vec<EmojiEntry> {
    data.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some(EmojiEntry { emoji: fields.next()?, group: fields.next()?, name: fields.next()? })
        })
        .collect()
}

pub fn all() -> &'static [EmojiEntry] {
    static ALL: OnceLock<Vec<EmojiEntry>> = OnceLock::new();
    ALL.get_or_init(|| parse(DATA))
}

/// Emoji whose name has every word of the query.
pub fn search(query: &str) -> Vec<&'static EmojiEntry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    all()
        .iter()
        .filter(|entry| words.iter().all(|word| entry.name.contains(word.as_str())))
        .collect()
}

pub fn by_emoji(emoji: &str) -> Option<&'static EmojiEntry> {
    all().iter().find(|entry| entry.emoji == emoji)
}

/// Types the emoji into whatever had focus before the picker opened, and copies it.
pub fn insert(emoji: &str) {
    let chosen = emoji.to_string();
    Settings::change(move |settings| {
        settings.recent_emoji.retain(|recent| *recent != chosen);
        settings.recent_emoji.insert(0, chosen);
        settings.recent_emoji.truncate(RECENT_LIMIT);
    });
    Ui::close();
    // the picker gives keyboard focus back when it hides, so typing waits a moment
    let quoted = shell_quote(emoji);
    amane::spawn(&format!("wl-copy -- {quoted}; sleep 0.15; wtype -- {quoted}"));
}

#[derive(Default)]
pub struct EmojiImages {
    pub images: HashMap<&'static str, PathBuf>,
    /// Emoji the installed font can't draw, hidden from the picker.
    pub unsupported: HashSet<&'static str>,
}

fn font_path() -> Option<PathBuf> {
    let path = amane::output("fc-match -f '%{file}' 'Noto Color Emoji'");
    let path = PathBuf::from(path.trim());
    path.is_file().then_some(path)
}

fn cache_path(emoji: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    emoji.hash(&mut hasher);
    cache_dir().join("emoji").join(format!("{:016x}.png", hasher.finish()))
}

struct Rasterizer<'a> {
    font: FontRef<'a>,
    shaping: ShapeContext,
    scaling: ScaleContext,
}

impl Rasterizer<'_> {
    /// The single glyph the font uses for this emoji, or `None` when it has none.
    fn glyph(&mut self, emoji: &str) -> Option<u16> {
        let mut shaper = self.shaping.builder(self.font).size(64.0).build();
        shaper.add_str(emoji);
        let mut glyphs = Vec::new();
        shaper.shape_with(|cluster| glyphs.extend(cluster.glyphs.iter().map(|glyph| (glyph.id, glyph.advance))));
        if glyphs.iter().any(|(id, _)| *id == 0) {
            return None;
        }
        // variation selectors and joiners take no space; a sequence the font knows
        // becomes one visible glyph, one it doesn't stays several
        let visible: Vec<u16> = glyphs.into_iter().filter(|(_, advance)| *advance > 0.0).map(|(id, _)| id).collect();
        (visible.len() == 1).then(|| visible[0])
    }

    fn render(&mut self, glyph: u16, path: &PathBuf) -> bool {
        let mut scaler = self.scaling.builder(self.font).size(64.0).build();
        let Some(image) = Render::new(&[Source::ColorBitmap(StrikeWith::BestFit), Source::ColorOutline(0)])
            .render(&mut scaler, glyph)
        else {
            return false;
        };
        if image.content != Content::Color || image.placement.width == 0 || image.placement.height == 0 {
            return false;
        }
        write_png(path, image.placement.width, image.placement.height, &image.data)
    }
}

fn write_png(path: &PathBuf, width: u32, height: u32, rgba: &[u8]) -> bool {
    let Some(folder) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(folder).is_err() {
        return false;
    }
    let partial = path.with_extension("part");
    let written = (|| {
        let file = fs::File::create(&partial).ok()?;
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
        writer.finish().ok()
    })();
    written.is_some() && fs::rename(&partial, path).is_ok()
}

impl Service for EmojiImages {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let Some(path) = font_path() else {
            return;
        };
        let Ok(data) = fs::read(&path) else {
            return;
        };
        let Some(font) = FontRef::from_index(&data, 0) else {
            return;
        };
        let mut rasterizer = Rasterizer { font, shaping: ShapeContext::new(), scaling: ScaleContext::new() };

        // what's cached already shows at once; the rest is drawn in batches
        let mut ready = HashMap::new();
        let mut unsupported = HashSet::new();
        let mut missing = Vec::new();
        for entry in all() {
            match rasterizer.glyph(entry.emoji) {
                None => {
                    unsupported.insert(entry.emoji);
                }
                Some(glyph) => {
                    let file = cache_path(entry.emoji);
                    if file.is_file() {
                        ready.insert(entry.emoji, file);
                    } else {
                        missing.push((entry.emoji, glyph, file));
                    }
                }
            }
        }
        {
            let mut images = EmojiImages::write();
            images.images = ready;
            images.unsupported = unsupported;
        }

        // recent emoji first, then in picker order
        let recent = Settings::read().recent_emoji.clone();
        missing.sort_by_key(|(emoji, _, _)| !recent.iter().any(|item| item == emoji));

        for batch in missing.chunks(64) {
            let mut done = Vec::new();
            for (emoji, glyph, file) in batch {
                if rasterizer.render(*glyph, file) {
                    done.push((*emoji, file.clone()));
                }
            }
            EmojiImages::write().images.extend(done);
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_list_is_complete() {
        let list = all();
        assert!(list.len() > 1800);
        assert_eq!(list[0].emoji, "😀");
        assert_eq!(list[0].name, "grinning face");
        // every group the picker has tabs for is present
        for (group, _, _) in GROUPS {
            assert!(list.iter().any(|entry| entry.group == group), "{group}");
        }
    }

    #[test]
    fn searches_by_words() {
        let found = search("red heart");
        assert!(found.iter().any(|entry| entry.emoji == "❤️"));
        assert!(search("zzzz").is_empty());
    }
}
