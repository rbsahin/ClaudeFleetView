//! Which transitions are worth a Windows toast, and the toast itself.
//!
//! The detector in `watch.rs` reports everything it sees; almost none of it is
//! worth interrupting someone for. This module is the filter, and it is split
//! in two on purpose: `should_send` is a pure function over one scan's events
//! and the user's settings, and `dispatch` is the thin impure shell that asks
//! the window whether it has focus and hands the result to the plugin. Only
//! the first half is tested — the second half has nothing in it but a call.
//!
//! Nothing here can fail upwards. A toast that cannot be sent is a toast that
//! was not sent; the panel keeps scanning either way.
//!
//! Two decisions worth knowing about:
//!
//! * The text lives here rather than in `i18n.ts`. The point of a toast is to
//!   reach someone whose window is in the background, and a minimised webview
//!   may be throttled or suspended — so the host has to be able to compose and
//!   send one without the frontend taking part. The UI is English only, so the
//!   one table in `i18n.ts` loses nothing but these five lines.
//! * Settings are read straight out of `prefs.json`, cached against the file's
//!   modification time. `prefs.rs` carries that file opaquely and its shape
//!   belongs to the frontend, so the host reads the one subtree it needs and
//!   falls back to "off" on anything it does not understand.

use std::collections::HashMap;
use std::time::SystemTime;

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::model::{Ownership, SessionState};
use crate::watch::{Event, EventKind};

/// Longest cooldown accepted from the stored file. A typo of a few extra
/// zeroes should not switch notifications off for the rest of the day.
const COOLDOWN_MAX: i64 = 3600;

/// The sound name Windows reads as "the usual toast sound". Nothing at all is
/// a silent toast, which is what the switch being off means.
const SOUND: &str = "Default";

/// Where the clicked session's id is carried, so the handler can say which row
/// to select without keeping a table of shown toasts.
const EXTRA_SESSION: &str = "sessionId";

/// What the plugin calls a click on the toast body, as opposed to one of the
/// buttons this version does not add.
const TAP: &str = "tap";

/// The event the panel listens for to select the session that was clicked.
const CLICK_EVENT: &str = "notify-click";

/// The `notify` subtree of the stored preferences.
///
/// Every field defaults, and the feature itself defaults to off: a build
/// starting against a file written before this existed must not begin sending
/// toasts on its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub enabled: bool,
    pub needs_you: bool,
    pub permission: bool,
    pub finished: bool,
    pub died: bool,
    pub context85: bool,
    pub sound: bool,
    /// Stay quiet while the FleetView window has focus: whoever is looking at
    /// the table has already been told.
    pub only_when_hidden: bool,
    pub cooldown_sec: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            // What the switches are once the feature is turned on: the four
            // that mean "a session is stuck or over", and not the threshold
            // one, which fires on a healthy session doing its job.
            needs_you: true,
            permission: true,
            finished: true,
            died: true,
            context85: false,
            sound: true,
            only_when_hidden: true,
            cooldown_sec: 60,
        }
    }
}

impl Settings {
    /// The `notify` subtree of a preferences document, or the defaults when it
    /// is absent or malformed.
    pub fn from_prefs_json(json: &str) -> Self {
        #[derive(Deserialize)]
        struct Doc {
            notify: Option<Settings>,
        }
        serde_json::from_str::<Doc>(json)
            .ok()
            .and_then(|doc| doc.notify)
            .unwrap_or_default()
    }

    fn cooldown_ms(&self) -> i64 {
        i64::from(self.cooldown_sec).clamp(0, COOLDOWN_MAX) * 1000
    }
}

/// Why a toast is being sent. Ordered by how much it deserves to interrupt:
/// when one scan produces several events for the same session the largest
/// wins, and the rest are dropped rather than queued behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// Context use crossed a threshold. Carries the threshold rather than the
    /// reading, so the text matches the setting that asked for it.
    Context(u8),
    Finished,
    Died,
    NeedsYou,
    Permission,
}

impl Reason {
    /// The high-priority reasons from the plan: a session that is blocked, or
    /// one that is gone. These get the sound; the rest are informational.
    fn urgent(self) -> bool {
        matches!(self, Reason::Permission | Reason::NeedsYou | Reason::Died)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub session_id: String,
    pub reason: Reason,
    pub title: String,
    pub body: String,
    pub urgent: bool,
    pub sound: bool,
}

/// When each session last had a toast, so a session flapping between states
/// does not produce one per scan.
#[derive(Debug, Default)]
pub struct Recent(HashMap<String, i64>);

/// The toasts one scan's events earn: in priority order, at most one per
/// session.
///
/// `hidden` is "the window does not have focus" — the caller's job, since it
/// is the only part of this that has to ask the windowing system. `recent` is
/// advanced in place for the toasts that come back, so a caller that throws
/// the result away would also have to not call this.
pub fn should_send(
    settings: &Settings,
    recent: &mut Recent,
    events: &[Event],
    hidden: bool,
    now: i64,
) -> Vec<Toast> {
    if !settings.enabled {
        return Vec::new();
    }
    if settings.only_when_hidden && !hidden {
        return Vec::new();
    }

    // Collected per session rather than per event: a session that woke, moved
    // to Permission and crossed a threshold in the same scan is one
    // interruption, not three.
    let mut best: Vec<(String, Reason, usize)> = Vec::new();
    for (order, event) in events.iter().enumerate() {
        let Some(reason) = reason_for(settings, event) else {
            continue;
        };
        match best.iter_mut().find(|(id, _, _)| *id == event.session_id) {
            Some(entry) if reason > entry.1 => {
                entry.1 = reason;
                entry.2 = order;
            }
            Some(_) => {}
            None => best.push((event.session_id.clone(), reason, order)),
        }
    }

    best.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));

    let cooldown = settings.cooldown_ms();
    let mut out = Vec::new();
    for (session_id, reason, order) in best {
        if let Some(&last) = recent.0.get(&session_id) {
            if cooldown > 0 && now.saturating_sub(last) < cooldown {
                continue;
            }
        }
        recent.0.insert(session_id.clone(), now);
        let event = &events[order];
        out.push(Toast {
            session_id,
            reason,
            title: title(reason, event),
            body: body(reason, event),
            urgent: reason.urgent(),
            sound: settings.sound,
        });
    }
    out
}

/// Forgets sessions that are no longer listed, so the map does not grow for
/// the life of the process — and so a reused id does not inherit a cooldown
/// from a previous life.
pub fn forget_missing(recent: &mut Recent, live: &[String]) {
    recent.0.retain(|id, _| live.iter().any(|l| l == id));
}

fn reason_for(settings: &Settings, event: &Event) -> Option<Reason> {
    match &event.kind {
        EventKind::StateChanged { to, .. } => match to {
            SessionState::Permission if settings.permission => Some(Reason::Permission),
            SessionState::NeedsYou if settings.needs_you => Some(Reason::NeedsYou),
            _ => None,
        },
        EventKind::Finished if settings.finished => Some(Reason::Finished),
        // A session FleetView did not start is not FleetView's to mourn: an
        // observed row disappearing is usually a terminal being closed on
        // purpose, somewhere the user can already see.
        EventKind::Vanished if settings.died && event.ownership == Ownership::Attached => {
            Some(Reason::Died)
        }
        EventKind::ContextCrossed { percent } if settings.context85 => {
            Some(Reason::Context(*percent))
        }
        _ => None,
    }
}

fn title(reason: Reason, event: &Event) -> String {
    let name = &event.name;
    match reason {
        Reason::Permission => format!("{name} is asking permission"),
        Reason::NeedsYou => format!("{name} needs you"),
        Reason::Finished => format!("{name} is done"),
        Reason::Died => format!("{name} stopped"),
        Reason::Context(at) => format!("{name} is past {at}% context"),
    }
}

fn body(reason: Reason, event: &Event) -> String {
    let cwd = &event.cwd;
    match reason {
        Reason::Permission => format!("Waiting for an answer in {cwd}."),
        Reason::NeedsYou => format!("Waiting on you in {cwd}."),
        Reason::Finished => format!("Finished its work in {cwd}."),
        Reason::Died => format!("The session in {cwd} is no longer running."),
        Reason::Context(_) => format!("The session in {cwd} will need a compact soon."),
    }
}

/// Everything about this that touches the outside world: the stored settings,
/// the window's focus, and the plugin.
#[derive(Debug, Default)]
pub struct Host {
    recent: Recent,
    /// The settings as last read, with the file's modification time, so the
    /// file is only parsed when it has actually been rewritten.
    cache: Option<(Option<SystemTime>, Settings)>,
}

impl Host {
    /// Re-reads `prefs.json` when it has changed since the last scan. A file
    /// that cannot be read or parsed gives the defaults, which are off.
    fn settings(&mut self) -> Settings {
        let stamp = crate::prefs::path()
            .and_then(|path| std::fs::metadata(path).ok())
            .and_then(|meta| meta.modified().ok());
        if let Some((seen, settings)) = &self.cache {
            if *seen == stamp {
                return settings.clone();
            }
        }
        let settings = crate::prefs::load()
            .map(|json| Settings::from_prefs_json(&json))
            .unwrap_or_default();
        self.cache = Some((stamp, settings.clone()));
        settings
    }
}

/// Sends whatever this scan's events earned. Called from the broadcast path,
/// which is the only place that has both the events and an `AppHandle`.
///
/// `live` is the ids currently listed, so sessions that are gone stop being
/// remembered. Errors are dropped on purpose: a toast is a courtesy, and the
/// scan behind it is not.
pub fn dispatch(app: &AppHandle, events: &[Event], live: &[String], now: i64) {
    let fleet = app.state::<crate::api::Fleet>();
    let Ok(mut host) = fleet.notify.lock() else {
        return;
    };
    let settings = host.settings();
    let hidden = !focused(app);
    let toasts = should_send(&settings, &mut host.recent, events, hidden, now);
    forget_missing(&mut host.recent, live);
    drop(host);

    for toast in toasts {
        let mut builder = app
            .notification()
            .builder()
            .title(toast.title)
            .body(toast.body)
            // Groups the toasts of one session together in the Action Center
            // rather than leaving a column of them.
            .group(&toast.session_id)
            .extra(EXTRA_SESSION, &toast.session_id);
        if toast.sound {
            builder = builder.sound(SOUND);
        }
        let _ = builder.show();
    }
}

/// Brings the window forward and names the clicked session, once, for the life
/// of the process. Registered at startup: the plugin reports nothing about a
/// toast shown before a handler existed.
///
/// Windows gives a toast one useful gesture — a click on the body — so that is
/// the whole interaction. There is no Allow/Deny on the toast; answering a
/// prompt means looking at the session.
pub fn listen(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |performed| {
        if performed.action_id() != TAP {
            return;
        }
        let session_id = performed
            .notification()
            .and_then(|n| {
                n.extra()
                    .get(EXTRA_SESSION)
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
                    // The group carries the same id, and is the one field the
                    // platform is most likely to report back.
                    .or_else(|| n.group().map(str::to_owned))
            })
            .unwrap_or_default();
        for window in handle.webview_windows().values() {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        if !session_id.is_empty() {
            let _ = handle.emit(CLICK_EVENT, session_id);
        }
    });
}

/// Whether the user is looking at FleetView right now. A window that cannot be
/// found or asked counts as not focused: the point of the setting is to stay
/// quiet while someone is watching, and "cannot tell" is not that.
fn focused(app: &AppHandle) -> bool {
    app.webview_windows()
        .values()
        .any(|w| w.is_focused().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, kind: EventKind) -> Event {
        Event {
            session_id: id.to_string(),
            name: format!("session {id}"),
            cwd: "C:/code/app".to_string(),
            ownership: Ownership::Attached,
            at: 0,
            kind,
        }
    }

    fn changed(id: &str, to: SessionState) -> Event {
        event(
            id,
            EventKind::StateChanged {
                from: SessionState::Working,
                to,
            },
        )
    }

    fn on() -> Settings {
        Settings {
            enabled: true,
            ..Settings::default()
        }
    }

    #[test]
    fn disabled_sends_nothing() {
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert!(should_send(&Settings::default(), &mut recent, &events, true, 0).is_empty());
    }

    #[test]
    fn focused_window_sends_nothing_by_default() {
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert!(should_send(&on(), &mut recent, &events, false, 0).is_empty());
    }

    #[test]
    fn focused_window_sends_when_the_user_asked_for_it() {
        let settings = Settings {
            only_when_hidden: false,
            ..on()
        };
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert_eq!(
            should_send(&settings, &mut recent, &events, false, 0).len(),
            1
        );
    }

    #[test]
    fn permission_and_needs_you_are_urgent() {
        let mut recent = Recent::default();
        let events = [
            changed("a", SessionState::Permission),
            changed("b", SessionState::NeedsYou),
        ];
        let sent = should_send(&on(), &mut recent, &events, true, 0);
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|t| t.urgent));
    }

    #[test]
    fn uninteresting_transitions_are_ignored() {
        let mut recent = Recent::default();
        let events = [
            changed("a", SessionState::Working),
            changed("b", SessionState::Idle),
            event("c", EventKind::Started),
            event("d", EventKind::Woke),
            event("e", EventKind::Slept),
            event("f", EventKind::GitChanged),
            event(
                "g",
                EventKind::Doing {
                    text: "reading a file".to_string(),
                },
            ),
        ];
        assert!(should_send(&on(), &mut recent, &events, true, 0).is_empty());
    }

    #[test]
    fn one_toast_per_session_and_the_worst_one_wins() {
        let settings = Settings {
            context85: true,
            ..on()
        };
        let mut recent = Recent::default();
        let events = [
            event("a", EventKind::ContextCrossed { percent: 85 }),
            changed("a", SessionState::Permission),
            event("a", EventKind::Finished),
        ];
        let sent = should_send(&settings, &mut recent, &events, true, 0);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].reason, Reason::Permission);
        assert!(sent[0].title.contains("asking permission"));
    }

    #[test]
    fn urgent_sessions_come_first() {
        let mut recent = Recent::default();
        let events = [
            event("a", EventKind::Finished),
            changed("b", SessionState::NeedsYou),
        ];
        let sent = should_send(&on(), &mut recent, &events, true, 0);
        let order: Vec<&str> = sent.iter().map(|t| t.session_id.as_str()).collect();
        assert_eq!(order, ["b", "a"]);
    }

    #[test]
    fn cooldown_holds_the_next_toast_for_the_same_session() {
        let mut recent = Recent::default();
        let first = [changed("a", SessionState::Permission)];
        assert_eq!(should_send(&on(), &mut recent, &first, true, 0).len(), 1);

        // Same session, inside the minute: dropped rather than queued.
        let again = [changed("a", SessionState::NeedsYou)];
        assert!(should_send(&on(), &mut recent, &again, true, 30_000).is_empty());
        assert_eq!(
            should_send(&on(), &mut recent, &again, true, 60_000).len(),
            1
        );
    }

    #[test]
    fn cooldown_is_per_session() {
        let mut recent = Recent::default();
        let a = [changed("a", SessionState::Permission)];
        let b = [changed("b", SessionState::Permission)];
        assert_eq!(should_send(&on(), &mut recent, &a, true, 0).len(), 1);
        assert_eq!(should_send(&on(), &mut recent, &b, true, 1_000).len(), 1);
    }

    #[test]
    fn zero_cooldown_sends_every_time() {
        let settings = Settings {
            cooldown_sec: 0,
            ..on()
        };
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert_eq!(
            should_send(&settings, &mut recent, &events, true, 0).len(),
            1
        );
        assert_eq!(
            should_send(&settings, &mut recent, &events, true, 1).len(),
            1
        );
    }

    #[test]
    fn a_silly_cooldown_is_clamped() {
        let settings = Settings {
            cooldown_sec: 9_999_999,
            ..on()
        };
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert_eq!(
            should_send(&settings, &mut recent, &events, true, 0).len(),
            1
        );
        // An hour later it is allowed again, whatever the file asked for.
        assert_eq!(
            should_send(&settings, &mut recent, &events, true, 3_600_000).len(),
            1
        );
    }

    #[test]
    fn only_owned_sessions_are_mourned() {
        let mut recent = Recent::default();
        let mut observed = event("a", EventKind::Vanished);
        observed.ownership = Ownership::Observed;
        assert!(should_send(&on(), &mut recent, &[observed], true, 0).is_empty());

        let owned = event("b", EventKind::Vanished);
        let sent = should_send(&on(), &mut recent, &[owned], true, 0);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].reason, Reason::Died);
        assert!(sent[0].urgent);
    }

    #[test]
    fn the_threshold_is_off_until_asked_for() {
        let mut recent = Recent::default();
        let events = [event("a", EventKind::ContextCrossed { percent: 85 })];
        assert!(should_send(&on(), &mut recent, &events, true, 0).is_empty());

        let settings = Settings {
            context85: true,
            ..on()
        };
        let sent = should_send(&settings, &mut recent, &events, true, 0);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].reason, Reason::Context(85));
        assert!(sent[0].title.contains("85%"));
        assert!(!sent[0].urgent);
    }

    #[test]
    fn switches_are_honoured_one_by_one() {
        let settings = Settings {
            permission: false,
            needs_you: false,
            finished: false,
            died: false,
            ..on()
        };
        let mut recent = Recent::default();
        let events = [
            changed("a", SessionState::Permission),
            changed("b", SessionState::NeedsYou),
            event("c", EventKind::Finished),
            event("d", EventKind::Vanished),
        ];
        assert!(should_send(&settings, &mut recent, &events, true, 0).is_empty());
    }

    #[test]
    fn the_sound_switch_travels_with_the_toast() {
        let quiet = Settings {
            sound: false,
            ..on()
        };
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert!(!should_send(&quiet, &mut recent, &events, true, 0)[0].sound);

        let mut recent = Recent::default();
        assert!(should_send(&on(), &mut recent, &events, true, 0)[0].sound);
    }

    #[test]
    fn the_text_names_the_session_and_its_directory() {
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        let sent = should_send(&on(), &mut recent, &events, true, 0);
        assert!(sent[0].title.contains("session a"));
        assert!(sent[0].body.contains("C:/code/app"));
    }

    #[test]
    fn missing_sessions_are_forgotten() {
        let mut recent = Recent::default();
        let events = [changed("a", SessionState::Permission)];
        assert_eq!(should_send(&on(), &mut recent, &events, true, 0).len(), 1);
        forget_missing(&mut recent, &["b".to_string()]);
        // Nothing is remembered about `a`, so its next event is not held back
        // by a cooldown left over from before it disappeared.
        assert_eq!(
            should_send(&on(), &mut recent, &events, true, 1_000).len(),
            1
        );
    }

    #[test]
    fn settings_come_out_of_the_notify_subtree() {
        let settings = Settings::from_prefs_json(
            r#"{"theme":"dark","notify":{"enabled":true,"cooldownSec":5,"context85":true}}"#,
        );
        assert!(settings.enabled);
        assert_eq!(settings.cooldown_sec, 5);
        assert!(settings.context85);
        // Fields the file does not mention keep their defaults rather than
        // going false.
        assert!(settings.permission);
    }

    #[test]
    fn a_file_without_the_subtree_is_off() {
        for json in [
            r#"{"theme":"dark"}"#,
            "not json",
            r#"{"notify":"yes please"}"#,
            r#"{"notify":null}"#,
        ] {
            assert_eq!(Settings::from_prefs_json(json), Settings::default());
        }
    }
}
