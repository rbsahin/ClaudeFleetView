//! What happened, in order — the other half of the table.
//!
//! The session list answers "what is going on now". It cannot answer "what
//! happened while I was out", because every scan overwrites the last. So one
//! consumer of [`crate::watch`] keeps the events instead of acting on them: a
//! ring buffer in memory for the panel to read, and an append-only
//! `feed.jsonl` in the state directory, so that closing the window is not the
//! same as forgetting the morning.
//!
//! Nothing is recomputed here. A feed entry *is* a [`Event`], stored
//! verbatim; if the feed and a notification disagreed about what happened one
//! of them would be lying, and neither is the place to decide.
//!
//! Three limits keep the file from becoming a log nobody asked for:
//!
//! * **[`CAP`] events in memory.** The drawer shows a few screens; a panel
//!   left running for a week does not get to hold a week of steps in RAM.
//! * **[`MAX_BYTES`] and [`MAX_AGE_MS`] on disk**, enforced by rewriting the
//!   file from the ring rather than by trimming it in place: the ring is
//!   already the bounded, pruned answer, and a rewrite cannot leave the file
//!   cut mid-record.
//! * **A per-session budget on `Doing`.** A working session renames its
//!   current step several times a second, and `watch` can only drop the
//!   repeats — the steps are genuinely different. So the burst is capped
//!   here, by [`admit`]. Every other kind passes free: a session going quiet
//!   or dying is never noise, and must not be the event that falls over the
//!   edge of a busy session's budget.
//!
//! None of this is allowed to fail upwards. An unwritable state directory
//! costs the user their history across restarts; it must not cost them the
//! scan, so every file error is swallowed and the ring carries on alone.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::watch::{Event, EventKind};

const FILE: &str = "feed.jsonl";

/// How many events are held in memory.
pub const CAP: usize = 2000;

/// The size at which the file is rewritten from the ring. Generous: an event
/// is a few hundred bytes, so this is weeks of ordinary use and still a file
/// that can be read in one go at startup.
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// How far back the feed goes. Older events are dropped when the file is read
/// and when it is rewritten — "what happened this morning" has no use for
/// last month.
pub const MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// How many `Doing` events one session may contribute per [`WINDOW_MS`].
/// Above that the step is dropped: the drawer is a record of what a session
/// did, not a transcript of how it phrased it.
pub const DOING_PER_WINDOW: usize = 6;

/// The budget window.
pub const WINDOW_MS: i64 = 60 * 1000;

/// Most events one query may return, whatever it asks for. The drawer pages;
/// handing the webview the whole ring in a single payload would not help it.
pub const QUERY_MAX: u32 = 500;

/// What one session has spent of its `Doing` budget, and when the window it
/// spent it in opened.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Budget {
    pub window_at: i64,
    pub spent: usize,
}

/// Whether this event is kept, charging the session's budget if it is one of
/// the kinds that has one.
///
/// Pure, and the only rate rule in the module: `Doing` is capped per session
/// per window, everything else passes without spending anything.
///
/// A clock that has gone backwards (`now` is wall time) opens a fresh window
/// rather than reading as "ages ago" and leaving the budget permanently
/// unspendable — or permanently free.
pub fn admit(budgets: &mut HashMap<String, Budget>, event: &Event, now: i64) -> bool {
    if !matches!(event.kind, EventKind::Doing(_)) {
        return true;
    }
    // A fresh budget's window opens now, not at the epoch: `Default` would
    // date it to 1970 and the first scan of a run would arrive to find it
    // already expired — harmless here, but it would make the window's first
    // minute depend on when the process started.
    let b = budgets
        .entry(event.session_id.clone())
        .or_insert(Budget {
            window_at: now,
            spent: 0,
        });
    if now < b.window_at || now - b.window_at >= WINDOW_MS {
        b.window_at = now;
        b.spent = 0;
    }
    if b.spent >= DOING_PER_WINDOW {
        return false;
    }
    b.spent += 1;
    true
}

/// Reads a stored feed back.
///
/// Every line is parsed on its own and one that will not parse is skipped:
/// the file is appended to by a process that can be killed mid-write, so the
/// last line of a crashed run is routinely half a record. One bad line is no
/// evidence about the others, and refusing the file over it would throw away
/// the week to save the second.
pub fn parse_lines(text: &str) -> Vec<Event> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<Event>(line).ok())
        .collect()
}

/// Drops events older than [`MAX_AGE_MS`] and keeps at most the newest
/// [`CAP`] of what is left. Order is preserved: the file is written oldest
/// first and read back the same way.
///
/// An event stamped in the future is kept. That is a clock that moved, not a
/// mistake to correct, and dropping it would make the feed lose entries it
/// had only just written.
pub fn prune(events: Vec<Event>, now: i64) -> VecDeque<Event> {
    let floor = now - MAX_AGE_MS;
    let mut kept: VecDeque<Event> = events.into_iter().filter(|e| e.at >= floor).collect();
    while kept.len() > CAP {
        kept.pop_front();
    }
    kept
}

/// Picks what a query asked for, newest first.
///
/// `since` is exclusive, so a drawer that asks again with the stamp of the
/// newest event it already has does not get that event back. Pure, so the
/// filter the panel sees is the filter the tests see.
pub fn select(
    ring: &VecDeque<Event>,
    since: Option<i64>,
    session_id: Option<&str>,
    limit: u32,
) -> Vec<Event> {
    let limit = if limit == 0 {
        QUERY_MAX
    } else {
        limit.min(QUERY_MAX)
    } as usize;
    ring.iter()
        .rev()
        .filter(|e| since.is_none_or(|t| e.at > t))
        .filter(|e| session_id.is_none_or(|id| e.session_id == id))
        .take(limit)
        .cloned()
        .collect()
}

/// Whether the file should be rewritten from the ring rather than appended to
/// any further: it has grown past [`MAX_BYTES`], or its oldest entry is past
/// [`MAX_AGE_MS`] and so is no longer in the ring at all.
pub fn stale(bytes: u64, oldest: Option<i64>, now: i64) -> bool {
    bytes > MAX_BYTES || oldest.is_some_and(|at| now - at > MAX_AGE_MS)
}

/// The feed as the broadcast path holds it: the ring, the budgets, and the
/// file it mirrors into.
#[derive(Debug, Default)]
pub struct Feed {
    ring: VecDeque<Event>,
    budgets: HashMap<String, Budget>,
    /// `None` when the platform would not give a state directory. The ring
    /// still works; it just does not survive a restart.
    file: Option<PathBuf>,
    /// The file's size as last known, so the rotation check is not a `stat`
    /// per scan.
    bytes: u64,
    /// The stamp of the oldest event *in the file*, which stops being the
    /// oldest in the ring once the ring has rolled over.
    oldest: Option<i64>,
}

impl Feed {
    /// The feed with whatever is on disk already in it, pruned to the limits.
    /// A first run, an unreadable file and a corrupt one all give an empty
    /// feed, which is what a first run looks like anyway.
    pub fn from_stored() -> Self {
        let file = crate::paths::state_dir().map(|dir| dir.join(FILE));
        let now = crate::metrics::now_ms();
        let stored = file
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_default();
        let ring = prune(parse_lines(&stored), now);
        let mut feed = Self {
            oldest: ring.front().map(|e| e.at),
            ring,
            budgets: HashMap::new(),
            file,
            bytes: stored.len() as u64,
        };
        // Reading may have thrown away lines the file still holds; the
        // rewrite below is what actually shortens it.
        feed.settle(now);
        feed
    }

    /// Folds one scan's events in. Returns how many were kept, which is only
    /// of interest to a caller wanting to skip work it does not need.
    pub fn push(&mut self, events: &[Event], now: i64) -> usize {
        let mut lines = String::new();
        let mut kept = 0;
        for e in events {
            if !admit(&mut self.budgets, e, now) {
                continue;
            }
            if let Ok(json) = serde_json::to_string(e) {
                lines.push_str(&json);
                lines.push('\n');
            }
            self.ring.push_back(e.clone());
            kept += 1;
        }
        while self.ring.len() > CAP {
            self.ring.pop_front();
        }
        if kept == 0 {
            return 0;
        }
        self.append(&lines);
        self.settle(now);
        kept
    }

    pub fn query(&self, since: Option<i64>, session_id: Option<&str>, limit: u32) -> Vec<Event> {
        select(&self.ring, since, session_id, limit)
    }

    /// Forgets everything, the file included. The user asked; an empty file
    /// is left rather than no file, so the next append does not have to
    /// wonder whether the directory is writable.
    pub fn clear(&mut self) {
        self.ring.clear();
        self.budgets.clear();
        self.oldest = None;
        self.bytes = 0;
        if let Some(path) = &self.file {
            let _ = fs::write(path, "");
        }
    }

    /// Drops the budget of a session that is gone, so a reused id does not
    /// inherit a spent window. Called with the ids the scan still has — the
    /// ring deliberately keeps the events of sessions that have ended, which
    /// is most of what the feed is for.
    pub fn retain(&mut self, present: &[String]) {
        self.budgets.retain(|id, _| present.contains(id));
    }

    fn append(&mut self, text: &str) {
        let Some(path) = &self.file else { return };
        let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
            return;
        };
        if file.write_all(text.as_bytes()).is_ok() {
            self.bytes += text.len() as u64;
            if self.oldest.is_none() {
                self.oldest = self.ring.front().map(|e| e.at);
            }
        }
    }

    /// Rewrites the file from the ring once the stored copy has outgrown its
    /// limits. The ring is the pruned answer, so this is also what enforces
    /// the age limit — on a panel left running for a fortnight as well as on
    /// one restarted every morning.
    fn settle(&mut self, now: i64) {
        if !stale(self.bytes, self.oldest, now) {
            return;
        }
        let Some(path) = self.file.clone() else { return };
        self.ring = prune(Vec::from(std::mem::take(&mut self.ring)), now);
        let text = render(&self.ring);
        if write_atomic(&path, &text).is_ok() {
            self.bytes = text.len() as u64;
            self.oldest = self.ring.front().map(|e| e.at);
        }
    }
}

/// The ring as the file's contents, oldest first.
fn render(ring: &VecDeque<Event>) -> String {
    let mut out = String::new();
    for e in ring {
        if let Ok(json) = serde_json::to_string(e) {
            out.push_str(&json);
            out.push('\n');
        }
    }
    out
}

/// Through a temporary file in the same directory, like the preferences: a
/// crash during a rewrite leaves the previous feed rather than half of one.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let temp = path.with_extension("jsonl.tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SessionState;

    fn event(id: &str, at: i64, kind: EventKind) -> Event {
        Event {
            at,
            session_id: id.to_string(),
            name: format!("{id}-name"),
            cwd: "C:\\Projeler\\fleetview".to_string(),
            owned: true,
            kind,
        }
    }

    fn doing(id: &str, at: i64, what: &str) -> Event {
        event(id, at, EventKind::Doing(what.to_string()))
    }

    #[test]
    fn every_kind_of_event_survives_the_round_trip_through_a_line() {
        for kind in [
            EventKind::Started,
            EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Idle,
            },
            EventKind::Doing("Reading feed.rs".to_string()),
            EventKind::Finished,
            EventKind::Vanished,
            EventKind::Slept,
            EventKind::Woke,
            EventKind::ContextCrossed(85),
            EventKind::GitChanged,
        ] {
            let e = event("a", 1_000, kind);
            let line = serde_json::to_string(&e).expect("serialise");
            assert_eq!(parse_lines(&line), vec![e], "line was {line}");
        }
    }

    #[test]
    fn a_half_written_last_line_is_skipped_and_the_rest_is_read() {
        let good = serde_json::to_string(&event("a", 10, EventKind::Started)).unwrap();
        let also = serde_json::to_string(&event("b", 20, EventKind::Finished)).unwrap();
        // What a process killed mid-append leaves behind.
        let half = &also[..also.len() / 2];
        let text = format!("{good}\n{also}\n{half}");

        let read = parse_lines(&text);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].session_id, "a");
        assert_eq!(read[1].session_id, "b");
    }

    #[test]
    fn a_blank_line_or_a_record_from_another_build_costs_only_itself() {
        let good = serde_json::to_string(&event("a", 10, EventKind::Started)).unwrap();
        let text = format!("\n{good}\n\n{{\"kind\":\"invented\",\"at\":1}}\nnot json at all\n");
        assert_eq!(parse_lines(&text).len(), 1);
    }

    #[test]
    fn a_burst_of_steps_from_one_session_is_capped() {
        let mut budgets = HashMap::new();
        let kept = (0..20)
            .filter(|i| admit(&mut budgets, &doing("a", 1_000, &format!("step {i}")), 1_000))
            .count();
        assert_eq!(kept, DOING_PER_WINDOW);
    }

    #[test]
    fn the_budget_is_per_session() {
        let mut budgets = HashMap::new();
        for i in 0..DOING_PER_WINDOW {
            assert!(admit(&mut budgets, &doing("a", 0, &format!("{i}")), 0));
        }
        assert!(!admit(&mut budgets, &doing("a", 0, "over"), 0));
        assert!(
            admit(&mut budgets, &doing("b", 0, "mine"), 0),
            "one noisy session does not spend another's budget"
        );
    }

    #[test]
    fn the_budget_refills_with_the_window() {
        let mut budgets = HashMap::new();
        for i in 0..DOING_PER_WINDOW {
            admit(&mut budgets, &doing("a", 0, &format!("{i}")), 0);
        }
        let edge = WINDOW_MS - 1;
        assert!(!admit(&mut budgets, &doing("a", edge, "still"), edge));
        assert!(admit(&mut budgets, &doing("a", WINDOW_MS, "fresh"), WINDOW_MS));
    }

    #[test]
    fn a_clock_that_went_backwards_does_not_hand_out_an_unlimited_window() {
        let mut budgets = HashMap::new();
        for i in 0..DOING_PER_WINDOW {
            admit(&mut budgets, &doing("a", 10_000, &format!("{i}")), 10_000);
        }
        // Time jumped back. That is a new window, not a free one.
        assert!(admit(&mut budgets, &doing("a", 5_000, "after"), 5_000));
        for i in 0..DOING_PER_WINDOW - 1 {
            admit(&mut budgets, &doing("a", 5_000, &format!("x{i}")), 5_000);
        }
        assert!(!admit(&mut budgets, &doing("a", 5_000, "over"), 5_000));
    }

    #[test]
    fn news_is_never_dropped_however_busy_the_session_is() {
        let mut budgets = HashMap::new();
        for i in 0..50 {
            admit(&mut budgets, &doing("a", 0, &format!("{i}")), 0);
        }
        for kind in [
            EventKind::Finished,
            EventKind::Vanished,
            EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Permission,
            },
            EventKind::ContextCrossed(95),
        ] {
            assert!(admit(&mut budgets, &event("a", 0, kind), 0));
        }
    }

    #[test]
    fn pruning_drops_the_old_and_then_the_excess() {
        let week = MAX_AGE_MS;
        let events = vec![
            event("old", 1_000, EventKind::Started),
            event("fresh", week + 2_000, EventKind::Started),
        ];
        let kept = prune(events, week + 2_000);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].session_id, "fresh");

        let many: Vec<Event> = (0..CAP as i64 + 10)
            .map(|i| event(&format!("s{i}"), 1_000 + i, EventKind::Started))
            .collect();
        let kept = prune(many, 1_000);
        assert_eq!(kept.len(), CAP);
        assert_eq!(
            kept.front().unwrap().session_id,
            "s10",
            "the oldest go, not the newest"
        );
    }

    #[test]
    fn an_event_stamped_in_the_future_is_kept() {
        let kept = prune(vec![event("a", 9_999_999, EventKind::Started)], 1_000);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn a_query_reads_newest_first_and_since_is_exclusive() {
        let ring: VecDeque<Event> = (1..=5)
            .map(|i| event("a", i * 100, EventKind::Started))
            .collect();
        let all = select(&ring, None, None, 0);
        assert_eq!(
            all.iter().map(|e| e.at).collect::<Vec<_>>(),
            vec![500, 400, 300, 200, 100]
        );
        let after = select(&ring, Some(300), None, 0);
        assert_eq!(after.iter().map(|e| e.at).collect::<Vec<_>>(), vec![500, 400]);
    }

    #[test]
    fn a_query_can_ask_about_one_session_and_is_capped() {
        let mut ring: VecDeque<Event> = VecDeque::new();
        for i in 0..10 {
            ring.push_back(event("a", i, EventKind::Started));
            ring.push_back(event("b", i, EventKind::Started));
        }
        let mine = select(&ring, None, Some("b"), 0);
        assert_eq!(mine.len(), 10);
        assert!(mine.iter().all(|e| e.session_id == "b"));

        assert_eq!(select(&ring, None, None, 3).len(), 3);
        assert_eq!(
            select(&ring, None, None, QUERY_MAX + 1_000).len(),
            20,
            "a limit past the ceiling is the ceiling, not an error"
        );
    }

    #[test]
    fn a_file_is_stale_when_it_is_too_big_or_too_old() {
        assert!(!stale(0, None, 1_000));
        assert!(!stale(MAX_BYTES, Some(1_000), 1_000));
        assert!(stale(MAX_BYTES + 1, None, 1_000));
        assert!(stale(10, Some(0), MAX_AGE_MS + 1));
        assert!(
            !stale(10, Some(0), MAX_AGE_MS),
            "exactly at the limit is still inside it"
        );
    }

    #[test]
    fn the_ring_holds_the_newest_cap_events_and_no_more() {
        let mut feed = Feed::default();
        let events: Vec<Event> = (0..CAP as i64 + 5)
            .map(|i| event(&format!("s{i}"), i, EventKind::Started))
            .collect();
        feed.push(&events, 0);
        assert_eq!(feed.ring.len(), CAP);
        assert_eq!(
            feed.query(None, None, 1)[0].session_id,
            format!("s{}", CAP + 4)
        );
    }

    #[test]
    fn clearing_forgets_the_events_and_the_budgets() {
        let mut feed = Feed::default();
        feed.push(&[doing("a", 0, "one"), event("a", 1, EventKind::Finished)], 0);
        assert_eq!(feed.query(None, None, 0).len(), 2);
        feed.clear();
        assert!(feed.query(None, None, 0).is_empty());
        assert!(feed.budgets.is_empty());
    }

    #[test]
    fn a_session_that_is_gone_keeps_its_events_and_loses_its_budget() {
        let mut feed = Feed::default();
        feed.push(&[doing("a", 0, "one")], 0);
        feed.retain(&["b".to_string()]);
        assert_eq!(feed.query(None, None, 0).len(), 1, "the record stays");
        assert!(feed.budgets.is_empty());
    }

    /// The file half: a feed pointed at a temp path, appended to, rotated,
    /// and read back the way `from_stored` reads it.
    #[test]
    fn the_file_is_appended_to_and_rewritten_when_it_outgrows_its_limits() {
        let dir = std::env::temp_dir().join(format!("fleetview-feed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(FILE);

        let mut feed = Feed {
            file: Some(path.clone()),
            ..Feed::default()
        };
        feed.push(&[event("a", 1_000, EventKind::Started)], 1_000);
        feed.push(&[event("b", 2_000, EventKind::Finished)], 2_000);
        let stored = fs::read_to_string(&path).expect("file written");
        assert_eq!(parse_lines(&stored).len(), 2, "appended, not overwritten");

        // A week later: the file's oldest line is past the age limit, so the
        // next push rewrites the file from the ring — which drops that line
        // and keeps everything still inside the window.
        let now = 1_000 + MAX_AGE_MS + 1;
        feed.push(&[event("c", now, EventKind::Started)], now);
        let stored = fs::read_to_string(&path).expect("file rewritten");
        let read = parse_lines(&stored);
        assert_eq!(
            read.iter().map(|e| e.session_id.as_str()).collect::<Vec<_>>(),
            vec!["b", "c"],
            "the week-old line is gone and the order is still oldest first"
        );
        assert_eq!(feed.bytes, stored.len() as u64);

        feed.clear();
        assert_eq!(fs::read_to_string(&path).unwrap(), "");

        let _ = fs::remove_dir_all(&dir);
    }
}
