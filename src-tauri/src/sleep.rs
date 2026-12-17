//! Sleeping sessions: stopped to free the machine, kept in the list to be
//! woken.
//!
//! Stopping a session is the only way to give its memory back and to drop the
//! client it holds on the daemon, but a stopped session falls out of the
//! registry and the panel forgets it ever existed — the conversation is then
//! only findable through History. A sleeping session is a stopped one this
//! file still remembers: the row stays, with no process behind it, and waking
//! it is `claude --bg --resume` in the directory it ran in.
//!
//! The store is its own file rather than part of the restore snapshot: that
//! one is a one-shot the next start consumes, while this is a standing list
//! that survives any number of runs.

use std::fs;
use std::path::PathBuf;

use crate::git::GitCache;
use crate::model::{Ownership, Session, SessionState, Source};
use crate::restore::Saved;
use crate::transcript::TranscriptCache;

const FILE: &str = "asleep.json";

fn path() -> Option<PathBuf> {
    crate::paths::state_dir().map(|dir| dir.join(FILE))
}

/// Everything asleep. A missing or unreadable file reads as nothing asleep:
/// the sessions are stopped either way, and an error here must not cost the
/// user the rest of the list.
pub fn list() -> Vec<Saved> {
    let Some(file) = path() else {
        return Vec::new();
    };
    fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<Saved>>(&text).ok())
        .unwrap_or_default()
}

/// Written through a temporary file in the same directory: a crash mid-write
/// would otherwise lose every sleeping session at once, and a stopped session
/// nobody remembers is a session the user has to hunt for in History.
fn write(entries: &[Saved]) -> Result<(), String> {
    let target = path().ok_or_else(|| "no state directory".to_string())?;
    let text = serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?;
    let temp = target.with_extension("json.tmp");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    fs::rename(&temp, &target).map_err(|e| e.to_string())
}

pub fn get(session_id: &str) -> Option<Saved> {
    list().into_iter().find(|e| e.session_id == session_id)
}

/// Adds an entry, replacing any older one for the same conversation.
pub fn remember(entry: Saved) -> Result<(), String> {
    let mut entries = list();
    entries.retain(|e| e.session_id != entry.session_id);
    entries.push(entry);
    write(&entries)
}

pub fn forget(session_id: &str) {
    let mut entries = list();
    let before = entries.len();
    entries.retain(|e| e.session_id != session_id);
    if entries.len() != before {
        let _ = write(&entries);
    }
}

/// The rows the panel shows for what is asleep.
///
/// A conversation that is running again — woken here, resumed from History, or
/// started by hand in a terminal — is dropped from the store rather than drawn
/// twice: the live record is the truth, and this list is only what nothing is
/// running for.
pub fn rows(
    live: &[Session],
    transcripts: &mut TranscriptCache,
    git: &mut GitCache,
) -> Vec<Session> {
    let entries = list();
    if entries.is_empty() {
        return Vec::new();
    }
    let running: Vec<&str> = live.iter().map(|s| s.session_id.as_str()).collect();
    let (awake, asleep): (Vec<Saved>, Vec<Saved>) = entries
        .into_iter()
        .partition(|e| running.contains(&e.session_id.as_str()));
    if !awake.is_empty() {
        let _ = write(&asleep);
    }
    asleep.iter().map(|e| row(e, transcripts, git)).collect()
}

/// One sleeping session as a row.
///
/// What the transcript holds is still read — context, model, spend, the last
/// thing it was told — because that is what the user is deciding on when they
/// pick which session to wake. What only a running process can answer (pid,
/// CPU, memory) is empty, which is the honest answer for something that is
/// not running.
fn row(entry: &Saved, transcripts: &mut TranscriptCache, git: &mut GitCache) -> Session {
    let activity = transcripts.activity(&entry.session_id, &entry.cwd);
    let usage = transcripts.usage(&entry.session_id);
    let (repo, branch) = crate::registry::git_info(&entry.cwd);
    let status = crate::registry::repo_root(&entry.cwd).and_then(|root| git.status(&root));
    Session {
        session_id: entry.session_id.clone(),
        // No process: the sampler keys on pid, and nothing is keyed on zero.
        pid: 0,
        proc_start: None,
        name: entry.name.clone().unwrap_or_else(|| "asleep".to_string()),
        cwd: entry.cwd.clone(),
        repo,
        branch,
        git: status,
        version: None,
        state: SessionState::Asleep,
        raw_status: Some("asleep".into()),
        state_since: entry.slept_at,
        // FleetView put it to sleep, so FleetView can wake it.
        ownership: Ownership::Attached,
        source: Source::FleetView,
        // The row is still a background session: it is what it will be again
        // the moment it is woken.
        kind: Some("bg".into()),
        // Deliberately absent: the short id died with the process, and every
        // CLI subcommand that takes one would address nothing.
        job_id: None,
        remote: entry.remote,

        context: activity.as_ref().map(|a| a.context.clone()),
        model: entry
            .model
            .clone()
            .or_else(|| activity.as_ref().and_then(|a| a.model.clone())),
        effort: entry
            .effort
            .clone()
            .or_else(|| activity.as_ref().and_then(|a| a.effort.clone())),
        usage,
        doing: None,
        last_user_message: activity.as_ref().and_then(|a| a.last_user_message.clone()),
        pending_question: None,
        asked_question: false,
        handoff: activity.as_ref().and_then(|a| a.handoff.clone()),
        handoff_done: activity.as_ref().is_some_and(|a| a.handoff_done),

        started_at: None,
        updated_at: entry.slept_at,
        last_activity_at: activity.as_ref().and_then(|a| a.last_activity_at),
    }
}
