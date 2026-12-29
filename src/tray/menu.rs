//! Tray item menus over `com.canonical.dbusmenu`: the layout is fetched when the
//! menu opens, drawn as a card, and clicks are sent back as `Event` calls.

use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use amane::{Center, Color, Column, Rectangle, Row, ScrollArea, Service, Widget};
use zbus::zvariant::{Structure, Value};

use super::{TrayItem, connection, icons};
use crate::services::ui_state::Ui;
use crate::theme::{Colors, Theme, icons as glyphs};
use crate::ui;

const MENU: &str = "com.canonical.dbusmenu";
const WIDTH: f32 = 280.0;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MenuNode {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    /// "checkmark" or "radio", with whether it's on.
    pub toggle: Option<(String, bool)>,
    pub icon: Option<std::path::PathBuf>,
    pub children: Vec<MenuNode>,
}

#[derive(Default)]
pub struct TrayMenu {
    pub key: String,
    pub bus: String,
    pub path: String,
    pub title: String,
    pub nodes: Vec<MenuNode>,
    pub loading: bool,
    pub expanded: HashSet<i32>,
}

impl Service for TrayMenu {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_secs(3600)
    }
}

/// Starts loading an item's menu; the card shows "Loading" until it arrives.
pub fn open(item: &TrayItem) {
    let Some(path) = item.menu.clone() else {
        return;
    };
    {
        let mut menu = TrayMenu::write();
        menu.key = item.key.clone();
        menu.bus = item.bus.clone();
        menu.path = path.clone();
        menu.title = item.title.clone();
        menu.nodes.clear();
        menu.expanded.clear();
        menu.loading = true;
    }
    let bus = item.bus.clone();
    let key = item.key.clone();
    thread::spawn(move || {
        let nodes = fetch(&bus, &path).unwrap_or_default();
        let mut menu = TrayMenu::write();
        if menu.key == key {
            menu.nodes = nodes;
            menu.loading = false;
        }
    });
}

fn fetch(bus: &str, path: &str) -> Option<Vec<MenuNode>> {
    let connection = connection()?;
    // apps build or refresh their menu in AboutToShow
    let _ = connection.call_method(Some(bus), path, Some(MENU), "AboutToShow", &(0i32,));
    let property_names: Vec<&str> = Vec::new();
    let reply = connection
        .call_method(Some(bus), path, Some(MENU), "GetLayout", &(0i32, -1i32, property_names))
        .ok()?;
    let body = reply.body();
    let structure: Structure = body.deserialize().ok()?;
    let layout = structure.fields().get(1)?;
    let color = Theme::read().c.on_surface.hex();
    Some(parse(layout, &color)?.children)
}

fn unwrap_variant<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
    match value {
        Value::Value(inner) => unwrap_variant(inner),
        other => other,
    }
}

/// One `(ia{sv}av)` layout node and everything under it.
pub fn parse(value: &Value<'_>, icon_color: &str) -> Option<MenuNode> {
    let Value::Structure(structure) = unwrap_variant(value) else {
        return None;
    };
    let fields = structure.fields();
    let Value::I32(id) = fields.first()? else {
        return None;
    };

    let mut node = MenuNode { id: *id, enabled: true, visible: true, ..MenuNode::default() };
    let mut toggle_type = String::new();
    let mut toggle_state = false;

    if let Some(Value::Dict(properties)) = fields.get(1) {
        for (key, value) in properties.iter() {
            let Value::Str(key) = key else {
                continue;
            };
            match (key.as_str(), unwrap_variant(value)) {
                ("label", Value::Str(label)) => node.label = clean_label(label),
                ("enabled", Value::Bool(enabled)) => node.enabled = *enabled,
                ("visible", Value::Bool(visible)) => node.visible = *visible,
                ("type", Value::Str(kind)) => node.separator = kind.as_str() == "separator",
                ("toggle-type", Value::Str(kind)) => toggle_type = kind.to_string(),
                ("toggle-state", Value::I32(state)) => toggle_state = *state == 1,
                ("icon-name", Value::Str(name)) => node.icon = icons::lookup(name, None, icon_color),
                _ => {}
            }
        }
    }
    if !toggle_type.is_empty() {
        node.toggle = Some((toggle_type, toggle_state));
    }

    if let Some(Value::Array(children)) = fields.get(2) {
        node.children = children.inner().iter().filter_map(|child| parse(child, icon_color)).collect();
    }

    Some(node)
}

/// Drops GTK/Qt mnemonic underscores: `_Quit` becomes `Quit`, `__` stays `_`.
pub fn clean_label(label: &str) -> String {
    let mut result = String::new();
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                result.push('_');
                chars.next();
            }
            continue;
        }
        result.push(c);
    }
    result
}

fn activate(id: i32) {
    let (bus, path) = {
        let menu = TrayMenu::read();
        (menu.bus.clone(), menu.path.clone())
    };
    Ui::close();
    thread::spawn(move || {
        if let Some(connection) = connection() {
            let timestamp = 0u32;
            let _ = connection.call_method(Some(bus.as_str()), path.as_str(), Some(MENU), "Event", &(id, "clicked", Value::I32(0), timestamp));
        }
    });
}

fn toggle_submenu(id: i32) {
    let mut menu = TrayMenu::write();
    if !menu.expanded.remove(&id) {
        menu.expanded.insert(id);
    }
}

pub fn card(t: &Colors) -> Rectangle {
    let menu = TrayMenu::read();
    let inner = WIDTH - 16.0;

    let mut rows: Vec<Box<dyn Widget>> = Vec::new();
    if !menu.title.is_empty() {
        rows.push(Box::new(
            Rectangle::new()
                .width(inner)
                .height(30.0)
                .padding(amane::Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 })
                .align_child(amane::Start, Center)
                .child(ui::strong(menu.title.clone(), 13.0, t.primary).elide()),
        ));
    }
    if menu.loading {
        rows.push(Box::new(Rectangle::new().width(inner).height(36.0).align_child(Center, Center).child(ui::text("Loading…", 13.0, t.on_surface_variant))));
    } else if menu.nodes.iter().all(|node| !node.visible) {
        rows.push(Box::new(Rectangle::new().width(inner).height(36.0).align_child(Center, Center).child(ui::text("This item has no menu", 13.0, t.on_surface_variant))));
    }
    add_rows(t, &menu.nodes, &menu.expanded, 0, inner, &mut rows);
    drop(menu);

    let column = Column::new(rows).gap(1.0).width(inner);
    let height = ui::height_of(&column);
    let body: Box<dyn Widget> = if height > 520.0 {
        Box::new(ScrollArea::new("tray:menu", column).width(inner).height(520.0))
    } else {
        Box::new(column)
    };
    let height = height.min(520.0) + 16.0;

    let rect = Rectangle::new().width(WIDTH).height(height).radius(18.0);
    crate::ui::glass::surface(rect, t, crate::ui::glass::Kind::Panel, |rect| {
        rect.fill(t.surface_container)
            .border(1.0, crate::theme::alpha(t.outline_variant, 0.5))
            .shadow(amane::Shadow::drop(t.shadow).blur(20.0).offset(0.0, 6.0).opacity(0.35))
    })
        .padding(8.0)
        .on_click(|_| {})
        .child(Row::new(vec![body]))
}

fn add_rows(t: &Colors, nodes: &[MenuNode], expanded: &HashSet<i32>, depth: usize, width: f32, rows: &mut Vec<Box<dyn Widget>>) {
    for node in nodes.iter().filter(|node| node.visible) {
        if node.separator {
            rows.push(Box::new(
                Rectangle::new()
                    .width(width)
                    .height(9.0)
                    .align_child(Center, Center)
                    .child(Rectangle::new().width(width - 16.0).height(1.0).fill(t.outline_variant)),
            ));
            continue;
        }

        let has_children = !node.children.is_empty();
        let open = expanded.contains(&node.id);
        let content = if node.enabled { t.on_surface } else { t.outline };

        let leading: Box<dyn Widget> = match (&node.toggle, &node.icon) {
            (Some((kind, on)), _) => {
                let codepoint = match (kind.as_str(), on) {
                    ("radio", true) => glyphs::CHECK,
                    (_, true) => glyphs::CHECK,
                    _ => ' ',
                };
                Box::new(ui::icon(codepoint, 18.0, t.primary))
            }
            (None, Some(path)) => Box::new(Rectangle::new().width(18.0).height(18.0).fill(amane::Image::contain(path.clone()))),
            (None, None) => Box::new(ui::space(18.0, 18.0)),
        };

        let mut parts: Vec<Box<dyn Widget>> = vec![leading, Box::new(ui::text(node.label.clone(), 14.0, content).elide())];
        if has_children {
            parts.push(Box::new(ui::icon(if open { glyphs::EXPAND_LESS } else { glyphs::EXPAND_MORE }, 18.0, t.on_surface_variant)));
        }

        let id = node.id;
        let enabled = node.enabled;
        let indent = depth as f32 * 14.0;
        let rect = Rectangle::new()
            .width(width)
            .height(34.0)
            .radius(10.0)
            .padding(amane::Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 + indent })
            .align_child(amane::Start, Center)
            .on_click(move |_| {
                if !enabled {
                    return;
                }
                if has_children {
                    toggle_submenu(id);
                } else {
                    activate(id);
                }
            })
            .child(Row::new(parts).gap(10.0).align(Center).width(amane::Parent));
        let rect = if enabled {
            ui::interactive(rect, &format!("tray:menu:{id}"), Color::TRANSPARENT, t.on_surface)
        } else {
            rect
        };
        rows.push(Box::new(rect));

        if has_children && open {
            add_rows(t, &node.children, expanded, depth + 1, width, rows);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use zbus::zvariant::{Array, StructureBuilder};

    #[test]
    fn cleans_mnemonics() {
        assert_eq!(clean_label("_Quit"), "Quit");
        assert_eq!(clean_label("Save__As"), "Save_As");
    }

    #[test]
    fn parses_nested_layout() {
        let mut child_props: HashMap<String, Value> = HashMap::new();
        child_props.insert("label".into(), Value::Value(Box::new(Value::from("_Enable Wi-Fi"))));
        child_props.insert("toggle-type".into(), Value::Value(Box::new(Value::from("checkmark"))));
        child_props.insert("toggle-state".into(), Value::Value(Box::new(Value::I32(1))));
        let child = StructureBuilder::new()
            .add_field(5i32)
            .append_field(Value::from(child_props))
            .append_field(Value::Array(Array::from(Vec::<Value>::new())))
            .build()
            .unwrap();

        let mut separator_props: HashMap<String, Value> = HashMap::new();
        separator_props.insert("type".into(), Value::Value(Box::new(Value::from("separator"))));
        let separator = StructureBuilder::new()
            .add_field(6i32)
            .append_field(Value::from(separator_props))
            .append_field(Value::Array(Array::from(Vec::<Value>::new())))
            .build()
            .unwrap();

        let children = vec![Value::Value(Box::new(Value::Structure(child))), Value::Value(Box::new(Value::Structure(separator)))];
        let root = StructureBuilder::new()
            .add_field(0i32)
            .append_field(Value::from(HashMap::<String, Value>::new()))
            .append_field(Value::Array(Array::from(children)))
            .build()
            .unwrap();

        let node = parse(&Value::Structure(root), "#ffffff").unwrap();
        assert_eq!(node.children.len(), 2);
        assert_eq!(node.children[0].label, "Enable Wi-Fi");
        assert_eq!(node.children[0].toggle, Some((String::from("checkmark"), true)));
        assert!(node.children[1].separator);
    }
}
