//! The `claude` CLI's background-session lifecycle, wrapped as commands.
//!
//! Every call shells out to the CLI rather than touching the registry or the
//! internal socket: the CLI is the supported surface, and it already owns the
//! bookkeeping (`sessions/<pid>.json`, log files, respawn state).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Sessions FleetView itself started, so the UI can tell "mine" from "merely
/// visible". Kept on disk because a background session outlives the panel.
const OWNED_FILE: &str = "owned.json";
/// Where builds up to 0.1 kept it.
const OWNED_LEGACY: &str = ".fleetview-owned.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnRequest {
    pub cwd: String,
    /// Optional first prompt. Without one the session starts idle.
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The display name the session carries, as `/rename` would set it.
    /// Without one the CLI names the session from what it is doing.
    #[serde(default)]
    pub name: Option<String>,
    /// Hand the session to Remote Control as it starts, so it can be driven
    /// from claude.ai without anyone attaching to it here.
    #[serde(default)]
    pub remote_control: bool,
    /// What it is called there. Empty means the CLI's own naming.
    #[serde(default)]
    pub remote_name: Option<String>,
    /// A past conversation to continue instead of starting a fresh one: the
    /// session uuid, as the history list carries it.
    #[serde(default)]
    pub resume: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnResult {
    /// The id `attach`, `logs`, `stop` and `rm` take.
    pub id: String,
    /// Everything the CLI printed, so an unexpected shape is still visible.
    pub output: String,
}

fn owned_path() -> Option<PathBuf> {
    crate::paths::state_file(OWNED_FILE, OWNED_LEGACY)
}

/// Ids of sessions started from this panel. A missing or corrupt file reads as
/// an empty set: ownership is a badge, never a safety check.
pub fn owned_ids() -> Vec<String> {
    let Some(path) = owned_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn remember(id: &str) {
    let Some(path) = owned_path() else { return };
    let mut ids = owned_ids();
    if ids.iter().any(|known| known == id) {
        return;
    }
    ids.push(id.to_string());
    // Bounded: the file is a hint, and an unbounded list of dead ids would
    // slow every scan.
    if ids.len() > 200 {
        let drop = ids.len() - 200;
        ids.drain(..drop);
    }
    if let Ok(json) = serde_json::to_string(&ids) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn forget(id: &str) {
    let Some(path) = owned_path() else { return };
    let ids: Vec<String> = owned_ids()
        .into_iter()
        .filter(|known| known != id)
        .collect();
    if let Ok(json) = serde_json::to_string(&ids) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// The `claude` binary, resolved against `PATH` once and then reused.
///
/// Every spawn runs with a session's directory as the working directory, and
/// `CreateProcess` searches that directory before `PATH`: a `claude.exe`
/// dropped into a project would otherwise be what FleetView ran. Resolving to
/// an absolute path up front removes the lookup, and with it the hijack.
///
/// A name that cannot be resolved is handed back unchanged, so a layout this
/// search does not understand still runs exactly as it did before.
pub fn claude_path() -> &'static str {
    static RESOLVED: OnceLock<String> = OnceLock::new();
    RESOLVED.get_or_init(|| which("claude").unwrap_or_else(|| "claude".into()))
}

/// A `which` small enough to keep in-tree. On Windows only the extensions
/// `CreateProcess` can start on its own count — a `.cmd` shim needs a shell,
/// which is not what the caller asked for, so those fall through to the bare
/// name and the behaviour the OS gave us before.
fn which(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for candidate in candidates(&dir, name) {
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

#[cfg(windows)]
fn candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    ["exe", "com"]
        .iter()
        .map(|ext| dir.join(format!("{name}.{ext}")))
        .collect()
}

#[cfg(not(windows))]
fn candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    vec![dir.join(name)]
}

/// Runs the CLI and returns its combined output, or the first line of stderr as
/// the error: the CLI's own message is more useful than a generic one.
fn run(args: &[&str], cwd: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new(claude_path());
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // Nothing is ever typed at these calls, and an inherited stdin is how they
    // hang: a CLI that stops to ask something — trust this directory, pick a
    // login — waits for an answer no one can give, and the panel waits with
    // it, for ever. Closed stdin turns that into an error that comes back.
    cmd.stdin(Stdio::null());
    // The CLI is a console program and FleetView is a GUI process with no
    // console of its own, so Windows would hand it a fresh one: on Windows 11
    // that means a terminal window flashing up on every call.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("could not run claude: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(if stdout.is_empty() { stderr } else { stdout })
    } else {
        Err(if stderr.is_empty() {
            format!("claude {} failed", args.join(" "))
        } else {
            stderr
        })
    }
}

/// `claude --bg` announces itself as `backgrounded . <id>`, where the id is the
/// eight hex characters the other subcommands take. The announcement line is
/// read first; failing that, the first id-shaped token anywhere in the output.
/// Only those two shapes are accepted, so a changed message can never hand a
/// sentence to `stop`.
fn extract_id(output: &str) -> Option<String> {
    for line in output.lines() {
        if !line.contains("backgrounded") {
            continue;
        }
        if let Some(id) = line.split_whitespace().find(|t| is_id(t)) {
            return Some(id.to_string());
        }
    }
    output
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .find(|token| is_id(token))
        .map(|token| token.to_string())
}

/// The short job id, or the full session uuid: both address a session.
fn is_id(token: &str) -> bool {
    is_short_id(token) || is_uuid(token)
}

fn is_short_id(token: &str) -> bool {
    token.len() == 8 && token.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_uuid(token: &str) -> bool {
    let groups: Vec<&str> = token.split('-').collect();
    groups.len() == 5
        && [8usize, 4, 4, 4, 12]
            .iter()
            .zip(&groups)
            .all(|(len, group)| group.len() == *len && group.chars().all(|c| c.is_ascii_hexdigit()))
}

pub fn spawn_background(req: &SpawnRequest) -> Result<SpawnResult, String> {
    let mut args: Vec<String> = vec!["--bg".into()];
    if let Some(model) = req.model.as_deref().filter(|m| !m.is_empty()) {
        args.push("--model".into());
        args.push(model.into());
    }
    if let Some(effort) = req.effort.as_deref().filter(|e| !e.is_empty()) {
        args.push("--effort".into());
        args.push(effort.into());
    }
    if let Some(name) = req.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        args.push("--name".into());
        args.push(name.into());
    }
    if req.remote_control {
        args.push("--remote-control".into());
        // The flag's name is optional, which makes it ambiguous in front of a
        // prompt: a session started with one always passes a name, derived
        // from the directory when the dialog left it blank.
        let name = req
            .remote_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .or_else(|| {
                // The session's own name is the better default of the two:
                // it is what the user already called this piece of work.
                req.name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| default_remote_name(&req.cwd));
        args.push(name);
    }
    // `--bg --resume <id>` continues that conversation under its own id, so
    // the row that appears is the session the user picked rather than a copy.
    if let Some(id) = req
        .resume
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--resume".into());
        args.push(id.into());
    }
    // The prompt is positional and must come last, or the CLI reads the flags
    // that follow as part of it. `--` closes the flags first, so a prompt that
    // begins with a dash is a prompt and not an option.
    if let Some(prompt) = req.prompt.as_deref().filter(|p| !p.trim().is_empty()) {
        args.push("--".into());
        args.push(prompt.into());
    }

    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run(&borrowed, Some(&req.cwd))?;
    let id = extract_id(&output)
        .ok_or_else(|| format!("claude --bg printed no session id:\n{output}"))?;
    remember(&id);
    Ok(SpawnResult { id, output })
}

/// The directory's own name, which is what the session is about, kept to the
/// characters a name is safe to carry. An unusable path falls back to a fixed
/// name rather than an empty argument.
fn default_remote_name(cwd: &str) -> String {
    let leaf = cwd
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        // A drive letter is not a project name.
        .find(|part| !part.is_empty() && !part.ends_with(':'))
        .unwrap_or("");
    let cleaned: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    if cleaned.is_empty() {
        "fleetview".to_string()
    } else {
        cleaned
    }
}

pub fn logs(id: &str) -> Result<String, String> {
    run(&["logs", id], None)
}

pub fn stop(id: &str) -> Result<String, String> {
    run(&["stop", id], None)
}

pub fn respawn(id: &str) -> Result<String, String> {
    let output = run(&["respawn", id], None)?;
    // A respawn may mint a new id; keep the ownership badge with it.
    if let Some(fresh) = extract_id(&output) {
        remember(&fresh);
    }
    Ok(output)
}

pub fn remove(id: &str) -> Result<String, String> {
    let output = run(&["rm", id], None)?;
    forget(id);
    Ok(output)
}

/// `claude agents --json`, passed through verbatim. The registry scan is still
/// the list the table draws; this is the CLI's view of what it is managing, and
/// is what the Manage panel trusts for background state.
pub fn agents(include_done: bool) -> Result<String, String> {
    if include_done {
        run(&["agents", "--json", "--all"], None)
    } else {
        run(&["agents", "--json"], None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_name_comes_from_the_directory() {
        assert_eq!(default_remote_name("C:\\code\\fleetview"), "fleetview");
        assert_eq!(default_remote_name("/home/me/my proj/"), "my-proj");
        assert_eq!(default_remote_name("C:\\"), "fleetview");
    }

    #[test]
    fn short_id_is_read_off_the_announcement() {
        let out = concat!(
            "Starting background service\n",
            "backgrounded \u{b7} fc405963 (idle \u{2014} send a prompt to start)\n",
            "  claude attach fc405963    open in this terminal"
        );
        assert_eq!(extract_id(out).as_deref(), Some("fc405963"));
    }

    #[test]
    fn a_uuid_is_accepted_too() {
        let out = "backgrounded \u{b7} cfd1f596-8ef7-41ee-b916-ad8a771eb4de";
        assert_eq!(
            extract_id(out).as_deref(),
            Some("cfd1f596-8ef7-41ee-b916-ad8a771eb4de")
        );
    }

    #[test]
    fn prose_alone_yields_nothing() {
        assert!(extract_id("could not start session").is_none());
    }
}
