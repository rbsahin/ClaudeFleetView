//! Reading what a session is actually doing.
//!
//! Each session appends to `~/.claude/projects/<encoded-cwd>/<id>.jsonl`.
//! Only the tail is read: the window below is enough to hold the current turn,
//! and a file that has not grown since the last read is not reopened at all.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much of the end of a transcript to parse, in steps.
///
/// The first step is the usual case: a turn with large tool results can
/// exceed it, and the fields that matter are rewritten on every assistant
/// message, so the next one recovers them.
///
/// The steps exist because a single record can be larger than the window on
/// its own. Claude Code writes `attachment` records of a few hundred
/// kilobytes, and one of those landing after the session's last message put
/// every field this parse reads out of view - the handoff with it, which left
/// an armed session sitting idle with nothing to carry it on, the one moment
/// it had to work. So the window grows until it holds an assistant record.
/// The last step is the cap: a transcript whose newest message is megabytes
/// back has nothing to say about what the session is doing now either.
const TAIL_STEPS: [u64; 3] = [96 * 1024, 768 * 1024, 6 * 1024 * 1024];

/// What a widened read is looking for. Matched as text, before any parsing:
/// the only question is whether this window is worth folding or whether to
/// reach further back.
const ASSISTANT_RECORD: &str = "\"type\":\"assistant\"";

/// Context window sizes to choose between, smallest first. Nothing on disk
/// records the window a session was started with, so it is inferred from how
/// much context the session has actually used: the smallest size that still
/// fits. A session is therefore shown against the smaller window until it
/// grows past it.
const WINDOW_TIERS: [u64; 2] = [200_000, 1_000_000];

/// How far back the first pass over a transcript reads when the file is
/// already large. Everything older than this is not counted, and the row says
/// so: a 400 MB transcript is not worth a cold read to put a dollar sign on.
const USAGE_SCAN_CAP: u64 = 64 * 1024 * 1024;

/// How often the usage file is rewritten, at most. The totals change on every
/// scan; the disk does not need to hear about each one.
const FLUSH_EVERY: Duration = Duration::from_secs(10);

/// Usage records kept in the file. Beyond this the oldest are dropped: the
/// file is a cache, and a dead session's totals are of no use to anyone.
const USAGE_KEEP: usize = 400;

/// How much of a summary is kept — a tool's target as well as the session's
/// own last answer. Both are carried whole, newlines and all: the cell shows
/// one line, the selected row and the tooltip show the rest, and cutting to
/// the first line left the useful half of a heredoc on the floor. The cap is
/// only here to keep a runaway line out of the payload.
const TEXT_MAX: usize = 2000;

/// The handoff a supervised session writes before it stops: everything a
/// session with no memory needs to pick the work up again. FleetView types it
/// back in after `/clear`, so it is collapsed to one line and kept short.
const HANDOFF_OPEN: &str = "<<<FLEETVIEW-CONTINUE";
const HANDOFF_CLOSE: &str = "FLEETVIEW-CONTINUE>>>";
const HANDOFF_DONE: &str = "<<<FLEETVIEW-DONE>>>";
const HANDOFF_MAX: usize = 900;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    pub tokens: u64,
    pub input: u64,
    pub cache_read: u64,
    pub cache_create: u64,
    pub window_limit: u64,
}

/// What one model cost a session, in tokens. Kept per model - and per speed,
/// since fast mode is priced differently - because a session that switched
/// models cannot be priced at one rate.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelUsage {
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// Cache writes at the 5-minute rate and at the 1-hour rate, which costs
    /// more. The transcript breaks the two down, so the price can too.
    pub cache_write5m: u64,
    pub cache_write1h: u64,
}

/// A session's cumulative usage, accumulated forward rather than recomputed:
/// the transcript only ever grows, so each pass reads the bytes that are new.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    /// Keyed by model id, with `#fast` appended where the response was billed
    /// at fast-mode rates.
    pub by_model: HashMap<String, ModelUsage>,
    /// Set when the first pass had to start mid-file: the totals are a floor,
    /// not the whole session.
    pub partial: bool,
    /// Byte offset the next pass starts from - always at a record boundary.
    pub offset: u64,
    /// Id of the last response counted. Claude Code writes one record per
    /// content block and repeats the whole response's usage on each, so
    /// without this a two-block answer would be billed twice.
    pub last_message: Option<String>,
    /// Unix seconds, for pruning the file.
    pub seen_at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub context: Context,
    pub model: Option<String>,
    /// The reasoning effort the session is running at, as the transcript
    /// records it on every assistant message — a per-turn override wins.
    pub effort: Option<String>,
    /// Rendered summary of the current tool call, e.g. `Bash: npm test`.
    pub doing: Option<String>,
    pub last_user_message: Option<String>,
    /// Set when the session asked a question and nothing has answered it.
    pub pending_question: Option<String>,
    /// The last thing the session said was a question, asked in prose. No
    /// tool is involved, so nothing else records it, and a session that has
    /// asked one is as stopped as one holding up a permission prompt.
    pub asked_question: bool,
    /// A tool call with no result yet — the session is either running it or
    /// waiting for the user to allow it.
    pub pending_tool: bool,
    /// The brief the session left for its own next run, with the markers
    /// stripped. Present only while it is the last thing it said.
    pub handoff: Option<String>,
    /// The session reported the whole job finished, so nothing should carry
    /// it any further.
    pub handoff_done: bool,
    pub last_activity_at: Option<i64>,
}

#[derive(Default)]
pub struct TranscriptCache {
    paths: HashMap<String, PathBuf>,
    /// sessionId -> (file length at last read, parsed result)
    seen: HashMap<String, (u64, Activity)>,
    /// sessionId -> cumulative usage, carried across restarts on disk.
    usage: HashMap<String, Usage>,
    usage_loaded: bool,
    dirty: bool,
    flushed: Option<Instant>,
}

/// How much of a transcript is read back for the reader. A long-running
/// session's file runs to tens of megabytes; the end of it is the part
/// somebody is looking for, and the start is one `--resume` away.
const READBACK_BYTES: u64 = 2 * 1024 * 1024;

/// And how much of what that holds is rendered. The report strip is for
/// reading, not for archiving.
const READBACK_CHARS: usize = 60_000;

impl TranscriptCache {
    /// The conversation itself, rendered for reading.
    ///
    /// Read straight off the transcript rather than through `claude logs`:
    /// that subcommand takes the short job id, which a stopped session no
    /// longer has, and this is for exactly the session that has stopped.
    ///
    /// `None` only when the transcript cannot be found at all; a file that is
    /// there but holds nothing renders as an empty string, which the caller
    /// reports as "nothing recorded yet".
    pub fn conversation(&mut self, session_id: &str, cwd: &str) -> Option<String> {
        let path = self.resolve(session_id, cwd)?;
        let (text, clipped) = read_tail(&path, READBACK_BYTES)?;
        Some(render_conversation(&text, clipped))
    }

    pub fn activity(&mut self, session_id: &str, cwd: &str) -> Option<Activity> {
        let path = self.resolve(session_id, cwd)?;
        let len = fs::metadata(&path).ok()?.len();

        if let Some((seen_len, activity)) = self.seen.get(session_id) {
            if *seen_len == len {
                return Some(activity.clone());
            }
        }

        // Counted before the tail is parsed, and whatever the parse makes of
        // it: the two read the same file for different reasons, and a turn
        // this build cannot summarise was still paid for.
        self.accumulate(session_id, &path, len);

        // Only the last 96 KB is parsed, so a turn with large tool results can
        // push the fields that were read off the top of the window. What the
        // window no longer shows has not stopped being true, so the previous
        // answer is carried forward rather than blanking the row; a parse that
        // failed outright is the same case.
        let previous = self.seen.get(session_id).map(|(_, a)| a.clone());
        let mut activity = match parse_tail(&path) {
            Some(parsed) => parsed,
            None => previous.clone().unwrap_or_default(),
        };
        if let Some(previous) = previous {
            carry_forward(&mut activity, &previous);
        }

        self.seen
            .insert(session_id.to_string(), (len, activity.clone()));
        Some(activity)
    }

    /// A session's cumulative usage, or `None` before anything has been
    /// counted - an empty row reads better than a confident zero.
    pub fn usage(&self, session_id: &str) -> Option<Usage> {
        let usage = self.usage.get(session_id)?;
        if usage.by_model.is_empty() {
            return None;
        }
        Some(usage.clone())
    }

    /// Folds the bytes added since the last pass into the session's totals.
    ///
    /// Nothing is re-read: the offset is kept at a record boundary, so a
    /// growing transcript costs one read of the new tail per scan. A file that
    /// shrank was replaced, and starts over.
    fn accumulate(&mut self, session_id: &str, path: &PathBuf, len: u64) {
        self.load_usage();
        let entry = self.usage.entry(session_id.to_string()).or_default();
        if entry.offset > len {
            *entry = Usage::default();
        }
        if entry.offset == len {
            return;
        }

        // A cold read of a huge transcript is skipped past rather than paid
        // for; the row shows the totals as partial.
        let mut start = entry.offset;
        let mut mid_record = false;
        if start == 0 && len > USAGE_SCAN_CAP {
            start = len - USAGE_SCAN_CAP;
            mid_record = true;
            entry.partial = true;
        }

        let Ok(mut file) = fs::File::open(path) else {
            return;
        };
        if file.seek(SeekFrom::Start(start)).is_err() {
            return;
        }
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err() {
            return;
        }

        // Whole records only. The offset stops at the last newline, so a
        // record still being written is read again on the next pass - and the
        // count is taken in bytes, not in characters, so a lossy decode cannot
        // shift it.
        let Some(last) = buf.iter().rposition(|b| *b == b'\n') else {
            return;
        };
        let consumed = last + 1;
        let mut slice = &buf[..consumed];
        if mid_record {
            match slice.iter().position(|b| *b == b'\n') {
                Some(i) => slice = &slice[i + 1..],
                None => return,
            }
        }

        for line in String::from_utf8_lossy(slice).lines() {
            count_line(entry, line);
        }

        entry.offset = start + consumed as u64;
        entry.seen_at = now_secs();
        self.dirty = true;
    }

    fn load_usage(&mut self) {
        if self.usage_loaded {
            return;
        }
        self.usage_loaded = true;
        let Some(path) = usage_path() else { return };
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        if let Ok(stored) = serde_json::from_str::<HashMap<String, Usage>>(&text) {
            self.usage = stored;
        }
    }

    /// Writes the usage cache back, at most every [`FLUSH_EVERY`]. Without the
    /// file every restart would re-read every transcript from the top.
    pub fn flush(&mut self, force: bool) {
        if !self.dirty {
            return;
        }
        if !force {
            if let Some(at) = self.flushed {
                if at.elapsed() < FLUSH_EVERY {
                    return;
                }
            }
        }
        let Some(path) = usage_path() else { return };

        if self.usage.len() > USAGE_KEEP {
            let mut ages: Vec<(String, i64)> = self
                .usage
                .iter()
                .map(|(id, u)| (id.clone(), u.seen_at))
                .collect();
            ages.sort_by_key(|(_, at)| *at);
            let excess = self.usage.len() - USAGE_KEEP;
            for (id, _) in ages.iter().take(excess) {
                self.usage.remove(id);
            }
        }

        let Ok(json) = serde_json::to_string(&self.usage) else {
            return;
        };
        let temp = path.with_extension("json.tmp");
        if fs::write(&temp, json).is_ok() && fs::rename(&temp, &path).is_ok() {
            self.dirty = false;
            self.flushed = Some(Instant::now());
        }
    }

    /// Finds the transcript, preferring the encoded-path convention and
    /// falling back to a scan — the encoding is not documented, and a wrong
    /// guess should cost a directory listing, not the column.
    fn resolve(&mut self, session_id: &str, cwd: &str) -> Option<PathBuf> {
        if let Some(p) = self.paths.get(session_id) {
            if p.exists() {
                return Some(p.clone());
            }
            self.paths.remove(session_id);
        }

        let projects = crate::registry::claude_home()?.join("projects");
        let file = format!("{session_id}.jsonl");

        let guess = projects.join(encode_cwd(cwd)).join(&file);
        if guess.exists() {
            self.paths.insert(session_id.to_string(), guess.clone());
            return Some(guess);
        }

        for entry in fs::read_dir(&projects).ok()?.flatten() {
            let candidate = entry.path().join(&file);
            if candidate.exists() {
                self.paths.insert(session_id.to_string(), candidate.clone());
                return Some(candidate);
            }
        }
        None
    }
}

/// `C:\Users\me\code\app` becomes `C--Users-me-code-app`.
fn encode_cwd(cwd: &str) -> String {
    cwd.chars()
        .map(|c| match c {
            ':' | '\\' | '/' | '.' | ' ' => '-',
            other => other,
        })
        .collect()
}

/// Fills in what this pass could not see from what the last one did.
///
/// Only fields that describe a standing fact — what the session is on, which
/// model, how much context — are carried. Nothing that means "right now" is:
/// a pending question that has been answered must go, and an open tool call
/// that has closed must not be reported as still running.
fn carry_forward(fresh: &mut Activity, previous: &Activity) {
    if fresh.doing.is_none() {
        fresh.doing = previous.doing.clone();
    }
    if fresh.model.is_none() {
        fresh.model = previous.model.clone();
    }
    if fresh.effort.is_none() {
        fresh.effort = previous.effort.clone();
    }
    if fresh.last_user_message.is_none() {
        fresh.last_user_message = previous.last_user_message.clone();
    }
    if fresh.last_activity_at.is_none() {
        fresh.last_activity_at = previous.last_activity_at;
    }
    // The context is a running total, never a decreasing one within a
    // session: a window with no usage record in it says nothing, not zero.
    if fresh.context.tokens == 0 {
        fresh.context = previous.context.clone();
    }
}

/// The last complete handoff block in a message, as a single line. An
/// unterminated block is ignored: half a brief is worse than none.
fn read_handoff(text: &str) -> Option<String> {
    let open = text.rfind(HANDOFF_OPEN)? + HANDOFF_OPEN.len();
    let rest = &text[open..];
    let close = rest.find(HANDOFF_CLOSE)?;
    let body = rest[..close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let body = body.trim().to_string();
    if body.is_empty() {
        return None;
    }
    Some(clip(&body, HANDOFF_MAX))
}

/// Whether the session signed off, as opposed to telling its successor how
/// to. `<<<FLEETVIEW-DONE>>>` counts only outside a handoff block: a brief
/// routinely ends with "say the date, then emit the done marker", and reading
/// that mention as this session's own sign-off disarmed the loop at the first
/// handoff - the one moment it had to carry.
/// Whether a message ends on a question put to the user.
///
/// The same rule the panel's `looksLikeQuestion` applies, and for the same
/// reason: a session that signed off by asking something is waiting on a
/// person, and nothing else in the record says so — no tool was called, so
/// there is no pending question and no stalled tool to read. A handoff block
/// ends on its closing marker, so a brief is never mistaken for a question.
fn ends_on_a_question(text: &str) -> bool {
    let Some(last) = text.lines().map(str::trim).rfind(|l| !l.is_empty()) else {
        return false;
    };
    // Trailing emphasis, quotes and brackets are punctuation, not an answer.
    let tail = last.trim_end_matches(['*', '_', '"', '\'', '`', ')', ']']);
    tail.ends_with('?') || tail.ends_with('？')
}

fn says_done(text: &str) -> bool {
    let mut rest = text;
    loop {
        let Some(open) = rest.find(HANDOFF_OPEN) else {
            return rest.contains(HANDOFF_DONE);
        };
        if rest[..open].contains(HANDOFF_DONE) {
            return true;
        }
        let after = &rest[open + HANDOFF_OPEN.len()..];
        // An unterminated block swallows the rest of the message, exactly as
        // `read_handoff` ignores it: half a brief is not a sign-off either.
        let Some(close) = after.find(HANDOFF_CLOSE) else {
            return false;
        };
        rest = &after[close + HANDOFF_CLOSE.len()..];
    }
}

fn usage_path() -> Option<PathBuf> {
    crate::paths::state_file("usage.json", ".fleetview-usage.json")
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Adds one record's usage to the running totals, if it has any.
fn count_line(entry: &mut Usage, line: &str) {
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let Ok(rec) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if rec.get("type").and_then(Value::as_str) != Some("assistant") {
        return;
    }
    let msg = &rec["message"];
    let Some(usage) = msg.get("usage") else {
        return;
    };

    // One response, however many records it was written as.
    let id = msg.get("id").and_then(Value::as_str);
    if id.is_some() && id.map(str::to_string) == entry.last_message {
        return;
    }
    entry.last_message = id.map(str::to_string);

    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let key = if usage.get("speed").and_then(Value::as_str) == Some("fast") {
        format!("{model}#fast")
    } else {
        model.to_string()
    };
    let totals = entry.by_model.entry(key).or_default();
    let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);

    totals.requests += 1;
    totals.input += n("input_tokens");
    totals.output += n("output_tokens");
    totals.cache_read += n("cache_read_input_tokens");

    // The per-TTL breakdown is what the two write rates need; a build that
    // does not write it is counted at the cheaper rate rather than guessed at.
    let split = usage.get("cache_creation");
    let ttl = |k: &str| {
        split
            .and_then(|c| c.get(k))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let w5 = ttl("ephemeral_5m_input_tokens");
    let w1 = ttl("ephemeral_1h_input_tokens");
    if w5 + w1 > 0 {
        totals.cache_write5m += w5;
        totals.cache_write1h += w1;
    } else {
        totals.cache_write5m += n("cache_creation_input_tokens");
    }
}

fn parse_tail(path: &PathBuf) -> Option<Activity> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let last = TAIL_STEPS.len() - 1;

    for (step, bytes) in TAIL_STEPS.iter().enumerate() {
        let start = len.saturating_sub(*bytes);
        file.seek(SeekFrom::Start(start)).ok()?;

        let mut buf = Vec::with_capacity((len - start) as usize);
        file.read_to_end(&mut buf).ok()?;

        // A mid-record start would not parse; drop everything before the
        // first newline unless the read began at the top of the file.
        let text = String::from_utf8_lossy(&buf);
        let body = if start == 0 {
            text.as_ref()
        } else {
            match text.find('\n') {
                Some(first) => &text[first + 1..],
                // One record, longer than the window, and not even its
                // start: there is nothing here to parse at any price.
                None => "",
            }
        };

        // A wider read is worth it only while there is more file behind this
        // window and nothing in it that the row is drawn from.
        if start == 0 || step == last || body.contains(ASSISTANT_RECORD) {
            return Some(fold(body));
        }
    }

    None
}

fn fold(body: &str) -> Activity {
    let mut activity = Activity::default();
    // Open tool calls, in the order they were issued: (id, name, target).
    let mut open_tools: Vec<(String, String, Option<String>)> = Vec::new();
    let mut last_text: Option<String> = None;

    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            continue;
        };

        match rec.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let msg = &rec["message"];
                if let Some(usage) = msg.get("usage") {
                    activity.context = read_usage(usage, msg.get("model").and_then(Value::as_str));
                }
                if let Some(model) = msg.get("model").and_then(Value::as_str) {
                    activity.model = Some(model.to_string());
                }
                // Effort sits on the record, not on the message, and is absent
                // on a build that did not write it: the column stays empty
                // rather than the row losing its model.
                if let Some(effort) = rec
                    .get("perTurnEffort")
                    .and_then(Value::as_str)
                    .or_else(|| rec.get("effort").and_then(Value::as_str))
                {
                    activity.effort = Some(effort.to_string());
                }
                if let Some(ts) = timestamp(&rec) {
                    activity.last_activity_at = Some(ts);
                }
                for block in msg["content"].as_array().into_iter().flatten() {
                    match block.get("type").and_then(Value::as_str) {
                        Some("tool_use") => {
                            let id = block["id"].as_str().unwrap_or_default().to_string();
                            let name = block["name"].as_str().unwrap_or("tool").to_string();
                            let target = tool_target(&name, &block["input"]);
                            if name == "AskUserQuestion" {
                                activity.pending_question =
                                    first_question(&block["input"]).or_else(|| target.clone());
                            }
                            open_tools.push((id, name, target));
                        }
                        Some("text") => {
                            if let Some(t) = block["text"].as_str() {
                                let t = t.trim();
                                if !t.is_empty() {
                                    last_text = Some(t.to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                if let Some(ts) = timestamp(&rec) {
                    activity.last_activity_at = Some(ts);
                }
                let content = &rec["message"]["content"];
                if let Some(text) = content.as_str() {
                    activity.last_user_message = Some(clip(text, 160));
                } else {
                    for block in content.as_array().into_iter().flatten() {
                        match block.get("type").and_then(Value::as_str) {
                            Some("tool_result") => {
                                if let Some(id) = block["tool_use_id"].as_str() {
                                    open_tools.retain(|(open, _, _)| open != id);
                                    // An answer closes the question too.
                                    activity.pending_question = None;
                                }
                            }
                            Some("text") => {
                                if let Some(t) = block["text"].as_str() {
                                    activity.last_user_message = Some(clip(t, 160));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // Read before `last_text` is consumed below, and from the text itself
    // rather than from the summary: the summary is clipped for the cell, and
    // the handoff sits at the end of a message.
    if let Some(text) = last_text.as_deref() {
        activity.handoff_done = says_done(text);
        activity.handoff = read_handoff(text);
    }

    // Read while `last_text` is still here, and only when no tool is open:
    // a question in the middle of a turn is rhetoric, one at the end of it
    // is the turn's last word.
    activity.asked_question =
        open_tools.is_empty() && last_text.as_deref().is_some_and(ends_on_a_question);

    activity.pending_tool = !open_tools.is_empty();
    activity.doing = match open_tools.last() {
        Some((_, name, target)) => Some(render(name, target.as_deref())),
        None => last_text.map(|t| clip(&t, TEXT_MAX)),
    };
    if open_tools.is_empty() {
        activity.pending_question = None;
    }
    activity
}

fn read_usage(usage: &Value, model: Option<&str>) -> Context {
    let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
    let input = n("input_tokens");
    let cache_read = n("cache_read_input_tokens");
    let cache_create = n("cache_creation_input_tokens");
    let tokens = input + cache_read + cache_create;
    Context {
        tokens,
        input,
        cache_read,
        cache_create,
        window_limit: window_for(model, tokens),
    }
}

fn window_for(model: Option<&str>, tokens: u64) -> u64 {
    if model.is_some_and(|m| m.contains("[1m]")) {
        return 1_000_000;
    }
    *WINDOW_TIERS
        .iter()
        .find(|tier| tokens <= **tier)
        .unwrap_or(WINDOW_TIERS.last().expect("tiers are not empty"))
}

/// Parses `2026-12-04T17:10:03.123Z` into epoch milliseconds, without pulling
/// in a date crate for the one format that appears here.
fn timestamp(rec: &Value) -> Option<i64> {
    let raw = rec.get("timestamp")?.as_str()?;
    let (date, rest) = raw.split_once('T')?;
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: i64 = d.next()?.parse().ok()?;
    let da: i64 = d.next()?.parse().ok()?;

    let time = rest.trim_end_matches('Z');
    let mut t = time.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next()?.parse().ok()?;
    let s: f64 = t.next()?.parse().ok()?;

    let days = days_from_civil(y, mo, da);
    Some((days * 86_400 + h * 3600 + mi * 60 + s as i64) * 1000)
}

/// Howard Hinnant's days_from_civil.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The one field of a tool's input that says what it is working on.
fn tool_target(name: &str, input: &Value) -> Option<String> {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    let target = match name {
        "Bash" | "PowerShell" => s("command").or_else(|| s("description")),
        "Read" | "Edit" | "Write" | "NotebookEdit" => s("file_path").map(short_path),
        "Grep" | "Glob" => s("pattern"),
        "Task" | "Agent" => s("description"),
        "WebFetch" => s("url"),
        "WebSearch" => s("query"),
        "Skill" => s("skill"),
        _ => s("description")
            .or_else(|| s("file_path").map(short_path))
            .or_else(|| s("command"))
            .or_else(|| s("query")),
    };
    target.map(|t| clip(&t, TEXT_MAX))
}

fn first_question(input: &Value) -> Option<String> {
    let q = input.get("questions")?.as_array()?.first()?;
    q.get("question")
        .or_else(|| q.get("header"))?
        .as_str()
        .map(|s| clip(s, 120))
}

/// Keeps the last two path segments: enough to recognise a file, short enough
/// for a table cell.
fn short_path(path: String) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    match parts.len() {
        0 => path,
        1 => parts[0].to_string(),
        n => format!("{}/{}", parts[n - 2], parts[n - 1]),
    }
}

fn render(name: &str, target: Option<&str>) -> String {
    match target {
        Some(t) if !t.is_empty() => format!("{name}: {t}"),
        _ => name.to_string(),
    }
}

/// The last `want` bytes of a file, and whether anything was left in front of
/// them. A cut lands mid-line and mid-character: the first partial line is
/// dropped rather than parsed, and the bytes are decoded lossily so a cut
/// through a multi-byte character costs that character and nothing else.
fn read_tail(path: &std::path::Path, want: u64) -> Option<(String, bool)> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let from = len.saturating_sub(want);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if from == 0 {
        return Some((text, false));
    }
    let rest = match text.find('\n') {
        Some(at) => text[at + 1..].to_string(),
        None => String::new(),
    };
    Some((rest, true))
}

/// One JSONL transcript as a conversation.
///
/// Only what a person said and what the session said back, plus a line per
/// tool call so the gaps are not silent. Tool results are left out: they are
/// the bulk of the file and the least of what is being looked for.
fn render_conversation(jsonl: &str, clipped: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in jsonl.lines() {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match rec.get("type").and_then(Value::as_str) {
            Some("user") => {
                if let Some(text) = message_text(&rec["message"]["content"]) {
                    out.push(format!("You:\n{text}"));
                }
            }
            Some("assistant") => {
                let content = &rec["message"]["content"];
                if let Some(text) = message_text(content) {
                    out.push(format!("Claude:\n{text}"));
                }
                for block in content.as_array().into_iter().flatten() {
                    if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                        continue;
                    }
                    let name = block["name"].as_str().unwrap_or("tool");
                    match tool_target(name, &block["input"]) {
                        Some(target) => out.push(format!("  \u{2192} {name} {target}")),
                        None => out.push(format!("  \u{2192} {name}")),
                    }
                }
            }
            _ => {}
        }
    }

    let mut text = out.join("\n\n");
    // Trimmed from the front: the end is the recent half of the conversation,
    // which is what the reader wants on screen first.
    let mut cut = clipped;
    if text.chars().count() > READBACK_CHARS {
        let skip = text.chars().count() - READBACK_CHARS;
        text = text.chars().skip(skip).collect();
        cut = true;
    }
    if cut {
        format!("[earlier turns not shown]\n\n{text}")
    } else {
        text
    }
}

/// The readable text of one message, whether the content is a bare string or
/// a list of blocks. A message that is only a tool result renders as nothing,
/// which drops it from the conversation.
fn message_text(content: &Value) -> Option<String> {
    if let Some(text) = content.as_str() {
        let text = text.trim();
        return (!text.is_empty()).then(|| text.to_string());
    }
    let mut parts: Vec<String> = Vec::new();
    for block in content.as_array().into_iter().flatten() {
        if block.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        if let Some(text) = block["text"].as_str() {
            let text = text.trim();
            if !text.is_empty() {
                parts.push(text.to_string());
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let kept: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}

#[cfg(test)]
mod tail_tests {
    use super::parse_tail;
    use std::fs;
    use std::path::PathBuf;

    fn scratch(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "fleetview-tail-{}-{}.jsonl",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_file(&path);
        path
    }

    fn assistant(text: &str) -> String {
        format!(
            "{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":{}}}]}}}}",
            serde_json::to_string(text).unwrap()
        )
    }

    /// The failure this guards against: a session wrote its handoff, Claude
    /// Code appended an attachment record larger than the first window, and
    /// the row went blank - so the auto-continue loop had nothing to carry on
    /// with and an armed session simply sat there.
    #[test]
    fn an_oversized_record_does_not_hide_the_handoff() {
        let path = scratch("oversized");
        let filler = "x".repeat(200 * 1024);
        let body = format!(
            "{}
{}
{{\"type\":\"attachment\",\"attachment\":{}}}
{{\"type\":\"mode\",\"mode\":\"default\"}}
",
            assistant("Phase 1 is done."),
            assistant(
                "Stopping here.

<<<FLEETVIEW-CONTINUE
Read PLAN.md, then start phase 2.
FLEETVIEW-CONTINUE>>>"
            ),
            serde_json::to_string(&filler).unwrap()
        );
        fs::write(&path, body).unwrap();

        let activity = parse_tail(&path).expect("a tail to parse");
        let _ = fs::remove_file(&path);
        assert_eq!(
            activity.handoff.as_deref(),
            Some("Read PLAN.md, then start phase 2.")
        );
    }

    /// And the ordinary case still reads only the first window: a transcript
    /// with an assistant record close to the end is not re-read.
    #[test]
    fn a_recent_message_is_read_from_the_first_window() {
        let path = scratch("recent");
        fs::write(
            &path,
            format!(
                "{}
",
                assistant("Working on it.")
            ),
        )
        .unwrap();

        let activity = parse_tail(&path).expect("a tail to parse");
        let _ = fs::remove_file(&path);
        assert_eq!(activity.doing.as_deref(), Some("Working on it."));
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::{ends_on_a_question, read_handoff, says_done};

    #[test]
    fn a_message_that_ends_on_a_question_is_one() {
        assert!(ends_on_a_question("Red or blue?"));
        // Trailing emphasis still reads as a question, and so does the
        // full-width mark a session writing CJK would use.
        assert!(ends_on_a_question(
            "I need a decision.\n\n**Which branch?**"
        ));
        assert!(ends_on_a_question("\u{4f55}\u{ff1f}"));
        // A question earlier in the message is not the message's last word.
        assert!(!ends_on_a_question("Which branch? I used main."));
        assert!(!ends_on_a_question("Done."));
        assert!(!ends_on_a_question(""));
    }

    #[test]
    fn the_block_is_read_as_one_line() {
        let text = concat!(
            "Phase 2 is done.\n\n",
            "<<<FLEETVIEW-CONTINUE\n",
            "Read PLAN.md and progress.md.\n",
            "Start phase 3: the export path.\n",
            "FLEETVIEW-CONTINUE>>>\n"
        );
        assert_eq!(
            read_handoff(text).as_deref(),
            Some("Read PLAN.md and progress.md. Start phase 3: the export path.")
        );
    }

    /// Typing half a brief back into a cleared session is worse than typing
    /// the fallback prompt, so an unterminated block is not one.
    #[test]
    fn an_unterminated_block_is_not_a_handoff() {
        assert!(read_handoff("<<<FLEETVIEW-CONTINUE\nstill writing").is_none());
        assert!(read_handoff("no markers here").is_none());
    }

    /// The protocol is quoted while it is being explained; what counts is the
    /// last block in the message.
    #[test]
    fn the_last_block_wins() {
        let text = concat!(
            "<<<FLEETVIEW-CONTINUE\nold brief\nFLEETVIEW-CONTINUE>>>\n",
            "<<<FLEETVIEW-CONTINUE\nnew brief\nFLEETVIEW-CONTINUE>>>"
        );
        assert_eq!(read_handoff(text).as_deref(), Some("new brief"));
    }

    /// The brief tells the next session how to finish, which means naming the
    /// done marker inside the block. That is an instruction, not a sign-off:
    /// reading it as one stopped the loop at the first handoff.
    #[test]
    fn a_done_marker_inside_the_block_is_not_a_sign_off() {
        let text = concat!(
            "Ready.\n\n",
            "<<<FLEETVIEW-CONTINUE\n",
            "Say tomorrow's date, then emit <<<FLEETVIEW-DONE>>>.\n",
            "FLEETVIEW-CONTINUE>>>"
        );
        assert!(!says_done(text));
        assert_eq!(
            read_handoff(text).as_deref(),
            Some("Say tomorrow's date, then emit <<<FLEETVIEW-DONE>>>.")
        );
    }

    #[test]
    fn a_done_marker_of_its_own_still_ends_the_job() {
        assert!(says_done("All finished.\n\n<<<FLEETVIEW-DONE>>>"));
        // Before the block, after the block, and with no block at all.
        assert!(says_done(
            "<<<FLEETVIEW-DONE>>>\n<<<FLEETVIEW-CONTINUE\nx\nFLEETVIEW-CONTINUE>>>"
        ));
        assert!(says_done(
            "<<<FLEETVIEW-CONTINUE\nx\nFLEETVIEW-CONTINUE>>>\n<<<FLEETVIEW-DONE>>>"
        ));
        assert!(!says_done("nothing of the sort"));
    }
}

#[cfg(test)]
mod carry_tests {
    use super::{carry_forward, Activity};

    /// A turn with large tool results pushes the last assistant text out of
    /// the parsed window. The cell held the summary for a second and then
    /// fell to a dash; it keeps what it had instead.
    #[test]
    fn a_window_that_saw_nothing_keeps_the_last_answer() {
        let previous = Activity {
            doing: Some("Bash: npm test".into()),
            model: Some("claude-opus-5".into()),
            effort: Some("medium".into()),
            ..Activity::default()
        };
        let mut fresh = Activity::default();
        carry_forward(&mut fresh, &previous);

        assert_eq!(fresh.doing.as_deref(), Some("Bash: npm test"));
        assert_eq!(fresh.model.as_deref(), Some("claude-opus-5"));
        assert_eq!(fresh.effort.as_deref(), Some("medium"));
    }

    /// What the window did see wins, and a question that has been answered
    /// stays answered: "right now" is never carried.
    #[test]
    fn what_was_read_this_pass_is_not_overwritten() {
        let previous = Activity {
            doing: Some("Bash: npm test".into()),
            pending_question: Some("Which branch?".into()),
            ..Activity::default()
        };
        let mut fresh = Activity {
            doing: Some("Edit: src/api.rs".into()),
            ..Activity::default()
        };
        carry_forward(&mut fresh, &previous);

        assert_eq!(fresh.doing.as_deref(), Some("Edit: src/api.rs"));
        assert!(fresh.pending_question.is_none());
    }
}

#[cfg(test)]
mod usage_tests {
    use super::{count_line, Usage};

    /// Claude Code writes one record per content block and repeats the whole
    /// response's usage on each. Counting both would bill a two-block answer
    /// twice, which at Opus rates is not a rounding error.
    #[test]
    fn a_response_written_as_two_blocks_is_counted_once() {
        let block = |i: u32| {
            format!(
                r#"{{"type":"assistant","apiBlockIndex":{i},"message":{{"id":"msg_1","model":"claude-opus-5","usage":{{"input_tokens":2,"output_tokens":115,"cache_read_input_tokens":41110,"cache_creation_input_tokens":9568,"cache_creation":{{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":9568}}}}}}}}"#
            )
        };
        let mut usage = Usage::default();
        count_line(&mut usage, &block(0));
        count_line(&mut usage, &block(1));

        let totals = &usage.by_model["claude-opus-5"];
        assert_eq!(totals.requests, 1);
        assert_eq!(totals.output, 115);
        assert_eq!(totals.cache_read, 41110);
        // The hour-long entries cost twice what input does, so they are kept
        // apart from the five-minute ones.
        assert_eq!(totals.cache_write1h, 9568);
        assert_eq!(totals.cache_write5m, 0);
    }

    #[test]
    fn fast_mode_is_a_price_of_its_own() {
        let line = r#"{"type":"assistant","message":{"id":"msg_2","model":"claude-opus-5","usage":{"input_tokens":10,"output_tokens":20,"speed":"fast"}}}"#;
        let mut usage = Usage::default();
        count_line(&mut usage, line);
        assert_eq!(usage.by_model["claude-opus-5#fast"].output, 20);
    }

    /// A build that writes no per-TTL breakdown is counted at the cheaper
    /// write rate rather than having a TTL guessed for it.
    #[test]
    fn writes_without_a_breakdown_take_the_five_minute_rate() {
        let line = r#"{"type":"assistant","message":{"id":"m","model":"claude-sonnet-5","usage":{"cache_creation_input_tokens":500}}}"#;
        let mut usage = Usage::default();
        count_line(&mut usage, line);
        let totals = &usage.by_model["claude-sonnet-5"];
        assert_eq!(totals.cache_write5m, 500);
        assert_eq!(totals.cache_write1h, 0);
    }

    #[test]
    fn a_user_record_costs_nothing() {
        let mut usage = Usage::default();
        count_line(&mut usage, r#"{"type":"user","message":{"content":"hi"}}"#);
        count_line(&mut usage, "not json at all");
        assert!(usage.by_model.is_empty());
    }
}

#[cfg(test)]
mod conversation_tests {
    use super::render_conversation;

    const TURNS: &str = concat!(
        r#"{"type":"user","message":{"content":"add the sleep button"}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"On it."},{"type":"tool_use","name":"Read","input":{"file_path":"src/App.svelte"}}]}}"#,
        "\n",
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"…"}]}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Done."}]}}"#,
        "\n"
    );

    #[test]
    fn both_sides_of_the_conversation_are_rendered() {
        let out = render_conversation(TURNS, false);
        assert!(out.contains("You:\nadd the sleep button"));
        assert!(out.contains("Claude:\nOn it."));
        assert!(out.ends_with("Claude:\nDone."));
    }

    #[test]
    fn a_tool_call_is_one_line_and_its_result_is_not_shown() {
        let out = render_conversation(TURNS, false);
        assert!(out.contains("Read src/App.svelte"));
        // The tool result is the bulk of a transcript and none of what is
        // being read.
        assert!(!out.contains('…'));
    }

    #[test]
    fn a_clipped_read_says_so() {
        assert!(render_conversation(TURNS, true).starts_with("[earlier turns not shown]"));
        assert!(!render_conversation(TURNS, false).starts_with('['));
    }

    #[test]
    fn a_half_written_line_costs_only_itself() {
        let broken = format!("{TURNS}{{\"type\":\"user\",\"messa");
        assert!(render_conversation(&broken, false).contains("Claude:\nDone."));
    }
}
