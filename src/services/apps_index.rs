//! The launcher's index of installed programs.
//!
//! amane's `Apps` finds icons but drops the parts a launcher needs (desktop ids,
//! keywords, window classes and `[Desktop Action]` entries such as Firefox's
//! "Open a New Private Window"), so the `.desktop` files are read here too and
//! joined with amane's list by icon name to get icon files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use amane::{Apps, Service};

use crate::settings::home;

#[derive(Debug, Clone, PartialEq)]
pub struct DesktopAction {
    pub name: String,
    pub exec: String,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The desktop file id, like `firefox.desktop`.
    pub id: String,
    pub name: String,
    pub generic_name: Option<String>,
    pub comment: Option<String>,
    pub exec: String,
    pub icon: Option<String>,
    pub icon_path: Option<PathBuf>,
    pub keywords: Vec<String>,
    pub wm_class: Option<String>,
    pub terminal: bool,
    pub actions: Vec<DesktopAction>,
}

impl Entry {
    pub fn launch(&self) {
        launch(&self.exec, self.terminal);
    }

    pub fn launch_action(&self, index: usize) {
        if let Some(action) = self.actions.get(index) {
            launch(&action.exec, self.terminal);
        }
    }

    /// Whether a Hyprland window class belongs to this program.
    pub fn matches_class(&self, class: &str) -> bool {
        let class = class.to_lowercase();
        if class.is_empty() {
            return false;
        }
        let stem = self.id.trim_end_matches(".desktop").to_lowercase();
        let last = stem.rsplit('.').next().unwrap_or(&stem).to_string();
        self.wm_class.as_deref().is_some_and(|wm| wm.to_lowercase() == class)
            || stem == class
            || last == class
            || self.name.to_lowercase() == class
    }
}

/// Starts a command detached from the shell, so it outlives a shell restart.
pub fn launch(exec: &str, terminal: bool) {
    let command = if terminal { format!("kitty -e {exec}") } else { exec.to_string() };
    amane::spawn(&format!("setsid -f sh -c {}", shell_quote(&command)));
}

pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[derive(Default)]
pub struct AppIndex {
    pub entries: Vec<Entry>,
}

impl AppIndex {
    pub fn by_id(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn for_class(&self, class: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.matches_class(class))
    }

    /// Entries matching `query`, best first.
    pub fn search(&self, query: &str, pins: &[String]) -> Vec<&Entry> {
        let query = query.trim().to_lowercase();
        let mut scored: Vec<(i32, &Entry)> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let score = score(&query, entry)?;
                let pinned = if pins.contains(&entry.id) { 25 } else { 0 };
                Some((score + pinned, entry))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored.into_iter().map(|(_, entry)| entry).collect()
    }
}

impl Service for AppIndex {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let icons: HashMap<String, PathBuf> = Apps::read()
                .list()
                .iter()
                .filter_map(|app| Some((app.icon()?.to_string(), app.icon_path()?.to_path_buf())))
                .collect();

            let mut entries = scan();
            for entry in &mut entries {
                entry.icon_path = entry.icon.as_ref().and_then(|icon| {
                    let path = Path::new(icon);
                    if path.is_absolute() { Some(path.to_path_buf()) } else { icons.get(icon).cloned() }
                });
            }

            if AppIndex::read().entries != entries {
                AppIndex::write().entries = entries;
            }

            // amane's first icon scan takes a few seconds; until then, look again soon
            let wait = if icons.is_empty() { 2 } else { 30 };
            thread::sleep(Duration::from_secs(wait));
        }
    }
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"));
    dirs.push(data_home);

    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let system = if system.is_empty() { "/usr/local/share:/usr/share".to_string() } else { system };
    dirs.extend(system.split(':').filter(|dir| !dir.is_empty()).map(PathBuf::from));

    dirs
}

fn scan() -> Vec<Entry> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut seen = HashSet::new();
    let mut entries = Vec::new();

    for dir in data_dirs() {
        let applications = dir.join("applications");
        let mut files = Vec::new();
        walk(&applications, &mut files);

        for path in files {
            let Some(id) = desktop_id(&applications, &path) else {
                continue;
            };
            // an earlier directory overrides the same id in a later one
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some(entry) = parse(&id, &text, &desktop) {
                entries.push(entry);
            }
        }
    }

    entries.sort_by_key(|entry| entry.name.to_lowercase());
    // some packages ship the same program twice under different ids
    entries.dedup_by(|later, earlier| later.name == earlier.name && later.exec == earlier.exec);
    entries
}

fn walk(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(folder) else {
        return;
    };
    for item in read.flatten() {
        let path = item.path();
        if path.is_dir() {
            walk(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "desktop") {
            files.push(path);
        }
    }
}

fn desktop_id(applications: &Path, path: &Path) -> Option<String> {
    Some(path.strip_prefix(applications).ok()?.to_str()?.replace('/', "-"))
}

/// Reads one desktop file. `None` for anything that isn't a visible application.
pub fn parse(id: &str, text: &str, current_desktop: &str) -> Option<Entry> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current = String::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        // translations like Name[de] are skipped, the plain key is the fallback every file has
        if key.contains('[') {
            continue;
        }
        sections
            .entry(current.clone())
            .or_default()
            .entry(key.to_string())
            .or_insert_with(|| value.trim().to_string());
    }

    let main = sections.get("Desktop Entry")?;
    let get = |key: &str| main.get(key).filter(|value| !value.is_empty()).cloned();
    let yes = |key: &str| main.get(key).is_some_and(|value| value == "true");

    if main.get("Type").map(String::as_str) != Some("Application") || yes("NoDisplay") || yes("Hidden") {
        return None;
    }

    let desktops: Vec<String> = current_desktop.split(':').map(str::to_lowercase).collect();
    let listed = |key: &str| {
        get(key).map(|list| {
            list.split(';')
                .filter(|item| !item.is_empty())
                .any(|item| desktops.contains(&item.to_lowercase()))
        })
    };
    if listed("OnlyShowIn") == Some(false) || listed("NotShowIn") == Some(true) {
        return None;
    }

    let name = get("Name")?;
    let exec = strip_field_codes(&get("Exec")?);

    let actions = get("Actions")
        .map(|list| {
            list.split(';')
                .filter(|action| !action.is_empty())
                .filter_map(|action| {
                    let section = sections.get(&format!("Desktop Action {action}"))?;
                    Some(DesktopAction {
                        name: section.get("Name")?.clone(),
                        exec: strip_field_codes(section.get("Exec")?),
                        icon: section.get("Icon").cloned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Some(Entry {
        id: id.to_string(),
        name,
        generic_name: get("GenericName"),
        comment: get("Comment"),
        exec,
        icon: get("Icon"),
        icon_path: None,
        keywords: get("Keywords")
            .map(|list| list.split(';').filter(|word| !word.is_empty()).map(str::to_lowercase).collect())
            .unwrap_or_default(),
        wm_class: get("StartupWMClass"),
        terminal: yes("Terminal"),
        actions,
    })
}

/// Removes `%f`-style field codes; `%%` stays a literal percent sign.
pub fn strip_field_codes(exec: &str) -> String {
    let mut result = String::new();
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            if let Some('%') = chars.next() { result.push('%') }
        } else {
            result.push(c);
        }
    }
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Higher is better; `None` when the entry doesn't match at all.
pub fn score(query: &str, entry: &Entry) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }

    let name = entry.name.to_lowercase();
    let generic = entry.generic_name.as_deref().unwrap_or_default().to_lowercase();
    let binary = entry
        .exec
        .split_whitespace()
        .next()
        .and_then(|program| program.rsplit('/').next())
        .unwrap_or_default()
        .to_lowercase();

    let length_penalty = (name.len() as i32 - query.len() as i32).abs().min(50);

    if name == query {
        return Some(1000);
    }
    if name.starts_with(query) {
        return Some(900 - length_penalty);
    }
    if name.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(query)) {
        return Some(800 - length_penalty);
    }
    if name.contains(query) {
        return Some(700 - length_penalty);
    }
    if binary.starts_with(query) {
        return Some(650);
    }
    if generic.starts_with(query) || entry.keywords.iter().any(|word| word.starts_with(query)) {
        return Some(600);
    }
    if generic.contains(query) || entry.keywords.iter().any(|word| word.contains(query)) {
        return Some(500);
    }
    // loose in-order matches only count when they start a word and stay close together,
    // so "ffx" finds Firefox without "fire" dragging in every name with those letters
    if query.len() >= 2
        && let Some(gaps) = subsequence_gaps(query, &name) {
            let starts_word = name
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word.starts_with(query.chars().next().unwrap_or(' ')));
            if starts_word && gaps <= query.len() as i32 + 2 {
                return Some(300 - gaps);
            }
        }
    if entry.comment.as_deref().is_some_and(|comment| comment.to_lowercase().contains(query)) {
        return Some(200);
    }
    None
}

/// How many letters were skipped to find `query` in order inside `text`.
fn subsequence_gaps(query: &str, text: &str) -> Option<i32> {
    let mut gaps = 0;
    let mut letters = text.chars();
    for wanted in query.chars() {
        let mut skipped = 0;
        loop {
            let c = letters.next()?;
            if c == wanted {
                break;
            }
            skipped += 1;
        }
        gaps += skipped;
    }
    Some(gaps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIREFOX: &str = "[Desktop Entry]\nName=Firefox\nName[de]=Feuerfuchs\nGenericName=Web Browser\nExec=firefox %u\nIcon=firefox\nType=Application\nKeywords=Internet;WWW;\nStartupWMClass=firefox\nActions=new-window;new-private-window;\n\n[Desktop Action new-window]\nName=Open a New Window\nExec=firefox --new-window %u\n\n[Desktop Action new-private-window]\nName=Open a New Private Window\nName[de]=Privat\nExec=firefox --private-window %u\n";

    fn entry(text: &str) -> Entry {
        parse("firefox.desktop", text, "Hyprland").expect("parses")
    }

    #[test]
    fn reads_actions_and_strips_codes() {
        let firefox = entry(FIREFOX);
        assert_eq!(firefox.name, "Firefox");
        assert_eq!(firefox.exec, "firefox");
        assert_eq!(firefox.actions.len(), 2);
        assert_eq!(firefox.actions[1].name, "Open a New Private Window");
        assert_eq!(firefox.actions[1].exec, "firefox --private-window");
        assert_eq!(firefox.keywords, vec!["internet", "www"]);
    }

    #[test]
    fn hides_what_should_not_show() {
        assert!(parse("a.desktop", "[Desktop Entry]\nType=Application\nName=A\nExec=a\nNoDisplay=true\n", "Hyprland").is_none());
        assert!(parse("a.desktop", "[Desktop Entry]\nType=Application\nName=A\nExec=a\nOnlyShowIn=KDE;\n", "Hyprland").is_none());
        assert!(parse("a.desktop", "[Desktop Entry]\nType=Link\nName=A\nURL=x\n", "Hyprland").is_none());
    }

    #[test]
    fn keeps_literal_percent() {
        assert_eq!(strip_field_codes("echo 100%% %F done"), "echo 100% done");
    }

    #[test]
    fn ranks_prefix_above_substring_above_fuzzy() {
        let firefox = entry(FIREFOX);
        let prefix = score("fire", &firefox).unwrap();
        let generic = score("browser", &firefox).unwrap();
        let fuzzy = score("ffx", &firefox).unwrap();
        assert!(prefix > generic && generic > fuzzy);
        assert!(score("zzz", &firefox).is_none());

        let mut game = entry(FIREFOX);
        game.name = "Feeding Frenzy".into();
        game.generic_name = None;
        game.keywords.clear();
        game.exec = "steam".into();
        game.comment = None;
        assert!(score("fire", &game).is_none());
    }

    #[test]
    fn matches_window_classes() {
        let mut zed = entry(FIREFOX);
        zed.id = "dev.zed.Zed.desktop".into();
        zed.wm_class = None;
        zed.name = "Zed".into();
        assert!(zed.matches_class("dev.zed.Zed"));
        assert!(zed.matches_class("zed"));
        assert!(!zed.matches_class(""));
    }
}
