//! The one-shot session snapshot: what the fleet looked like when the user
//! last pressed Save, so the next run can bring the same work back.
//!
//! Written to disk the moment it is armed rather than on the way out, because
//! the machine may never get as far as a clean exit: a power cut, a forced
//! reboot, or a crash all leave the sessions gone and the snapshot intact.
//! A clean exit refreshes it first, so what comes back is the fleet as it was
//! at that point and not as it was when the button was pressed.
//!
//! The snapshot is consumed on read ([`take`]): "save once, restore once" is
//! what the button promises, and a file left behind would keep resurrecting
//! sessions the user has since finished with.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::Session;

const FILE: &str = "restore.json";

/// One background session, in the terms `claude --bg --resume` needs to bring
/// it back. The conversation itself lives in its transcript; this is only the
/// handful of flags the spawn would otherwise lose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    /// The session uuid, which is what `--resume` takes. The job id is not
    /// stable across a restart, so it is not what the snapshot is keyed by.
    pub session_id: String,
    /// The short id, kept only so a clean exit can stop this session.
    #[serde(default)]
    pub job_id: Option<String>,
    pub cwd: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub remote: bool,
    /// When the session was put to sleep, in Unix seconds. Only the sleeping
    /// store sets it; a restore snapshot leaves it empty.
    #[serde(default)]
    pub slept_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    /// False once the snapshot has been used or stood down. The file is
    /// removed in that case, so a stored `false` only ever comes from a file
    /// written by a build that kept one.
    pub armed: bool,
    /// Unix seconds, for the button's tooltip.
    pub saved_at: i64,
    pub sessions: Vec<Saved>,
}

fn path() -> Option<PathBuf> {
    crate::paths::state_dir().map(|dir| dir.join(FILE))
}

/// Everything the snapshot can bring back: the background sessions, which are
/// the only ones FleetView can respawn. An interactive session belongs to the
/// terminal that started it and is not ours to recreate.
pub fn snapshot_of(sessions: &[Session]) -> Vec<Saved> {
    sessions
        .iter()
        .filter(|s| is_background(s))
        .map(|s| Saved {
            session_id: s.session_id.clone(),
            job_id: s.job_id.clone(),
            cwd: s.cwd.clone(),
            name: Some(s.name.clone()).filter(|n| !n.trim().is_empty()),
            model: s.model.clone(),
            effort: s.effort.clone(),
            remote: s.remote,
            slept_at: None,
        })
        .collect()
}

/// The same test the panel applies: a job id and a `bg`-ish kind. Both the
/// registry's `bg` and the CLI's `background` count.
fn is_background(s: &Session) -> bool {
    let kind = s.kind.as_deref().unwrap_or("").to_ascii_lowercase();
    s.job_id.is_some() && (kind == "bg" || kind.contains("background"))
}

/// What is stored, or an unarmed snapshot when there is nothing — or when what
/// is there cannot be read. A corrupt file must not stop the panel starting,
/// and "restore nothing" is the safe way to fail.
pub fn load() -> Snapshot {
    let Some(file) = path() else {
        return Snapshot::default();
    };
    fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Snapshot>(&text).ok())
        .unwrap_or_default()
}

/// Arms the snapshot over whatever was stored before. Written through a
/// temporary file in the same directory, so a crash mid-write leaves the
/// previous snapshot rather than a truncated one.
pub fn save(sessions: Vec<Saved>) -> Result<Snapshot, String> {
    let snapshot = Snapshot {
        armed: true,
        saved_at: now(),
        sessions,
    };
    let target = path().ok_or_else(|| "no state directory".to_string())?;
    let text = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
    let temp = target.with_extension("json.tmp");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    fs::rename(&temp, &target).map_err(|e| e.to_string())?;
    Ok(snapshot)
}

/// Stands the snapshot down. Removing the file is the whole of it: a missing
/// file and an unarmed one mean the same thing.
pub fn clear() {
    if let Some(file) = path() {
        let _ = fs::remove_file(file);
    }
}

/// Reads the snapshot and clears it in one go — the restore is one-shot, and a
/// second run must not repeat it even if this one failed halfway.
pub fn take() -> Snapshot {
    let snapshot = load();
    if snapshot.armed {
        clear();
    }
    snapshot
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
