//! The system tray: a StatusNotifierItem watcher and host on the session bus.
//!
//! The shell becomes `org.kde.StatusNotifierWatcher` when the name is free, so apps
//! register their items with it. When another bar already owns the name, the shell
//! acts as a second host and follows that watcher instead. Item properties are read
//! with `GetAll` and read again when the item signals a change.

mod icons;
pub mod menu;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use amane::{Button, Center, Full, Image, Monitor, Rectangle, Row, Scroll, Service, Widget};
use zbus::blocking::{Connection, MessageIterator};
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::{Header, Type};
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MatchRule, interface};

use crate::bar::{Anchor, BarMetrics, island_with};
use crate::services::ui_state::{Panel, Ui};
use crate::theme::{Colors, Theme, icons as glyphs};
use crate::ui;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";

static CONNECTION: OnceLock<Connection> = OnceLock::new();

pub fn connection() -> Option<&'static Connection> {
    CONNECTION.get()
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayItem {
    /// `bus` + `path`, the name the watcher lists it under.
    pub key: String,
    pub bus: String,
    pub path: String,
    /// The unique name that owns `bus`, which its signals come from.
    owner: String,
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon: Option<PathBuf>,
    pub menu: Option<String>,
    pub item_is_menu: bool,
}

#[derive(Default)]
pub struct Tray {
    pub items: Vec<TrayItem>,
}

enum Event {
    Register { bus: String, path: String, owner: String },
    Unregister(String),
    Changed { sender: String, path: String },
    NameGone(String),
    WatcherGone,
}

/// The watcher object, served when the shell owns the watcher name.
struct Watcher {
    events: Sender<Event>,
}

static REGISTERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str, #[zbus(header)] header: Header<'_>) {
        let sender = header.sender().map(|sender| sender.to_string()).unwrap_or_default();
        // items register either a bus name, or (libappindicator, Electron) only an object path
        let (bus, path) = if service.starts_with('/') {
            (sender.clone(), service.to_string())
        } else {
            (service.to_string(), String::from("/StatusNotifierItem"))
        };
        let _ = self.events.send(Event::Register { bus, path, owner: sender });
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        REGISTERED.lock().map(|items| items.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

fn become_watcher(connection: &Connection) -> bool {
    let reply = connection.request_name_with_flags(WATCHER, RequestNameFlags::DoNotQueue.into());
    let owned = matches!(reply, Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner));
    if owned {
        let _ = connection.emit_signal(None::<&str>, WATCHER_PATH, WATCHER, "StatusNotifierHostRegistered", &());
    }
    owned
}

/// Splits a watcher entry like `:1.45/org/ayatana/NotificationItem/nm` into bus and path.
pub fn split_entry(entry: &str) -> (String, String) {
    match entry.find('/') {
        Some(slash) => (entry[..slash].to_string(), entry[slash..].to_string()),
        None => (entry.to_string(), String::from("/StatusNotifierItem")),
    }
}

fn name_owner(connection: &Connection, name: &str) -> String {
    if name.starts_with(':') {
        return name.to_string();
    }
    connection
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(name,))
        .ok()
        .and_then(|reply| reply.body().deserialize::<String>().ok())
        .unwrap_or_default()
}

/// Items already registered with a watcher another program runs.
fn existing_items(connection: &Connection) -> Vec<String> {
    connection
        .call_method(Some(WATCHER), WATCHER_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(WATCHER, "RegisteredStatusNotifierItems"))
        .ok()
        .and_then(|reply| reply.body().deserialize::<OwnedValue>().ok())
        .and_then(|value| <Vec<String>>::try_from(value).ok())
        .unwrap_or_default()
}

fn text(properties: &HashMap<String, OwnedValue>, key: &str) -> String {
    match properties.get(key).map(|value| &**value) {
        Some(Value::Str(text)) => text.to_string(),
        Some(Value::ObjectPath(path)) => path.to_string(),
        _ => String::new(),
    }
}

fn pixmaps(value: Option<&OwnedValue>) -> Vec<(i32, i32, Vec<u8>)> {
    let Some(Value::Array(array)) = value.map(|value| &**value) else {
        return Vec::new();
    };
    array
        .inner()
        .iter()
        .filter_map(|entry| {
            let Value::Structure(structure) = entry else {
                return None;
            };
            let fields = structure.fields();
            let (Some(Value::I32(width)), Some(Value::I32(height)), Some(Value::Array(bytes))) = (fields.first(), fields.get(1), fields.get(2)) else {
                return None;
            };
            let data = bytes
                .inner()
                .iter()
                .map(|byte| if let Value::U8(byte) = byte { *byte } else { 0 })
                .collect();
            Some((*width, *height, data))
        })
        .collect()
}

fn read_item(connection: &Connection, bus: &str, path: &str, owner: &str, recolor: &str) -> Option<TrayItem> {
    let reply = connection
        .call_method(Some(bus), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &(ITEM,))
        .ok()?;
    let properties: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;

    let status = text(&properties, "Status");
    let theme_path = text(&properties, "IconThemePath");
    let (name_key, pixmap_key) = if status == "NeedsAttention" {
        ("AttentionIconName", "AttentionIconPixmap")
    } else {
        ("IconName", "IconPixmap")
    };

    let icon = icons::lookup(&text(&properties, name_key), Some(&theme_path), recolor)
        .or_else(|| icons::pixmap(&pixmaps(properties.get(pixmap_key))))
        .or_else(|| icons::lookup(&text(&properties, "IconName"), Some(&theme_path), recolor))
        .or_else(|| icons::pixmap(&pixmaps(properties.get("IconPixmap"))));

    let menu = text(&properties, "Menu");
    let item_is_menu = matches!(properties.get("ItemIsMenu").map(|value| &**value), Some(Value::Bool(true)));

    // the tooltip title is the most readable name most items have
    let tooltip = match properties.get("ToolTip").map(|value| &**value) {
        Some(Value::Structure(structure)) => match structure.fields().get(2) {
            Some(Value::Str(title)) => title.to_string(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    let title = [tooltip, text(&properties, "Title"), text(&properties, "Id")]
        .into_iter()
        .find(|candidate| !candidate.is_empty())
        .unwrap_or_default();

    Some(TrayItem {
        key: format!("{bus}{path}"),
        bus: bus.to_string(),
        path: path.to_string(),
        owner: owner.to_string(),
        id: text(&properties, "Id"),
        title,
        status,
        icon,
        menu: (!menu.is_empty() && menu != "/").then_some(menu),
        item_is_menu,
    })
}

fn listen_signals(connection: &Connection, events: Sender<Event>) {
    let item_events = events.clone();
    let items_connection = connection.clone();
    thread::spawn(move || {
        let Ok(rule) = MatchRule::builder().msg_type(Type::Signal).interface(ITEM).map(|builder| builder.build()) else {
            return;
        };
        let Ok(messages) = MessageIterator::for_match_rule(rule, &items_connection, None) else {
            return;
        };
        for message in messages.flatten() {
            let header = message.header();
            let sender = header.sender().map(|sender| sender.to_string()).unwrap_or_default();
            let path = header.path().map(|path| path.to_string()).unwrap_or_default();
            if item_events.send(Event::Changed { sender, path }).is_err() {
                return;
            }
        }
    });

    let owner_events = events.clone();
    let owners_connection = connection.clone();
    thread::spawn(move || {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.freedesktop.DBus")
            .and_then(|builder| builder.member("NameOwnerChanged"))
            .map(|builder| builder.build());
        let Ok(rule) = rule else {
            return;
        };
        let Ok(messages) = MessageIterator::for_match_rule(rule, &owners_connection, None) else {
            return;
        };
        for message in messages.flatten() {
            let Ok((name, _old, new)) = message.body().deserialize::<(String, String, String)>() else {
                continue;
            };
            let event = if name == WATCHER && new.is_empty() {
                Event::WatcherGone
            } else if new.is_empty() {
                Event::NameGone(name)
            } else {
                continue;
            };
            if owner_events.send(event).is_err() {
                return;
            }
        }
    });

    // when another program is the watcher, follow its announcements too
    let watcher_connection = connection.clone();
    thread::spawn(move || {
        let Ok(rule) = MatchRule::builder().msg_type(Type::Signal).interface(WATCHER).map(|builder| builder.build()) else {
            return;
        };
        let Ok(messages) = MessageIterator::for_match_rule(rule, &watcher_connection, None) else {
            return;
        };
        let own = watcher_connection.unique_name().map(|name| name.to_string());
        for message in messages.flatten() {
            let header = message.header();
            if header.path().is_some_and(|path| path.as_str() != WATCHER_PATH) {
                continue;
            }
            // our own announcements, when the shell is the watcher
            if header.sender().map(|sender| sender.to_string()) == own {
                continue;
            }
            let member = header.member().map(|member| member.to_string()).unwrap_or_default();
            let Ok(entry) = message.body().deserialize::<String>() else {
                continue;
            };
            let event = match member.as_str() {
                "StatusNotifierItemRegistered" => {
                    let (bus, path) = split_entry(&entry);
                    let owner = name_owner(&watcher_connection, &bus);
                    Event::Register { bus, path, owner }
                }
                "StatusNotifierItemUnregistered" => Event::Unregister(entry),
                _ => continue,
            };
            if events.send(event).is_err() {
                return;
            }
        }
    });
}

fn publish(items: &BTreeMap<String, TrayItem>) {
    // "Passive" only means the item may be tucked away; apps like Spotify stay passive
    // all the time, so every item is shown
    let list: Vec<TrayItem> = items.values().cloned().collect();
    if let Ok(mut registered) = REGISTERED.lock() {
        *registered = items.keys().cloned().collect();
    }
    if Tray::read().items != list {
        Tray::write().items = list;
    }
}

fn recolor() -> String {
    Theme::read().c.on_surface.hex()
}

fn run(connection: &Connection, events: Sender<Event>, receiver: Receiver<Event>) {
    let _ = connection.object_server().at(WATCHER_PATH, Watcher { events: events.clone() });
    listen_signals(connection, events);

    let mut items: BTreeMap<String, TrayItem> = BTreeMap::new();
    let mut color = recolor();

    if !become_watcher(connection) {
        for entry in existing_items(connection) {
            let (bus, path) = split_entry(&entry);
            let owner = name_owner(connection, &bus);
            if let Some(item) = read_item(connection, &bus, &path, &owner, &color) {
                items.insert(item.key.clone(), item);
            }
        }
    }
    publish(&items);

    loop {
        let event = match receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(event) => Some(event),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };

        match event {
            Some(Event::Register { bus, path, owner }) => {
                let owner = if owner.is_empty() || !bus.starts_with(':') && owner == bus { name_owner(connection, &bus) } else { owner };
                if let Some(item) = read_item(connection, &bus, &path, &owner, &color) {
                    let key = item.key.clone();
                    items.insert(key.clone(), item);
                    let _ = connection.emit_signal(None::<&str>, WATCHER_PATH, WATCHER, "StatusNotifierItemRegistered", &(key,));
                }
            }
            Some(Event::Unregister(key)) => {
                items.remove(&key);
            }
            Some(Event::Changed { sender, path }) => {
                let keys: Vec<String> = items
                    .values()
                    .filter(|item| (item.owner == sender || item.bus == sender) && item.path == path)
                    .map(|item| item.key.clone())
                    .collect();
                for key in keys {
                    let Some((bus, path, owner)) = items.get(&key).map(|item| (item.bus.clone(), item.path.clone(), item.owner.clone())) else {
                        continue;
                    };
                    match read_item(connection, &bus, &path, &owner, &color) {
                        Some(item) => {
                            items.insert(key, item);
                        }
                        None => {
                            items.remove(&key);
                        }
                    }
                }
            }
            Some(Event::NameGone(name)) => {
                let gone: Vec<String> = items
                    .values()
                    .filter(|item| item.owner == name || item.bus == name)
                    .map(|item| item.key.clone())
                    .collect();
                for key in gone {
                    items.remove(&key);
                    let _ = connection.emit_signal(None::<&str>, WATCHER_PATH, WATCHER, "StatusNotifierItemUnregistered", &(key,));
                }
            }
            Some(Event::WatcherGone) => {
                // the other bar quit; taking over makes every app register again with us
                if become_watcher(connection) {
                    items.clear();
                }
            }
            None => {
                // symbolic icons were recolored for the old theme
                let now = recolor();
                if now != color {
                    color = now;
                    let keys: Vec<(String, String, String, String)> =
                        items.values().map(|item| (item.key.clone(), item.bus.clone(), item.path.clone(), item.owner.clone())).collect();
                    for (key, bus, path, owner) in keys {
                        if let Some(item) = read_item(connection, &bus, &path, &owner, &color) {
                            items.insert(key, item);
                        }
                    }
                }
            }
        }

        publish(&items);
    }
}

impl Service for Tray {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let Ok(connection) = Connection::session() else {
            return;
        };
        let connection = CONNECTION.get_or_init(|| connection).clone();
        let (events, receiver) = mpsc::channel();
        run(&connection, events, receiver);
    }
}

/// Calls a method on an item without waiting in the drawing thread.
fn call_item(bus: String, path: String, method: &'static str, body: (i32, i32)) {
    thread::spawn(move || {
        if let Some(connection) = connection() {
            let _ = connection.call_method(Some(bus.as_str()), path.as_str(), Some(ITEM), method, &body);
        }
    });
}

fn scroll_item(bus: String, path: String, delta: i32) {
    thread::spawn(move || {
        if let Some(connection) = connection() {
            let _ = connection.call_method(Some(bus.as_str()), path.as_str(), Some(ITEM), "Scroll", &(delta, "vertical"));
        }
    });
}

fn clicked(item: &TrayItem, button: Button, monitor: &str, anchor: Anchor) {
    let wants_menu = button == Button::Right || (button == Button::Left && item.item_is_menu);
    match (button, wants_menu, &item.menu) {
        (_, true, Some(_)) => {
            menu::open(item);
            crate::bar::toggle(Panel::TrayMenu(item.key.clone()), monitor, anchor);
        }
        (_, true, None) => call_item(item.bus.clone(), item.path.clone(), "ContextMenu", (0, 0)),
        (Button::Middle, _, _) => call_item(item.bus.clone(), item.path.clone(), "SecondaryActivate", (0, 0)),
        _ => {
            Ui::close();
            call_item(item.bus.clone(), item.path.clone(), "Activate", (0, 0));
        }
    }
}

/// The tray's island in the bar, or nothing while no app has an item.
pub fn bar_island(t: &Colors, m: &BarMetrics, monitor: &Monitor, right: f32) -> Option<Rectangle> {
    let items = Tray::read().items.clone();
    if items.is_empty() {
        return None;
    }

    let size = m.island - 6.0;
    let total = items.len() as f32 * (size + 2.0);
    let mut buttons: Vec<Box<dyn Widget>> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        // distance from the monitor's right edge to this button's right edge
        let anchor = Anchor::Right(right + 3.0 + total - (index as f32 + 1.0) * (size + 2.0));
        let selected = Ui::read().is_open(&Panel::TrayMenu(item.key.clone()), &monitor.name);

        let content: Box<dyn Widget> = match &item.icon {
            Some(path) => Box::new(Rectangle::new().width(18.0).height(18.0).fill(Image::contain(path.clone()).thumbnail(48, 48))),
            None => Box::new(ui::icon(glyphs::APPS, 18.0, t.on_surface_variant)),
        };

        let clicked_item = item.clone();
        let scrolled = item.clone();
        let name = monitor.name.clone();
        let rect = Rectangle::new()
            .width(size)
            .height(size)
            .radius(Full)
            .align_child(Center, Center)
            .on_click(move |button| clicked(&clicked_item, button, &name, anchor))
            .on_scroll(move |scroll: Scroll| {
                let delta = if scroll.y > 0.0 { 1 } else { -1 };
                scroll_item(scrolled.bus.clone(), scrolled.path.clone(), delta);
            })
            .child(Row::new(vec![content]));
        let fill = if selected { t.secondary_container } else { amane::Color::TRANSPARENT };
        buttons.push(Box::new(ui::interactive(rect, &format!("tray:{}:{}", monitor.name, item.key), fill, t.on_surface)));
    }

    Some(island_with(t, m, Row::new(buttons).gap(2.0).align(Center), 3.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_watcher_entries() {
        assert_eq!(
            split_entry(":1.45/org/ayatana/NotificationItem/nm_applet"),
            (String::from(":1.45"), String::from("/org/ayatana/NotificationItem/nm_applet"))
        );
        assert_eq!(
            split_entry("org.kde.StatusNotifierItem-12-1"),
            (String::from("org.kde.StatusNotifierItem-12-1"), String::from("/StatusNotifierItem"))
        );
    }
}
