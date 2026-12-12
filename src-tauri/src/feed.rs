//! What the fleet did, kept across runs.
//!
//! The panel holds its own copy of the stream while it is open (`feed.svelte.ts`),
//! but that copy dies with the page, and the question the feed answers — "what
//! happened this morning?" — is usually asked after the window has been closed
//! and reopened. So the host writes every event it detects to one append-only
//! file and hands back the tail of it on request.
//!
//! Three deliberately dull choices:
//!
//! - **One line of JSON per event, appended.** A feed is a log; rewriting a
//!   2000-entry array on every scan to add one line would be the only
//!   expensive thing in the scan path.
//! - **No new shape.** `watch::Event` is stored as it is serialised for the
//!   webview, so there is one definition of an event and the file is readable
//!   by anything that can read the panel's own payloads.
//! - **A half-written line is skipped, not an error.** The process can be
//!   killed mid-append; one truncated line at the end of the file costs one
//!   event, and refusing to load the rest would cost all of them.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

use crate::watch::Event;

const FILE: &str = "feed.jsonl";

/// Events kept in memory, and the most the file is trimmed back to. Enough for
/// a long day of a busy fleet; past that the oldest lines are what nobody is
/// going to ask for.
pub const CAP: usize = 2000;

/// Rotate once the file passes this. A rotation keeps the newest `CAP` events
/// and drops the rest, so the file is bounded by whichever of the two limits
/// bites first.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// How far back the file is allowed to reach. Older lines are dropped when the
/// file is read, which is the only time anybody would see them.
const RETAIN_MS: i64 = 7 * 24 * 60 * 60 * 1000;

pub fn path() -> Option<PathBuf> {
    crate::paths::state_dir().map(|dir| dir.join(FILE))
}

/// The ring and the file behind it.
///
/// `path` is `None` when the platform will not say where to put state; the
/// store then works entirely in memory, which is what every other state file
/// in FleetView degrades to.
#[derive(Debug, Default)]
pub struct Store {
    ring: VecDeque<Event>,
    path: Option<PathBuf>,
    /// The file's size as last known, so the rotation check is not a `stat`
    /// per scan.
    bytes: u64,
}

impl Store {
    /// Reads the tail of the stored file. Called once at startup; a missing,
    /// unreadable or corrupt file is a store that starts empty.
    pub fn load() -> Self {
        let path = path();
        let mut store = Store {
            ring: VecDeque::new(),
            bytes: 0,
            path: path.clone(),
        };
        let Some(path) = path else { return store };
        let Ok(text) = fs::read_to_string(&path) else {
            return store;
        };
        store.bytes = text.len() as u64;
        store.ring = parse(&text, crate::metrics::now_ms()).into();
        store
    }

    /// For the tests, and for a run with nowhere to write: a store that keeps
    /// the ring and nothing else.
    #[cfg(test)]
    fn in_dir(dir: &Path) -> Self {
        Store {
            ring: VecDeque::new(),
            path: Some(dir.join(FILE)),
            bytes: 0,
        }
    }

    /// Takes a scan's events: into the ring, then onto the end of the file.
    ///
    /// Write failures are dropped on the floor. The feed is a convenience, and
    /// a full or read-only disk must not stop the scan that found the events —
    /// the panel's live stream carries them either way.
    pub fn record(&mut self, events: &[Event]) {
        if events.is_empty() {
            return;
        }
        for event in events {
            if self.ring.len() == CAP {
                self.ring.pop_front();
            }
            self.ring.push_back(event.clone());
        }
        self.append(events);
    }

    fn append(&mut self, events: &[Event]) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let mut text = String::new();
        for event in events {
            if let Ok(line) = serde_json::to_string(event) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        if text.is_empty() {
            return;
        }
        let ok = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .is_ok();
        if !ok {
            return;
        }
        self.bytes += text.len() as u64;
        if self.bytes > MAX_BYTES {
            self.rotate();
        }
    }

    /// Rewrites the file from the ring — which is already the newest `CAP`
    /// events — through a temporary file, so a crash mid-rotation leaves the
    /// previous file rather than half of one.
    fn rotate(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let mut text = String::new();
        for event in &self.ring {
            if let Ok(line) = serde_json::to_string(event) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let temp = path.with_extension("jsonl.tmp");
        if fs::write(&temp, &text).is_ok() && fs::rename(&temp, &path).is_ok() {
            self.bytes = text.len() as u64;
        }
    }

    /// The newest events first, filtered as the panel asked.
    ///
    /// `since` is exclusive and in epoch milliseconds, so a panel that already
    /// has a tail asks for what it is missing. `limit` of zero means `CAP`:
    /// an unasked question gets the whole ring, not nothing.
    pub fn events(&self, since: Option<i64>, session_id: Option<&str>, limit: u32) -> Vec<Event> {
        let want = if limit == 0 {
            CAP
        } else {
            (limit as usize).min(CAP)
        };
        self.ring
            .iter()
            .rev()
            .filter(|e| since.is_none_or(|t| e.at > t))
            .filter(|e| session_id.is_none_or(|id| e.session_id == id))
            .take(want)
            .cloned()
            .collect()
    }

    /// Forgets everything, file included. The user asked.
    pub fn clear(&mut self) {
        self.ring.clear();
        self.bytes = 0;
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.ring.len()
    }
}

/// Parses a stored file into the events worth keeping: oldest first, at most
/// `CAP` of them, nothing older than `RETAIN_MS`.
///
/// Pure, so the three things that go wrong with a log file — a truncated last
/// line, a line from a build whose events this one does not know, and a week
/// of history nobody wants — are tested by passing text in.
fn parse(text: &str, now: i64) -> Vec<Event> {
    let floor = now - RETAIN_MS;
    let mut out: Vec<Event> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Event>(line).ok())
        .filter(|e| e.at >= floor)
        .collect();
    if out.len() > CAP {
        out.drain(..out.len() - CAP);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Ownership, SessionState};
    use crate::watch::EventKind;
    use std::sync::atomic::{AtomicU32, Ordering};

    const NOW: i64 = 1_700_000_000_000;

    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fleetview-feed-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn event(id: &str, at: i64, kind: EventKind) -> Event {
        Event {
            session_id: id.to_string(),
            name: format!("session {id}"),
            cwd: "C:/code/app".to_string(),
            ownership: Ownership::Attached,
            at,
            kind,
        }
    }

    fn step(id: &str, at: i64) -> Event {
        event(
            id,
            at,
            EventKind::Doing {
                text: format!("step at {at}"),
            },
        )
    }

    fn lines(path: &Path) -> usize {
        fs::read_to_string(path).unwrap().lines().count()
    }

    #[test]
    fn appends_one_line_per_event_and_reads_them_back() {
        let dir = scratch("append");
        let mut store = Store::in_dir(&dir);
        store.record(&[step("a", NOW), step("b", NOW + 1)]);
        store.record(&[event("a", NOW + 2, EventKind::Finished)]);

        let path = dir.join(FILE);
        assert_eq!(lines(&path), 3);

        let reloaded = parse(&fs::read_to_string(&path).unwrap(), NOW + 3);
        assert_eq!(reloaded.len(), 3);
        assert_eq!(reloaded[2].kind, EventKind::Finished);
        // The order on disk is the order they happened in.
        assert_eq!(reloaded[0].at, NOW);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skips_a_half_written_line() {
        // The process was killed mid-append: the last line is a prefix of
        // JSON. Everything before it is still good.
        let whole = serde_json::to_string(&step("a", NOW)).unwrap();
        let cut = &whole[..whole.len() / 2];
        let text = format!("{whole}\n{whole}\n{cut}");

        let out = parse(&text, NOW);
        assert_eq!(out.len(), 2, "the truncated tail costs one event, not all");
    }

    #[test]
    fn skips_a_line_this_build_cannot_read() {
        // A kind added by a newer build, and a line that is not JSON at all.
        let whole = serde_json::to_string(&step("a", NOW)).unwrap();
        let text = format!(
            "{whole}\n{{\"sessionId\":\"a\",\"kind\":\"somethingNew\"}}\nnot json at all\n{whole}\n"
        );
        assert_eq!(parse(&text, NOW).len(), 2);
    }

    #[test]
    fn drops_what_is_older_than_a_week() {
        let old = serde_json::to_string(&step("a", NOW - RETAIN_MS - 1)).unwrap();
        let edge = serde_json::to_string(&step("a", NOW - RETAIN_MS)).unwrap();
        let fresh = serde_json::to_string(&step("a", NOW)).unwrap();

        let out = parse(&format!("{old}\n{edge}\n{fresh}\n"), NOW);
        assert_eq!(out.len(), 2, "the week-old line goes, the edge stays");
        assert_eq!(out[0].at, NOW - RETAIN_MS);
    }

    #[test]
    fn keeps_only_the_newest_cap_events_on_load() {
        let mut text = String::new();
        for i in 0..CAP + 10 {
            text.push_str(&serde_json::to_string(&step("a", NOW + i as i64)).unwrap());
            text.push('\n');
        }
        let out = parse(&text, NOW + CAP as i64 + 10);
        assert_eq!(out.len(), CAP);
        assert_eq!(out[0].at, NOW + 10, "the oldest ten are the ones dropped");
    }

    #[test]
    fn the_ring_is_bounded_whatever_the_file_does() {
        let dir = scratch("ring");
        let mut store = Store::in_dir(&dir);
        let many: Vec<Event> = (0..CAP + 5).map(|i| step("a", NOW + i as i64)).collect();
        store.record(&many);
        assert_eq!(store.len(), CAP);
        assert_eq!(store.events(None, None, 1)[0].at, NOW + CAP as i64 + 4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_a_file_that_has_grown_past_the_limit() {
        let dir = scratch("rotate");
        let mut store = Store::in_dir(&dir);
        // Pretend the file is already at the limit: the next append tips it
        // over, and what is left is the ring and nothing else.
        store.record(&[step("a", NOW)]);
        store.bytes = MAX_BYTES;
        store.record(&[step("a", NOW + 1), step("b", NOW + 2)]);

        let path = dir.join(FILE);
        assert_eq!(lines(&path), 3, "the ring is written back whole");
        assert!(store.bytes < MAX_BYTES, "the size is the new file's");
        assert!(
            !path.with_extension("jsonl.tmp").exists(),
            "the temporary file does not survive the rotation"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rotation_is_what_bounds_a_long_run() {
        let dir = scratch("bound");
        let mut store = Store::in_dir(&dir);
        for i in 0..CAP + 50 {
            store.record(&[step("a", NOW + i as i64)]);
            // The limit is reached over and over; each rotation trims the file
            // back to the ring.
            store.bytes = store.bytes.max(MAX_BYTES + 1);
            store.record(&[step("b", NOW + i as i64)]);
        }
        assert_eq!(store.len(), CAP);
        assert!(lines(&dir.join(FILE)) <= CAP + 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn answers_newest_first_and_filters_as_asked() {
        let dir = scratch("query");
        let mut store = Store::in_dir(&dir);
        store.record(&[
            step("a", NOW),
            step("b", NOW + 1),
            event("a", NOW + 2, EventKind::Finished),
        ]);

        let all = store.events(None, None, 0);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].at, NOW + 2, "newest first");

        assert_eq!(store.events(None, None, 2).len(), 2);

        let mine = store.events(None, Some("a"), 0);
        assert_eq!(mine.len(), 2);
        assert!(mine.iter().all(|e| e.session_id == "a"));

        // `since` is exclusive: a panel that has NOW+1 asks for what came
        // after it and is not handed the line it already has.
        let newer = store.events(Some(NOW + 1), None, 0);
        assert_eq!(newer.len(), 1);
        assert_eq!(newer[0].at, NOW + 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clear_takes_the_file_with_it() {
        let dir = scratch("clear");
        let mut store = Store::in_dir(&dir);
        store.record(&[step("a", NOW)]);
        assert!(dir.join(FILE).exists());

        store.clear();
        assert_eq!(store.len(), 0);
        assert!(!dir.join(FILE).exists());

        // And the store still works afterwards.
        store.record(&[step("a", NOW + 1)]);
        assert_eq!(lines(&dir.join(FILE)), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_store_with_nowhere_to_write_still_keeps_the_ring() {
        let mut store = Store::default();
        store.record(&[step("a", NOW), event("a", NOW + 1, EventKind::Slept)]);
        assert_eq!(store.events(None, None, 0).len(), 2);
    }

    /// The stored line is the same JSON the panel receives live, so one parser
    /// reads both.
    #[test]
    fn the_stored_line_is_the_wire_format() {
        let line = serde_json::to_string(&event(
            "a",
            NOW,
            EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Permission,
            },
        ))
        .unwrap();
        assert!(line.contains("\"kind\":\"stateChanged\""), "{line}");
        assert!(line.contains("\"to\":\"permission\""), "{line}");
        assert!(!line.contains('\n'), "one event is one line");
    }
}
