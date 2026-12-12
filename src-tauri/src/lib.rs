mod agent;
mod api;
mod diff;
mod feed;
mod foreground;
mod git;
mod history;
mod metrics;
mod model;
mod notify;
mod paste;
mod paths;
mod prefs;
mod pty;
mod queue;
mod quota;
mod registry;
mod restore;
mod sleep;
mod transcript;
mod watch;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify_debouncer_mini::new_debouncer;
use notify_debouncer_mini::notify::RecursiveMode;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_notification::NotificationExt;

use agent::{SpawnRequest, SpawnResult};
use api::Fleet;
use metrics::{MetricsPayload, Sampler};
use model::Session;
use watch::Event;
use pty::PtyHost;

/// Collapses the burst of writes a single status change produces.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// Safety net: a rescan on a timer, in case a filesystem event is missed or a
/// process dies without rewriting its record. Its tick is also the one that
/// publishes unconditionally — see `broadcast`.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// The floor under file-event rescans.
///
/// Transcripts are watched too, and a working session rewrites its own
/// constantly: the debounce above fired six or seven times a second, and each
/// one rebuilt every session record from disk. The list does not carry
/// anything that a person reads at that rate. An action the user took does not
/// wait for the floor — see `nudge`.
const MIN_SCAN: Duration = Duration::from_secs(1);

/// Resource sampling cadence while the window is on screen.
const SAMPLE_VISIBLE: Duration = Duration::from_secs(2);

/// And while it is minimised or hidden: the numbers are still collected, so the
/// sparkline has no gap, but nobody is watching them tick.
const SAMPLE_HIDDEN: Duration = Duration::from_secs(10);

// Every command below is a wrapper: it unpacks Tauri's state and calls the
// plain function in `api`, which the remote server calls too. Keep them free of
// logic, so the two transports cannot diverge.

#[tauri::command]
fn list_sessions(fleet: State<'_, Fleet>) -> Vec<Session> {
    api::list_sessions(&fleet)
}

#[tauri::command]
fn host_metrics(fleet: State<'_, Fleet>) -> MetricsPayload {
    api::host_metrics(&fleet)
}

#[tauri::command]
fn bring_to_front(pid: u32, fleet: State<'_, Fleet>) -> Result<(), String> {
    api::bring_to_front(&fleet, pid)
}

// The six commands below each wait for a `claude` process to finish. A
// synchronous Tauri command runs on the main thread, so that wait would freeze
// the window; `spawn_blocking` keeps it off the UI thread instead.
async fn offload<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| format!("command thread failed: {e}"))?
}

#[tauri::command]
async fn start_session(app: AppHandle, req: SpawnRequest) -> Result<SpawnResult, String> {
    let started = offload(move || api::start_session(req)).await;
    if started.is_ok() {
        nudge(&app);
    }
    started
}

#[tauri::command]
async fn session_logs(id: String) -> Result<String, String> {
    offload(move || api::session_logs(&id)).await
}

#[tauri::command]
async fn stop_session(app: AppHandle, id: String) -> Result<String, String> {
    let done = offload(move || api::stop_session(&id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn remove_session(app: AppHandle, id: String) -> Result<String, String> {
    let done = offload(move || api::remove_session(&id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn respawn_session(app: AppHandle, id: String) -> Result<String, String> {
    let done = offload(move || api::respawn_session(&id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn sleep_session(
    app: AppHandle,
    host: State<'_, Arc<PtyHost>>,
    id: String,
) -> Result<String, String> {
    // The pty was attached to a process that is about to stop, so it goes
    // first: left behind it is a dead terminal holding a daemon client open.
    let _ = api::terminal_close(&host, &id);
    // The fleet is reached through the handle rather than taken as state: the
    // stop below waits on a `claude` process, which belongs off the UI thread.
    let handle = app.clone();
    let done = offload(move || api::sleep_session(&handle.state::<Fleet>(), &id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn wake_session(app: AppHandle, id: String) -> Result<SpawnResult, String> {
    let done = offload(move || api::wake_session(&id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
fn discard_sleeping(app: AppHandle, id: String) {
    api::discard_sleeping(&id);
    nudge(&app);
}

#[tauri::command]
async fn background_agents(include_done: bool) -> Result<String, String> {
    offload(move || api::background_agents(include_done)).await
}

#[tauri::command]
fn session_transcript(fleet: State<'_, Fleet>, id: String, cwd: String) -> Result<String, String> {
    api::session_transcript(&fleet, &id, &cwd)
}

#[tauri::command]
fn session_history(limit: Option<usize>) -> Vec<history::HistoryEntry> {
    api::session_history(limit.unwrap_or(0))
}

#[tauri::command]
fn terminal_open(
    app: AppHandle,
    host: State<'_, Arc<PtyHost>>,
    key: String,
    target: String,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
) -> Result<bool, String> {
    api::terminal_open(&app, &host, &key, target, cwd.as_deref(), cols, rows)
}

#[tauri::command]
fn terminal_open_shell(
    app: AppHandle,
    fleet: State<'_, Fleet>,
    host: State<'_, Arc<PtyHost>>,
    key: String,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
) -> Result<bool, String> {
    api::terminal_open_shell(&app, &fleet, &host, &key, cwd.as_deref(), cols, rows)
}

#[tauri::command]
fn terminal_write(host: State<'_, Arc<PtyHost>>, key: String, data: String) -> Result<(), String> {
    api::terminal_write(&host, &key, &data)
}

#[tauri::command]
fn terminal_resize(
    host: State<'_, Arc<PtyHost>>,
    key: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    api::terminal_resize(&host, &key, cols, rows)
}

#[tauri::command]
fn terminal_close(host: State<'_, Arc<PtyHost>>, key: String) -> Result<(), String> {
    api::terminal_close(&host, &key)
}

#[tauri::command]
fn terminal_keys(host: State<'_, Arc<PtyHost>>) -> Vec<String> {
    api::terminal_keys(&host)
}

/// Reading the host clipboard is a write-shaped privilege: see `api::is_write`.
#[tauri::command]
fn clipboard_image(app: AppHandle) -> Result<Option<String>, String> {
    api::clipboard_image(&app)
}

#[tauri::command]
fn clipboard_has_image(app: AppHandle) -> bool {
    api::clipboard_has_image(&app)
}

#[tauri::command]
fn load_prefs() -> Option<String> {
    api::load_prefs()
}

#[tauri::command]
fn save_prefs(fleet: State<'_, Fleet>, json: String) -> Result<(), String> {
    api::save_prefs(&fleet, &json)
}

/// The feed drawer's events, newest first. `since` lets an open drawer ask
/// only for what it has not seen.
#[tauri::command]
fn feed_events(
    fleet: State<'_, Fleet>,
    since: Option<i64>,
    session_id: Option<String>,
    limit: u32,
) -> Vec<Event> {
    api::feed_events(&fleet, since, session_id, limit)
}

#[tauri::command]
fn feed_clear(fleet: State<'_, Fleet>) {
    api::feed_clear(&fleet);
}

/// The worklist, for a panel that has just opened. Every change to it after
/// that arrives on the `queue` event — see `broadcast`.
#[tauri::command]
fn queue_load(fleet: State<'_, Fleet>) -> queue::Queue {
    api::queue_load(&fleet)
}

#[tauri::command]
fn queue_save(fleet: State<'_, Fleet>, jobs: Vec<queue::Job>) -> Result<queue::Queue, String> {
    api::queue_save(&fleet, jobs)
}

#[tauri::command]
fn queue_cancel(fleet: State<'_, Fleet>, id: String) -> bool {
    api::queue_cancel(&fleet, &id)
}

#[tauri::command]
fn queue_attach(fleet: State<'_, Fleet>, id: String, session_id: String) -> bool {
    api::queue_attach(&fleet, &id, &session_id)
}

/// The file list behind a row's Git column. Both of these leave the process,
/// so they are `async` and run off the webview's thread, like the other reads
/// that spawn something.
#[tauri::command]
async fn session_diff(
    fleet: State<'_, Fleet>,
    cwd: String,
    staged: bool,
) -> Result<diff::DiffSummary, String> {
    api::session_diff(&fleet, &cwd, staged)
}

#[tauri::command]
async fn file_diff(
    cwd: String,
    path: String,
    staged: bool,
    context: u32,
) -> Result<diff::FileDiff, String> {
    api::file_diff(&cwd, &path, staged, context)
}

#[tauri::command]
fn claude_home_path() -> Option<String> {
    api::claude_home_path()
}

#[tauri::command]
fn restore_state() -> restore::Snapshot {
    api::restore_state()
}

#[tauri::command]
async fn arm_restore(fleet: State<'_, Fleet>) -> Result<restore::Snapshot, String> {
    api::arm_restore(&fleet)
}

#[tauri::command]
fn disarm_restore() {
    api::disarm_restore()
}

#[tauri::command]
fn take_restore() -> restore::Snapshot {
    api::take_restore()
}

/// The last list that went out, so an identical one does not go out again.
static PUBLISHED: Mutex<Option<String>> = Mutex::new(None);

/// Rescans and pushes the list to the UI.
///
/// A list that matches the last one published is dropped: a session that is
/// simply sitting there produces a stream of transcript writes and no visible
/// change, and every one of them used to re-sort and re-render the table.
/// Compared whole, as serialised — choosing which fields to watch would mean
/// choosing which staleness is acceptable, and none is.
///
/// `forced` publishes whatever the comparison says. Two callers need that: the
/// heartbeat, because the auto-continue loop uses the arrival of a list as its
/// clock and an armed session that has gone quiet changes nothing for it to
/// notice, and a dropped event has nothing else to correct it; and an action
/// the user just took, which must show at once.
fn broadcast(app: &AppHandle, forced: bool) {
    let sessions = api::list_sessions(&app.state::<Fleet>());
    // Before the comparison below, not after: an unchanged list is still a
    // scan, and the transition detector is counting scans. Nothing reads the
    // events yet.
    let events = api::observe(&app.state::<Fleet>(), &sessions);
    toast(app, &sessions, &events);
    // Likewise before the comparison: a queue tick is about what the sessions
    // are doing, not about whether the table looks different, and the job it
    // decides to start is the one thing here that must not wait for a change.
    if let Some(update) = api::run_queue(&app.state::<Fleet>(), &sessions) {
        let _ = app.emit("queue", update);
    }
    let snapshot = serde_json::to_string(&sessions).ok();
    if let Ok(mut published) = PUBLISHED.lock() {
        if !forced && snapshot.is_some() && *published == snapshot {
            return;
        }
        *published = snapshot;
    }
    let _ = app.emit("sessions", sessions);
}

/// Sends whatever this scan's events are worth interrupting the user for.
///
/// The decision is `notify::should_send`'s and is tested there; what is left
/// here is the part that cannot be: asking the window whether it is in front,
/// and handing the text to Windows. Both failures are swallowed — a toast that
/// does not appear costs a glance at the table, and nothing about the panel
/// should stop because the notification service did.
fn toast(app: &AppHandle, sessions: &[Session], events: &[Event]) {
    if events.is_empty() {
        return;
    }
    let toasts = api::toasts(&app.state::<Fleet>(), sessions, events, in_front(app));
    for t in toasts {
        let mut builder = app.notification().builder().title(&t.title).body(&t.body);
        if t.sound {
            builder = builder.sound("Default");
        }
        let _ = builder.show();
    }
}

/// Whether the window is the one the user is looking at.
///
/// Stricter than [`on_screen`], which only asks whether the pixels are
/// reachable: a panel sitting behind a full-screen editor is visible and not
/// minimised, and is exactly the case notifications exist for. An unknown
/// answer counts as *not* in front, so the doubt costs a toast the user did
/// not need rather than one they did.
fn in_front(app: &AppHandle) -> bool {
    match app.get_webview_window("main") {
        Some(window) => {
            window.is_visible().unwrap_or(false)
                && !window.is_minimized().unwrap_or(false)
                && window.is_focused().unwrap_or(false)
        }
        None => false,
    }
}

/// A rescan the user is waiting for: starting, stopping or removing a session
/// is a change they made, and it goes out without waiting for the floor or the
/// comparison.
fn nudge(app: &AppHandle) {
    broadcast(app, true);
}

/// Watches the registry directory and rescans on change.
fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let Some(dir) = registry::sessions_dir() else {
            return;
        };
        // The directory is created when the first session starts, so it may
        // not exist yet.
        if !dir.exists() {
            let _ = std::fs::create_dir_all(&dir);
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(mut debouncer) = new_debouncer(DEBOUNCE, tx) else {
            return;
        };
        if debouncer
            .watcher()
            .watch(&dir, RecursiveMode::NonRecursive)
            .is_err()
        {
            return;
        }

        // Transcripts live elsewhere and change on every tool call, which is
        // what the activity column reflects. A failure here costs liveness of
        // that column, not the list, so it is not fatal.
        if let Some(home) = registry::claude_home() {
            let projects = home.join("projects");
            if projects.exists() {
                let _ = debouncer
                    .watcher()
                    .watch(&projects, RecursiveMode::Recursive);
            }
        }

        // `debouncer` must stay alive for the watch to hold.
        //
        // Two clocks: `scanned` holds file events to one rescan a second, and
        // `beat` is the heartbeat, which is measured from the last
        // unconditional publish rather than from the last rescan — a session
        // churning away must not be able to starve it.
        let mut dirty = false;
        let mut scanned = Instant::now() - MIN_SCAN;
        let mut beat = Instant::now();
        loop {
            let wait = if dirty {
                MIN_SCAN.saturating_sub(scanned.elapsed())
            } else {
                HEARTBEAT.saturating_sub(beat.elapsed())
            };
            match rx.recv_timeout(wait) {
                Ok(_) => dirty = true,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let due = beat.elapsed() >= HEARTBEAT;
            if due || (dirty && scanned.elapsed() >= MIN_SCAN) {
                broadcast(&app, due);
                dirty = false;
                scanned = Instant::now();
                if due {
                    beat = Instant::now();
                }
            }
        }
        drop(debouncer);
    });
}

/// Samples host and per-session resource use on its own timer, independent of
/// the registry watcher: CPU is a rate, so it needs an even cadence.
fn spawn_sampler(app: AppHandle) {
    std::thread::spawn(move || {
        let mut sampler = Sampler::new();
        loop {
            let payload = api::store_sample(&app.state::<Fleet>(), &mut sampler);
            let _ = app.emit("metrics", payload);
            std::thread::sleep(if on_screen(&app) {
                SAMPLE_VISIBLE
            } else {
                SAMPLE_HIDDEN
            });
        }
    });
}

/// Whether anyone can see the numbers. An unknown state counts as visible: the
/// cost of sampling too often is lower than that of a stale window.
fn on_screen(app: &AppHandle) -> bool {
    match app.get_webview_window("main") {
        Some(window) => {
            window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
        }
        None => true,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // The native directory picker the start dialog and the saved-directory
        // list both reach for; typing a path by hand stays available.
        .plugin(tauri_plugin_dialog::init())
        // Copy and paste in the terminal panel: the webview's own clipboard
        // API is not available from the custom protocol a release build is
        // served from, so the host does the reading and writing.
        .plugin(tauri_plugin_clipboard_manager::init())
        // Windows toasts for the few events worth looking up for. Off in the
        // preferences by default, so registering the plugin costs nothing
        // until the user asks — see `notify.rs`.
        .plugin(tauri_plugin_notification::init())
        .manage(Arc::new(PtyHost::default()))
        .manage(Fleet::new())
        .invoke_handler(tauri::generate_handler![
            list_sessions,
            claude_home_path,
            host_metrics,
            bring_to_front,
            load_prefs,
            save_prefs,
            feed_events,
            feed_clear,
            queue_load,
            queue_save,
            queue_cancel,
            queue_attach,
            session_diff,
            file_diff,
            start_session,
            session_logs,
            session_transcript,
            stop_session,
            remove_session,
            respawn_session,
            background_agents,
            session_history,
            terminal_open,
            terminal_open_shell,
            terminal_write,
            terminal_resize,
            terminal_close,
            terminal_keys,
            clipboard_image,
            clipboard_has_image,
            sleep_session,
            wake_session,
            discard_sleeping,
            restore_state,
            arm_restore,
            disarm_restore,
            take_restore
        ])
        .setup(|app| {
            spawn_watcher(app.handle().clone());
            spawn_sampler(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running FleetView")
        // Everything FleetView started is stopped here. `ExitRequested` is the
        // last event that still has the managed state attached, and it fires
        // once however the window was closed.
        .run(|app, event| {
            if let RunEvent::ExitRequested { .. } = event {
                let fleet = app.state::<Fleet>();
                let host = app.state::<Arc<PtyHost>>();
                api::shutdown(&fleet, &host);
            }
        });
}
