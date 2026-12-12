//! What changed since the last scan.
//!
//! Notifications, the feed and the queue all ask the same question — "what is
//! different about this list?" — and all three were free to answer it their
//! own way. Three answers to one question is three sets of edge cases, so the
//! comparison lives here once and they read its output.
//!
//! The one thing this module is careful about is the registry's own noise. A
//! session's status file is rewritten several times a second while it works,
//! `SessionState::from_raw` matches on substrings, and the result wobbles: a
//! working session reads as idle for one scan and back again. A person never
//! sees that wobble in the table — the row re-renders and settles — but a
//! toast or a feed line cannot be taken back. So a new state has to survive
//! two consecutive scans before it counts as a transition.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::git::GitStatus;
use crate::model::{Ownership, Session, SessionState};

/// The context percentages worth an event.
///
/// One for now, the one the notification settings name. The threshold travels
/// inside the event rather than being implied by it, so adding a second is
/// this line and nothing else.
const THRESHOLDS: [u8; 1] = [85];

/// What the last scan left behind for one session.
#[derive(Debug, Clone)]
pub struct Seen {
    /// The last state that held for two scans — not necessarily the last one
    /// the registry reported.
    pub state: SessionState,
    pub doing: Option<String>,
    /// When the state last changed, in epoch milliseconds.
    pub at: i64,
    /// A state reported once and not yet confirmed. Held here rather than
    /// published: see the note at the top of the module.
    candidate: Option<SessionState>,
    /// The highest threshold already reported, so a session sitting at 86%
    /// does not announce it on every scan.
    context_mark: Option<u8>,
    /// Enough of the git counts to tell a change from a redraw.
    git: Option<(u32, u32, u32)>,
    handoff_done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum EventKind {
    /// A session id the previous list did not carry.
    Started,
    StateChanged {
        from: SessionState,
        to: SessionState,
    },
    /// The templated summary of the current tool call changed. Repeats of the
    /// same text produce nothing.
    Doing {
        text: String,
    },
    /// The session reported that the whole job is over, which is not the same
    /// thing as its state. Plain idleness arrives as a transition to `Idle`,
    /// and how long a row has to sit there to count as finished is a question
    /// for whoever consumes these, not for the detector.
    Finished,
    /// The row is gone and was not put down on purpose. A sleeping session
    /// keeps its row and so never reaches this.
    Vanished,
    Slept,
    Woke,
    /// Context use crossed one of `THRESHOLDS` upwards.
    ContextCrossed {
        percent: u8,
    },
    /// Something in the working tree or the upstream distance moved.
    GitChanged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub session_id: String,
    /// Carried along so a consumer can render the event without holding a
    /// session list of its own: by the time a feed line is read, the session
    /// may be gone.
    pub name: String,
    pub cwd: String,
    pub ownership: Ownership,
    pub at: i64,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// Compares `next` against what `seen` remembers and hands back what changed.
///
/// `seen` is advanced in place: it is the detector's whole memory, and the
/// result depends on nothing else, so a test drives the thing by passing lists
/// and a clock.
pub fn events(seen: &mut HashMap<String, Seen>, next: &[Session], now: i64) -> Vec<Event> {
    let mut out = Vec::new();

    for session in next {
        let at = session.state_since.unwrap_or(now);
        match seen.get_mut(&session.session_id) {
            None => {
                // The first list of a run is every session appearing at once.
                // That is what it is: a consumer that does not want a toast
                // per row on startup drops the first batch, which only it
                // knows how to recognise.
                out.push(event(session, now, EventKind::Started));
                seen.insert(session.session_id.clone(), first(session, at));
            }
            Some(prior) => compare(prior, session, now, at, &mut out),
        }
    }

    // A session that is no longer listed is either gone or has been discarded
    // from the sleeping store. Sleeping itself keeps a row, so nothing here is
    // merely asleep.
    let live: HashSet<&str> = next.iter().map(|s| s.session_id.as_str()).collect();
    let lost: Vec<String> = seen
        .keys()
        .filter(|id| !live.contains(id.as_str()))
        .cloned()
        .collect();
    for id in lost {
        let prior = seen.remove(&id).expect("key came from the map");
        // A slept row leaving the list was thrown away on purpose. Nothing
        // crashed, so it is not news.
        if prior.state == SessionState::Asleep {
            continue;
        }
        out.push(Event {
            session_id: id,
            name: String::new(),
            cwd: String::new(),
            ownership: Ownership::Observed,
            at: now,
            kind: EventKind::Vanished,
        });
    }

    out
}

fn first(session: &Session, at: i64) -> Seen {
    Seen {
        state: session.state,
        doing: session.doing.clone(),
        at,
        candidate: None,
        context_mark: crossed(session),
        git: git_of(session.git.as_ref()),
        handoff_done: session.handoff_done,
    }
}

fn compare(prior: &mut Seen, session: &Session, now: i64, at: i64, out: &mut Vec<Event>) {
    let from = prior.state;
    let to = session.state;

    // Sleeping and waking are deliberate acts, written by the sleeping store
    // rather than matched out of a status string, so they do not wobble and
    // do not wait for a second scan.
    let deliberate = to == SessionState::Asleep || from == SessionState::Asleep;
    if to != from && deliberate {
        prior.state = to;
        prior.candidate = None;
        prior.at = at;
        let kind = if to == SessionState::Asleep {
            EventKind::Slept
        } else {
            EventKind::Woke
        };
        out.push(event(session, now, kind));
    } else if to == from {
        // Back where it was: whatever was waiting for confirmation was noise.
        prior.candidate = None;
    } else if prior.candidate == Some(to) {
        prior.state = to;
        prior.candidate = None;
        prior.at = at;
        out.push(event(session, now, EventKind::StateChanged { from, to }));
    } else {
        prior.candidate = Some(to);
    }

    if session.handoff_done && !prior.handoff_done {
        out.push(event(session, now, EventKind::Finished));
    }
    prior.handoff_done = session.handoff_done;

    if let Some(doing) = session.doing.as_deref() {
        if prior.doing.as_deref() != Some(doing) {
            out.push(event(
                session,
                now,
                EventKind::Doing {
                    text: doing.to_string(),
                },
            ));
        }
    }
    // A step that ends leaves `doing` empty, and that is not an event; it is
    // still remembered, so the same step starting again is one.
    prior.doing = session.doing.clone();

    let mark = crossed(session);
    if mark != prior.context_mark {
        if let Some(pct) = mark {
            out.push(event(
                session,
                now,
                EventKind::ContextCrossed { percent: pct },
            ));
        }
        // Falling back below a threshold — a compact — only clears the mark,
        // so crossing it again is reported.
        prior.context_mark = mark;
    }

    let git = git_of(session.git.as_ref());
    // Git being unreadable for one scan is not a change in the working tree,
    // and the first reading of it is not one either.
    if git.is_some() && git != prior.git {
        if prior.git.is_some() {
            out.push(event(session, now, EventKind::GitChanged));
        }
        prior.git = git;
    }
}

fn event(session: &Session, now: i64, kind: EventKind) -> Event {
    Event {
        session_id: session.session_id.clone(),
        name: session.name.clone(),
        cwd: session.cwd.clone(),
        ownership: session.ownership,
        at: now,
        kind,
    }
}

/// The highest threshold the session's context use is at or above. `None` when
/// it is under all of them, or when the transcript carries no context at all.
fn crossed(session: &Session) -> Option<u8> {
    let context = session.context.as_ref()?;
    if context.window_limit == 0 {
        return None;
    }
    let pct = (context.tokens.saturating_mul(100) / context.window_limit).min(100) as u8;
    THRESHOLDS.iter().rev().copied().find(|t| pct >= *t)
}

fn git_of(git: Option<&GitStatus>) -> Option<(u32, u32, u32)> {
    git.map(|g| (g.changed, g.ahead, g.behind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;
    use crate::transcript::Context;

    const NOW: i64 = 1_700_000_000_000;

    /// A session carrying only what the detector reads.
    fn session(id: &str, state: SessionState) -> Session {
        Session {
            session_id: id.to_string(),
            pid: 0,
            proc_start: None,
            name: format!("session {id}"),
            cwd: "C:/code/app".to_string(),
            repo: None,
            branch: None,
            git: None,
            version: None,
            state,
            raw_status: None,
            state_since: None,
            ownership: Ownership::Attached,
            source: Source::FleetView,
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
            asked_question: false,
            handoff: None,
            handoff_done: false,
            started_at: None,
            updated_at: None,
            last_activity_at: None,
        }
    }

    fn git(changed: u32, ahead: u32) -> GitStatus {
        GitStatus {
            changed,
            unstaged: changed,
            ahead,
            ..Default::default()
        }
    }

    fn context(tokens: u64) -> Context {
        Context {
            tokens,
            input: 0,
            cache_read: 0,
            cache_create: 0,
            window_limit: 100_000,
        }
    }

    fn kinds(events: &[Event]) -> Vec<EventKind> {
        events.iter().map(|e| e.kind.clone()).collect()
    }

    /// Settles a detector on one session, so a test starts from a known state
    /// rather than from the arrival of the session itself.
    fn settled(s: &Session) -> HashMap<String, Seen> {
        let mut seen = HashMap::new();
        events(&mut seen, std::slice::from_ref(s), NOW);
        seen
    }

    #[test]
    fn reports_a_session_that_was_not_there() {
        let mut seen = HashMap::new();
        let out = events(&mut seen, &[session("a", SessionState::Working)], NOW);
        assert_eq!(kinds(&out), vec![EventKind::Started]);
        // And not again on the next scan.
        let out = events(&mut seen, &[session("a", SessionState::Working)], NOW + 1);
        assert!(out.is_empty());
    }

    #[test]
    fn holds_a_transition_until_a_second_scan_agrees() {
        let working = session("a", SessionState::Working);
        let mut seen = settled(&working);

        // The status file wobbles to idle for one scan.
        let out = events(&mut seen, &[session("a", SessionState::Idle)], NOW + 1);
        assert!(out.is_empty(), "a single scan is not a transition");

        // And back, which confirms it was noise.
        let out = events(&mut seen, &[working], NOW + 2);
        assert!(out.is_empty());

        // Twice in a row is a transition.
        events(&mut seen, &[session("a", SessionState::Idle)], NOW + 3);
        let out = events(&mut seen, &[session("a", SessionState::Idle)], NOW + 4);
        assert_eq!(
            kinds(&out),
            vec![EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Idle,
            }]
        );
    }

    #[test]
    fn reports_a_confirmed_transition_once() {
        let mut seen = settled(&session("a", SessionState::Working));
        let idle = session("a", SessionState::Idle);
        events(&mut seen, std::slice::from_ref(&idle), NOW + 1);
        events(&mut seen, std::slice::from_ref(&idle), NOW + 2);
        let out = events(&mut seen, &[idle], NOW + 3);
        assert!(out.is_empty(), "the same state is not a new event");
    }

    #[test]
    fn a_wobble_through_a_third_state_still_needs_two_agreeing_scans() {
        let mut seen = settled(&session("a", SessionState::Working));
        // Idle, then unknown, then idle: no state ever repeats, so nothing is
        // confirmed and nothing goes out.
        let wobble = [
            SessionState::Idle,
            SessionState::Unknown,
            SessionState::Idle,
            SessionState::Unknown,
        ];
        for (i, state) in wobble.into_iter().enumerate() {
            let out = events(&mut seen, &[session("a", state)], NOW + i as i64);
            assert!(out.is_empty(), "scan {i} should not have reported");
        }
        assert_eq!(seen["a"].state, SessionState::Working);
    }

    #[test]
    fn coalesces_a_repeated_step() {
        let mut s = session("a", SessionState::Working);
        s.doing = Some("Reading watch.rs".to_string());
        let mut seen = HashMap::new();
        let out = events(&mut seen, &[s.clone()], NOW);
        assert_eq!(kinds(&out), vec![EventKind::Started]);

        let out = events(&mut seen, &[s.clone()], NOW + 1);
        assert!(out.is_empty(), "the same step is not a new event");

        s.doing = Some("Writing watch.rs".to_string());
        let out = events(&mut seen, &[s.clone()], NOW + 2);
        assert_eq!(
            kinds(&out),
            vec![EventKind::Doing {
                text: "Writing watch.rs".to_string()
            }]
        );

        // A step that ends is not an event, but the same step starting again
        // after it is.
        s.doing = None;
        assert!(events(&mut seen, &[s.clone()], NOW + 3).is_empty());
        s.doing = Some("Writing watch.rs".to_string());
        let out = events(&mut seen, &[s], NOW + 4);
        assert_eq!(
            kinds(&out),
            vec![EventKind::Doing {
                text: "Writing watch.rs".to_string()
            }]
        );
    }

    #[test]
    fn reports_a_session_that_left_the_list() {
        let mut seen = settled(&session("a", SessionState::Working));
        let out = events(&mut seen, &[], NOW + 1);
        assert_eq!(kinds(&out), vec![EventKind::Vanished]);
        assert!(seen.is_empty(), "a gone session is forgotten");
        assert!(events(&mut seen, &[], NOW + 2).is_empty());
    }

    #[test]
    fn a_sleeping_session_has_not_vanished() {
        let mut seen = settled(&session("a", SessionState::Working));

        // Sleeping keeps the row, with a state nothing else writes, so it is
        // taken at the first scan.
        let out = events(&mut seen, &[session("a", SessionState::Asleep)], NOW + 1);
        assert_eq!(kinds(&out), vec![EventKind::Slept]);

        let out = events(&mut seen, &[session("a", SessionState::Working)], NOW + 2);
        assert_eq!(kinds(&out), vec![EventKind::Woke]);
    }

    #[test]
    fn discarding_a_slept_session_is_not_a_crash() {
        let mut seen = settled(&session("a", SessionState::Asleep));
        let out = events(&mut seen, &[], NOW + 1);
        assert!(out.is_empty(), "a discard is not a vanishing");
        assert!(seen.is_empty());
    }

    #[test]
    fn reports_the_job_being_over_once() {
        let mut s = session("a", SessionState::Working);
        let mut seen = settled(&s);
        s.handoff_done = true;
        let out = events(&mut seen, &[s.clone()], NOW + 1);
        assert_eq!(kinds(&out), vec![EventKind::Finished]);
        let out = events(&mut seen, &[s], NOW + 2);
        assert!(out.is_empty());
    }

    #[test]
    fn crosses_a_context_threshold_once_each_way() {
        let mut s = session("a", SessionState::Working);
        s.context = Some(context(10_000));
        let mut seen = settled(&s);

        s.context = Some(context(86_000));
        let out = events(&mut seen, &[s.clone()], NOW + 1);
        assert_eq!(kinds(&out), vec![EventKind::ContextCrossed { percent: 85 }]);

        s.context = Some(context(90_000));
        assert!(events(&mut seen, &[s.clone()], NOW + 2).is_empty());

        // A compact clears the mark without an event of its own...
        s.context = Some(context(20_000));
        assert!(events(&mut seen, &[s.clone()], NOW + 3).is_empty());
        // ...so the threshold is worth reporting again.
        s.context = Some(context(86_000));
        let out = events(&mut seen, &[s.clone()], NOW + 4);
        assert_eq!(kinds(&out), vec![EventKind::ContextCrossed { percent: 85 }]);

        // A transcript that stops carrying context reports nothing.
        s.context = None;
        assert!(events(&mut seen, &[s], NOW + 5).is_empty());
    }

    #[test]
    fn a_window_limit_of_zero_is_not_a_division() {
        let mut s = session("a", SessionState::Working);
        s.context = Some(Context {
            tokens: 1,
            input: 0,
            cache_read: 0,
            cache_create: 0,
            window_limit: 0,
        });
        let mut seen = HashMap::new();
        let out = events(&mut seen, &[s], NOW);
        assert_eq!(kinds(&out), vec![EventKind::Started]);
    }

    #[test]
    fn reports_the_working_tree_moving() {
        let mut s = session("a", SessionState::Working);
        let mut seen = settled(&s);

        // The first reading is not a change: git was simply not known yet.
        s.git = Some(git(2, 0));
        assert!(events(&mut seen, &[s.clone()], NOW + 1).is_empty());

        s.git = Some(git(3, 0));
        let out = events(&mut seen, &[s.clone()], NOW + 2);
        assert_eq!(kinds(&out), vec![EventKind::GitChanged]);

        // Same counts, read again: nothing.
        assert!(events(&mut seen, &[s.clone()], NOW + 3).is_empty());

        // A commit moves the upstream distance and nothing else.
        s.git = Some(git(3, 1));
        let out = events(&mut seen, &[s.clone()], NOW + 4);
        assert_eq!(kinds(&out), vec![EventKind::GitChanged]);

        // Git failing for a scan is not a change in the tree, and the counts
        // it last had are kept.
        s.git = None;
        assert!(events(&mut seen, &[s.clone()], NOW + 5).is_empty());
        s.git = Some(git(3, 1));
        assert!(events(&mut seen, &[s], NOW + 6).is_empty());
    }

    #[test]
    fn carries_enough_to_render_an_event_later() {
        let mut seen = HashMap::new();
        let out = events(&mut seen, &[session("a", SessionState::Working)], NOW);
        let first = &out[0];
        assert_eq!(first.session_id, "a");
        assert_eq!(first.name, "session a");
        assert_eq!(first.cwd, "C:/code/app");
        assert_eq!(first.ownership, Ownership::Attached);
        assert_eq!(first.at, NOW);
    }

    #[test]
    fn watches_every_session_in_the_list_separately() {
        let mut seen = HashMap::new();
        events(
            &mut seen,
            &[
                session("a", SessionState::Working),
                session("b", SessionState::Working),
            ],
            NOW,
        );
        // Only `a` moves, and it takes two scans like any other.
        let list = [
            session("a", SessionState::Idle),
            session("b", SessionState::Working),
        ];
        events(&mut seen, &list, NOW + 1);
        let out = events(&mut seen, &list, NOW + 2);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].session_id, "a");
    }

    /// The panel parses these off the `watch` event, so the JSON shape is part
    /// of the contract and not an implementation detail. Both payload-carrying
    /// variants are struct variants for a reason: serde cannot serialize an
    /// internally tagged newtype variant wrapping a string or a number, and
    /// `emit` would fail at run time rather than here.
    #[test]
    fn serialises_the_shape_the_panel_reads() {
        let base = event(
            &session("s", SessionState::Working),
            NOW,
            EventKind::Started,
        );
        let json = |kind: EventKind| {
            serde_json::to_value(Event {
                kind,
                ..base.clone()
            })
            .expect("every kind serialises")
        };

        let started = json(EventKind::Started);
        assert_eq!(started["kind"], "started");
        assert_eq!(started["sessionId"], "s");
        assert_eq!(started["ownership"], "attached");
        assert_eq!(started["at"], NOW);

        assert_eq!(
            json(EventKind::Doing {
                text: "Reading watch.rs".to_string()
            })["text"],
            "Reading watch.rs"
        );
        assert_eq!(
            json(EventKind::ContextCrossed { percent: 85 })["percent"],
            85
        );

        let changed = json(EventKind::StateChanged {
            from: SessionState::Idle,
            to: SessionState::Permission,
        });
        assert_eq!(changed["kind"], "stateChanged");
        assert_eq!(changed["from"], "idle");
        assert_eq!(changed["to"], "permission");
    }
}
