mod agent;
mod api;
mod foreground;
mod history;
mod metrics;
mod model;
mod paths;
mod prefs;
mod pty;
mod quota;
mod registry;
mod transcript;

use std::sync::Arc;
use std::time::Duration;

use notify_debouncer_mini::new_debouncer;
use notify_debouncer_mini::notify::RecursiveMode;
use tauri::{AppHandle, Emitter, Manager, State};

use agent::{SpawnRequest, SpawnResult};
use api::Fleet;
use metrics::{MetricsPayload, Sampler};
use model::Session;
use pty::PtyHost;

/// Collapses the burst of writes a single status change produces.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// Safety net: a rescan on a timer, in case a filesystem event is missed or a
/// process dies without rewriting its record.
const HEARTBEAT: Duration = Duration::from_secs(5);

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
async fn start_session(req: SpawnRequest) -> Result<SpawnResult, String> {
    offload(move || api::start_session(req)).await
}

#[tauri::command]
async fn session_logs(id: String) -> Result<String, String> {
    offload(move || api::session_logs(&id)).await
}

#[tauri::command]
async fn stop_session(id: String) -> Result<String, String> {
    offload(move || api::stop_session(&id)).await
}

#[tauri::command]
async fn remove_session(id: String) -> Result<String, String> {
    offload(move || api::remove_session(&id)).await
}

#[tauri::command]
async fn respawn_session(id: String) -> Result<String, String> {
    offload(move || api::respawn_session(&id)).await
}

#[tauri::command]
async fn background_agents(include_done: bool) -> Result<String, String> {
    offload(move || api::background_agents(include_done)).await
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

#[tauri::command]
fn load_prefs() -> Option<String> {
    api::load_prefs()
}

#[tauri::command]
fn save_prefs(json: String) -> Result<(), String> {
    api::save_prefs(&json)
}

#[tauri::command]
fn claude_home_path() -> Option<String> {
    api::claude_home_path()
}

fn broadcast(app: &AppHandle) {
    let sessions = api::list_sessions(&app.state::<Fleet>());
    let _ = app.emit("sessions", sessions);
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
        loop {
            match rx.recv_timeout(HEARTBEAT) {
                Ok(_) => broadcast(&app),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => broadcast(&app),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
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
        .manage(Arc::new(PtyHost::default()))
        .manage(Fleet::new())
        .invoke_handler(tauri::generate_handler![
            list_sessions,
            claude_home_path,
            host_metrics,
            bring_to_front,
            load_prefs,
            save_prefs,
            start_session,
            session_logs,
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
            terminal_keys
        ])
        .setup(|app| {
            spawn_watcher(app.handle().clone());
            spawn_sampler(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running FleetView");
}
