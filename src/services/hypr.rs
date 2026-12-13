//! Hyprland's own sockets: the focused window and monitor from the event socket,
//! and requests/dispatches on the command socket.
//!
//! Since 0.56 a Lua config reads `dispatch` arguments as Lua, so [`dispatch`] tries
//! the classic form first and falls back to the `hl.dsp` form, remembering which one
//! Hyprland accepted (the same approach amane's own Hyprland backend takes).

use std::collections::{HashMap, HashSet};
use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use amane::Service;
use serde_json::Value;

fn socket(name: &str) -> Option<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR")?;
    let instance = env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(PathBuf::from(runtime).join("hypr").join(instance).join(name))
}

/// One request per connection: Hyprland answers, then closes it.
pub fn request(command: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket(".socket.sock")?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(command.as_bytes()).ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    Some(reply)
}

pub fn request_json(command: &str) -> Option<Value> {
    serde_json::from_str(&request(&format!("j/{command}"))?).ok()
}

#[derive(Clone, Copy, PartialEq)]
enum Syntax {
    Classic,
    Lua,
}

static SYNTAX: OnceLock<Syntax> = OnceLock::new();

/// Runs a dispatcher, in whichever syntax the running config accepts, and says
/// whether Hyprland accepted it.
pub fn dispatch(classic: &str, lua: &str) -> bool {
    let classic = format!("dispatch {classic}");
    let lua = format!("dispatch {lua}");
    let accepted = |reply: Option<String>| reply.is_some_and(|reply| reply.trim().starts_with("ok"));

    match SYNTAX.get() {
        Some(Syntax::Classic) => accepted(request(&classic)),
        Some(Syntax::Lua) => accepted(request(&lua)),
        None => {
            if request(&classic).is_some_and(|reply| reply.trim() == "ok") {
                let _ = SYNTAX.set(Syntax::Classic);
                true
            } else if accepted(request(&lua)) {
                let _ = SYNTAX.set(Syntax::Lua);
                true
            } else {
                false
            }
        }
    }
}

/// Has Hyprland apply focus-follows-mouse again, by moving the cursor to where it
/// already is. Needed after one of the shell's layers vanishes from under a still
/// pointer: nothing else tells Hyprland to focus the window that is there now.
pub fn refocus_under_cursor() {
    thread::spawn(|| {
        let Some(position) = request_json("cursorpos") else {
            return;
        };
        let (Some(x), Some(y)) = (position["x"].as_i64(), position["y"].as_i64()) else {
            return;
        };
        dispatch(&format!("movecursor {x} {y}"), &format!("hl.dsp.cursor.move({{ x = {x}, y = {y} }})"));
    });
}

/// Gives keyboard focus back after the lock screen goes away. Hyprland can be left
/// thinking a window is focused while no surface actually has the keyboard; focusing
/// that window explicitly repairs it, then follow-mouse settles on the pointer.
pub fn refocus_after_unlock() {
    thread::spawn(|| {
        if let Some(window) = request_json("activewindow") {
            let address = text(&window["address"]);
            if !address.is_empty() {
                dispatch(
                    &format!("focuswindow address:{address}"),
                    &format!("hl.dsp.focus({{ window = \"address:{address}\" }})"),
                );
            }
        }
        refocus_under_cursor();
    });
}

/// Ends the Hyprland session; if Hyprland refuses, logind ends the login session.
pub fn exit() {
    thread::spawn(|| {
        if !dispatch("exit", "hl.dsp.exit()") {
            amane::spawn("loginctl terminate-session \"$XDG_SESSION_ID\"");
        }
    });
}

/// The window a monitor shows on its active workspace.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ShownWindow {
    pub address: String,
    pub class: String,
    pub title: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Hypr {
    pub focused_monitor: String,
    pub class: String,
    pub title: String,
    address: String,
    /// Per monitor, the last focused window of its active workspace.
    pub shown: HashMap<String, ShownWindow>,
    /// Every connected monitor's name.
    pub monitors: Vec<String>,
    /// Monitors whose active workspace has a window in true fullscreen, which covers
    /// the bar (a maximized window doesn't).
    pub fullscreen: HashSet<String>,
}

/// Events after which a monitor may show a different window.
const LAYOUT_EVENTS: [&str; 13] = [
    "workspace", "workspacev2", "focusedmon", "openwindow", "closewindow", "movewindow", "movewindowv2",
    "activewindowv2", "createworkspace", "destroyworkspace", "moveworkspace", "monitoradded", "fullscreen",
];

impl Hypr {
    fn query() -> Self {
        let mut state = Self::default();

        if let Some(window) = request_json("activewindow") {
            state.class = text(&window["class"]);
            state.title = text(&window["title"]);
            state.address = text(&window["address"]).trim_start_matches("0x").to_string();
        }

        state.monitors = monitor_names();

        if let Some(Value::Array(monitors)) = request_json("monitors")
            && let Some(monitor) = monitors.iter().find(|monitor| monitor["focused"].as_bool() == Some(true)) {
                state.focused_monitor = text(&monitor["name"]);
            }

        let layout = layout();
        state.shown = layout.shown;
        state.fullscreen = layout.fullscreen;
        state
    }

    /// The window each monitor shows, as the focused window is only one of them.
    pub fn window_on(&self, monitor: &str) -> Option<(String, String)> {
        if monitor == self.focused_monitor && !(self.class.is_empty() && self.title.is_empty()) {
            return Some((self.class.clone(), self.title.clone()));
        }
        self.shown
            .get(monitor)
            .filter(|window| !window.class.is_empty() || !window.title.is_empty())
            .map(|window| (window.class.clone(), window.title.clone()))
    }

    /// Applies one event line, returning whether anything shown changed.
    fn apply(&mut self, line: &str) -> bool {
        let Some((event, data)) = line.split_once(">>") else {
            return false;
        };

        let before = self.clone();

        match event {
            "activewindow" => {
                let (class, title) = data.split_once(',').unwrap_or((data, ""));
                self.class = class.to_string();
                self.title = title.to_string();
            }
            "activewindowv2" => self.address = data.to_string(),
            "windowtitlev2" => {
                if let Some((address, title)) = data.split_once(',') {
                    if address == self.address {
                        self.title = title.to_string();
                    }
                    for window in self.shown.values_mut().filter(|window| window.address == address) {
                        window.title = title.to_string();
                    }
                }
            }
            "focusedmon" => {
                let monitor = data.split_once(',').map_or(data, |(monitor, _)| monitor);
                self.focused_monitor = monitor.to_string();
            }
            _ => {}
        }

        *self != before
    }
}

fn monitor_names() -> Vec<String> {
    match request_json("monitors") {
        Some(Value::Array(monitors)) => monitors.iter().map(|monitor| text(&monitor["name"])).collect(),
        _ => Vec::new(),
    }
}

/// What every monitor's active workspace shows.
#[derive(Default)]
struct Layout {
    shown: HashMap<String, ShownWindow>,
    fullscreen: HashSet<String>,
}

/// Asks Hyprland which window every monitor's active workspace shows, and which
/// of those workspaces have a fullscreen window.
fn layout() -> Layout {
    let mut layout = Layout::default();
    let (Some(Value::Array(monitors)), Some(Value::Array(workspaces)), Some(Value::Array(clients))) =
        (request_json("monitors"), request_json("workspaces"), request_json("clients"))
    else {
        return layout;
    };

    layout.fullscreen = fullscreen_monitors(&monitors, &clients);

    for monitor in &monitors {
        let active = monitor["activeWorkspace"]["id"].as_i64();
        let Some(workspace) = workspaces.iter().find(|workspace| workspace["id"].as_i64() == active) else {
            continue;
        };
        let address = text(&workspace["lastwindow"]);
        let class = clients
            .iter()
            .find(|client| text(&client["address"]) == address)
            .map(|client| text(&client["class"]))
            .unwrap_or_default();
        // an empty workspace still remembers its last title, but no window is there
        if class.is_empty() || workspace["windows"].as_u64() == Some(0) {
            continue;
        }
        layout.shown.insert(
            text(&monitor["name"]),
            ShownWindow { address: address.trim_start_matches("0x").to_string(), class, title: text(&workspace["lastwindowtitle"]) },
        );
    }
    layout
}

/// Monitors whose active workspace has a client in true fullscreen. A client's
/// `fullscreen` is a set of bits: 1 maximized, 2 fullscreen. The workspace's own
/// `hasfullscreen` is true for maximized windows too, and those leave the bar visible.
fn fullscreen_monitors(monitors: &[Value], clients: &[Value]) -> HashSet<String> {
    monitors
        .iter()
        .filter(|monitor| {
            let active = monitor["activeWorkspace"]["id"].as_i64();
            active.is_some()
                && clients.iter().any(|client| {
                    client["workspace"]["id"].as_i64() == active && client["fullscreen"].as_i64().unwrap_or(0) & 2 != 0
                })
        })
        .map(|monitor| text(&monitor["name"]))
        .collect()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

impl Service for Hypr {
    fn new() -> Self {
        Self::query()
    }

    fn listen() {
        loop {
            let stream = socket(".socket2.sock").and_then(|path| UnixStream::connect(path).ok());

            if let Some(stream) = stream {
                // the state may have moved on while disconnected
                let fresh = Self::query();
                if *Self::read() != fresh {
                    *Self::write() = fresh;
                }

                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else {
                        break;
                    };

                    let mut next = Self::read().clone();
                    let mut changed = next.apply(&line);
                    let event = line.split_once(">>").map_or("", |(event, _)| event);
                    if event.starts_with("monitoradded") || event.starts_with("monitorremoved") {
                        next.monitors = monitor_names();
                        changed = true;
                    }
                    if LAYOUT_EVENTS.contains(&event) {
                        let layout = layout();
                        if layout.shown != next.shown || layout.fullscreen != next.fullscreen {
                            next.shown = layout.shown;
                            next.fullscreen = layout.fullscreen;
                            changed = true;
                        }
                    }
                    if changed {
                        *Self::write() = next;
                    }
                }
            }

            thread::sleep(Duration::from_secs(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_focus_and_titles() {
        let mut state = Hypr::default();
        assert!(state.apply("activewindow>>firefox,Mozilla, the site"));
        assert_eq!(state.class, "firefox");
        assert_eq!(state.title, "Mozilla, the site");

        state.apply("activewindowv2>>55d0c0ffee");
        assert!(state.apply("windowtitlev2>>55d0c0ffee,New title"));
        assert_eq!(state.title, "New title");
        assert!(!state.apply("windowtitlev2>>other,Ignored"));

        assert!(state.apply("focusedmon>>HDMI-A-1,3"));
        assert_eq!(state.focused_monitor, "HDMI-A-1");
        assert!(!state.apply("workspace>>3"));
    }

    #[test]
    fn only_true_fullscreen_covers_the_bar() {
        let monitor = |name: &str, workspace: i64| serde_json::json!({ "name": name, "activeWorkspace": { "id": workspace } });
        let client = |workspace: i64, fullscreen: i64| serde_json::json!({ "workspace": { "id": workspace }, "fullscreen": fullscreen });
        let fullscreen = |clients: &[Value]| {
            let mut names: Vec<String> = fullscreen_monitors(&[monitor("eDP-1", 1), monitor("HDMI-A-1", 2)], clients).into_iter().collect();
            names.sort();
            names
        };

        assert!(fullscreen(&[client(1, 0)]).is_empty());
        // maximized keeps the bar
        assert!(fullscreen(&[client(1, 1)]).is_empty());
        assert_eq!(fullscreen(&[client(1, 2)]), ["eDP-1"]);
        assert_eq!(fullscreen(&[client(2, 3), client(1, 1)]), ["HDMI-A-1"]);
        // a fullscreen window on a workspace no monitor shows
        assert!(fullscreen(&[client(5, 2)]).is_empty());
    }
}
