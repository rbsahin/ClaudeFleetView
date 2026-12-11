//! Windows toasts for the events worth looking up for.
//!
//! The panel's whole premise is that it can be left in the background, which
//! only works if it can interrupt. A session that has stopped to ask for
//! permission is the case: it is doing nothing, costing nothing, and waiting
//! for a human who has no reason to look.
//!
//! What this module is *not* is a second opinion about what changed.
//! [`crate::watch`] decides that; here the only questions are which of its
//! events deserve an interruption and how often. Both answers live in
//! [`should_send`], which is pure and tested — the toast call itself is a few
//! lines in the broadcast path and is not tested at all.
//!
//! Three kinds of noise are refused:
//!
//! * **Off by default.** Nothing is sent until the user asks for it. A panel
//!   that starts shouting on first run is uninstalled by lunchtime.
//! * **Cooldown.** One toast per session per minute, whatever happened. A
//!   session that finishes and goes idle produces two events a scan apart and
//!   they are the same news.
//! * **Repeats.** The same event for the same session inside
//!   [`REPEAT_WINDOW_MS`] is treated as a wobble rather than a second piece of
//!   news, even once the cooldown has expired. `watch` already collapses what
//!   it can see; this catches a session crossing back and forth over a
//!   substring match for ten minutes.
//!
//! Nothing here is allowed to fail upwards. A toast that does not go out costs
//! the user a glance at the table; a panel that stops scanning because the
//! notification service was unavailable costs them the fleet.

use std::collections::HashMap;

use crate::model::SessionState;
use crate::watch::{Event, EventKind};

/// How long an identical event for the same session stays stale news. Longer
/// than the cooldown on purpose: the cooldown is about bursts, this is about a
/// state that cannot make up its mind.
pub const REPEAT_WINDOW_MS: i64 = 10 * 60 * 1000;

/// Ceiling on the stored cooldown. A value past this is a typo, and a session
/// that may only be announced once an hour is not notified at all.
pub const COOLDOWN_MAX_SEC: u32 = 3600;

/// The context marks worth a toast. `watch` reports 75 as well; being three
/// quarters full is a thing to see in the table, not to be interrupted for.
const CONTEXT_FLOOR: u8 = 85;

/// Which events the user wants, as the preferences file says.
///
/// The frontend owns the shape of `prefs.json` (see [`crate::prefs`]), so this
/// is parsed permissively out of it: a missing field, or one whose type has
/// changed, falls back to the default for that field alone and never costs the
/// whole block.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    /// The master switch, and the only field that is off by default.
    pub enabled: bool,
    pub needs_you: bool,
    pub permission: bool,
    pub finished: bool,
    pub died: bool,
    pub context85: bool,
    pub sound: bool,
    /// Stay quiet while the window is in front of the user. On by default: a
    /// toast about a row they are already looking at is pure interruption.
    pub only_when_hidden: bool,
    pub cooldown_sec: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            // Off until asked for. Every switch below is already on, so
            // turning the master switch on is one click and gives the set the
            // plan calls sensible.
            enabled: false,
            needs_you: true,
            permission: true,
            finished: true,
            died: true,
            // The one sub-switch that starts off: a long session crosses this
            // on its way to doing nothing wrong.
            context85: false,
            sound: true,
            only_when_hidden: true,
            cooldown_sec: 60,
        }
    }
}

impl Prefs {
    /// Reads the `notify` block out of the stored preferences. Anything
    /// unparseable — including a file from a build that had no such block —
    /// leaves the defaults, which are silent.
    pub fn parse(json: &str) -> Self {
        let mut p = Self::default();
        let Ok(root) = serde_json::from_str::<serde_json::Value>(json) else {
            return p;
        };
        let Some(n) = root.get("notify") else {
            return p;
        };
        let flag = |key: &str, now: bool| n.get(key).and_then(|v| v.as_bool()).unwrap_or(now);
        p.enabled = flag("enabled", p.enabled);
        p.needs_you = flag("needsYou", p.needs_you);
        p.permission = flag("permission", p.permission);
        p.finished = flag("finished", p.finished);
        p.died = flag("died", p.died);
        p.context85 = flag("context85", p.context85);
        p.sound = flag("sound", p.sound);
        p.only_when_hidden = flag("onlyWhenHidden", p.only_when_hidden);
        if let Some(sec) = n.get("cooldownSec").and_then(|v| v.as_f64()) {
            if sec.is_finite() && sec >= 0.0 {
                p.cooldown_sec = (sec.round() as u32).min(COOLDOWN_MAX_SEC);
            }
        }
        p
    }
}

/// The last toast sent about one session.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    /// What it was about — see [`tag`]. Compared rather than the event itself,
    /// so that "needs you again" and "needs you still" are the same thing.
    pub tag: String,
    pub at: i64,
}

/// What a caller should actually show. Built here so that the decision and the
/// wording cannot disagree about which session is meant.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub session_id: String,
    pub title: String,
    pub body: String,
    pub sound: bool,
}

/// The notifier's memory: the preferences as last loaded, and one [`Sent`] per
/// session. Held by the broadcast path, which is the only thing with an
/// `AppHandle` to send through.
#[derive(Debug, Default)]
pub struct Sink {
    prefs: Prefs,
    last: HashMap<String, Sent>,
}

impl Sink {
    /// A sink carrying whatever the preferences file already says. Nothing is
    /// stored yet on a first run, which is the silent default anyway.
    pub fn from_stored() -> Self {
        let mut sink = Self::default();
        if let Some(json) = crate::prefs::load() {
            sink.load_prefs(&json);
        }
        sink
    }

    /// Called at startup and whenever the panel saves its preferences — the
    /// file is the frontend's, and re-reading it every scan would be a disk
    /// read a second for a value that changes twice a month.
    pub fn load_prefs(&mut self, json: &str) {
        self.prefs = Prefs::parse(json);
    }

    /// Picks the toasts to send from one scan's events and records them as
    /// sent. `visible` is whether the user can see the window right now; it is
    /// checked before anything else, so a suppressed toast does not spend the
    /// session's cooldown on news that was never delivered.
    pub fn pick(&mut self, events: &[Event], visible: bool, now: i64) -> Vec<Toast> {
        if !self.prefs.enabled || (visible && self.prefs.only_when_hidden) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for e in events {
            if !should_send(e, &self.prefs, self.last.get(&e.session_id), now) {
                continue;
            }
            let Some(tag) = tag(e, &self.prefs) else {
                continue;
            };
            let Some((title, body)) = text(e) else {
                continue;
            };
            self.last.insert(e.session_id.clone(), Sent { tag, at: now });
            out.push(Toast {
                session_id: e.session_id.clone(),
                title,
                body,
                sound: self.prefs.sound,
            });
        }
        out
    }

    /// Drops the memory of a session that is gone, so a reused id is not
    /// judged against it. Called with the ids the scan still has.
    pub fn retain(&mut self, present: &[String]) {
        self.last.retain(|id, _| present.contains(id));
    }
}

/// What this event would be announced as, or `None` when it is not the kind of
/// thing to interrupt anyone for — either because no event of its kind ever
/// is, or because the user switched that kind off.
///
/// The tag, not the event, is what the repeat rule compares: a session that
/// goes `Permission → working → Permission` asks the same question twice, and
/// the state it came back from is not news.
pub fn tag(event: &Event, prefs: &Prefs) -> Option<String> {
    match &event.kind {
        EventKind::StateChanged { to, .. } => match to {
            SessionState::Permission => prefs.permission.then(|| "permission".to_string()),
            SessionState::NeedsYou => prefs.needs_you.then(|| "needs_you".to_string()),
            // A session of ours going idle is the other way a job ends: not
            // every run reports through the auto-continue protocol. One we
            // only watch goes idle constantly and is not ours to announce.
            SessionState::Idle if event.owned => prefs.finished.then(|| "finished".to_string()),
            _ => None,
        },
        // The protocol's own word that the work is over. Shares the `finished`
        // tag with the idle case above, so the pair of events a finishing
        // session produces is one toast rather than two.
        EventKind::Finished if event.owned => prefs.finished.then(|| "finished".to_string()),
        EventKind::Vanished if event.owned => prefs.died.then(|| "died".to_string()),
        // The mark is in the tag: 85 and then 95 are two different pieces of
        // news, and the cooldown is what keeps them from arriving together.
        EventKind::ContextCrossed(mark) if *mark >= CONTEXT_FLOOR => {
            prefs.context85.then(|| format!("context{mark}"))
        }
        _ => None,
    }
}

/// The whole filter, as a function of its inputs.
///
/// `last` is the last toast sent about *this* session, or `None` if there has
/// not been one. The window's visibility is deliberately not an input: it is
/// decided once per scan by the caller, not once per event.
pub fn should_send(event: &Event, prefs: &Prefs, last: Option<&Sent>, now: i64) -> bool {
    if !prefs.enabled {
        return false;
    }
    let Some(tag) = tag(event, prefs) else {
        return false;
    };
    let Some(last) = last else {
        return true;
    };
    // A clock that went backwards — `now` is wall time — must not be read as
    // "ages ago" and open the gate.
    if now < last.at {
        return false;
    }
    let since = now - last.at;
    if since < i64::from(prefs.cooldown_sec) * 1000 {
        return false;
    }
    if tag == last.tag && since < REPEAT_WINDOW_MS {
        return false;
    }
    true
}

/// Title and body for a toast. English, like the rest of the panel: these
/// templates sit next to the decision that produces them rather than in
/// `i18n.ts`, because the host is what hands them to Windows.
fn text(event: &Event) -> Option<(String, String)> {
    let at = dir(&event.cwd);
    let who = if event.name.is_empty() {
        at.clone()
    } else {
        event.name.clone()
    };
    Some(match &event.kind {
        EventKind::StateChanged { to, .. } => match to {
            SessionState::Permission => ("Permission needed".into(), format!("{who} · {at}")),
            SessionState::NeedsYou => ("Waiting on you".into(), format!("{who} · {at}")),
            SessionState::Idle => ("Session finished".into(), format!("{who} · {at}")),
            _ => return None,
        },
        EventKind::Finished => ("Job done".into(), format!("{who} · {at}")),
        EventKind::Vanished => ("Session died".into(), format!("{who} · {at}")),
        EventKind::ContextCrossed(mark) => (
            format!("Context {mark}% full"),
            format!("{who} · {at} — compact or clear it"),
        ),
        _ => return None,
    })
}

/// The last component of a path, which is what a person calls the project.
/// Both separators, because a cwd can arrive either way.
fn dir(cwd: &str) -> String {
    cwd.trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(cwd)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Prefs {
        Prefs {
            enabled: true,
            context85: true,
            ..Prefs::default()
        }
    }

    fn event(kind: EventKind) -> Event {
        Event {
            at: 0,
            session_id: "a".into(),
            name: "alpha".into(),
            cwd: "C:\\repo\\fleetview".into(),
            owned: true,
            kind,
        }
    }

    fn to(state: SessionState) -> Event {
        event(EventKind::StateChanged {
            from: SessionState::Working,
            to: state,
        })
    }

    #[test]
    fn nothing_is_sent_until_the_user_asks() {
        let silent = Prefs::default();
        assert!(!silent.enabled);
        for e in [
            to(SessionState::Permission),
            to(SessionState::NeedsYou),
            event(EventKind::Finished),
            event(EventKind::Vanished),
        ] {
            assert!(!should_send(&e, &silent, None, 0), "{:?}", e.kind);
        }
    }

    #[test]
    fn the_events_the_plan_names_are_the_ones_sent() {
        let p = on();
        assert!(should_send(&to(SessionState::Permission), &p, None, 0));
        assert!(should_send(&to(SessionState::NeedsYou), &p, None, 0));
        assert!(should_send(&to(SessionState::Idle), &p, None, 0));
        assert!(should_send(&event(EventKind::Finished), &p, None, 0));
        assert!(should_send(&event(EventKind::Vanished), &p, None, 0));
        assert!(should_send(&event(EventKind::ContextCrossed(85)), &p, None, 0));
    }

    #[test]
    fn routine_events_are_never_sent() {
        // These exist for the feed and the queue. Being told that a session
        // started reading a file is not a reason to leave what you are doing.
        let p = on();
        for kind in [
            EventKind::Started,
            EventKind::Doing("Reading notify.rs".into()),
            EventKind::Slept,
            EventKind::Woke,
            EventKind::GitChanged,
            EventKind::ContextCrossed(75),
            EventKind::StateChanged {
                from: SessionState::Idle,
                to: SessionState::Working,
            },
        ] {
            assert!(!should_send(&event(kind.clone()), &p, None, 0), "{kind:?}");
        }
    }

    #[test]
    fn a_session_we_only_watch_is_not_announced_as_finished_or_dead() {
        // An observed session goes idle between every question its own user
        // asks it, and its process ending is their business.
        let p = on();
        for kind in [
            EventKind::StateChanged {
                from: SessionState::Working,
                to: SessionState::Idle,
            },
            EventKind::Finished,
            EventKind::Vanished,
        ] {
            let mut e = event(kind.clone());
            e.owned = false;
            assert!(!should_send(&e, &p, None, 0), "{kind:?}");
        }

        // But a question is a question whoever started the session: it is on
        // this machine and it is blocked.
        let mut asking = to(SessionState::Permission);
        asking.owned = false;
        assert!(should_send(&asking, &p, None, 0));
    }

    #[test]
    fn each_switch_turns_off_its_own_kind_only() {
        let off = |f: fn(&mut Prefs)| {
            let mut p = on();
            f(&mut p);
            p
        };
        let p = off(|p| p.permission = false);
        assert!(!should_send(&to(SessionState::Permission), &p, None, 0));
        assert!(should_send(&to(SessionState::NeedsYou), &p, None, 0));

        let p = off(|p| p.finished = false);
        assert!(!should_send(&event(EventKind::Finished), &p, None, 0));
        assert!(!should_send(&to(SessionState::Idle), &p, None, 0));
        assert!(should_send(&event(EventKind::Vanished), &p, None, 0));
    }

    #[test]
    fn a_second_toast_for_the_same_session_waits_out_the_cooldown() {
        let p = on();
        let last = Sent {
            tag: "permission".into(),
            at: 0,
        };
        let died = event(EventKind::Vanished);
        assert!(!should_send(&died, &p, Some(&last), 30_000), "inside");
        assert!(should_send(&died, &p, Some(&last), 60_000), "at the edge");
    }

    #[test]
    fn the_cooldown_is_per_session() {
        let p = on();
        let last = Sent {
            tag: "permission".into(),
            at: 0,
        };
        let mut other = to(SessionState::Permission);
        other.session_id = "b".into();
        // `b` has no record of its own, which is what the caller passes.
        assert!(should_send(&other, &p, None, 1_000));
        assert!(!should_send(
            &to(SessionState::Permission),
            &p,
            Some(&last),
            1_000
        ));
    }

    #[test]
    fn the_same_event_again_is_not_news_for_ten_minutes() {
        let p = on();
        let last = Sent {
            tag: "needs_you".into(),
            at: 0,
        };
        let again = to(SessionState::NeedsYou);
        assert!(
            !should_send(&again, &p, Some(&last), 5 * 60_000),
            "the cooldown is over but the question has not changed"
        );
        assert!(
            should_send(&again, &p, Some(&last), REPEAT_WINDOW_MS),
            "still unanswered after ten minutes is worth saying again"
        );
        // Different news about the same session only waits out the cooldown.
        assert!(should_send(
            &event(EventKind::Vanished),
            &p,
            Some(&last),
            61_000
        ));
    }

    #[test]
    fn finishing_twice_produces_one_toast() {
        // `handoff_done` and the transition into idle arrive a scan apart and
        // are the same event as far as anyone reading a toast is concerned.
        let mut sink = Sink::default();
        sink.load_prefs(r#"{"notify":{"enabled":true}}"#);
        let first = sink.pick(&[event(EventKind::Finished)], false, 0);
        assert_eq!(first.len(), 1);
        assert!(sink.pick(&[to(SessionState::Idle)], false, 1_000).is_empty());
    }

    #[test]
    fn a_visible_window_sends_nothing_and_spends_nothing() {
        let mut sink = Sink::default();
        sink.load_prefs(r#"{"notify":{"enabled":true}}"#);
        assert!(sink
            .pick(&[to(SessionState::Permission)], true, 0)
            .is_empty());
        // The cooldown was not spent on a toast nobody saw.
        assert_eq!(
            sink.pick(&[to(SessionState::Permission)], false, 1_000).len(),
            1
        );
    }

    #[test]
    fn only_when_hidden_off_sends_to_a_visible_window() {
        let mut sink = Sink::default();
        sink.load_prefs(r#"{"notify":{"enabled":true,"onlyWhenHidden":false}}"#);
        assert_eq!(sink.pick(&[to(SessionState::Permission)], true, 0).len(), 1);
    }

    #[test]
    fn a_clock_that_goes_backwards_stays_quiet() {
        let p = on();
        let last = Sent {
            tag: "permission".into(),
            at: 10_000,
        };
        assert!(!should_send(&event(EventKind::Vanished), &p, Some(&last), 0));
    }

    #[test]
    fn a_forgotten_session_starts_clean() {
        let mut sink = Sink::default();
        sink.load_prefs(r#"{"notify":{"enabled":true}}"#);
        assert_eq!(sink.pick(&[to(SessionState::Permission)], false, 0).len(), 1);
        sink.retain(&[]);
        assert_eq!(sink.pick(&[to(SessionState::Permission)], false, 1).len(), 1);
    }

    #[test]
    fn a_toast_names_the_session_and_its_project() {
        let mut sink = Sink::default();
        sink.load_prefs(r#"{"notify":{"enabled":true}}"#);
        let out = sink.pick(&[to(SessionState::Permission)], false, 0);
        assert_eq!(out[0].session_id, "a");
        assert_eq!(out[0].title, "Permission needed");
        assert_eq!(out[0].body, "alpha · fleetview");
    }

    #[test]
    fn missing_preferences_are_silent_rather_than_an_error() {
        // A file from 0.1, a file from a newer build, and a file that is not
        // JSON at all all mean the same thing: say nothing.
        for json in ["{}", r#"{"theme":"dark"}"#, "not json", "[]"] {
            assert_eq!(Prefs::parse(json), Prefs::default(), "{json}");
        }
    }

    #[test]
    fn a_field_of_the_wrong_type_costs_only_that_field() {
        let p = Prefs::parse(
            r#"{"notify":{"enabled":true,"permission":"yes","cooldownSec":null,"died":false}}"#,
        );
        assert!(p.enabled);
        assert!(p.permission, "fell back to its own default");
        assert_eq!(p.cooldown_sec, 60);
        assert!(!p.died);
    }

    #[test]
    fn a_stored_cooldown_is_read_and_bounded() {
        assert_eq!(Prefs::parse(r#"{"notify":{"cooldownSec":5}}"#).cooldown_sec, 5);
        assert_eq!(Prefs::parse(r#"{"notify":{"cooldownSec":0}}"#).cooldown_sec, 0);
        assert_eq!(
            Prefs::parse(r#"{"notify":{"cooldownSec":99999}}"#).cooldown_sec,
            COOLDOWN_MAX_SEC
        );
        assert_eq!(
            Prefs::parse(r#"{"notify":{"cooldownSec":-5}}"#).cooldown_sec,
            60,
            "a negative cooldown is a typo, not no cooldown"
        );
    }

    #[test]
    fn a_cwd_with_a_trailing_separator_still_names_the_project() {
        assert_eq!(dir("C:\\repo\\fleetview\\"), "fleetview");
        assert_eq!(dir("/home/me/fleetview"), "fleetview");
        assert_eq!(dir(""), "");
    }
}
