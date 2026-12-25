//! Session discovery.
//!
//! Claude Code keeps a live record per session at
//! `~/.claude/sessions/<pid>.json`. That file is the primary source: identity
//! and status come from it. A record is only reported when the process it
//! names is still alive, which is checked against both the pid and the
//! recorded process start time so a recycled pid cannot resurrect a dead
//! session.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::git::GitCache;
use crate::metrics::Metrics;
use crate::model::{Ownership, RegistryRecord, Session, SessionState, Source};
use crate::transcript::TranscriptCache;

/// 100-nanosecond intervals between the FILETIME epoch (1601) and the Unix
/// epoch (1970).
const FILETIME_TO_UNIX_SECS: i64 = 11_644_473_600;

/// How far a process's reported start time may sit from the recorded
/// `procStart` before the record is treated as stale. The registry is written
/// shortly after the process starts, and the two clocks round differently.
const START_TIME_TOLERANCE_SECS: i64 = 15;

/// A session's process tree must be quieter than this, as a share of the whole
/// machine, before an unanswered tool call is read as waiting for approval.
/// Not zero: the terminal host redraws, and the runtime has a GC.
const STALLED_CPU_MAX: f32 = 1.5;

/// And it must have been quiet for this long. A tool call that is simply slow
/// is indistinguishable from one awaiting approval, and fifteen seconds of
/// quiet proved to be something most slow calls manage — a build that pauses
/// on I/O, a shell waiting on a server to come up. A prompt, once up, stays up
/// until a person answers it, so waiting longer costs a late badge; guessing
/// early costs a stopped queue and an interruption that was never needed.
const STALLED_FOR_MS: i64 = 45_000;

/// How long a refresh of the process table stays good enough to scan
/// against.
///
/// Enumerating every process on the machine is the most expensive thing a scan
/// does, and it was done on each one: a working session rewrites its
/// transcript constantly, so the watcher's debounce fired several times a
/// second and the whole table was rebuilt each time. Liveness and parentage do
/// not move that fast. The sampler keeps its own `System` and its own cadence
/// (it collects CPU and memory, which a scan does not need) — deliberately, so
/// neither can hold the other up.
const PROCS_TTL: Duration = Duration::from_secs(1);

/// The process table the scan reads, with the clock that says when it was last
/// rebuilt.
pub struct Procs {
    sys: System,
    refreshed: Option<Instant>,
}

impl Procs {
    pub fn new() -> Self {
        Self {
            sys: System::new(),
            refreshed: None,
        }
    }

    /// Rebuilds the table unless the last rebuild is still inside the TTL.
    pub fn refresh(&mut self) {
        if self.refreshed.is_some_and(|at| at.elapsed() < PROCS_TTL) {
            return;
        }
        self.force();
    }

    /// Rebuilds it whatever the clock says, for a caller acting on what it
    /// finds: raising a window targets a pid, and a pid that has since been
    /// replaced raises nothing.
    pub fn force(&mut self) {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        self.refreshed = Some(Instant::now());
    }

    pub fn sys(&self) -> &System {
        &self.sys
    }
}

impl Default for Procs {
    fn default() -> Self {
        Self::new()
    }
}

pub fn claude_home() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".claude"))
}

pub fn sessions_dir() -> Option<PathBuf> {
    claude_home().map(|c| c.join("sessions"))
}

/// Whether the registry has a record carrying this job id yet.
///
/// `claude --bg` prints the id and returns before the session it started has
/// written its record: measured on Windows, the file lands about two thirds of
/// a second after the command exits. The rescan fired the moment the spawn
/// returned therefore found nothing, and the row the user was waiting for —
/// and the terminal that opens with it — arrived on whatever the watcher did
/// next, up to a second and a half later. This is the question worth asking on
/// a tight loop in between.
///
/// Deliberately not a `scan`: it reads nothing but the id out of each record,
/// and touches neither the process table nor a transcript. A caller polling
/// every tenth of a second must cost nothing.
pub fn has_job(job_id: &str) -> bool {
    match sessions_dir() {
        Some(dir) => has_job_in(&dir, job_id),
        None => false,
    }
}

fn has_job_in(dir: &Path, job_id: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(rec) = serde_json::from_str::<RegistryRecord>(&text) else {
            continue;
        };
        // The id the CLI prints is the short job id, but a record may be found
        // by its session id too: `wake_session` resumes a conversation, and
        // what it hands back is whichever of the two the CLI chose to print.
        if rec.job_id.as_deref() == Some(job_id) || rec.session_id.as_deref() == Some(job_id) {
            return true;
        }
    }
    false
}

/// Reads the registry and returns every session whose process is still alive,
/// enriched with what its transcript says it is doing.
pub fn scan(
    procs: &mut Procs,
    transcripts: &mut TranscriptCache,
    metrics: &Metrics,
    git: &mut GitCache,
) -> Vec<Session> {
    procs.refresh();
    let sys = procs.sys();

    let Some(dir) = sessions_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    // Read once per scan: ownership is a lookup for every record, and the
    // file changes only when a session is started or removed from the panel.
    let owned = crate::agent::owned_ids();

    let mut out: Vec<Session> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        // The directory also holds `<pid>.<hash>.key` files holding peer
        // tokens. Those are secrets and are never read.
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Some(session) = read_record(&path, sys, transcripts, metrics, git, &owned) {
            out.push(session);
        }
    }

    // Repositories no live session is in are no longer worth a cache entry.
    let live: Vec<PathBuf> = out.iter().filter_map(|s| repo_root(&s.cwd)).collect();
    git.retain(&live);

    out.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)).then(a.name.cmp(&b.name)));
    out
}

/// Attention first, then running, then quiet — the list answers "which one is
/// waiting for me" in its top row.
fn sort_key(s: &Session) -> u8 {
    match s.state {
        SessionState::NeedsYou => 0,
        SessionState::Working => 1,
        SessionState::Unknown => 2,
        SessionState::Idle => 3,
        // Nothing is running, so nothing on it is urgent: the bottom of the
        // list is where a sleeping session belongs.
        SessionState::Asleep => 4,
    }
}

/// The pids of every record on disk, taken from the file names. Used by the
/// sampler, which needs the roots of the process trees to measure and must not
/// pay for a full scan to get them.
pub fn session_pids() -> Vec<u32> {
    let Some(dir) = sessions_dir() else {
        return Vec::new();
    };
    pids_in(&dir)
}

/// The pids named by the `<pid>.json` files in one directory. Anything else in
/// there — the `.key` files holding peer tokens, a stray name — is skipped
/// rather than guessed at.
fn pids_in(dir: &Path) -> Vec<u32> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .filter_map(|e| {
            e.path()
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u32>().ok())
        })
        .collect()
}

/// The session pid followed by its ancestors, closest first — the chain a
/// window search walks.
pub fn process_chain(pid: u32, sys: &System) -> Vec<u32> {
    let mut chain = vec![pid];
    let mut current = pid;
    // Bounded: a parent chain this long means the pointers loop.
    for _ in 0..16 {
        let Some(parent) = sys
            .process(Pid::from_u32(current))
            .and_then(|p| p.parent())
            .map(|p| p.as_u32())
        else {
            break;
        };
        if parent == 0 || chain.contains(&parent) {
            break;
        }
        chain.push(parent);
        current = parent;
    }
    chain
}

fn read_record(
    path: &Path,
    sys: &System,
    transcripts: &mut TranscriptCache,
    metrics: &Metrics,
    git: &mut GitCache,
    owned: &[String],
) -> Option<Session> {
    let text = fs::read_to_string(path).ok()?;
    let rec: RegistryRecord = serde_json::from_str(&text).ok()?;

    let pid = rec.pid?;
    let session_id = rec.session_id.clone()?;
    if !is_alive(pid, rec.proc_start.as_deref(), sys) {
        return None;
    }

    let cwd = rec.cwd.clone().unwrap_or_default();
    let root = repo_root(&cwd);
    let (repo, branch) = match &root {
        Some(root) => (
            root.file_name().map(|n| n.to_string_lossy().into_owned()),
            read_branch(&root.join(".git")),
        ),
        None => (None, None),
    };
    // One call per repository per few seconds, however many sessions are in
    // it: the cache is keyed on the root, not the session.
    let status = root.as_deref().and_then(|root| git.status(root));
    let activity = transcripts.activity(&session_id, &cwd);
    // Read after the scan above has advanced it, and before the struct below
    // takes the id.
    let usage = transcripts.usage(&session_id);

    // Anything a person has to answer outranks whatever the registry last
    // wrote, because the registry only knows the process is running — it does
    // not know the process is running a prompt. Three shapes, one state:
    //
    //  * a question put through `AskUserQuestion`;
    //  * a question asked in prose, which no tool-shaped check would see;
    //  * a tool call with no result, on a tree spending no CPU, quiet for long
    //    enough that a slow call would have said something by now — the
    //    approval prompt, as it looks from outside the terminal.
    let mut state = SessionState::from_raw(rec.status.as_deref());
    let waiting_on_a_person = activity.as_ref().is_some_and(|a| {
        a.pending_question.is_some()
            || a.asked_question
            || (a.pending_tool
                && !waits_without_cpu(a.pending_tool_name.as_deref())
                && is_stalled(pid, a.last_activity_at, metrics))
    });
    if waiting_on_a_person {
        state = SessionState::NeedsYou;
    }

    // Ownership is recorded under the short job id the CLI prints, so match
    // either identifier: the panel may also have learned the session id.
    let job = rec.job_id.clone();
    let mine = owned
        .iter()
        .any(|id| *id == session_id || job.as_deref() == Some(id.as_str()));

    Some(Session {
        session_id,
        pid,
        proc_start: rec.proc_start.clone(),
        name: rec.name.clone().unwrap_or_else(|| format!("pid {pid}")),
        cwd,
        repo,
        branch,
        git: status,
        version: rec.version.clone(),
        state,
        raw_status: rec.status.clone(),
        state_since: rec.status_updated_at.or(rec.updated_at),
        // Started from the panel: it can be driven. Anything else is
        // read-only, however it was launched.
        ownership: if mine {
            Ownership::Attached
        } else {
            Ownership::Observed
        },
        source: if mine {
            Source::FleetView
        } else {
            Source::classify(rec.kind.as_deref(), rec.entrypoint.as_deref())
        },
        kind: rec.kind.clone(),
        job_id: job,
        remote: rec.bridge_session_id.is_some(),

        context: activity.as_ref().map(|a| a.context.clone()),
        model: activity.as_ref().and_then(|a| a.model.clone()),
        effort: activity.as_ref().and_then(|a| a.effort.clone()),
        usage,
        doing: activity.as_ref().and_then(|a| a.doing.clone()),
        last_user_message: activity.as_ref().and_then(|a| a.last_user_message.clone()),
        pending_question: activity.as_ref().and_then(|a| a.pending_question.clone()),
        asked_question: activity.as_ref().is_some_and(|a| a.asked_question),
        handoff: activity.as_ref().and_then(|a| a.handoff.clone()),
        handoff_done: activity.as_ref().is_some_and(|a| a.handoff_done),

        started_at: rec.started_at,
        updated_at: rec.updated_at,
        last_activity_at: activity.as_ref().and_then(|a| a.last_activity_at),
    })
}

/// A record is live when its pid exists and, where both times are known, the
/// process started when the registry says it did.
fn is_alive(pid: u32, proc_start: Option<&str>, sys: &System) -> bool {
    // No session runs as pid 0, but Windows reports the idle process under it,
    // so a record whose pid field was missing or zeroed would otherwise read as
    // permanently live.
    if pid == 0 {
        return false;
    }
    let Some(proc) = sys.process(Pid::from_u32(pid)) else {
        return false;
    };

    let Some(recorded) = proc_start.and_then(filetime_to_unix) else {
        // No recorded start time to compare against: the live pid is all we
        // have, so trust it rather than hiding a session that is running.
        return true;
    };

    let actual = proc.start_time() as i64;
    if actual == 0 {
        return true;
    }
    (actual - recorded).abs() <= START_TIME_TOLERANCE_SECS
}

/// Tools that sit for a long time on purpose, spending no CPU while they do:
/// a fetch, a search, a wait, anything an MCP server is answering over the
/// network. An open call to one of these looks exactly like a session parked
/// on an approval prompt — same silent transcript, same idle process tree —
/// so the CPU heuristic below must not be asked about it at all. Being wrong
/// here is asymmetric: a missed prompt costs one scan's delay once the call
/// returns, while a false prompt stops the queue and interrupts a person for
/// nothing.
fn waits_without_cpu(name: Option<&str>) -> bool {
    let Some(name) = name else {
        return false;
    };
    // Every MCP tool is a request to another process: whatever it is doing,
    // it is not doing it here.
    if name.starts_with("mcp__") {
        return true;
    }
    matches!(
        name,
        "WebFetch"
            | "WebSearch"
            | "Monitor"
            | "Agent"
            | "Task"
            | "TaskOutput"
            | "SendMessage"
            | "AskUserQuestion"
            | "ScheduleWakeup"
            | "RemoteTrigger"
            | "PushNotification"
    )
}

/// Whether a session's tree looks parked rather than slow.
fn is_stalled(pid: u32, last_activity_at: Option<i64>, metrics: &Metrics) -> bool {
    // Before the first sample every tree reads as 0 % busy, which would mark
    // every pending tool call as a permission prompt.
    if !metrics.is_primed() {
        return false;
    }
    let Some(usage) = metrics.for_pid(pid) else {
        return false;
    };
    if usage.cpu > STALLED_CPU_MAX {
        return false;
    }
    match last_activity_at {
        Some(at) => crate::metrics::now_ms() - at >= STALLED_FOR_MS,
        // Nothing in the transcript to date it: do not guess.
        None => false,
    }
}

fn filetime_to_unix(raw: &str) -> Option<i64> {
    let ft: i64 = raw.trim().parse().ok()?;
    Some(ft / 10_000_000 - FILETIME_TO_UNIX_SECS)
}

/// Walks up from the session's working directory to the repository root and
/// reads the checked-out branch. Worktrees are handled: there `.git` is a file
/// pointing at the real git directory.
pub fn git_info(cwd: &str) -> (Option<String>, Option<String>) {
    match repo_root(cwd) {
        Some(root) => (
            root.file_name().map(|n| n.to_string_lossy().into_owned()),
            read_branch(&root.join(".git")),
        ),
        None => (None, None),
    }
}

/// The repository root at or above a session's working directory, found by the
/// `.git` marker. A worktree's marker is a file rather than a directory; both
/// mark a root.
pub fn repo_root(cwd: &str) -> Option<PathBuf> {
    if cwd.is_empty() {
        return None;
    }
    let mut dir = Path::new(cwd);
    loop {
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
        dir = dir.parent()?;
    }
}

fn read_branch(marker: &Path) -> Option<String> {
    let git_dir = if marker.is_dir() {
        marker.to_path_buf()
    } else {
        // `gitdir: C:/repo/.git/worktrees/feature-x`
        let text = fs::read_to_string(marker).ok()?;
        let rest = text.trim().strip_prefix("gitdir:")?.trim();
        PathBuf::from(rest)
    };

    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => Some(branch.to_string()),
        // Detached head: show the short sha instead.
        None => Some(head.chars().take(8).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// 2024-01-01T00:00:00Z, as a Windows FILETIME.
    const FT_2024: &str = "133485408000000000";
    const UNIX_2024: i64 = 1_704_067_200;

    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fleetview-registry-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_job_is_found_by_either_id_and_nothing_else_is() {
        let dir = scratch("has-job");
        fs::write(
            dir.join("11.json"),
            r#"{"pid":11,"sessionId":"cfd1f596-8ef7-41ee-b916-ad8a771eb4de","jobId":"fc405963"}"#,
        )
        .expect("record");
        // Peer tokens share the directory and are never read.
        fs::write(dir.join("12.key"), "fc405963").expect("key");
        assert!(has_job_in(&dir, "fc405963"));
        assert!(has_job_in(&dir, "cfd1f596-8ef7-41ee-b916-ad8a771eb4de"));
        assert!(!has_job_in(&dir, "00000000"));
    }

    #[test]
    fn a_registry_that_is_not_there_yet_simply_has_no_job() {
        let dir = scratch("has-job-missing");
        fs::remove_dir_all(&dir).expect("remove");
        assert!(!has_job_in(&dir, "fc405963"));
    }

    #[test]
    fn a_half_written_record_is_skipped_rather_than_fatal() {
        let dir = scratch("has-job-partial");
        fs::write(dir.join("11.json"), "{\"pid\":11,\"jobId\":").expect("record");
        fs::write(dir.join("12.json"), r#"{"pid":12,"jobId":"fc405963"}"#).expect("record");
        assert!(has_job_in(&dir, "fc405963"));
    }

    fn live_system() -> System {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        sys
    }

    #[test]
    fn a_filetime_converts_to_its_unix_second() {
        assert_eq!(filetime_to_unix(FT_2024), Some(UNIX_2024));
        // The registry writes the number as text, and text picks up padding.
        assert_eq!(filetime_to_unix("  133485408000000000\n"), Some(UNIX_2024));
    }

    #[test]
    fn anything_that_is_not_a_filetime_is_no_time_at_all() {
        // A future CLI could write an ISO date here. None means "unknown", and
        // an unknown start time leaves the pid as the only evidence — it must
        // not read as the epoch, which no live process could ever match.
        assert_eq!(filetime_to_unix("2024-01-01T00:00:00Z"), None);
        assert_eq!(filetime_to_unix(""), None);
        assert_eq!(filetime_to_unix("1.7e9"), None);
    }

    #[test]
    fn a_call_that_waits_on_the_network_is_never_a_prompt() {
        // These spend no CPU and write nothing to the transcript while they
        // run, which is the whole of the approval heuristic's evidence.
        for name in [
            "WebFetch",
            "WebSearch",
            "Monitor",
            "Agent",
            "mcp__claude-in-chrome__navigate",
        ] {
            assert!(waits_without_cpu(Some(name)), "{name} should be exempt");
        }
    }

    #[test]
    fn a_call_that_does_its_work_here_can_still_be_a_prompt() {
        // The common prompts — a shell command, a write, an edit — are exactly
        // the ones that must keep reading as waiting for approval.
        for name in ["Bash", "Write", "Edit", "Read", "NotebookEdit"] {
            assert!(
                !waits_without_cpu(Some(name)),
                "{name} should not be exempt"
            );
        }
        // Nothing open means nothing to exempt.
        assert!(!waits_without_cpu(None));
    }

    #[test]
    fn attention_sorts_above_work_and_work_above_quiet() {
        let mut states = [
            SessionState::Idle,
            SessionState::Working,
            SessionState::Asleep,
            SessionState::Unknown,
            SessionState::NeedsYou,
        ];
        states.sort_by_key(|s| sort_key(&session_in(*s)));
        assert_eq!(
            states,
            [
                SessionState::NeedsYou,
                SessionState::Working,
                SessionState::Unknown,
                SessionState::Idle,
                SessionState::Asleep,
            ]
        );
    }

    #[test]
    fn a_dead_pid_is_not_live() {
        let sys = live_system();
        let highest = sys
            .processes()
            .keys()
            .map(|p| p.as_u32())
            .max()
            .unwrap_or(0);
        assert!(
            !is_alive(highest.saturating_add(64), None, &sys),
            "a pid no process holds is a session that has exited"
        );
    }

    #[test]
    fn pid_zero_is_never_a_session() {
        // Windows reports the idle process as pid 0, so a record whose pid
        // field never made it to disk must not read as a live session.
        assert!(!is_alive(0, None, &live_system()));
    }

    #[test]
    fn this_process_is_live_without_a_recorded_start() {
        let sys = live_system();
        assert!(is_alive(std::process::id(), None, &sys));
        assert!(is_alive(std::process::id(), Some("not a filetime"), &sys));
    }

    #[test]
    fn a_recycled_pid_cannot_resurrect_a_dead_session() {
        let sys = live_system();
        let me = std::process::id();
        let actual = sys
            .process(Pid::from_u32(me))
            .map(|p| p.start_time() as i64)
            .expect("this process is in the list");
        if actual == 0 {
            // No start time to compare against on this platform: the pid is
            // all there is, and the case above covers it.
            return;
        }

        let filetime = |unix: i64| ((unix + FILETIME_TO_UNIX_SECS) * 10_000_000).to_string();
        assert!(
            is_alive(me, Some(&filetime(actual)), &sys),
            "the recorded start time matches, so the session is live"
        );
        assert!(
            is_alive(
                me,
                Some(&filetime(actual + START_TIME_TOLERANCE_SECS)),
                &sys
            ),
            "the two clocks round differently, and that much is tolerated"
        );
        assert!(
            !is_alive(me, Some(&filetime(actual - 3600)), &sys),
            "a record from an hour before this process started is a stale pid"
        );
    }

    #[test]
    fn the_process_chain_starts_at_the_session_and_does_not_loop() {
        let sys = live_system();
        let chain = process_chain(std::process::id(), &sys);
        assert_eq!(chain.first(), Some(&std::process::id()));
        assert!(chain.len() <= 17, "the walk is bounded");
        let mut seen = chain.clone();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), chain.len(), "no pid appears twice");
    }

    #[test]
    fn only_pid_named_json_files_are_read_as_sessions() {
        let dir = scratch("pids");
        for name in [
            "1234.json",
            "7.json",
            // Peer tokens, a lock file and a backup: none of them is a session.
            "1234.abc123.key",
            "sessions.lock",
            "4321.json.bak",
            "notapid.json",
        ] {
            fs::write(dir.join(name), "{}").unwrap();
        }
        fs::create_dir_all(dir.join("9999.json.d")).unwrap();

        let mut pids = pids_in(&dir);
        pids.sort_unstable();
        assert_eq!(pids, vec![7, 1234]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_sessions_directory_is_no_sessions() {
        assert!(pids_in(Path::new("fleetview-no-such-directory")).is_empty());
    }

    #[test]
    fn a_checked_out_branch_is_read_from_head() {
        let dir = scratch("branch");
        let git = dir.join(".git");
        fs::create_dir_all(&git).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/feature/dash-ui\n").unwrap();

        let (repo, branch) = git_info(dir.to_str().unwrap());
        assert_eq!(branch.as_deref(), Some("feature/dash-ui"));
        assert_eq!(
            repo,
            dir.file_name().map(|n| n.to_string_lossy().into_owned()),
            "the repository is named by the directory holding .git"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_detached_head_shows_a_short_sha() {
        let dir = scratch("detached");
        let git = dir.join(".git");
        fs::create_dir_all(&git).unwrap();
        fs::write(
            git.join("HEAD"),
            "9f1c0de4a7b2c3d4e5f60718293a4b5c6d7e8f90\n",
        )
        .unwrap();

        let (_, branch) = git_info(dir.to_str().unwrap());
        assert_eq!(branch.as_deref(), Some("9f1c0de4"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_worktree_follows_its_gitdir_pointer() {
        let root = scratch("worktree");
        let real = root.join("repo/.git/worktrees/feature-x");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("HEAD"), "ref: refs/heads/feature-x\n").unwrap();

        let tree = root.join("feature-x");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();

        let (repo, branch) = git_info(tree.to_str().unwrap());
        assert_eq!(branch.as_deref(), Some("feature-x"));
        assert_eq!(repo.as_deref(), Some("feature-x"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_session_below_the_repository_root_still_finds_the_branch() {
        let root = scratch("nested");
        let git = root.join(".git");
        fs::create_dir_all(&git).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let deep = root.join("src/lib/widgets");
        fs::create_dir_all(&deep).unwrap();

        let (repo, branch) = git_info(deep.to_str().unwrap());
        assert_eq!(branch.as_deref(), Some("main"));
        assert_eq!(
            repo,
            root.file_name().map(|n| n.to_string_lossy().into_owned())
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_outside_a_repository_reports_neither() {
        let dir = scratch("bare");
        assert_eq!(git_info(dir.to_str().unwrap()), (None, None));
        assert_eq!(git_info(""), (None, None));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_git_directory_without_a_head_still_names_the_repository() {
        // Mid-clone, or a `.git` file pointing somewhere that is gone: the
        // branch column empties, the row does not vanish.
        let dir = scratch("nohead");
        fs::create_dir_all(dir.join(".git")).unwrap();

        let (repo, branch) = git_info(dir.to_str().unwrap());
        assert!(repo.is_some());
        assert_eq!(branch, None);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A session carrying nothing but a state — all the sort looks at.
    fn session_in(state: SessionState) -> Session {
        Session {
            session_id: String::new(),
            pid: 0,
            proc_start: None,
            name: String::new(),
            cwd: String::new(),
            repo: None,
            branch: None,
            git: None,
            version: None,
            state,
            raw_status: None,
            state_since: None,
            ownership: Ownership::Observed,
            source: Source::Unknown,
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
}
