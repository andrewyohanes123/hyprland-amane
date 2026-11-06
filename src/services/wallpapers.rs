//! The images the settings window offers as wallpapers: PNG and JPEG files in the
//! chosen folder, two levels deep (amane can't read WebP).

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

use crate::settings::Settings;

#[derive(Default, Clone, PartialEq)]
pub struct Wallpapers {
    pub folder: String,
    pub images: Vec<PathBuf>,
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
}

pub fn scan(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let hidden = path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            if depth > 0 {
                scan(&path, depth - 1, found);
            }
        } else if is_image(&path) {
            found.push(path);
        }
    }
}

impl Service for Wallpapers {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut scanned: Option<(String, Instant)> = None;
        loop {
            let folder = Settings::read().wallpaper.folder.clone();
            let stale = scanned
                .as_ref()
                .is_none_or(|(last, when)| *last != folder || when.elapsed() > Duration::from_secs(30));
            if stale {
                let mut images = Vec::new();
                scan(Path::new(&folder), 1, &mut images);
                images.sort_by_key(|path| path.file_name().map(|name| name.to_ascii_lowercase()));
                let next = Wallpapers { folder: folder.clone(), images };
                if *Wallpapers::read() != next {
                    *Wallpapers::write() = next;
                }
                scanned = Some((folder, Instant::now()));
            }
            thread::sleep(Duration::from_millis(700));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_formats_amane_reads() {
        assert!(is_image(Path::new("/a/wall.JPG")));
        assert!(is_image(Path::new("/a/wall.png")));
        assert!(is_image(Path::new("/a/wall.jpeg")));
        assert!(!is_image(Path::new("/a/wall.webp")));
        assert!(!is_image(Path::new("/a/notes.txt")));
    }
}
