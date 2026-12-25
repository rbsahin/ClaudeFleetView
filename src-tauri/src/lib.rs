mod agent;
mod api;
mod diff;
mod feed;
mod foreground;
mod git;
mod history;
mod log;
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
mod slash;
mod sleep;
mod transcript;
mod watch;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify_debouncer_mini::new_debouncer;
use notify_debouncer_mini::notify::RecursiveMode;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use agent::{SpawnRequest, SpawnResult};
use api::Fleet;
use metrics::{MetricsPayload, Sampler};
use model::Session;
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

/// A rescan that takes longer than this is written to the log. The whole of a
/// scan is directory reads and transcript tails; on this machine it is a
/// handful of milliseconds, and a quarter of a second means the disk, the
/// antivirus or the session count has made the table slow to follow. This is
/// the number a report of "it stops updating" is read against.
const SLOW_SCAN: Duration = Duration::from_millis(250);

/// And a command that waits on a `claude` process. Those take about a second
/// by design, so only the ones well past that are worth a line.
const SLOW_CALL: Duration = Duration::from_secs(5);

/// How often the sampler writes a line saying what the fleet looks like. Often
/// enough to bracket an incident, rare enough that an idle day of logging is a
/// few hundred lines.
const PULSE: Duration = Duration::from_secs(300);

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

/// The same, with the call written down.
///
/// These are the commands behind nearly every report of a panel that stopped
/// answering: each one waits on a `claude` process, and what the user sees is
/// a button that does nothing for as long as that takes. The start is logged
/// before the wait, so a log that ends mid-command still says which command it
/// ended in.
async fn offload_logged<T, F>(what: &'static str, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    crate::log_debug!("cmd", "{what} started");
    let began = Instant::now();
    let done = offload(work).await;
    let ms = began.elapsed().as_millis();
    match &done {
        Ok(_) if began.elapsed() >= SLOW_CALL => crate::log_warn!("cmd", "{what} took {ms}ms"),
        Ok(_) => crate::log_debug!("cmd", "{what} done in {ms}ms"),
        Err(e) => crate::log_error!("cmd", "{what} failed after {ms}ms: {e}"),
    }
    done
}

#[tauri::command]
async fn start_session(app: AppHandle, req: SpawnRequest) -> Result<SpawnResult, String> {
    crate::log_info!(
        "session",
        // The prompt itself is never written down — only whether there was
        // one. See the note on content in `log.rs`.
        "start requested cwd={} model={} effort={} prompt={} resume={}",
        req.cwd,
        req.model.as_deref().unwrap_or("(default)"),
        req.effort.as_deref().unwrap_or("(default)"),
        req.prompt.as_deref().map_or(0, str::len),
        req.resume.is_some()
    );
    let started = offload_logged("start_session", move || api::start_session(req)).await;
    if let Ok(result) = &started {
        nudge_for_job(&app, result.id.clone());
    }
    started
}

#[tauri::command]
async fn session_logs(id: String) -> Result<String, String> {
    offload_logged("session_logs", move || api::session_logs(&id)).await
}

#[tauri::command]
async fn stop_session(app: AppHandle, id: String) -> Result<String, String> {
    let done = offload_logged("stop_session", move || api::stop_session(&id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn remove_session(app: AppHandle, id: String) -> Result<String, String> {
    let done = offload_logged("remove_session", move || api::remove_session(&id)).await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn respawn_session(app: AppHandle, id: String) -> Result<String, String> {
    let done = offload_logged("respawn_session", move || api::respawn_session(&id)).await;
    if done.is_ok() {
        // A respawn may mint a new id and what the CLI prints around it is
        // prose, so there is no id to watch for: the table is nudged and the
        // watcher picks the row up as it always did.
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
    let done = offload_logged("sleep_session", move || {
        api::sleep_session(&handle.state::<Fleet>(), &id)
    })
    .await;
    if done.is_ok() {
        nudge(&app);
    }
    done
}

#[tauri::command]
async fn wake_session(app: AppHandle, id: String) -> Result<SpawnResult, String> {
    let done = offload_logged("wake_session", move || api::wake_session(&id)).await;
    if let Ok(result) = &done {
        nudge_for_job(&app, result.id.clone());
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
    offload_logged("background_agents", move || {
        api::background_agents(include_done)
    })
    .await
}

#[tauri::command]
fn session_transcript(fleet: State<'_, Fleet>, id: String, cwd: String) -> Result<String, String> {
    api::session_transcript(&fleet, &id, &cwd)
}

#[tauri::command]
fn session_blocks(
    fleet: State<'_, Fleet>,
    id: String,
    cwd: String,
    since: Option<u64>,
) -> Result<transcript::Conversation, String> {
    api::session_blocks(&fleet, &id, &cwd, since.unwrap_or(0))
}

/// What `/` offers in a directory, for the conversation view's own menu.
#[tauri::command]
fn slash_commands(cwd: Option<String>) -> Vec<slash::SlashCommand> {
    slash::commands(cwd.as_deref())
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
    let opened = api::terminal_open(&app, &host, &key, target, cwd.as_deref(), cols, rows);
    log_terminal("terminal_open", &key, cols, rows, &opened);
    opened
}

/// What an attach attempt did, for the log.
///
/// A terminal that never appears is one of the three reports this feature was
/// built for, and from the panel's side the three outcomes look nothing alike:
/// a pty that opened, a key that was already live (the UI mounting twice), and
/// a spawn that failed.
fn log_terminal(what: &str, key: &str, cols: u16, rows: u16, result: &Result<bool, String>) {
    match result {
        Ok(true) => crate::log_info!("pty", "{what} opened key={key} {cols}x{rows}"),
        Ok(false) => crate::log_debug!("pty", "{what} already open key={key}"),
        Err(e) => crate::log_error!("pty", "{what} failed key={key}: {e}"),
    }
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
    let opened = api::terminal_open_shell(&app, &fleet, &host, &key, cwd.as_deref(), cols, rows);
    log_terminal("terminal_open_shell", &key, cols, rows, &opened);
    opened
}

#[tauri::command]
fn terminal_write(host: State<'_, Arc<PtyHost>>, key: String, data: String) -> Result<(), String> {
    let written = api::terminal_write(&host, &key, &data);
    // Only the failure, and only its size: what was typed is the one thing in
    // this whole path that must never reach a file somebody sends on.
    if let Err(e) = &written {
        crate::log_error!("pty", "write failed key={key} bytes={}: {e}", data.len());
    }
    written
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
fn image_preview(path: String) -> Result<Option<String>, String> {
    api::image_preview(&path)
}

/* ------------------------------------------------------------- logging -- */

// The diagnostic log the user can switch on. Everything but `log_write` is
// about the files themselves: where they are, what is in them, and getting one
// into the user's hands. See `log.rs`.

#[tauri::command]
fn log_status() -> log::Status {
    api::log_status()
}

/// Records what the panel saw. Batched by the frontend — see `src/lib/log.ts`
/// — because one IPC call per line would itself be a reason the window stopped
/// answering.
#[tauri::command]
fn log_write(lines: Vec<api::LogLine>) {
    api::log_write(&lines);
}

#[tauri::command]
fn log_clear() -> Result<(), String> {
    api::log_clear()
}

#[tauri::command]
fn log_bundle() -> Result<String, String> {
    let path = api::log_bundle()?;
    // Revealed as well as written: the point of a bundle is to be attached to
    // a message, and a path the user then has to go and find is half an answer.
    let _ = log::reveal(Some(std::path::Path::new(&path)));
    Ok(path)
}

#[tauri::command]
fn log_reveal(name: Option<String>) -> Result<(), String> {
    api::log_reveal(name.as_deref())
}

#[tauri::command]
fn load_prefs() -> Option<String> {
    api::load_prefs()
}

#[tauri::command]
fn save_prefs(fleet: State<'_, Fleet>, json: String) -> Result<(), String> {
    api::save_prefs(&fleet, &json)
}

#[tauri::command]
fn feed_events(
    fleet: State<'_, Fleet>,
    since: Option<i64>,
    session_id: Option<String>,
    limit: Option<u32>,
) -> Vec<watch::Event> {
    api::feed_events(&fleet, since, session_id.as_deref(), limit.unwrap_or(0))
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
    let fleet = app.state::<Fleet>();
    let began = Instant::now();
    let sessions = api::list_sessions(&fleet);
    // The scan is the whole of what the table costs, and on a machine where
    // the panel "stops updating" it is nearly always the thing that has grown:
    // a thousand transcripts, a network drive, a virus scanner reading every
    // file FleetView opens. The count is on the line because the two are read
    // together.
    if began.elapsed() >= SLOW_SCAN {
        crate::log_warn!(
            "scan",
            "took {}ms for {} session(s)",
            began.elapsed().as_millis(),
            sessions.len()
        );
    }

    // Compared on every scan, including the ones the test below drops: the
    // transition detector counts scans, and a list identical to the one last
    // published is not necessarily identical to the one last compared. This is
    // also why the comparison lives here and not in `api` — the state is kept
    // per app, and `list_sessions` stays a question anyone may ask at any
    // cadence without moving the detector on.
    let events = {
        let mut seen = fleet.watch.lock().expect("watch lock poisoned");
        watch::events(&mut seen, &sessions, metrics::now_ms())
    };
    if !events.is_empty() {
        // What changed, without what it changed to: a transition is the useful
        // half of this for a report, and the summary of a tool call is the
        // conversation's own text.
        for event in &events {
            crate::log_debug!("watch", "{} {}", event.session_id, kind_label(&event.kind));
        }
        // Toasts first: the filter has its own idea of what is worth an
        // interruption, and it is the only consumer that must not be skipped
        // when the webview is minimised and the frontend is not listening.
        let live: Vec<String> = sessions.iter().map(|s| s.session_id.clone()).collect();
        notify::dispatch(app, &events, &live, metrics::now_ms());
        // Stored before it is published, for the same reason: a webview that
        // is minimised may not be listening, and the feed is the surface that
        // is read afterwards.
        if let Ok(mut store) = fleet.feed.lock() {
            store.record(&events);
        }
        let _ = app.emit("watch", events);
    }

    // Likewise before the comparison: a queue tick is about what the sessions
    // are doing, not about whether the table looks different, and the job it
    // decides to start is the one thing here that must not wait for a change.
    if let Some(update) = api::run_queue(&fleet, &sessions) {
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

/// How one detected change reads in the log. Kinds that carry text carry the
/// conversation's own words, so only the kind itself is named — a state
/// transition excepted, which is two labels and the thing a report turns on.
fn kind_label(kind: &watch::EventKind) -> String {
    match kind {
        watch::EventKind::Started => "started".into(),
        watch::EventKind::StateChanged { from, to } => format!("{from:?} -> {to:?}"),
        watch::EventKind::Doing { .. } => "doing".into(),
        watch::EventKind::Finished => "finished".into(),
        watch::EventKind::Vanished => "vanished".into(),
        watch::EventKind::Slept => "slept".into(),
        watch::EventKind::Woke => "woke".into(),
        watch::EventKind::ContextCrossed { percent } => format!("context {percent}%"),
        watch::EventKind::GitChanged => "git".into(),
    }
}

/// A rescan the user is waiting for: starting, stopping or removing a session
/// is a change they made, and it goes out without waiting for the floor or the
/// comparison.
fn nudge(app: &AppHandle) {
    broadcast(app, true);
}

/// How often a freshly started session is looked for, and for how long.
///
/// The spawn is the only moment where the registry is known to be behind and
/// the user is known to be waiting: the panel opens the terminal on the row,
/// so every millisecond between the record landing and the rescan noticing is
/// a millisecond of blank window. `claude --bg` returns in about nine tenths
/// of a second and the record follows two thirds of a second later, so the
/// deadline only has to cover a machine several times slower than that.
const SPAWN_POLL: Duration = Duration::from_millis(100);
const SPAWN_WAIT: Duration = Duration::from_secs(8);

/// Publish as soon as a just-started session is in the registry.
///
/// Nudges once straight away — the record is occasionally already there, and a
/// start the user made should move the table whether or not it is — and then
/// watches for the id on its own thread. The watcher would get there in the
/// end: this is about *when*, and its floor is a second.
///
/// The poll asks the cheap question (`has_job`) and only pays for a rescan
/// when the answer changes, so a session that never registers costs eighty
/// directory reads and nothing else.
fn nudge_for_job(app: &AppHandle, job_id: String) {
    nudge(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let until = Instant::now() + SPAWN_WAIT;
        while Instant::now() < until {
            std::thread::sleep(SPAWN_POLL);
            if registry::has_job(&job_id) {
                broadcast(&app, true);
                return;
            }
        }
    });
}

/// Wraps the generated command handler so every call from the webview leaves a
/// line.
///
/// Only the name: the arguments carry prompts, paths and terminal input, and
/// none of that belongs in a file the user sends on. The name alone is enough
/// for the question this answers — which call the panel was in when it stopped
/// coming back.
fn logged_handler<F>(
    handler: F,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static
where
    F: Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
{
    move |invoke| {
        // The one call that must not be logged: logging it would log the
        // logging, every batch for ever.
        let command = invoke.message.command();
        if command != "log_write" {
            crate::log_debug!("ipc", "{command}");
        }
        handler(invoke)
    }
}

/// Sets the log's header and applies the stored settings.
///
/// The header is what makes one hourly file worth sending on its own: a report
/// arrives as a single attachment, and everything a reply has to ask for
/// afterwards — which build, which Windows, where the state lives — is a round
/// trip that need not happen.
fn start_logging(app: &AppHandle) {
    let package = app.package_info();
    let mut lines = vec![
        format!(
            "{} {} on {} {}",
            package.name,
            package.version,
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        format!(
            "state {}",
            paths::state_dir()
                .map(|d| d.display().to_string())
                .unwrap_or_else(|| "(unavailable)".into())
        ),
        format!(
            "claude home {}",
            registry::claude_home()
                .map(|d| d.display().to_string())
                .unwrap_or_else(|| "(not found)".into())
        ),
        "times are UTC; prompts, transcripts and terminal output are never recorded".to_string(),
    ];
    // The one environment variable that moves every path FleetView reads. A
    // machine where it is set and one where it is not behave differently
    // enough that a report has to say which this is.
    if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
        lines.push(format!("CLAUDE_CONFIG_DIR={dir}"));
    }
    log::set_header(&lines);
    log::load_from_disk();
    crate::log_info!("app", "started");
}

/// Watches the registry directory and rescans on change.
fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let Some(dir) = registry::sessions_dir() else {
            crate::log_error!(
                "watcher",
                "no sessions directory: the list cannot be watched"
            );
            return;
        };
        // The directory is created when the first session starts, so it may
        // not exist yet.
        if !dir.exists() {
            let _ = std::fs::create_dir_all(&dir);
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(mut debouncer) = new_debouncer(DEBOUNCE, tx) else {
            crate::log_error!("watcher", "the file watcher could not be created");
            return;
        };
        if let Err(e) = debouncer.watcher().watch(&dir, RecursiveMode::NonRecursive) {
            // The list then only moves on the heartbeat, which is exactly what
            // "it updates late on my other machine" looks like. A watch is
            // refused on some network and virtualised filesystems, so this is
            // the first line to look for in such a report.
            crate::log_error!("watcher", "cannot watch {}: {e}", dir.display());
            return;
        }

        // Transcripts live elsewhere and change on every tool call, which is
        // what the activity column reflects. A failure here costs liveness of
        // that column, not the list, so it is not fatal.
        if let Some(home) = registry::claude_home() {
            let projects = home.join("projects");
            if projects.exists() {
                if let Err(e) = debouncer
                    .watcher()
                    .watch(&projects, RecursiveMode::Recursive)
                {
                    crate::log_warn!(
                        "watcher",
                        "cannot watch transcripts in {}: {e}",
                        projects.display()
                    );
                }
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
                // A heartbeat that is late is the one symptom the panel cannot
                // see from the inside: the table simply stops moving. Measured
                // against twice the interval, so a scan that merely ran long
                // does not report itself twice.
                if due && beat.elapsed() >= HEARTBEAT * 2 {
                    crate::log_warn!(
                        "watcher",
                        "heartbeat was {}ms late",
                        (beat.elapsed() - HEARTBEAT).as_millis()
                    );
                }
                broadcast(&app, due);
                dirty = false;
                scanned = Instant::now();
                if due {
                    beat = Instant::now();
                }
            }
        }
        crate::log_error!("watcher", "the watch ended: the list will not update again");
        drop(debouncer);
    });
}

/// Samples host and per-session resource use on its own timer, independent of
/// the registry watcher: CPU is a rate, so it needs an even cadence.
fn spawn_sampler(app: AppHandle) {
    std::thread::spawn(move || {
        let mut sampler = Sampler::new();
        let mut pulsed = Instant::now() - PULSE;
        loop {
            let payload = api::store_sample(&app.state::<Fleet>(), &mut sampler);
            // The periodic line: where the machine was, every five minutes,
            // whether or not anything went wrong. A report says "it froze at
            // about three" and this is what brackets it — a host at 100% CPU
            // for an hour is a different fault from one sitting idle.
            if pulsed.elapsed() >= PULSE && log::enabled(log::Level::Info) {
                pulsed = Instant::now();
                let host = &payload.host;
                crate::log_info!(
                    "pulse",
                    "cpu={:.0}% mem={:.0}% sessions={} terminals={} window={}",
                    host.cpu,
                    host.mem_pct,
                    payload.sessions.len(),
                    app.state::<Arc<PtyHost>>().keys().len(),
                    if on_screen(&app) { "shown" } else { "hidden" }
                );
            }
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
        // Local Windows toasts for sessions that need attention while the
        // window is in the background. Nothing leaves this machine.
        .plugin(tauri_plugin_notification::init())
        .manage(Arc::new(PtyHost::default()))
        .manage(Fleet::new())
        // Wrapped rather than handed over bare: every call the webview
        // makes is written down at debug, which is the other half of a
        // freeze report — the host's log says what was asked for, and the
        // panel's own lines say what came back. Nothing but the command
        // name is taken: the arguments carry prompts and paths.
        .invoke_handler(logged_handler(tauri::generate_handler![
            list_sessions,
            claude_home_path,
            host_metrics,
            bring_to_front,
            load_prefs,
            save_prefs,
            log_status,
            log_write,
            log_clear,
            log_bundle,
            log_reveal,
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
            session_blocks,
            stop_session,
            remove_session,
            respawn_session,
            background_agents,
            session_history,
            slash_commands,
            terminal_open,
            terminal_open_shell,
            terminal_write,
            terminal_resize,
            terminal_close,
            terminal_keys,
            clipboard_image,
            clipboard_has_image,
            image_preview,
            sleep_session,
            wake_session,
            discard_sleeping,
            restore_state,
            arm_restore,
            disarm_restore,
            take_restore
        ]))
        .setup(|app| {
            start_logging(app.handle());
            notify::listen(app.handle());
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
                crate::log_info!("app", "closing");
                let fleet = app.state::<Fleet>();
                let host = app.state::<Arc<PtyHost>>();
                api::shutdown(&fleet, &host);
            }
        });
}
