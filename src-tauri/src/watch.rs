//! What changed since the last scan.
//!
//! The list the panel publishes is a snapshot: it says what every session is
//! doing now and nothing about how it got there. Notifications, the feed and
//! the queue all want the other half — "this one just stopped", "that one is
//! asking you something" — and none of them should compute it for itself, or
//! three consumers would disagree about what counts as a change.
//!
//! So there is one transition detector. [`events`] is pure: it takes what was
//! confirmed before, the previous scan, the current scan and the clock, and
//! returns the events plus the memory to keep. [`Watch`] is the thin stateful
//! wrapper the broadcast path holds.
//!
//! Two sources of noise are handled here rather than in every consumer:
//!
//! * The registry's status file wobbles. `SessionState::from_raw` matches
//!   substrings, a session rewrites its record several times a second, and a
//!   single real change can be observed as `working → idle → working`. A new
//!   state therefore has to hold for **two consecutive scans** before it is
//!   believed. One scan of a value is a rumour; the confirmed state does not
//!   move until the next scan agrees.
//! * `doing` is templated from the current tool call and repeats constantly.
//!   The same value twice in a row produces nothing.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::git::GitStatus;
use crate::model::{Ownership, Session, SessionState};

/// Context fills worth announcing, as percentages, lowest first. Crossing one
/// upward is an event; going back down is not, and a mark is only ever
/// reported once per session per crossing.
const CONTEXT_MARKS: [u8; 3] = [75, 85, 95];

/// What was last *confirmed* about a session — not what the last scan said.
/// A state that has only been seen once is deliberately absent from here.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub state: SessionState,
    pub doing: Option<String>,
    /// When the confirmed state was adopted. A consumer that cares about a
    /// *long* idle rather than the transition into it reads this.
    pub at: i64,
    /// `handoff_done`, as last seen: the auto-continue protocol's own report
    /// that the job is over.
    pub done: bool,
    /// Context fill in percent, when the transcript gave one.
    pub pct: Option<u8>,
    /// Last git counts that could actually be read. A failed read is `None`
    /// and leaves this alone — unknown is not a change.
    pub git: Option<GitStatus>,
}

/// Deserialisable as well as serialisable: the feed writes these to disk and
/// reads them back at startup, so the wire shape is also the stored shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "camelCase")]
pub enum EventKind {
    /// A session id the detector had not seen before.
    Started,
    StateChanged {
        from: SessionState,
        to: SessionState,
    },
    /// The templated summary of the current tool call changed.
    Doing(String),
    /// The session reported, through the auto-continue protocol, that the
    /// whole job is done. Not the same as going idle.
    Finished,
    /// The row is gone and nobody asked for it to be: the process died, or
    /// its record was removed from under us.
    Vanished,
    /// Stopped on purpose. A sleeping session still has a row, so this is a
    /// state change like any other — it is named separately because "it went
    /// away" and "you put it away" deserve different treatment.
    Slept,
    Woke,
    ContextCrossed(u8),
    GitChanged,
}

/// An event, with just enough of the session attached to be rendered or
/// notified without a second lookup — by the time a consumer reads this the
/// row may already be gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: i64,
    pub session_id: String,
    pub name: String,
    pub cwd: String,
    /// Whether FleetView started this session. Carried on the event because
    /// the row may be gone by the time anyone reads it, and because what to do
    /// about a session ending depends entirely on whose it was: ours finishing
    /// is news, somebody else's going idle between questions is not.
    pub owned: bool,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// The detector's memory, as the broadcast path holds it.
///
/// Both halves are needed: `seen` is what has been confirmed, `prev` is the
/// one scan that has not been confirmed yet. The two-scan rule cannot be
/// decided from either alone.
#[derive(Debug, Default)]
pub struct Watch {
    seen: HashMap<String, Seen>,
    prev: Option<Vec<Session>>,
}

impl Watch {
    /// Folds one scan in and returns what it changed.
    ///
    /// The very first scan of a run is adopted silently: every session alive
    /// when FleetView starts would otherwise be announced as having just
    /// started, which is both wrong and, with notifications on, loud.
    pub fn observe(&mut self, next: &[Session], now: i64) -> Vec<Event> {
        let (events, seen) = events(&self.seen, self.prev.as_deref(), next, now);
        self.seen = seen;
        self.prev = Some(next.to_vec());
        events
    }
}

/// The whole detector, as a function of its inputs.
///
/// `prev` is the scan before `next`, or `None` on the first scan of a run.
/// Returns the events and the memory to carry forward; sessions missing from
/// `next` are dropped from it, so a long-running panel does not accumulate
/// every session it has ever seen.
pub fn events(
    seen: &HashMap<String, Seen>,
    prev: Option<&[Session]>,
    next: &[Session],
    now: i64,
) -> (Vec<Event>, HashMap<String, Seen>) {
    let cold = prev.is_none();
    let prev_states: HashMap<&str, SessionState> = prev
        .unwrap_or(&[])
        .iter()
        .map(|s| (s.session_id.as_str(), s.state))
        .collect();

    let mut out = Vec::new();
    let mut keep = HashMap::with_capacity(next.len());

    for s in next {
        let Some(was) = seen.get(&s.session_id) else {
            // New to the detector. Its state is taken as given rather than
            // waiting for a second scan: the first thing known about a
            // session is not a transition, so there is nothing to doubt.
            if !cold {
                out.push(event(s, now, EventKind::Started));
            }
            keep.insert(s.session_id.clone(), adopt(s, now));
            continue;
        };

        let mut now_seen = was.clone();

        // State, under the two-scan rule: the new value must also be what the
        // previous scan said.
        if s.state != was.state && prev_states.get(s.session_id.as_str()) == Some(&s.state) {
            out.push(event(
                s,
                now,
                match (was.state, s.state) {
                    (_, SessionState::Asleep) => EventKind::Slept,
                    (SessionState::Asleep, _) => EventKind::Woke,
                    (from, to) => EventKind::StateChanged { from, to },
                },
            ));
            now_seen.state = s.state;
            now_seen.at = now;
        }

        // `doing` carries no such doubt — it is informational, and holding it
        // back a scan would only make the activity column lag. Repeats are
        // dropped, which is the whole of the coalescing.
        if s.doing.is_some() && s.doing != was.doing {
            out.push(event(
                s,
                now,
                EventKind::Doing(s.doing.clone().unwrap_or_default()),
            ));
        }
        if s.doing.is_some() {
            now_seen.doing = s.doing.clone();
        }

        if s.handoff_done && !was.done {
            out.push(event(s, now, EventKind::Finished));
        }
        now_seen.done = s.handoff_done;

        if let Some(pct) = fill(s) {
            if let Some(mark) = crossed(was.pct, pct) {
                out.push(event(s, now, EventKind::ContextCrossed(mark)));
            }
            now_seen.pct = Some(pct);
        }

        // A git read that failed says nothing about the repository, so it is
        // not allowed to say "changed" either.
        if let Some(git) = &s.git {
            if was.git.as_ref().is_some_and(|old| old != git) {
                out.push(event(s, now, EventKind::GitChanged));
            }
            now_seen.git = Some(git.clone());
        }

        keep.insert(s.session_id.clone(), now_seen);
    }

    // Gone. A sleeping row is excluded: it was stopped on purpose, its
    // `Slept` event has already gone out, and discarding it afterwards is
    // another thing the user did — none of that is a session dying.
    let present: Vec<&str> = next.iter().map(|s| s.session_id.as_str()).collect();
    for s in prev.unwrap_or(&[]) {
        if present.contains(&s.session_id.as_str()) {
            continue;
        }
        let was_asleep =
            seen.get(&s.session_id).map(|w| w.state).unwrap_or(s.state) == SessionState::Asleep;
        if !was_asleep {
            out.push(event(s, now, EventKind::Vanished));
        }
    }

    (out, keep)
}

fn event(s: &Session, now: i64, kind: EventKind) -> Event {
    Event {
        at: now,
        session_id: s.session_id.clone(),
        name: s.name.clone(),
        cwd: s.cwd.clone(),
        owned: s.ownership == Ownership::Attached,
        kind,
    }
}

fn adopt(s: &Session, now: i64) -> Seen {
    Seen {
        state: s.state,
        doing: s.doing.clone(),
        at: s.state_since.unwrap_or(now),
        done: s.handoff_done,
        pct: fill(s),
        git: s.git.clone(),
    }
}

/// Context fill in percent, or `None` when the transcript did not say.
fn fill(s: &Session) -> Option<u8> {
    let c = s.context.as_ref()?;
    if c.window_limit == 0 {
        return None;
    }
    let pct = c.tokens.saturating_mul(100) / c.window_limit;
    Some(pct.min(100) as u8)
}

/// The highest mark passed on the way from `from` to `to`, if any. A session
/// whose fill was unknown is not treated as having come from zero: reporting
/// a crossing nobody crossed is worse than missing the first one.
fn crossed(from: Option<u8>, to: u8) -> Option<u8> {
    let from = from?;
    CONTEXT_MARKS
        .iter()
        .rev()
        .find(|&&mark| from < mark && to >= mark)
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Ownership, Source};
    use crate::transcript::Context;

    fn session(id: &str, state: SessionState) -> Session {
        Session {
            session_id: id.into(),
            pid: 100,
            proc_start: None,
            name: id.into(),
            cwd: "C:\\repo".into(),
            repo: None,
            branch: None,
            git: None,
            version: None,
            state,
            raw_status: None,
            state_since: None,
            ownership: Ownership::Attached,
            source: Source::Terminal,
            kind: None,
            job_id: None,
            remote: false,
            context: None,
            model: None,
            effort: None,
            usage: None,
            doing: None,
            last_user_message: None,
            pending_question: None,
            handoff: None,
            handoff_done: false,
            started_at: None,
            updated_at: None,
            last_activity_at: None,
        }
    }

    /// Feeds a run of scans through the detector and returns what each one
    /// produced, so a test reads as the sequence it is about.
    fn run(scans: &[Vec<Session>]) -> Vec<Vec<EventKind>> {
        let mut watch = Watch::default();
        scans
            .iter()
            .enumerate()
            .map(|(i, scan)| {
                watch
                    .observe(scan, i as i64)
                    .into_iter()
                    .map(|e| e.kind)
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_first_scan_announces_nothing() {
        // Everything running when the panel opens has not just started.
        let got = run(&[vec![
            session("a", SessionState::Working),
            session("b", SessionState::Idle),
        ]]);
        assert_eq!(got[0], Vec::<EventKind>::new());
    }

    #[test]
    fn a_session_that_appears_later_is_started_once() {
        let a = session("a", SessionState::Working);
        let b = session("b", SessionState::Idle);
        let got = run(&[
            vec![a.clone()],
            vec![a.clone(), b.clone()],
            vec![a.clone(), b.clone()],
        ]);
        assert_eq!(got[1], vec![EventKind::Started]);
        assert_eq!(got[2], Vec::<EventKind>::new(), "and not again");
    }

    #[test]
    fn a_state_seen_once_is_not_believed() {
        // The registry wobbles: working → idle → working inside a second is
        // one session doing nothing unusual.
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![session("a", SessionState::Idle)],
            vec![session("a", SessionState::Working)],
        ]);
        assert_eq!(got[1], Vec::<EventKind>::new(), "one scan is a rumour");
        assert_eq!(got[2], Vec::<EventKind>::new(), "and it was never adopted");
    }

    #[test]
    fn a_state_that_holds_for_two_scans_is_reported_once() {
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![session("a", SessionState::Idle)],
            vec![session("a", SessionState::Idle)],
            vec![session("a", SessionState::Idle)],
        ]);
        assert_eq!(got[1], Vec::<EventKind>::new());
        assert_eq!(
            got[2],
            vec![EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Idle
            }]
        );
        assert_eq!(got[3], Vec::<EventKind>::new(), "no repeats");
    }

    #[test]
    fn a_flicker_between_two_new_states_adopts_neither() {
        // Permission and NeedsYou both come from substring matching on the
        // same wobbling field.
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![session("a", SessionState::Permission)],
            vec![session("a", SessionState::NeedsYou)],
            vec![session("a", SessionState::NeedsYou)],
        ]);
        assert_eq!(got[1], Vec::<EventKind>::new());
        assert_eq!(got[2], Vec::<EventKind>::new());
        assert_eq!(
            got[3],
            vec![EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::NeedsYou
            }],
            "the value that held is the one reported, and from the confirmed state"
        );
    }

    #[test]
    fn the_same_doing_twice_produces_one_event() {
        let mut busy = session("a", SessionState::Working);
        busy.doing = Some("Reading watch.rs".into());
        let mut later = busy.clone();
        later.doing = Some("Editing watch.rs".into());
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![busy.clone()],
            vec![busy.clone()],
            vec![later],
        ]);
        assert_eq!(got[1], vec![EventKind::Doing("Reading watch.rs".into())]);
        assert_eq!(got[2], Vec::<EventKind>::new());
        assert_eq!(got[3], vec![EventKind::Doing("Editing watch.rs".into())]);
    }

    #[test]
    fn a_doing_that_goes_missing_is_not_an_event() {
        // Between tool calls there is nothing to report, and the next call is
        // often the same one as before.
        let mut busy = session("a", SessionState::Working);
        busy.doing = Some("Running tests".into());
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![busy.clone()],
            vec![session("a", SessionState::Working)],
            vec![busy.clone()],
        ]);
        assert_eq!(got[1], vec![EventKind::Doing("Running tests".into())]);
        assert_eq!(got[2], Vec::<EventKind>::new());
        assert_eq!(got[3], Vec::<EventKind>::new(), "still the same call");
    }

    #[test]
    fn a_session_that_disappears_vanishes() {
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![session("a", SessionState::Working)],
            vec![],
        ]);
        assert_eq!(got[2], vec![EventKind::Vanished]);
    }

    #[test]
    fn a_sleeping_session_is_never_counted_as_vanished() {
        // Sleeping is deliberate: the row goes to Asleep, then the user may
        // discard it. Neither is a session dying.
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![session("a", SessionState::Asleep)],
            vec![session("a", SessionState::Asleep)],
            vec![],
        ]);
        assert_eq!(got[2], vec![EventKind::Slept]);
        assert_eq!(got[3], Vec::<EventKind>::new());
    }

    #[test]
    fn waking_is_its_own_event() {
        let got = run(&[
            vec![session("a", SessionState::Asleep)],
            vec![session("a", SessionState::Working)],
            vec![session("a", SessionState::Working)],
        ]);
        assert_eq!(got[2], vec![EventKind::Woke]);
    }

    #[test]
    fn handoff_done_is_reported_once_and_is_not_a_state_change() {
        let mut done = session("a", SessionState::Working);
        done.handoff_done = true;
        let got = run(&[
            vec![session("a", SessionState::Working)],
            vec![done.clone()],
            vec![done.clone()],
        ]);
        assert_eq!(got[1], vec![EventKind::Finished]);
        assert_eq!(got[2], Vec::<EventKind>::new());
    }

    #[test]
    fn a_context_mark_is_crossed_once_and_only_upward() {
        let at = |pct: u64| {
            let mut s = session("a", SessionState::Working);
            s.context = Some(Context {
                tokens: pct * 10,
                input: 0,
                cache_read: 0,
                cache_create: 0,
                window_limit: 1000,
            });
            s
        };
        let got = run(&[
            vec![at(70)],
            vec![at(86)],
            vec![at(90)],
            // A compaction drops the fill back; climbing past the mark again
            // is a new crossing, because it is new information.
            vec![at(10)],
            vec![at(99)],
        ]);
        assert_eq!(got[1], vec![EventKind::ContextCrossed(85)]);
        assert_eq!(got[2], Vec::<EventKind>::new());
        assert_eq!(got[3], Vec::<EventKind>::new(), "falling is not a crossing");
        assert_eq!(
            got[4],
            vec![EventKind::ContextCrossed(95)],
            "the highest mark passed, not every one"
        );
    }

    #[test]
    fn an_unknown_context_crosses_nothing() {
        let mut full = session("a", SessionState::Working);
        full.context = Some(Context {
            tokens: 950,
            input: 0,
            cache_read: 0,
            cache_create: 0,
            window_limit: 1000,
        });
        let got = run(&[vec![session("a", SessionState::Working)], vec![full]]);
        assert_eq!(
            got[1],
            Vec::<EventKind>::new(),
            "the first reading is not a crossing"
        );
    }

    #[test]
    fn a_failed_git_read_is_not_a_git_change() {
        let with = |changed: u32| {
            let mut s = session("a", SessionState::Working);
            s.git = Some(GitStatus {
                changed,
                ..GitStatus::default()
            });
            s
        };
        let got = run(&[
            vec![with(1)],
            vec![session("a", SessionState::Working)],
            vec![with(1)],
            vec![with(2)],
        ]);
        assert_eq!(got[1], Vec::<EventKind>::new(), "unknown is not changed");
        assert_eq!(got[2], Vec::<EventKind>::new(), "and nothing moved");
        assert_eq!(got[3], vec![EventKind::GitChanged]);
    }

    #[test]
    fn a_session_that_leaves_is_forgotten() {
        // Otherwise a panel left open for a week carries every session it has
        // ever seen, and a reused id would be judged against stale memory.
        let mut watch = Watch::default();
        watch.observe(&[session("a", SessionState::Working)], 0);
        watch.observe(&[session("a", SessionState::Working)], 1);
        watch.observe(&[], 2);
        assert!(watch.seen.is_empty());

        // Coming back is a start, not a continuation.
        let back = watch.observe(&[session("a", SessionState::Idle)], 3);
        assert_eq!(
            back.into_iter().map(|e| e.kind).collect::<Vec<_>>(),
            vec![EventKind::Started]
        );
    }

    #[test]
    fn one_sessions_noise_does_not_touch_another() {
        let got = run(&[
            vec![
                session("a", SessionState::Working),
                session("b", SessionState::Working),
            ],
            vec![
                session("a", SessionState::Idle),
                session("b", SessionState::Working),
            ],
            vec![
                session("a", SessionState::Idle),
                session("b", SessionState::Working),
            ],
        ]);
        assert_eq!(
            got[2],
            vec![EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Idle
            }]
        );
    }

    #[test]
    fn an_event_carries_enough_to_render_a_vanished_row() {
        let mut watch = Watch::default();
        watch.observe(&[session("a", SessionState::Working)], 10);
        watch.observe(&[session("a", SessionState::Working)], 20);
        let gone = watch.observe(&[], 30);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].session_id, "a");
        assert_eq!(gone[0].name, "a");
        assert_eq!(gone[0].cwd, "C:\\repo");
        assert_eq!(gone[0].at, 30);
        assert!(gone[0].owned, "and whose it was, which the row no longer is");
    }
}
