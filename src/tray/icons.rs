//! Turning what a tray item sends into an image file amane can draw: an icon
//! name looked up in the icon theme, or raw ARGB pixels written out as a PNG.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::settings::{cache_dir, home};

/// Every icon file of the user's theme and its fallbacks, by name. Built once.
fn index() -> &'static HashMap<String, Vec<PathBuf>> {
    static INDEX: OnceLock<HashMap<String, Vec<PathBuf>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let bases = [
            home().join(".local/share/icons"),
            home().join(".icons"),
            PathBuf::from("/usr/local/share/icons"),
            PathBuf::from("/usr/share/icons"),
        ];
        let mut themes = vec![theme_name()];
        themes.extend(["hicolor", "Adwaita", "breeze", "Papirus"].map(String::from));
        themes.dedup();

        for theme in &themes {
            for base in &bases {
                walk(&base.join(theme), 0, &mut index);
            }
        }
        walk(Path::new("/usr/share/pixmaps"), 3, &mut index);
        index
    })
}

fn theme_name() -> String {
    let settings = home().join(".config/gtk-3.0/settings.ini");
    fs::read_to_string(settings)
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix("gtk-icon-theme-name=").map(|name| name.trim().to_string()))
        })
        .unwrap_or_else(|| String::from("hicolor"))
}

fn walk(folder: &Path, depth: usize, index: &mut HashMap<String, Vec<PathBuf>>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, depth + 1, index);
            continue;
        }
        let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
            continue;
        };
        if !matches!(extension, "png" | "svg") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            index.entry(stem.to_string()).or_default().push(path);
        }
    }
}

/// Prefers scalable icons, then the bitmap closest to 32 pixels; earlier themes win ties.
fn rank(path: &Path) -> i32 {
    let text = path.to_string_lossy();
    if text.contains("scalable") || path.extension().is_some_and(|extension| extension == "svg") {
        return 0;
    }
    let size = text
        .split('/')
        .filter_map(|part| part.split('x').next()?.parse::<i32>().ok())
        .next()
        .unwrap_or(16);
    (size - 32).abs() + if size < 32 { 8 } else { 0 }
}

/// Finds an icon by name, searching the item's own theme folder first.
pub fn lookup(name: &str, theme_path: Option<&str>, recolor: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_path_buf());
    }

    let mut found: Option<PathBuf> = None;
    if let Some(folder) = theme_path.filter(|folder| !folder.is_empty()) {
        let mut local = HashMap::new();
        walk(Path::new(folder), 0, &mut local);
        found = local.remove(name).and_then(|paths| paths.into_iter().min_by_key(|path| rank(path)));
    }

    let found = found.or_else(|| {
        let index = index();
        let candidates = index.get(name).or_else(|| index.get(name.trim_end_matches("-symbolic")))?;
        candidates.iter().enumerate().min_by_key(|(order, path)| (rank(path), *order as i32)).map(|(_, path)| path.clone())
    })?;

    Some(recolor_symbolic(&found, recolor))
}

/// Symbolic icons are drawn in a dark grey meant to be recolored by the toolkit,
/// which would vanish on a dark bar; this writes a copy in the theme's text color.
fn recolor_symbolic(path: &Path, color: &str) -> PathBuf {
    let is_symbolic = path.to_string_lossy().contains("symbolic") && path.extension().is_some_and(|extension| extension == "svg");
    if !is_symbolic {
        return path.to_path_buf();
    }
    let Ok(text) = fs::read_to_string(path) else {
        return path.to_path_buf();
    };

    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    color.hash(&mut hasher);
    let target = cache_dir().join("tray").join(format!("{:016x}.svg", hasher.finish()));
    if target.is_file() {
        return target;
    }

    let mut recolored = text;
    for grey in ["#2e3436", "#2e3434", "#232323", "#474747", "#bebebe", "#222222", "#000000", "#333333", "#363636"] {
        recolored = recolored.replace(grey, color).replace(&grey.to_uppercase(), color);
    }
    recolored = recolored.replace("currentColor", color);
    if !recolored.contains("fill=") && !recolored.contains("fill:") {
        recolored = recolored.replacen("<svg", &format!("<svg fill=\"{color}\""), 1);
    }

    if fs::create_dir_all(target.parent().expect("cache folder")).is_err() || fs::write(&target, recolored).is_err() {
        return path.to_path_buf();
    }
    target
}

/// Writes the best-sized pixmap (ARGB32, network byte order) to a PNG once.
pub fn pixmap(pixmaps: &[(i32, i32, Vec<u8>)]) -> Option<PathBuf> {
    let best = pixmaps
        .iter()
        .filter(|(width, height, data)| *width > 0 && *height > 0 && data.len() >= (*width * *height * 4) as usize)
        .min_by_key(|(width, _, _)| if *width >= 32 { *width - 32 } else { (32 - *width) * 4 })?;
    let (width, height, data) = best;

    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    let path = cache_dir().join("tray").join(format!("{:016x}.png", hasher.finish()));
    if path.is_file() {
        return Some(path);
    }

    let rgba = argb_to_rgba(&data[..(*width * *height * 4) as usize]);

    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock();

    fs::create_dir_all(path.parent()?).ok()?;
    let file = fs::File::create(&path).ok()?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), *width as u32, *height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&rgba).ok()?;
    writer.finish().ok()?;
    Some(path)
}

pub fn argb_to_rgba(argb: &[u8]) -> Vec<u8> {
    argb.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[1], pixel[2], pixel[3], pixel[0]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_argb_pixels() {
        assert_eq!(argb_to_rgba(&[255, 10, 20, 30, 0, 1, 2, 3]), vec![10, 20, 30, 255, 1, 2, 3, 0]);
    }

    #[test]
    fn ranks_scalable_then_closest_size() {
        let scalable = rank(Path::new("/usr/share/icons/hicolor/scalable/apps/a.svg"));
        let exact = rank(Path::new("/usr/share/icons/hicolor/32x32/apps/a.png"));
        let small = rank(Path::new("/usr/share/icons/hicolor/16x16/apps/a.png"));
        let big = rank(Path::new("/usr/share/icons/hicolor/256x256/apps/a.png"));
        assert!(scalable <= exact && exact < small && exact < big);
    }
}
