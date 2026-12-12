//! Every operation the panel can ask for, as a plain function.
//!
//! `lib.rs` wraps each one in a `#[tauri::command]` for the webview. The same
//! functions are reachable by name through [`dispatch`], which is what a
//! network transport would serve: there is one implementation of each
//! operation, so a local and a remote panel cannot drift apart. No such
//! transport ships yet — see the note above `dispatch` itself.

use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::Value;
use tauri::AppHandle;

use crate::agent::{self, SpawnRequest, SpawnResult};
use crate::diff::{DiffCache, DiffSummary, FileDiff};
use crate::feed::Feed;
use crate::foreground;
use crate::git::GitCache;
use crate::history::{self, HistoryEntry};
use crate::metrics::{Metrics, MetricsPayload, Sampler};
use crate::model::Session;
use crate::notify::{Sink, Toast};
use crate::paste;
use crate::prefs;
use crate::pty::PtyHost;
use crate::queue::{Job, Queue, Runner, Update};
use crate::quota::Accounts;
use crate::registry;
use crate::restore::{self, Saved, Snapshot};
use crate::sleep;
use crate::transcript::TranscriptCache;
use crate::watch::{Event, Watch};

/// Shared, long-lived state. Held by Tauri as managed state; the remote server
/// borrows the same instance.
pub struct Fleet {
    /// The process table, refreshed on its own TTL rather than on every scan.
    pub procs: Mutex<registry::Procs>,
    pub transcripts: Mutex<TranscriptCache>,
    /// Latest resource sample. Written by the sampler thread, read by the
    /// session scan, which needs CPU to tell a stalled tool call from a slow
    /// one.
    pub metrics: Mutex<Metrics>,
    /// Per-repository git counts, so sessions sharing a repository share one
    /// `git status` and a quiet one is not re-read every scan.
    pub git: Mutex<GitCache>,
    /// What the last two scans said, so the next one can be read as a set of
    /// changes rather than a snapshot. See [`observe`].
    pub watch: Mutex<Watch>,
    /// Which of those changes have already been announced, and the user's
    /// settings for which are worth announcing at all. See [`toasts`].
    pub notify: Mutex<Sink>,
    /// The same changes, kept rather than acted on, so the panel can be asked
    /// what happened while nobody was looking. See [`feed_events`].
    pub feed: Mutex<Feed>,
    /// Per-repository file lists behind the Git column, so a drawer left open
    /// polls a cache rather than spawning a `git diff` a second. See
    /// [`session_diff`].
    pub diff: Mutex<DiffCache>,
    /// The worklist, and the host's half of running it: every scan asks it
    /// what to do next. Held here rather than in the panel because deciding
    /// that a job has finished is the risky part, and the host is what has the
    /// scan. See [`run_queue`].
    pub queue: Mutex<Runner>,
    /// Which accounts' allowance to read, as the stored preferences name them.
    /// Held rather than read per sample for the same reason as [`Fleet::notify`]:
    /// the file is the panel's, and it changes about as often as a password.
    pub accounts: Mutex<Accounts>,
}

impl Fleet {
    pub fn new() -> Self {
        Self {
            procs: Mutex::new(registry::Procs::new()),
            transcripts: Mutex::new(TranscriptCache::default()),
            metrics: Mutex::new(Metrics::default()),
            git: Mutex::new(GitCache::default()),
            watch: Mutex::new(Watch::default()),
            // Loaded from the stored preferences rather than left at the
            // defaults: a user who switched notifications on last week should
            // not have to open Settings again for the first scan to count.
            notify: Mutex::new(Sink::from_stored()),
            // Likewise from disk: the drawer's whole point is answering what
            // happened before the panel was opened, including before it was
            // last closed.
            feed: Mutex::new(Feed::from_stored()),
            diff: Mutex::new(DiffCache::default()),
            // And from disk again: a queue outlives the panel, so jobs laid
            // out last night are still waiting their turn this morning.
            queue: Mutex::new(Runner::from_stored()),
            accounts: Mutex::new(Accounts::from_stored()),
        }
    }
}

impl Default for Fleet {
    fn default() -> Self {
        Self::new()
    }
}

/// Writes a fresh sample into the shared slot and hands back the payload to
/// publish. Kept here so the sampler thread does not reach into the fields.
pub fn store_sample(fleet: &Fleet, sampler: &mut Sampler) -> MetricsPayload {
    let roots = registry::session_pids();
    let sample = sampler.sample(&roots);
    // Cloned and released before the metrics lock is taken: both this and
    // `host_metrics` need the two, and taking them in opposite orders is how
    // a deadlock is written.
    let accounts = fleet.accounts.lock().expect("accounts lock poisoned").clone();
    let payload = MetricsPayload::of(&sample, &accounts);
    *fleet.metrics.lock().expect("metrics lock poisoned") = sample;
    payload
}

pub fn list_sessions(fleet: &Fleet) -> Vec<Session> {
    let mut procs = fleet.procs.lock().expect("process table lock poisoned");
    let mut transcripts = fleet.transcripts.lock().expect("transcript lock poisoned");
    let metrics = fleet.metrics.lock().expect("metrics lock poisoned");
    let mut git = fleet.git.lock().expect("git lock poisoned");
    let mut sessions = registry::scan(&mut procs, &mut transcripts, &metrics, &mut git);
    // Sleeping sessions have no record on disk to scan: they are stopped.
    // They are appended rather than merged in, which also puts them below the
    // running rows in the default order.
    sessions.extend(sleep::rows(&sessions, &mut transcripts, &mut git));
    // The totals the scan just advanced are worth keeping across a restart,
    // but not worth a write per scan.
    transcripts.flush(false);
    // The scan already dropped status entries for repositories nobody is in;
    // the file lists for the same repositories go the same way. Done here
    // rather than inside the scan because the diff cache is not something the
    // scan touches — it must not start taking the lock on every heartbeat.
    let live: Vec<std::path::PathBuf> = sessions
        .iter()
        .filter_map(|s| registry::repo_root(&s.cwd))
        .collect();
    fleet
        .diff
        .lock()
        .expect("diff lock poisoned")
        .retain(&live);
    sessions
}

/// Folds a freshly scanned list into the transition detector and hands back
/// what changed.
///
/// Called from the broadcast path on every scan, published or not: the
/// detector counts scans, and a list identical to the last one is exactly the
/// evidence a wobbling state needs before it is believed.
///
/// The events are also recorded here, before any consumer sees them: the feed
/// keeps everything, whether or not a toast was sent for it or the drawer is
/// even open. Two locks are taken one after the other rather than together —
/// nothing else holds both.
pub fn observe(fleet: &Fleet, sessions: &[Session]) -> Vec<Event> {
    let now = crate::metrics::now_ms();
    let events = {
        let mut watch = fleet.watch.lock().expect("watch lock poisoned");
        watch.observe(sessions, now)
    };
    if !events.is_empty() {
        let present: Vec<String> = sessions.iter().map(|s| s.session_id.clone()).collect();
        let mut feed = fleet.feed.lock().expect("feed lock poisoned");
        feed.push(&events, now);
        feed.retain(&present);
    }
    events
}

/// What the drawer asks for: the events it does not have yet, newest first.
///
/// `since` is the stamp of the newest event the caller already holds, so a
/// drawer left open polls for the difference rather than the whole ring. A
/// request for one session is the same query with the filter applied here,
/// where the ring is, rather than over a payload of everything.
pub fn feed_events(
    fleet: &Fleet,
    since: Option<i64>,
    session_id: Option<String>,
    limit: u32,
) -> Vec<Event> {
    let feed = fleet.feed.lock().expect("feed lock poisoned");
    feed.query(since, session_id.as_deref(), limit)
}

/// Forgets the feed, on disk as well as in memory. A write: it destroys
/// something, even if what it destroys is only a record.
pub fn feed_clear(fleet: &Fleet) {
    fleet.feed.lock().expect("feed lock poisoned").clear();
}

/* ------------------------------------------------------------------ queue -- */

/// One scan's worth of queue work: what the panel should now do, and the
/// worklist it has already been recorded in.
///
/// Called from the broadcast path, next to [`observe`] and [`toasts`], because
/// that is where the scan is. `None` when there is nothing to do, which is
/// almost every scan — an empty event is not worth waking the panel for.
pub fn run_queue(fleet: &Fleet, sessions: &[Session]) -> Option<Update> {
    let mut runner = fleet.queue.lock().expect("queue lock poisoned");
    let actions = runner.tick(sessions, crate::metrics::now_ms());
    if actions.is_empty() {
        return None;
    }
    Some(Update {
        actions,
        jobs: runner.queue().jobs.clone(),
    })
}

/// The worklist as it stands, for a panel that has just opened.
pub fn queue_load(fleet: &Fleet) -> Queue {
    fleet
        .queue
        .lock()
        .expect("queue lock poisoned")
        .queue()
        .clone()
}

/// Stores the list the user has edited. What comes back is the merged list —
/// see [`crate::queue::merge`] for which half of a row each side owns — so the panel
/// renders what was stored rather than what it sent.
pub fn queue_save(fleet: &Fleet, jobs: Vec<Job>) -> Result<Queue, String> {
    let mut runner = fleet.queue.lock().expect("queue lock poisoned");
    runner.store(jobs)?;
    Ok(runner.queue().clone())
}

/// Stops one job. `false` when it had already ended, which is not an error:
/// two clicks on the same row, or a job that finished while the menu was open.
pub fn queue_cancel(fleet: &Fleet, id: &str) -> bool {
    fleet
        .queue
        .lock()
        .expect("queue lock poisoned")
        .cancel(id, crate::metrics::now_ms())
}

/// Tells the host which session a job it handed out is now running in. The
/// panel calls this as soon as it has opened one; until it does, the job is
/// running with nothing to watch and [`crate::queue::START_MS`] is counting.
pub fn queue_attach(fleet: &Fleet, id: &str, session_id: &str) -> bool {
    fleet
        .queue
        .lock()
        .expect("queue lock poisoned")
        .attach(id, session_id)
}

/// What the repository behind a row has changed, as a file list.
///
/// Addressed by working directory rather than by session id, like
/// [`session_transcript`]: the caller already has the row, and resolving an id
/// here would mean a whole scan to look up one string. `staged` picks the side
/// — the index against HEAD, or the working tree against the index.
pub fn session_diff(fleet: &Fleet, cwd: &str, staged: bool) -> Result<DiffSummary, String> {
    let root = registry::repo_root(cwd).ok_or_else(|| format!("{cwd} is not in a repository"))?;
    let mut cache = fleet.diff.lock().expect("diff lock poisoned");
    cache
        .summary(&root, staged)
        .ok_or_else(|| format!("could not read the diff in {}", root.display()))
}

/// One file's unified diff, with `context` lines of surroundings.
///
/// Not cached, and so needing no shared state at all: the file list is what
/// the open drawer re-reads on its own, and one file's text is read once, when
/// somebody clicks its name.
pub fn file_diff(cwd: &str, path: &str, staged: bool, context: u32) -> Result<FileDiff, String> {
    let root = registry::repo_root(cwd).ok_or_else(|| format!("{cwd} is not in a repository"))?;
    crate::diff::file(&root, path, staged, context)
}

pub fn host_metrics(fleet: &Fleet) -> MetricsPayload {
    let accounts = fleet.accounts.lock().expect("accounts lock poisoned").clone();
    let metrics = fleet.metrics.lock().expect("metrics lock poisoned");
    MetricsPayload::of(&metrics, &accounts)
}

/// Raises the window hosting a session, so a row in the table leads to the
/// terminal it belongs to.
pub fn bring_to_front(fleet: &Fleet, pid: u32) -> Result<(), String> {
    let mut procs = fleet.procs.lock().expect("process table lock poisoned");
    // The parent pointers must be current: the host process may have changed
    // since the last scan, and the TTL the scan reads under is not good enough
    // for something that acts on a pid.
    procs.force();
    let chain = registry::process_chain(pid, procs.sys());
    drop(procs);
    foreground::bring_to_front(&chain)
}

/// Starts a session with `claude --bg`, in `cwd`, and records it as ours. The
/// registry record appears on its own; the caller publishes the list once this
/// returns, so the row does not wait on the watcher.
pub fn start_session(req: SpawnRequest) -> Result<SpawnResult, String> {
    agent::spawn_background(&req)
}

pub fn session_logs(id: &str) -> Result<String, String> {
    agent::logs(id)
}

/// The conversation, read off the transcript.
///
/// Works for any session the panel can see, running or not: `claude logs`
/// needs the short job id, which a stopped session has given up, and this
/// needs only the file the session has been writing all along.
pub fn session_transcript(fleet: &Fleet, session_id: &str, cwd: &str) -> Result<String, String> {
    let mut transcripts = fleet.transcripts.lock().expect("transcript lock poisoned");
    transcripts
        .conversation(session_id, cwd)
        .ok_or_else(|| format!("no transcript found for {session_id}"))
}

/// Destructive: the UI confirms before calling either of these.
pub fn stop_session(id: &str) -> Result<String, String> {
    agent::stop(id)
}

pub fn remove_session(id: &str) -> Result<String, String> {
    agent::remove(id)
}

pub fn respawn_session(id: &str) -> Result<String, String> {
    agent::respawn(id)
}

/* ------------------------------------------------------------------ sleep -- */

/// Stops a session but keeps its row: the memory and the daemon client go,
/// the conversation stays one click from running.
///
/// Remembered before it is stopped. The other order loses the session on a
/// crash in between — the process would be gone with nothing on disk saying
/// it should come back — and a remembered session that failed to stop is
/// cleaned up on the next list, which draws the live record instead.
pub fn sleep_session(fleet: &Fleet, session_id: &str) -> Result<String, String> {
    let sessions = list_sessions(fleet);
    let session = sessions
        .iter()
        .find(|s| s.session_id == session_id)
        .ok_or_else(|| format!("no session {session_id} is running"))?;
    let job = session
        .job_id
        .clone()
        .ok_or_else(|| "only a background session can be put to sleep".to_string())?;
    let entry = Saved {
        session_id: session.session_id.clone(),
        job_id: Some(job.clone()),
        cwd: session.cwd.clone(),
        name: Some(session.name.clone()).filter(|n| !n.trim().is_empty()),
        model: session.model.clone(),
        effort: session.effort.clone(),
        remote: session.remote,
        slept_at: Some(restore::now()),
    };
    sleep::remember(entry)?;
    match agent::stop(&job) {
        Ok(output) => Ok(output),
        Err(e) => {
            sleep::forget(session_id);
            Err(e)
        }
    }
}

/// Starts a sleeping session again, continuing the same conversation. Only
/// dropped from the store once the spawn has been accepted: a failed wake
/// leaves the row where it was rather than losing it.
pub fn wake_session(session_id: &str) -> Result<SpawnResult, String> {
    let entry =
        sleep::get(session_id).ok_or_else(|| format!("no sleeping session {session_id}"))?;
    let result = agent::spawn_background(&SpawnRequest {
        cwd: entry.cwd.clone(),
        // No prompt: waking is picking the conversation back up, not sending
        // it something new.
        prompt: None,
        model: entry.model.clone(),
        effort: entry.effort.clone(),
        name: entry.name.clone(),
        remote_control: entry.remote,
        remote_name: None,
        resume: Some(entry.session_id.clone()),
    })?;
    sleep::forget(session_id);
    Ok(result)
}

/// Drops a sleeping session from the list without waking it. The conversation
/// is untouched — it stays in History like any other finished session.
pub fn discard_sleeping(session_id: &str) {
    sleep::forget(session_id);
}

pub fn background_agents(include_done: bool) -> Result<String, String> {
    agent::agents(include_done)
}

/// Conversations that have already run, newest first. Read-only: resuming one
/// goes through `start_session` like any other spawn.
pub fn session_history(limit: usize) -> Vec<HistoryEntry> {
    history::list(limit)
}

/// Opens a pty running `claude attach <id>` and streams it to the UI. Returns
/// false when the terminal was already open, so a remount does not restart it.
pub fn terminal_open(
    app: &AppHandle,
    host: &Arc<PtyHost>,
    key: &str,
    // `target` is the short job id the CLI takes, which is not the session id
    // the panel keys terminals by.
    target: String,
    cwd: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<bool, String> {
    host.open(
        app,
        key,
        agent::claude_path(),
        &["attach".to_string(), target],
        cwd,
        cols,
        rows,
    )
}

/// Shells open in a session's own directory, so that is the whole of what is
/// allowed: a path that matches no live session is refused rather than
/// started. The check is on the directory the caller sent, not on a button.
fn session_dir(fleet: &Fleet, cwd: &str) -> Result<String, String> {
    let wanted = normalize_dir(cwd);
    list_sessions(fleet)
        .iter()
        .map(|s| s.cwd.clone())
        .find(|dir| normalize_dir(dir) == wanted)
        .ok_or_else(|| format!("no live session runs in {cwd}"))
}

/// Compared the way the host compares paths: separators unified, trailing ones
/// dropped, and case ignored where the filesystem ignores it.
fn normalize_dir(dir: &str) -> String {
    let unified = dir.replace('\\', "/");
    let trimmed = unified.trim_end_matches('/');
    let base = if trimmed.is_empty() {
        unified.as_str()
    } else {
        trimmed
    };
    if cfg!(windows) {
        base.to_lowercase()
    } else {
        base.to_string()
    }
}

/// A plain shell in the session's directory — the escape hatch for a session
/// the CLI will not attach to.
pub fn terminal_open_shell(
    app: &AppHandle,
    fleet: &Fleet,
    host: &Arc<PtyHost>,
    key: &str,
    cwd: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<bool, String> {
    // Without a directory the shell lands wherever FleetView itself runs,
    // which is no more than the caller already has.
    let dir = match cwd {
        Some(cwd) if !cwd.trim().is_empty() => Some(session_dir(fleet, cwd)?),
        _ => None,
    };
    host.open(app, key, &shell(), &[], dir.as_deref(), cols, rows)
}

/// The user's own interactive shell, as the host names it. Only the fallback
/// differs between platforms: the environment variable is what a user who has
/// chosen a different shell expects to be honoured.
#[cfg(windows)]
fn shell() -> String {
    std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
}

#[cfg(not(windows))]
fn shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
}

pub fn terminal_write(host: &Arc<PtyHost>, key: &str, data: &str) -> Result<(), String> {
    host.write(key, data)
}

pub fn terminal_resize(host: &Arc<PtyHost>, key: &str, cols: u16, rows: u16) -> Result<(), String> {
    host.resize(key, cols, rows)
}

pub fn terminal_close(host: &Arc<PtyHost>, key: &str) -> Result<(), String> {
    host.close(key)
}

/// Which terminals survive a UI reload: the pty outlives the webview.
pub fn terminal_keys(host: &Arc<PtyHost>) -> Vec<String> {
    host.keys()
}

/// The path of the clipboard's image, spooled to a file; `None` when the
/// clipboard holds no image.
pub fn clipboard_image(app: &AppHandle) -> Result<Option<String>, String> {
    paste::clipboard_image(app)
}

/// Whether the clipboard holds an image, with nothing spooled.
pub fn clipboard_has_image(app: &AppHandle) -> bool {
    paste::clipboard_has_image(app)
}

pub fn load_prefs() -> Option<String> {
    prefs::load()
}

/// Stores the preferences and re-reads the part of them the host itself acts
/// on. Only the notifier qualifies: every other field is read by the frontend,
/// which already has the new value in hand.
///
/// Done here rather than by polling the file on every scan — the panel saves
/// twice a month and scans once a second.
pub fn save_prefs(fleet: &Fleet, json: &str) -> Result<(), String> {
    prefs::save(json)?;
    fleet
        .notify
        .lock()
        .expect("notify lock poisoned")
        .load_prefs(json);
    // The account list is read out of the same file, and an account added in
    // Settings should show its gauge on the next tick rather than the next
    // start.
    *fleet.accounts.lock().expect("accounts lock poisoned") = Accounts::parse(json);
    // Same again for the concurrency limit: lowering it should hold the next
    // job back, not the one after the restart.
    fleet
        .queue
        .lock()
        .expect("queue lock poisoned")
        .load_prefs(json);
    Ok(())
}

/// The toasts to show for one scan's events, and the record that they were
/// shown. `visible` is whether the user can see the window: see
/// [`crate::notify`] for why that is settled once per scan.
///
/// Returns an empty list — not an error — whenever notifications are off,
/// which is the default.
pub fn toasts(fleet: &Fleet, sessions: &[Session], events: &[Event], visible: bool) -> Vec<Toast> {
    let present: Vec<String> = sessions.iter().map(|s| s.session_id.clone()).collect();
    let mut sink = fleet.notify.lock().expect("notify lock poisoned");
    let out = sink.pick(events, visible, crate::metrics::now_ms());
    // After the pick, not before: a `Vanished` event is about a session that
    // is no longer in the list, and forgetting it first would lose the
    // cooldown that keeps the toast from arriving twice.
    sink.retain(&present);
    out
}

pub fn claude_home_path() -> Option<String> {
    registry::claude_home().map(|p| p.to_string_lossy().into_owned())
}

/* ---------------------------------------------------------------- restore -- */

/// Whether a snapshot is waiting, and what is in it. Read-only: the button
/// shows its state from this.
pub fn restore_state() -> Snapshot {
    restore::load()
}

/// Arms the snapshot over the fleet as it stands. Written now rather than on
/// the way out: a machine that never gets a clean exit still has it.
pub fn arm_restore(fleet: &Fleet) -> Result<Snapshot, String> {
    restore::save(restore::snapshot_of(&list_sessions(fleet)))
}

pub fn disarm_restore() {
    restore::clear();
}

/// The snapshot, consumed. The panel calls this once on startup and spawns
/// what comes back.
pub fn take_restore() -> Snapshot {
    restore::take()
}

/// Everything FleetView owns, shut down in the order that keeps the daemon
/// tidy: the attached terminals first — each one is a client the daemon holds
/// open, and leaving them behind is what used to accumulate against it — then
/// the sessions themselves, but only when the user asked for them to come
/// back. An unarmed exit leaves the fleet running, which is the behaviour
/// every build so far has had.
///
/// The snapshot is rewritten from the live list first, so a session started
/// after the button was pressed comes back too.
pub fn shutdown(fleet: &Fleet, host: &Arc<PtyHost>) {
    for key in host.keys() {
        let _ = host.close(&key);
    }
    if !restore::load().armed {
        return;
    }
    let saved: Vec<Saved> = restore::snapshot_of(&list_sessions(fleet));
    let _ = restore::save(saved.clone());
    // A session that will not stop is left running rather than retried: the
    // window is already closing, and the snapshot skips whatever is still
    // alive when it is restored.
    for entry in saved {
        if let Some(job) = entry.job_id.as_deref() {
            let _ = stop_session(job);
        }
    }
}

/* --------------------------------------------------------------- dispatch -- */

// Nothing below is called yet. Remote access — serving the panel to a browser
// over a WebSocket, which `src/lib/rpc.ts` already speaks — is a planned
// feature, and this is the half of it that decides what a remote caller may
// do. It is written and tested ahead of the transport so the command surface
// and the read-only split are settled first; hence the dead-code allowances.
// Either the transport lands or this goes, but it does not sit here unread.

/// What a caller arriving over the network needs in order to be served: the
/// same handles the webview commands are given.
#[allow(dead_code)]
pub struct Ctx<'a> {
    pub app: &'a AppHandle,
    pub fleet: &'a Fleet,
    pub host: &'a Arc<PtyHost>,
    /// A remote caller is not trusted with a shell in an arbitrary directory
    /// unless the user has turned that on. Local callers always are.
    pub allow_shell: bool,
    /// Whether this caller may change anything at all. A read-only remote
    /// client still sees the fleet and reads logs; it cannot touch a session.
    pub allow_writes: bool,
}

/// Whether a command changes something — a session, a pty, the preferences, or
/// the user's desktop. Everything else only reads.
///
/// The list is deliberately the reads: a command added later counts as a write
/// until somebody lists it here, which is the safe direction to fail in.
#[allow(dead_code)]
pub fn is_write(cmd: &str) -> bool {
    !matches!(
        cmd,
        "list_sessions"
            | "host_metrics"
            | "claude_home_path"
            | "load_prefs"
            | "session_logs"
            | "session_transcript"
            | "background_agents"
            | "session_history"
            | "terminal_keys"
            | "restore_state"
            | "feed_events"
            | "queue_load"
            | "session_diff"
            | "file_diff"
    )
}

/// The terminal commands share one argument shape; the unused fields default
/// rather than being required per command.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct TermArgs {
    key: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    data: String,
    #[serde(default = "default_cols")]
    cols: u16,
    #[serde(default = "default_rows")]
    rows: u16,
}

#[allow(dead_code)]
fn default_cols() -> u16 {
    80
}

#[allow(dead_code)]
fn default_rows() -> u16 {
    24
}

#[allow(dead_code)]
fn str_arg(args: &Value, name: &str) -> Result<String, String> {
    args.get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("`{name}` must be a string"))
}

#[allow(dead_code)]
fn ser<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

#[allow(dead_code)]
fn term_args(args: &Value) -> Result<TermArgs, String> {
    serde_json::from_value::<TermArgs>(args.clone()).map_err(|e| e.to_string())
}

/// Runs a command by the same name and argument shape the webview uses, so the
/// frontend's `call()` works unchanged over either transport.
///
/// An unknown command is an error rather than a silent no-op: it means the two
/// sides were built from different sources.
#[allow(dead_code)]
pub fn dispatch(ctx: &Ctx<'_>, cmd: &str, args: &Value) -> Result<Value, String> {
    // Hiding a button is a courtesy; refusing the command is the protection.
    // Both guards run before any argument is parsed.
    if !ctx.allow_writes && is_write(cmd) {
        return Err(READ_ONLY.into());
    }
    match cmd {
        "list_sessions" => ser(list_sessions(ctx.fleet)),
        "host_metrics" => ser(host_metrics(ctx.fleet)),
        "claude_home_path" => ser(claude_home_path()),
        "restore_state" => ser(restore_state()),
        "arm_restore" => ser(arm_restore(ctx.fleet)?),
        "disarm_restore" => {
            disarm_restore();
            Ok(Value::Null)
        }
        "take_restore" => ser(take_restore()),
        "load_prefs" => ser(load_prefs()),
        "feed_events" => {
            let since = args.get("since").and_then(Value::as_i64);
            let session_id = args
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(0) as u32;
            ser(feed_events(ctx.fleet, since, session_id, limit))
        }
        "feed_clear" => {
            feed_clear(ctx.fleet);
            Ok(Value::Null)
        }
        "queue_load" => ser(queue_load(ctx.fleet)),
        "queue_save" => {
            let jobs = args
                .get("jobs")
                .ok_or_else(|| "missing argument `jobs`".to_string())?;
            let jobs: Vec<Job> = serde_json::from_value(jobs.clone()).map_err(|e| e.to_string())?;
            ser(queue_save(ctx.fleet, jobs)?)
        }
        "queue_cancel" => ser(queue_cancel(ctx.fleet, &str_arg(args, "id")?)),
        "queue_attach" => ser(queue_attach(
            ctx.fleet,
            &str_arg(args, "id")?,
            &str_arg(args, "sessionId")?,
        )),
        "session_diff" => {
            let staged = args.get("staged").and_then(Value::as_bool).unwrap_or(false);
            ser(session_diff(ctx.fleet, &str_arg(args, "cwd")?, staged)?)
        }
        "file_diff" => {
            let staged = args.get("staged").and_then(Value::as_bool).unwrap_or(false);
            let context = args.get("context").and_then(Value::as_u64).unwrap_or(3) as u32;
            ser(file_diff(
                &str_arg(args, "cwd")?,
                &str_arg(args, "path")?,
                staged,
                context,
            )?)
        }
        "save_prefs" => save_prefs(ctx.fleet, &str_arg(args, "json")?).map(|_| Value::Null),
        "bring_to_front" => {
            let pid = args
                .get("pid")
                .and_then(Value::as_u64)
                .ok_or_else(|| "`pid` must be a number".to_string())? as u32;
            bring_to_front(ctx.fleet, pid).map(|_| Value::Null)
        }
        "start_session" => {
            let req = args
                .get("req")
                .ok_or_else(|| "missing argument `req`".to_string())?;
            let req: SpawnRequest =
                serde_json::from_value(req.clone()).map_err(|e| e.to_string())?;
            ser(start_session(req)?)
        }
        "session_history" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
            ser(session_history(limit))
        }
        "session_logs" => ser(session_logs(&str_arg(args, "id")?)?),
        "session_transcript" => ser(session_transcript(
            ctx.fleet,
            &str_arg(args, "id")?,
            &str_arg(args, "cwd")?,
        )?),
        "stop_session" => ser(stop_session(&str_arg(args, "id")?)?),
        "remove_session" => ser(remove_session(&str_arg(args, "id")?)?),
        "respawn_session" => ser(respawn_session(&str_arg(args, "id")?)?),
        "sleep_session" => ser(sleep_session(ctx.fleet, &str_arg(args, "id")?)?),
        "wake_session" => ser(wake_session(&str_arg(args, "id")?)?),
        "discard_sleeping" => {
            discard_sleeping(&str_arg(args, "id")?);
            Ok(Value::Null)
        }
        "background_agents" => {
            let include_done = args
                .get("includeDone")
                .or_else(|| args.get("include_done"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ser(background_agents(include_done)?)
        }
        "terminal_open" => {
            let a = term_args(args)?;
            ser(terminal_open(
                ctx.app,
                ctx.host,
                &a.key,
                a.target,
                a.cwd.as_deref(),
                a.cols,
                a.rows,
            )?)
        }
        "terminal_open_shell" => {
            // The largest piece of the attack surface, and the one least
            // needed from a phone: refused before the arguments are even read.
            if !ctx.allow_shell {
                return Err(SHELL_REFUSED.into());
            }
            let a = term_args(args)?;
            ser(terminal_open_shell(
                ctx.app,
                ctx.fleet,
                ctx.host,
                &a.key,
                a.cwd.as_deref(),
                a.cols,
                a.rows,
            )?)
        }
        "terminal_write" => {
            let a = term_args(args)?;
            terminal_write(ctx.host, &a.key, &a.data).map(|_| Value::Null)
        }
        "terminal_resize" => {
            let a = term_args(args)?;
            terminal_resize(ctx.host, &a.key, a.cols, a.rows).map(|_| Value::Null)
        }
        "terminal_close" => {
            let a = term_args(args)?;
            terminal_close(ctx.host, &a.key).map(|_| Value::Null)
        }
        "terminal_keys" => ser(terminal_keys(ctx.host)),
        "clipboard_image" => ser(clipboard_image(ctx.app)?),
        "clipboard_has_image" => ser(clipboard_has_image(ctx.app)),
        other => Err(format!("unknown command `{other}`")),
    }
}

/// Shown to the user verbatim, so it is named rather than inlined.
#[allow(dead_code)]
pub const SHELL_REFUSED: &str = "a shell is not enabled for remote clients";

/// Likewise: what a read-only client is told when it tries to change something.
#[allow(dead_code)]
pub const READ_ONLY: &str = "this client is read-only";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_directory_matches_however_it_was_spelled() {
        assert_eq!(
            normalize_dir(r"C:\Projects\App\"),
            normalize_dir("C:/Projects/App")
        );
        // Case is the host's business: ignored on Windows, kept elsewhere.
        assert_eq!(
            normalize_dir("C:/Projects/App") == normalize_dir("c:/projects/app"),
            cfg!(windows)
        );
        assert_ne!(
            normalize_dir("C:/projects/app"),
            normalize_dir("C:/projects")
        );
        // A lone separator is a directory, not an empty string.
        assert_eq!(normalize_dir("/"), "/");
    }

    #[test]
    fn terminal_args_fill_in_a_missing_size() {
        let a = term_args(&json!({ "key": "abc" })).unwrap();
        assert_eq!(a.key, "abc");
        assert_eq!((a.cols, a.rows), (80, 24));
        assert!(a.cwd.is_none());
    }

    #[test]
    fn a_missing_argument_is_named_in_the_error() {
        let e = str_arg(&json!({}), "id").unwrap_err();
        assert!(e.contains("`id`"), "{e}");
    }

    /// The read/write split is what a read-only remote client stands on, so it
    /// is pinned here rather than left to a reader of the match arms.
    #[test]
    fn reads_and_writes_are_sorted() {
        for cmd in [
            "list_sessions",
            "host_metrics",
            "session_logs",
            "load_prefs",
            "queue_load",
        ] {
            assert!(!is_write(cmd), "{cmd} should be a read");
        }
        for cmd in [
            "stop_session",
            "remove_session",
            "respawn_session",
            "start_session",
            "save_prefs",
            "bring_to_front",
            "terminal_open",
            "terminal_open_shell",
            "terminal_write",
            "terminal_resize",
            "terminal_close",
            "queue_save",
            "queue_cancel",
            "queue_attach",
        ] {
            assert!(is_write(cmd), "{cmd} should be a write");
        }
    }

    /// An unrecognised command counts as a write: one added later is refused
    /// to a read-only client until it is deliberately listed as a read.
    #[test]
    fn an_unlisted_command_is_treated_as_a_write() {
        assert!(is_write("something_added_next_week"));
    }

    /// Both spellings reach the same flag: Tauri converts camelCase to
    /// snake_case on its side, the WebSocket carries whatever the caller sent.
    #[test]
    fn include_done_is_read_in_either_spelling() {
        for args in [
            json!({ "includeDone": true }),
            json!({ "include_done": true }),
        ] {
            let got = args
                .get("includeDone")
                .or_else(|| args.get("include_done"))
                .and_then(Value::as_bool);
            assert_eq!(got, Some(true));
        }
    }
}
