//! Sessions that have already run, read off the transcripts on disk.
//!
//! The CLI has no machine-readable list of past conversations, so the list is
//! the transcript tree itself: `~/.claude/projects/<encoded-cwd>/<id>.jsonl`,
//! newest write first. Only each file's head is parsed — the directory it sits
//! in and its first real prompt are all a row needs, and a transcript can be
//! hundreds of megabytes.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::Value;

/// How much of a transcript's head is read to name it. The first user turn is
/// within a few kilobytes of the start in practice; the rest of the window is
/// headroom for a session that opens with a large pasted context.
const HEAD_BYTES: usize = 64 * 1024;

/// How much of the first prompt a row carries. The dialog clips what it shows;
/// this keeps the payload from carrying a whole essay per entry.
const SUMMARY_MAX: usize = 240;

/// How many entries a request gets when it does not say.
const DEFAULT_LIMIT: usize = 120;

/// And the ceiling, whatever it asks for: the heads of a thousand files is a
/// visible pause, and nobody scrolls that far.
const LIMIT_MAX: usize = 400;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    /// The session uuid, which is what `claude --resume` takes.
    pub session_id: String,
    /// Where it ran. A resume starts in the same directory, so an entry
    /// without one is not offered at all.
    pub cwd: String,
    pub branch: Option<String>,
    /// Last write to the transcript, in ms, like the registry's own stamps.
    pub updated_at: i64,
    /// Its first real prompt, clipped; absent when the session never got one.
    pub summary: Option<String>,
}

/// Newest first. A missing or unreadable projects tree reads as no history:
/// this is a convenience list, never something to fail a window over.
pub fn list(limit: usize) -> Vec<HistoryEntry> {
    let limit = if limit == 0 {
        DEFAULT_LIMIT
    } else {
        limit.min(LIMIT_MAX)
    };
    let Some(projects) = crate::registry::claude_home().map(|home| home.join("projects")) else {
        return Vec::new();
    };

    // Stamps first, for every transcript, then the heads of only the newest:
    // metadata is a stat per file, parsing is a read.
    let mut found: Vec<(i64, std::path::PathBuf)> = Vec::new();
    let Ok(dirs) = fs::read_dir(&projects) else {
        return Vec::new();
    };
    for dir in dirs.flatten() {
        let Ok(files) = fs::read_dir(dir.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Some(stamp) = modified_ms(&path) else {
                continue;
            };
            found.push((stamp, path));
        }
    }

    found.sort_unstable_by_key(|(stamp, _)| std::cmp::Reverse(*stamp));
    found
        .into_iter()
        .filter_map(|(stamp, path)| entry(&path, stamp))
        .take(limit)
        .collect()
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_millis() as i64)
}

/// One row, or nothing when the head says too little to resume from: the
/// session id is the file's name, but the directory it ran in is only in the
/// records themselves.
fn entry(path: &Path, updated_at: i64) -> Option<HistoryEntry> {
    let session_id = path.file_stem()?.to_str()?.to_string();
    let head = head(path)?;
    let (cwd, branch, summary) = read_head(&head);
    Some(HistoryEntry {
        session_id,
        cwd: cwd?,
        branch,
        updated_at,
        summary,
    })
}

fn head(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; HEAD_BYTES];
    let read = file.read(&mut buf).ok()?;
    buf.truncate(read);
    let text = String::from_utf8_lossy(&buf).into_owned();
    // The window almost certainly ends mid-record; a half line is not JSON.
    match text.rfind('\n') {
        Some(end) => Some(text[..=end].to_string()),
        None => Some(text),
    }
}

/// Where it ran, on what branch, and what it was first asked to do.
fn read_head(head: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut cwd = None;
    let mut branch = None;
    let mut summary = None;
    for line in head.lines() {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if cwd.is_none() {
            cwd = rec
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        if branch.is_none() {
            branch = rec
                .get("gitBranch")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "HEAD")
                .map(str::to_string);
        }
        if summary.is_none() {
            summary = prompt(&rec);
        }
        if cwd.is_some() && branch.is_some() && summary.is_some() {
            break;
        }
    }
    (cwd, branch, summary)
}

/// The text of a user turn, if this record is one the user actually typed.
///
/// A transcript opens with bookkeeping the user never wrote — the caveat
/// banner, a slash command's echo, a sidechain's own prompt — and a row named
/// after any of those says nothing about the session.
fn prompt(rec: &Value) -> Option<String> {
    if rec.get("type").and_then(Value::as_str) != Some("user") {
        return None;
    }
    if rec.get("isMeta").and_then(Value::as_bool) == Some(true)
        || rec.get("isSidechain").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let content = rec.get("message")?.get("content")?;
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .find_map(|block| block.get("text").and_then(Value::as_str))
            .map(str::to_string)?,
        _ => return None,
    };
    let trimmed = text.trim();
    if trimmed.is_empty() || is_machinery(trimmed) {
        return None;
    }
    Some(clip(trimmed, SUMMARY_MAX))
}

/// Turns written by the harness rather than by the user.
fn is_machinery(text: &str) -> bool {
    const TAGS: [&str; 5] = [
        "<local-command",
        "<command-name>",
        "<command-message>",
        "<system-reminder>",
        "<user-prompt-submit-hook>",
    ];
    TAGS.iter().any(|tag| text.starts_with(tag))
        || text.starts_with("Caveat:")
        // A tool result returned as a user turn, not a prompt.
        || text.starts_with("[Request interrupted")
}

/// Clipped on a character boundary, with an ellipsis so the cut is visible.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let kept: String = s.chars().take(max).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAVEAT: &str = r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>x</local-command-caveat>"},"cwd":"C:\\Projeler\\fleetview","gitBranch":"main"}"#;
    const SLASH: &str = r#"{"type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>"}}"#;
    const REAL: &str = r#"{"type":"user","message":{"role":"user","content":"add a history list next to new session"}}"#;

    #[test]
    fn the_first_typed_turn_names_the_session() {
        let head = format!("{CAVEAT}\n{SLASH}\n{REAL}\n");
        let (cwd, branch, summary) = read_head(&head);
        assert_eq!(cwd.as_deref(), Some("C:\\Projeler\\fleetview"));
        assert_eq!(branch.as_deref(), Some("main"));
        assert_eq!(
            summary.as_deref(),
            Some("add a history list next to new session")
        );
    }

    #[test]
    fn a_transcript_of_nothing_but_machinery_has_no_summary() {
        let (_, _, summary) = read_head(&format!("{CAVEAT}\n{SLASH}\n"));
        assert!(summary.is_none());
    }

    #[test]
    fn a_detached_head_is_not_a_branch() {
        let line = r#"{"type":"mode","cwd":"/tmp/x","gitBranch":"HEAD"}"#;
        let (cwd, branch, _) = read_head(line);
        assert_eq!(cwd.as_deref(), Some("/tmp/x"));
        assert!(branch.is_none());
    }

    #[test]
    fn a_block_list_is_read_as_its_text() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"type":"image"},{"type":"text","text":"ship it"}]}}"#;
        let (_, _, summary) = read_head(line);
        assert_eq!(summary.as_deref(), Some("ship it"));
    }

    #[test]
    fn a_long_prompt_is_clipped() {
        let long = "x".repeat(SUMMARY_MAX + 10);
        assert_eq!(clip(&long, SUMMARY_MAX).chars().count(), SUMMARY_MAX + 1);
    }
}
