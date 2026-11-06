//! Clipboard history from cliphist. The list is read when the history opens and
//! again whenever cliphist's database changes while it's open; image entries get
//! a decoded copy in the cache so they can be shown as thumbnails.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime};

use amane::Service;

use crate::services::apps_index::shell_quote;
use crate::services::ui_state::{Panel, Ui};
use crate::settings::{cache_dir, home};

/// How many image entries near the top get a thumbnail.
const THUMBNAILS: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub struct ClipEntry {
    pub id: u64,
    /// The line as cliphist printed it, which `cliphist delete` takes back.
    pub line: String,
    pub preview: String,
    /// For images: format and size, like ("png", "1920x1080").
    pub image: Option<(String, String)>,
    pub thumbnail: Option<PathBuf>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Clipboard {
    pub entries: Vec<ClipEntry>,
    pub loaded: bool,
}

/// Parses one `cliphist list` line: `ID<TAB>preview`.
pub fn parse_line(line: &str) -> Option<ClipEntry> {
    let (id, preview) = line.split_once('\t')?;
    let id = id.trim().parse().ok()?;

    // images look like "[[ binary data 23 KiB png 100x200 ]]"
    let image = preview
        .strip_prefix("[[ binary data ")
        .and_then(|rest| rest.strip_suffix(" ]]"))
        .map(|rest| {
            let words: Vec<&str> = rest.split_whitespace().collect();
            let format = words.get(2).copied().unwrap_or("png").to_string();
            let size = words.get(3).copied().unwrap_or_default().to_string();
            (format, size)
        });

    Some(ClipEntry { id, line: line.to_string(), preview: preview.to_string(), image, thumbnail: None })
}

fn database() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"));
    base.join("cliphist").join("db")
}

fn modified() -> Option<SystemTime> {
    fs::metadata(database()).and_then(|metadata| metadata.modified()).ok()
}

impl Clipboard {
    fn load(previous: &Clipboard) -> Clipboard {
        let output = amane::output("cliphist list");
        let mut entries: Vec<ClipEntry> = output.lines().filter_map(parse_line).collect();

        let folder = cache_dir().join("clipboard");
        let _ = fs::create_dir_all(&folder);

        for entry in entries.iter_mut().filter(|entry| entry.image.is_some()).take(THUMBNAILS) {
            // reuse what the previous load decoded
            if let Some(old) = previous.entries.iter().find(|old| old.id == entry.id)
                && old.thumbnail.is_some() {
                    entry.thumbnail = old.thumbnail.clone();
                    continue;
                }
            let extension = match entry.image.as_ref().map(|(format, _)| format.as_str()) {
                Some("jpeg") | Some("jpg") => "jpg",
                Some("svg") | Some("svg+xml") => "svg",
                _ => "png",
            };
            let path = folder.join(format!("{}.{extension}", entry.id));
            if !path.is_file() {
                let command = format!("cliphist decode {} > {}", entry.id, shell_quote(&path.to_string_lossy()));
                amane::output(&command);
            }
            if path.is_file() && fs::metadata(&path).map(|metadata| metadata.len() > 0).unwrap_or(false) {
                entry.thumbnail = Some(path);
            }
        }

        Clipboard { entries, loaded: true }
    }

    /// Puts an entry back on the clipboard.
    pub fn copy(id: u64) {
        amane::spawn(&format!("cliphist decode {id} | wl-copy"));
    }

    pub fn delete(entry: &ClipEntry) {
        Clipboard::write().entries.retain(|item| item.id != entry.id);
        amane::spawn(&format!("printf '%s' {} | cliphist delete", shell_quote(&entry.line)));
    }

    pub fn wipe() {
        Clipboard::write().entries.clear();
        amane::spawn("cliphist wipe");
    }
}

impl Service for Clipboard {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut was_open = false;
        let mut seen = None;
        loop {
            let open = Ui::read().open.as_ref().is_some_and(|open| open.panel == Panel::Clipboard);
            if open {
                let stamp = modified();
                if !was_open || stamp != seen {
                    seen = stamp;
                    let previous = Clipboard::read().clone();
                    let next = Clipboard::load(&previous);
                    if next != previous {
                        *Clipboard::write() = next;
                    }
                }
            }
            was_open = open;
            thread::sleep(Duration::from_millis(if open { 400 } else { 250 }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_and_image_lines() {
        let text = parse_line("42\thello world").unwrap();
        assert_eq!(text.id, 42);
        assert_eq!(text.preview, "hello world");
        assert!(text.image.is_none());

        let image = parse_line("7\t[[ binary data 23 KiB png 100x200 ]]").unwrap();
        assert_eq!(image.image, Some((String::from("png"), String::from("100x200"))));

        assert!(parse_line("not a line").is_none());
    }
}
