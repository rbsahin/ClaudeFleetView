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
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::AppHandle;

use crate::agent::{self, SpawnRequest, SpawnResult};
use crate::foreground;
use crate::history::{self, HistoryEntry};
use crate::metrics::{Metrics, MetricsPayload, Sampler};
use crate::model::Session;
use crate::prefs;
use crate::pty::PtyHost;
use crate::registry;
use crate::transcript::TranscriptCache;

/// Shared, long-lived state. Held by Tauri as managed state; the remote server
/// borrows the same instance.
pub struct Fleet {
    pub sys: Mutex<System>,
    pub transcripts: Mutex<TranscriptCache>,
    /// Latest resource sample. Written by the sampler thread, read by the
    /// session scan, which needs CPU to tell a stalled tool call from a slow
    /// one.
    pub metrics: Mutex<Metrics>,
}

impl Fleet {
    pub fn new() -> Self {
        Self {
            sys: Mutex::new(System::new()),
            transcripts: Mutex::new(TranscriptCache::default()),
            metrics: Mutex::new(Metrics::default()),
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
    let payload = MetricsPayload::of(&sample);
    *fleet.metrics.lock().expect("metrics lock poisoned") = sample;
    payload
}

pub fn list_sessions(fleet: &Fleet) -> Vec<Session> {
    let mut sys = fleet.sys.lock().expect("sysinfo lock poisoned");
    let mut transcripts = fleet.transcripts.lock().expect("transcript lock poisoned");
    let metrics = fleet.metrics.lock().expect("metrics lock poisoned");
    let sessions = registry::scan(&mut sys, &mut transcripts, &metrics);
    // The totals the scan just advanced are worth keeping across a restart,
    // but not worth a write per scan.
    transcripts.flush(false);
    sessions
}

pub fn host_metrics(fleet: &Fleet) -> MetricsPayload {
    let metrics = fleet.metrics.lock().expect("metrics lock poisoned");
    MetricsPayload::of(&metrics)
}

/// Raises the window hosting a session, so a row in the table leads to the
/// terminal it belongs to.
pub fn bring_to_front(fleet: &Fleet, pid: u32) -> Result<(), String> {
    let mut sys = fleet.sys.lock().expect("sysinfo lock poisoned");
    // The parent pointers must be current: the host process may have changed
    // since the last scan.
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let chain = registry::process_chain(pid, &sys);
    drop(sys);
    foreground::bring_to_front(&chain)
}

/// Starts a session with `claude --bg`, in `cwd`, and records it as ours. The
/// registry record appears on its own; the watcher picks it up within a
/// heartbeat, so nothing is pushed to the UI here.
pub fn start_session(req: SpawnRequest) -> Result<SpawnResult, String> {
    agent::spawn_background(&req)
}

pub fn session_logs(id: &str) -> Result<String, String> {
    agent::logs(id)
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

pub fn load_prefs() -> Option<String> {
    prefs::load()
}

pub fn save_prefs(json: &str) -> Result<(), String> {
    prefs::save(json)
}

pub fn claude_home_path() -> Option<String> {
    registry::claude_home().map(|p| p.to_string_lossy().into_owned())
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
            | "background_agents"
            | "session_history"
            | "terminal_keys"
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
        "load_prefs" => ser(load_prefs()),
        "save_prefs" => save_prefs(&str_arg(args, "json")?).map(|_| Value::Null),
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
        "stop_session" => ser(stop_session(&str_arg(args, "id")?)?),
        "remove_session" => ser(remove_session(&str_arg(args, "id")?)?),
        "respawn_session" => ser(respawn_session(&str_arg(args, "id")?)?),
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
