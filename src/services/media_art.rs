//! Local copies of cover art. Players often give an `https://` link (Spotify always
//! does), which amane can't draw, so covers are downloaded once into the cache.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use crate::settings::cache_dir;

fn cached(url: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    cache_dir().join("art").join(format!("{:016x}.jpg", hasher.finish()))
}

/// Downloads the cover if needed and returns its file. Waits, so call it off the drawing thread.
pub fn fetch(url: &str) -> Option<PathBuf> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some(PathBuf::from(path));
    }
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }

    let path = cached(url);
    if path.is_file() {
        return Some(path);
    }

    fs::create_dir_all(path.parent()?).ok()?;
    let partial = path.with_extension("part");
    let status = Command::new("curl").args(["-fsSL", "--max-time", "10", "-o"]).arg(&partial).arg(url).status().ok()?;
    if !status.success() {
        let _ = fs::remove_file(&partial);
        return None;
    }
    fs::rename(&partial, &path).ok()?;
    Some(path)
}

static FETCHING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// For views: the cover if it's already here, otherwise starts a download in the
/// background and gives nothing until the next redraw finds it.
pub fn ready(url: &str) -> Option<PathBuf> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some(PathBuf::from(path));
    }
    if !url.starts_with("http") {
        return None;
    }
    let path = cached(url);
    if path.is_file() {
        return Some(path);
    }
    let fresh = FETCHING
        .lock()
        .map(|mut fetching| fetching.get_or_insert_with(HashSet::new).insert(url.to_string()))
        .unwrap_or(false);
    if fresh {
        let url = url.to_string();
        thread::spawn(move || {
            fetch(&url);
        });
    }
    None
}
