//! Which control the pointer is over.
//!
//! amane redraws only the window a pointer event happened in, so a plain static is
//! enough here and hovering never wakes the other windows.

use std::sync::Mutex;

static HOVERED: Mutex<Option<String>> = Mutex::new(None);

pub fn is(key: &str) -> bool {
    HOVERED
        .lock()
        .map(|hovered| hovered.as_deref() == Some(key))
        .unwrap_or(false)
}

pub fn track(key: &str) -> impl Fn(bool) + 'static {
    let key = key.to_string();
    move |inside| {
        let Ok(mut hovered) = HOVERED.lock() else {
            return;
        };
        if inside {
            *hovered = Some(key.clone());
        } else if hovered.as_deref() == Some(key.as_str()) {
            *hovered = None;
        }
    }
}
