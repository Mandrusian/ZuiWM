//! Notifications.
use crate::tray::{BusMsg, BusTx};
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::fdo::RequestNameFlags;
use zbus::zvariant::OwnedValue;

pub const SUMMARY_MAX: usize = 120;
pub const BODY_MAX: usize = 400;
const BODY_LINES: usize = 4;
const TIMEOUT_MS: u32 = 5000;
const VISIBLE_MAX: usize = 3;
const QUEUE_MAX: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: u32,
    pub summary: String,
    pub body: String,
    /// 0 means it stays until dismissed.
    pub timeout_ms: u32,
}

impl Note {
    /// Cleans up what a client sent. A negative `expire` asks for the default timeout.
    pub fn new(id: u32, summary: &str, body: &str, expire: i32) -> Note {
        let summary = clean(summary).split_whitespace().collect::<Vec<_>>().join(" ");
        let lines: Vec<String> = clean(body).trim().lines().take(BODY_LINES).map(|l| l.trim_end().to_string()).collect();
        Note {
            id,
            summary: summary.chars().take(SUMMARY_MAX).collect(),
            body: lines.join("\n").chars().take(BODY_MAX).collect(),
            timeout_ms: u32::try_from(expire).unwrap_or(TIMEOUT_MS),
        }
    }
}

/// Bounded, markup-free text without control characters other than newlines.
fn clean(s: &str) -> String {
    let cut: String = s.chars().take(8 * BODY_MAX).collect();
    strip_markup(&cut).chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect()
}

/// Removes tags and decodes the basic entities.
pub fn strip_markup(s: &str) -> String {
    const ENTITIES: [(&str, char); 5] = [("&lt;", '<'), ("&gt;", '>'), ("&amp;", '&'), ("&quot;", '"'), ("&apos;", '\'')];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c == '<' && rest[1..].starts_with(|n: char| n.is_ascii_alphabetic() || n == '/') {
            if let Some(end) = rest.find('>') {
                rest = &rest[end + 1..];
                continue;
            }
        }
        if let Some((name, ch)) = ENTITIES.iter().find(|(name, _)| rest.starts_with(name)) {
            out.push(*ch);
            rest = &rest[name.len()..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Notes in arrival order: the first three show, the rest wait.
#[derive(Debug, Default)]
pub struct Queue {
    notes: Vec<Note>,
}

impl Queue {
    pub fn push(&mut self, note: Note) {
        match self.notes.iter_mut().find(|n| n.id == note.id) {
            Some(old) => *old = note,
            None => {
                // A flood drops the oldest waiting note, never one on screen.
                if self.notes.len() >= QUEUE_MAX {
                    self.notes.remove(VISIBLE_MAX);
                }
                self.notes.push(note);
            }
        }
    }

    pub fn close(&mut self, id: u32) {
        self.notes.retain(|n| n.id != id);
    }

    pub fn visible(&self) -> &[Note] {
        &self.notes[..self.notes.len().min(VISIBLE_MAX)]
    }
}

const PATH: &str = "/org/freedesktop/Notifications";
const NAME: &str = "org.freedesktop.Notifications";

struct Server {
    tx: BusTx,
    last_id: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        _app_name: &str,
        replaces_id: u32,
        _app_icon: &str,
        summary: &str,
        body: &str,
        _actions: Vec<String>,
        _hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.last_id = self.last_id.checked_add(1).unwrap_or(1);
            self.last_id
        };
        self.tx.send(BusMsg::Notify(Note::new(id, summary, body, expire_timeout)));
        id
    }

    async fn close_notification(&self, id: u32, #[zbus(connection)] conn: &zbus::Connection) {
        self.tx.send(BusMsg::CloseNote(id));
        // Reason 3: closed by a call to CloseNotification.
        if let Err(e) = conn.emit_signal(None::<&str>, PATH, NAME, "NotificationClosed", &(id, 3u32)).await {
            eprintln!("zuiwm: notifications: {e}");
        }
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("zuiwm".into(), "zuiwm".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// Serves org.freedesktop.Notifications on an existing connection.
pub fn serve(conn: &Connection, tx: BusTx) -> zbus::Result<()> {
    conn.object_server().at(PATH, Server { tx, last_id: 0 })?;
    conn.request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32) -> Note {
        Note::new(id, "s", "b", -1)
    }

    #[test]
    fn markup_stripped() {
        let n = Note::new(1, "<b>Hi</b>\nthere", "<a href=\"x\">link</a> a &lt; b &amp;&amp; c < d", -1);
        assert_eq!(n.summary, "Hi there");
        assert_eq!(n.body, "link a < b && c < d");
        assert_eq!(strip_markup("&amp;lt; &bogus; &"), "&lt; &bogus; &");
    }

    #[test]
    fn huge_body_truncated_to_4_lines() {
        let n = Note::new(1, &"s".repeat(100_000), &"line\n".repeat(100_000), -1);
        assert_eq!(n.body, "line\nline\nline\nline");
        assert!(n.summary.chars().count() <= SUMMARY_MAX);
        assert!(Note::new(1, "", &"é<".repeat(100_000), -1).body.chars().count() <= BODY_MAX);
    }

    #[test]
    fn timeouts() {
        assert_eq!(Note::new(1, "", "", -1).timeout_ms, 5000);
        assert_eq!(Note::new(1, "", "", 0).timeout_ms, 0);
        assert_eq!(Note::new(1, "", "", 70).timeout_ms, 70);
    }

    #[test]
    fn fourth_note_queued() {
        let mut q = Queue::default();
        (1..=4).for_each(|i| q.push(note(i)));
        let ids = |q: &Queue| q.visible().iter().map(|n| n.id).collect::<Vec<_>>();
        assert_eq!(ids(&q), [1, 2, 3]);
        q.push(Note::new(2, "new", "", -1));
        assert_eq!((ids(&q), q.visible()[1].summary.as_str()), (vec![1, 2, 3], "new"));
        q.close(1);
        assert_eq!(ids(&q), [2, 3, 4]);
    }

    #[test]
    fn flood_is_bounded() {
        let mut q = Queue::default();
        (1..=10_000).for_each(|i| q.push(note(i)));
        assert_eq!(q.notes.len(), QUEUE_MAX);
        assert_eq!(q.visible()[0].id, 1);
    }
}
