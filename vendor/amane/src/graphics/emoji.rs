/*
 * hyprland-shell patch: color emoji inside text
 *
 * letters are drawn one by one from their outlines, which a color emoji font
 * like noto color emoji doesn't have, and an emoji is often several letters:
 * a heart and a variation selector, a hand and a skin tone, people joined
 * into a family, two regional indicators making a flag. text is split into
 * letters and emoji sequences here; a sequence is shaped with the color font
 * into the one picture the font has for it, and drawn as an image. the
 * invisible letters that only steer layout (zero width spaces, direction
 * marks, joiners on their own) take no room instead of showing as boxes
 */

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Arc, OnceLock};

use fontconfig::{CharSet, Fontconfig, Pattern, UnicodeCoverage};
use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, Source, StrikeWith};
use swash::shape::ShapeContext;

use crate::graphics::font::{self, MeasuredLetter};
use crate::graphics::image::Bitmap;

const VARIATION_EMOJI: char = '\u{FE0F}';
const VARIATION_TEXT: char = '\u{FE0E}';
const JOINER: char = '\u{200D}';
const KEYCAP: char = '\u{20E3}';

// a part of a line of text before any font is chosen
#[derive(Debug, PartialEq)]
pub enum Segment<'a> {
    Letter(char),
    Emoji(&'a str),
}

// a part of a line of text, measured at a text size
pub enum Piece {
    Letter(MeasuredLetter),

    // one picture from the color emoji font
    Emoji {
        font: FontRef<'static>,
        id: u16,
        advance: f32,
    },
}

impl Piece {
    pub fn advance(&self) -> f32 {
        match self {
            Piece::Letter(letter) => letter.advance,
            Piece::Emoji { advance, .. } => *advance,
        }
    }
}

// an emoji drawn once at a size: its pixels and where they sit from the pen on the baseline
#[derive(Clone)]
pub struct Picture {
    pub image: Arc<Bitmap>,
    pub left: f32,
    pub top: f32,
}

thread_local! {
    static SHAPING: RefCell<ShapeContext> = RefCell::new(ShapeContext::new());

    // each sequence's glyphs and advances at a size, none when the color font lacks it
    static SHAPED: RefCell<HashMap<(String, u32), Option<Vec<(u16, f32)>>>> =
        RefCell::new(HashMap::new());

    /*
     * never emptied: the gpu knows an image by where it lives, so a picture
     * that was dropped and replaced could be mistaken for the old one
     */
    static PICTURES: RefCell<HashMap<(u64, u16, u32), Option<Picture>>> =
        RefCell::new(HashMap::new());
}

// the pieces of a line, each with the font that draws it and how far it moves the pen
pub fn pieces(font: FontRef<'static>, content: &str, size: f32) -> Vec<Piece> {
    // most text is plain, and needs no look at sequences
    if content.is_ascii() {
        return content
            .chars()
            .map(|letter| Piece::Letter(font::measure_letter(font, letter, size)))
            .collect();
    }

    let mut pieces = Vec::new();

    for segment in split(content) {
        match segment {
            Segment::Letter(letter) => {
                pieces.push(Piece::Letter(font::measure_letter(font, letter, size)));
            }

            Segment::Emoji(sequence) => match shaped(sequence, size) {
                Some((emoji_font, glyphs)) => {
                    for (id, advance) in glyphs {
                        pieces.push(Piece::Emoji {
                            font: emoji_font,
                            id,
                            advance,
                        });
                    }
                }

                // without a color font for it, its first letter shows as text
                None => {
                    if let Some(letter) = sequence.chars().next() {
                        pieces.push(Piece::Letter(font::measure_letter(font, letter, size)));
                    }
                }
            },
        }
    }

    pieces
}

// the emoji's color pixels at a size in pixels, none when the font has no color for it
pub fn picture(font: FontRef<'static>, id: u16, size: f32) -> Option<Picture> {
    let key = (font.key.value(), id, size.to_bits());

    PICTURES.with_borrow_mut(|pictures| {
        pictures
            .entry(key)
            .or_insert_with(|| rasterize(font, id, size))
            .clone()
    })
}

fn rasterize(font: FontRef<'static>, id: u16, size: f32) -> Option<Picture> {
    font::with_context(|context| {
        let mut scaler = context.builder(font).size(size).build();

        let image = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
        ])
        .render(&mut scaler, id)?;

        let placement = image.placement;

        if image.content != Content::Color || placement.width == 0 || placement.height == 0 {
            return None;
        }

        // swash counts top upward from the baseline, amane counts it downward
        Some(Picture {
            image: Arc::new(Bitmap::new(placement.width, placement.height, image.data)),
            left: placement.left as f32,
            top: -placement.top as f32,
        })
    })
}

// the sequence's visible glyphs in the color font, none when it has no picture for all of it
fn shaped(sequence: &str, size: f32) -> Option<(FontRef<'static>, Vec<(u16, f32)>)> {
    let emoji_font = color_font()?;

    let key = (String::from(sequence), size.to_bits());

    let glyphs = SHAPED.with_borrow_mut(|shaped| {
        shaped
            .entry(key)
            .or_insert_with(|| shape(emoji_font, sequence, size))
            .clone()
    })?;

    Some((emoji_font, glyphs))
}

/*
 * swash keeps a variation selector the font has no glyph for as a missing
 * glyph, which also stops the font from joining the sequence (a keycap, a
 * rainbow flag); fonts like noto join them without, so that is tried first
 */
fn shape(font: FontRef<'static>, sequence: &str, size: f32) -> Option<Vec<(u16, f32)>> {
    let bare: String = sequence.chars().filter(|letter| !matches!(*letter, VARIATION_EMOJI | VARIATION_TEXT)).collect();

    shape_exactly(font, &bare, size).or_else(|| shape_exactly(font, sequence, size))
}

fn shape_exactly(font: FontRef<'static>, sequence: &str, size: f32) -> Option<Vec<(u16, f32)>> {
    if sequence.is_empty() {
        return None;
    }

    let mut glyphs = Vec::new();

    SHAPING.with_borrow_mut(|context| {
        let mut shaper = context.builder(font).size(size).build();

        shaper.add_str(sequence);

        shaper.shape_with(|cluster| {
            glyphs.extend(cluster.glyphs.iter().map(|glyph| (glyph.id, glyph.advance)));
        });
    });

    // selectors and joiners the font folds into the picture take no room
    let visible: Vec<(u16, f32)> = glyphs.into_iter().filter(|(_, advance)| *advance > 0.0).collect();

    // a sequence newer than the font still shows, one picture per part
    if visible.is_empty() || visible.iter().any(|(id, _)| *id == 0) {
        return None;
    }

    Some(visible)
}

// the installed color emoji font, looked for once
fn color_font() -> Option<FontRef<'static>> {
    static FOUND: OnceLock<Option<FontRef<'static>>> = OnceLock::new();

    *FOUND.get_or_init(find_color_font)
}

fn find_color_font() -> Option<FontRef<'static>> {
    let fontconfig = Fontconfig::new()?;

    // "emoji" is fontconfig's name for whichever emoji font is preferred
    for family in ["Noto Color Emoji", "Twemoji", "JoyPixels", "emoji"] {
        let mut pattern = Pattern::new(&fontconfig).ok()?;

        let family = CString::new(family).ok()?;

        pattern.add_string(c"family", &family).ok()?;

        let mut charset = CharSet::new(&fontconfig).ok()?;

        charset.add_char('😀').ok()?;

        pattern.add_charset(charset).ok()?;

        let candidates = pattern.sort_fonts(UnicodeCoverage::Trim).ok()?;

        // only the best few matches; opening a font file is slow
        for candidate in candidates.iter().take(3) {
            let Ok(path) = candidate.filename() else {
                continue;
            };

            let index = candidate.face_index().unwrap_or(0) as u32;

            let found = font::load_file(path, index);

            if draws_in_color(found) {
                return Some(found);
            }
        }
    }

    None
}

fn draws_in_color(font: FontRef<'static>) -> bool {
    let id = font.charmap().map('😀');

    id != 0 && rasterize(font, id, 16.0).is_some()
}

/*
 * letters and emoji sequences, in order; letters that only steer layout are
 * left out. a sequence starts with a letter shown as emoji by default, or
 * any letter asking for emoji style with a variation selector or a skin
 * tone, and goes on through selectors, skin tones, keycaps, tags and joiners
 */
pub fn split(content: &str) -> Vec<Segment<'_>> {
    let letters: Vec<(usize, char)> = content.char_indices().collect();

    let letter_at = |index: usize| letters.get(index).map(|(_, letter)| *letter);

    let mut segments = Vec::new();

    let mut index = 0;

    while let Some(letter) = letter_at(index) {
        let next = letter_at(index + 1);

        let emoji = if is_keycap_base(letter) {
            // 1️⃣ is an emoji, a 1 with only a selector is still a 1
            next == Some(KEYCAP)
                || (next == Some(VARIATION_EMOJI) && letter_at(index + 2) == Some(KEYCAP))
        } else if next == Some(VARIATION_TEXT) {
            false
        } else {
            // a selector or skin tone only makes a symbol an emoji, never a word's letter
            let asks = next == Some(VARIATION_EMOJI) || next.is_some_and(is_skin_tone);

            is_emoji(letter) || (asks && !letter.is_alphanumeric() && !letter.is_whitespace())
        };

        if !emoji {
            if !is_invisible(letter) {
                segments.push(Segment::Letter(letter));
            }

            index += 1;

            continue;
        }

        let mut end = index + 1;

        if is_regional_indicator(letter) {
            // two of them make a flag
            if letter_at(end).is_some_and(is_regional_indicator) {
                end += 1;
            }
        } else {
            loop {
                match letter_at(end) {
                    Some(modifier) if is_modifier(modifier) => end += 1,

                    Some(JOINER) if letter_at(end + 1).is_some_and(is_joinable) => end += 2,

                    _ => break,
                }
            }
        }

        let start = letters[index].0;

        let stop = letters.get(end).map_or(content.len(), |(offset, _)| *offset);

        segments.push(Segment::Emoji(&content[start..stop]));

        index = end;
    }

    segments
}

fn is_keycap_base(letter: char) -> bool {
    letter.is_ascii_digit() || letter == '#' || letter == '*'
}

fn is_regional_indicator(letter: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&letter)
}

fn is_skin_tone(letter: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&letter)
}

// letters that change the emoji before them
fn is_modifier(letter: char) -> bool {
    matches!(letter, VARIATION_EMOJI | VARIATION_TEXT | KEYCAP | '\u{E0020}'..='\u{E007F}')
        || is_skin_tone(letter)
}

// what may follow a joiner: another emoji, or a symbol like ♀, ⚕ or ❤
fn is_joinable(letter: char) -> bool {
    is_emoji(letter) || ('\u{2000}'..='\u{2BFF}').contains(&letter)
}

// letters with no look of their own, which only steer how text is laid out
fn is_invisible(letter: char) -> bool {
    matches!(
        letter,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{20E3}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/*
 * letters shown as emoji even without a selector: every pictograph past
 * U+1F000, and the older symbols unicode gives emoji style by default
 */
fn is_emoji(letter: char) -> bool {
    if ('\u{1F000}'..='\u{1FAFF}').contains(&letter) {
        return true;
    }

    matches!(
        letter,
        '\u{231A}'
            | '\u{231B}'
            | '\u{23E9}'..='\u{23EC}'
            | '\u{23F0}'
            | '\u{23F3}'
            | '\u{25FD}'
            | '\u{25FE}'
            | '\u{2614}'
            | '\u{2615}'
            | '\u{2648}'..='\u{2653}'
            | '\u{267F}'
            | '\u{2693}'
            | '\u{26A1}'
            | '\u{26AA}'
            | '\u{26AB}'
            | '\u{26BD}'
            | '\u{26BE}'
            | '\u{26C4}'
            | '\u{26C5}'
            | '\u{26CE}'
            | '\u{26D4}'
            | '\u{26EA}'
            | '\u{26F2}'
            | '\u{26F3}'
            | '\u{26F5}'
            | '\u{26FA}'
            | '\u{26FD}'
            | '\u{2705}'
            | '\u{270A}'
            | '\u{270B}'
            | '\u{2728}'
            | '\u{274C}'
            | '\u{274E}'
            | '\u{2753}'..='\u{2755}'
            | '\u{2757}'
            | '\u{2795}'..='\u{2797}'
            | '\u{27B0}'
            | '\u{27BF}'
            | '\u{2B1B}'
            | '\u{2B1C}'
            | '\u{2B50}'
            | '\u{2B55}'
    )
}

#[cfg(test)]
mod tests {
    use super::Segment::{Emoji, Letter};
    use super::*;

    #[test]
    fn plain_text_is_letters() {
        assert_eq!(split("a b"), vec![Letter('a'), Letter(' '), Letter('b')]);
        assert_eq!(split("é❤"), vec![Letter('é'), Letter('❤')]);
    }

    #[test]
    fn sequences_stay_whole() {
        assert_eq!(split("a😂b"), vec![Letter('a'), Emoji("😂"), Letter('b')]);
        assert_eq!(split("👍🏽"), vec![Emoji("👍🏽")]);
        assert_eq!(split("❤️"), vec![Emoji("❤️")]);
        assert_eq!(split("👨‍👩‍👧"), vec![Emoji("👨‍👩‍👧")]);
        assert_eq!(split("🏳️‍🌈"), vec![Emoji("🏳️‍🌈")]);
        assert_eq!(split("👩‍⚕️"), vec![Emoji("👩‍⚕️")]);
        assert_eq!(split("1️⃣2"), vec![Emoji("1️⃣"), Letter('2')]);
        assert_eq!(split("🏴󠁧󠁢󠁳󠁣󠁴󠁿"), vec![Emoji("🏴󠁧󠁢󠁳󠁣󠁴󠁿")]);
    }

    #[test]
    fn flags_pair_up() {
        assert_eq!(split("🇮🇩🇯"), vec![Emoji("🇮🇩"), Emoji("🇯")]);
    }

    #[test]
    fn text_style_and_invisible_letters() {
        // a text selector keeps the letter as text
        assert_eq!(split("❤︎"), vec![Letter('❤')]);
        // a selector on a plain digit is dropped
        assert_eq!(split("1️"), vec![Letter('1')]);
        // zero width spaces, direction marks and isolates take no room
        assert_eq!(split("\u{2068}Ann\u{2069}\u{200E}\u{200B}!"), vec![Letter('A'), Letter('n'), Letter('n'), Letter('!')]);
        // a joiner with nothing to join is dropped too
        assert_eq!(split("😂\u{200D}"), vec![Emoji("😂")]);
        // a skin tone after a word's letter doesn't swallow the letter
        assert_eq!(split("a🏽"), vec![Letter('a'), Emoji("🏽")]);
    }
}
