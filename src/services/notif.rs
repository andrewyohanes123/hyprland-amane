//! Bookkeeping amane's notification daemon leaves to the shell: which
//! notifications are still shown as toasts, and how many are unread.
//!
//! amane keeps every notification until it's dismissed and ignores timeouts, so a
//! toast here lasts `TOAST_TIME` (critical ones stay until closed) while the
//! notification itself stays in the center.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use amane::{Notifications, Service, Urgency};

use crate::settings::Settings;

pub const TOAST_TIME: Duration = Duration::from_secs(6);

#[derive(Default, Clone, PartialEq)]
pub struct NotificationState {
    /// Arrived since the center was last opened.
    pub unread: usize,
    /// Notifications currently shown as toasts, oldest first.
    pub toasts: Vec<u32>,
}

/// Bookkeeping no window shows, kept apart so updating it never wakes a window.
#[derive(Default)]
struct Seen {
    seen: HashSet<u32>,
    /// Toasts closed by hand or timed out; the notification may still be in the center.
    retired: HashSet<u32>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

fn with_seen<T>(work: impl FnOnce(&mut Seen) -> T) -> T {
    let mut guard = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    work(guard.get_or_insert_with(Seen::default))
}

impl NotificationState {
    pub fn mark_read() {
        if NotificationState::read().unread != 0 {
            NotificationState::write().unread = 0;
        }
    }

    /// Hides a toast without removing the notification from the center.
    pub fn retire(id: u32) {
        with_seen(|seen| seen.retired.insert(id));
        NotificationState::write().toasts.retain(|toast| *toast != id);
    }

    /// Returns how many notifications are new, the toasts to show, and how many exist.
    fn step(now: SystemTime) -> (usize, Vec<u32>, usize) {
        let notifications = Notifications::read();
        let dnd = Settings::read().do_not_disturb;
        let ids: HashSet<u32> = notifications.list().iter().map(|notification| notification.id()).collect();

        with_seen(|seen| {
            let mut added = 0;

            for notification in notifications.list() {
                let id = notification.id();
                if seen.seen.insert(id) {
                    added += 1;
                }

                let age = now.duration_since(notification.received()).unwrap_or_default();
                let lasting = notification.urgency() == Urgency::Critical;
                if (!lasting && age > TOAST_TIME) || dnd {
                    seen.retired.insert(id);
                }
            }

            // forget what the daemon no longer has
            seen.seen.retain(|id| ids.contains(id));
            seen.retired.retain(|id| ids.contains(id));

            let toasts = notifications
                .list()
                .iter()
                .map(|notification| notification.id())
                .filter(|id| !seen.retired.contains(id))
                .collect();

            (added, toasts, ids.len())
        })
    }
}

impl Service for NotificationState {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let (added, toasts, total) = NotificationState::step(SystemTime::now());
            let changed = {
                let current = NotificationState::read();
                added > 0 || current.unread > total || current.toasts != toasts
            };
            if changed {
                // added onto the count as it is now, so a mark_read in between isn't undone
                let mut state = NotificationState::write();
                state.unread = (state.unread + added).min(total);
                state.toasts = toasts;
            }
            thread::sleep(Duration::from_millis(400));
        }
    }
}

/// Removes simple markup (`<b>`, `<i>`, `<a href>`) and entities from a body.
pub fn plain(body: &str) -> String {
    let mut text = String::with_capacity(body.len());
    let mut inside = false;
    for c in body.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => text.push(c),
            _ => {}
        }
    }
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

/// "now", "5m", "3h", or the date for older ones.
pub fn ago(received: SystemTime, now: SystemTime) -> String {
    let seconds = now.duration_since(received).unwrap_or_default().as_secs();
    match seconds {
        0..=59 => String::from("now"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86_399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_markup() {
        assert_eq!(plain("<b>Hi</b> &amp; <a href=\"x\">bye</a>"), "Hi & bye");
        assert_eq!(plain("2 < 3 is true"), "2 ");
    }

    #[test]
    fn describes_age() {
        let now = SystemTime::now();
        assert_eq!(ago(now, now), "now");
        assert_eq!(ago(now - Duration::from_secs(300), now), "5m");
        assert_eq!(ago(now - Duration::from_secs(7200), now), "2h");
    }
}
